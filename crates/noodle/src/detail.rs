//! Levels of detail, made by the engine. A big mesh is cut into patches of a couple of thousand triangles, and each patch
//! gets simpler versions of itself, with half the triangles of the one before and a note of how far it strays from the
//! original. Every frame, each patch in sight is drawn with the simplest version whose difference is too small to see: to the
//! graphics chip a triangle smaller than a pixel, or behind the player, costs as much as any other.
//!
//! Vertices are never moved or added: a version is only another list of triangles, so all of them share the vertices of the
//! original, whatever is stored with those.

use crate::ecs::FxMap;
use crate::host::bytes;
use crate::math::*;
use crate::mesh::*;

/// A mesh cut into patches, with every version of each.
#[derive(Clone, Debug, Default)]
pub struct Detail {
    pub patches: Vec<Patch>,
    /// The mesh as one, for when it is far off or there are many of it: all of it first, then simpler and simpler. `error` is
    /// how far off it can look, in the mesh's own metres. The borders of patches have to stay, or gaps would open where a
    /// neighbour is drawn at another level. These have no such borders, so they get much simpler.
    pub levels: Vec<Part>,
    /// Level after level, and patch after patch in each, so what is drawn together mostly sits together. Then the rest of
    /// `levels`.
    pub indices: Vec<u32>,
}
#[derive(Clone, Debug)]
pub struct Patch {
    pub center: Vec3,
    pub radius: f32,
    /// All of it first. A patch that can't be made as simple as the others repeats its last.
    pub levels: Vec<Part>,
}
/// A stretch of the indices.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Part {
    pub first: u32,
    pub count: u32,
    pub error: f32,
}
struct Level {
    indices: Vec<u32>,
    error: f32,
}

/// Meshes with fewer triangles than this are left alone.
pub(crate) const WORTH_IT: usize = 256;
/// The simplest version of a patch has about this many.
const FEWEST: usize = 24;
const MOST_LEVELS: usize = 12;
/// How many levels of the patches are put together before the borders are let go.
const AS_ONE: usize = 2;
/// Triangles in a patch, at most.
const PATCH: usize = 2048;

/// The sum of squared distances to a set of planes, as a function of a point.
#[derive(Clone, Copy, Default)]
struct Quadric {
    xx: f32,
    yy: f32,
    zz: f32,
    xy: f32,
    xz: f32,
    yz: f32,
    b: Vec3,
    c: f32,
    weight: f32,
}
impl Quadric {
    fn plane(n: Vec3, d: f32, w: f32) -> Quadric {
        Quadric { xx: n.x * n.x * w, yy: n.y * n.y * w, zz: n.z * n.z * w, xy: n.x * n.y * w, xz: n.x * n.z * w, yz: n.y * n.z * w, b: n * (d * w), c: d * d * w, weight: w }
    }
    fn add(&mut self, o: &Quadric) {
        self.xx += o.xx;
        self.yy += o.yy;
        self.zz += o.zz;
        self.xy += o.xy;
        self.xz += o.xz;
        self.yz += o.yz;
        self.b += o.b;
        self.c += o.c;
        self.weight += o.weight;
    }
    /// How far off a point is, on average.
    fn error(&self, p: Vec3) -> f32 {
        let q = self.xx * p.x * p.x + self.yy * p.y * p.y + self.zz * p.z * p.z + 2.0 * (self.xy * p.x * p.y + self.xz * p.x * p.z + self.yz * p.y * p.z + self.b.dot(p)) + self.c;
        (q.abs() / self.weight.max(1e-20)).sqrt()
    }
}

/// How a point would best move: its cost and where to. Worked out again when something near it changed.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Unknown,
    None,
    To(f32, u32),
}

struct Work {
    /// The mesh's numbers for the vertices here.
    ids: Vec<u32>,
    /// Everything but the position that a vertex carries: `kinds` numbers each.
    traits: Vec<f32>,
    kinds: usize,
    ways: Vec<Way>,
    /// The surface's own direction at each point, from the original: a face may never turn its back on it.
    out: Vec<Vec3>,
    /// Sized so that the whole mesh is about 1 across: single precision goes further.
    points: Vec<Vec3>,
    /// Which point each vertex sits on. Vertices share one where the surface has a crease or a seam in its picture.
    at: Vec<u32>,
    triangles: Vec<[u32; 3]>,
    quadrics: Vec<Quadric>,
    /// Triangles around each point.
    first: Vec<u32>,
    around: Vec<u32>,
    /// On an open edge, or somewhere too knotted to touch.
    edge: Vec<bool>,
    stuck: Vec<bool>,
}

impl Work {
    /// `mine`: the triangles of one patch. `shared`: vertices that other patches have too, which have to stay.
    fn new(mesh: &Mesh, spot: &[u32], mine: &[[u32; 3]], shared: &[bool]) -> (Work, f32) {
        let far = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        // Only the vertices it uses, under numbers of its own.
        let mut ids: Vec<u32> = mine.iter().flatten().copied().collect();
        ids.sort_unstable();
        ids.dedup();
        let local = |i: u32| ids.binary_search(&i).unwrap() as u32;
        let (lo, hi) = ids.iter().map(|i| mesh.vertices[*i as usize].pos).fold(far, |(l, h), p| (l.min(p), h.max(p)));
        let size = (hi - lo).max_element().max(1e-9);
        let mut points = Vec::new();
        let mut known: FxMap<u32, u32> = FxMap::default();
        let at: Vec<u32> = (ids.iter())
            .map(|i| {
                let v = &mesh.vertices[*i as usize];
                *known.entry(spot[*i as usize]).or_insert_with(|| {
                    points.push((v.pos - lo) / size);
                    points.len() as u32 - 1
                })
            })
            .collect();
        let whole = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| at[i as usize]);
            a != b && b != c && c != a
        };
        let triangles: Vec<[u32; 3]> = mine.iter().map(|t| t.map(local)).filter(whole).collect();
        let n = points.len();
        // Traits that never change in this mesh can't be told apart, so leave them out.
        let mut kinds: Vec<Box<dyn Fn(usize) -> f32>> = Vec::new();
        let (v, ids) = (&mesh.vertices, &ids);
        for k in 0..3 {
            kinds.push(Box::new(move |i| v[ids[i] as usize].normal[k] as f32 / 127.0 * 0.5));
        }
        for k in 0..4 {
            kinds.push(Box::new(move |i| v[ids[i] as usize].color[k] as f32 / 255.0));
        }
        if !mesh.uv.is_empty() {
            (0..2).for_each(|k| kinds.push(Box::new(move |i| mesh.uv[ids[i] as usize][k])));
        }
        for d in mesh.data.iter().filter(|d| !d.is_empty()) {
            (0..4).for_each(|k| kinds.push(Box::new(move |i| d[ids[i] as usize][k])));
        }
        kinds.retain(|f| (1..ids.len()).any(|i| f(i) != f(0)));
        let traits = (0..ids.len()).flat_map(|i| kinds.iter().map(move |f| f(i))).collect();
        let kinds = kinds.len();
        let mut w = Work { ids: Vec::new(), traits, kinds, ways: vec![Way::Unknown; n], out: vec![Vec3::ZERO; n], points, at, triangles, quadrics: vec![Quadric::default(); n], first: Vec::new(), around: Vec::new(), edge: vec![false; n], stuck: vec![false; n] };
        w.look_around();
        for t in &w.triangles {
            let [a, b, c] = t.map(|i| w.at[i as usize]);
            let [p, q, r] = [a, b, c].map(|i| w.points[i as usize]);
            let n = (q - p).cross(r - p);
            let area = n.len();
            if area > 1e-14 {
                let n = n / area;
                let plane = Quadric::plane(n, -n.dot(p), area);
                for i in [a, b, c] {
                    w.quadrics[i as usize].add(&plane);
                    w.out[i as usize] += n * area;
                }
            }
        }
        // Open edges must not shrink: hold them with a wall standing on each.
        let mut walls = Vec::new();
        for t in &w.triangles {
            let ids = t.map(|i| w.at[i as usize]);
            let [p, q, r] = ids.map(|i| w.points[i as usize]);
            let n = (q - p).cross(r - p).normalize();
            for k in 0..3 {
                let (a, b) = (ids[k], ids[(k + 1) % 3]);
                match w.shared(a, b) {
                    1 => {
                        let (p, q) = (w.points[a as usize], w.points[b as usize]);
                        let side = (q - p).cross(n).normalize();
                        walls.push((a, b, Quadric::plane(side, -side.dot(p), (q - p).len2() * 8.0)));
                    }
                    2 => {}
                    _ => (w.stuck[a as usize], w.stuck[b as usize]) = (true, true),
                }
            }
        }
        for (a, b, q) in walls {
            for i in [a, b] {
                w.quadrics[i as usize].add(&q);
                w.edge[i as usize] = true;
            }
        }
        for (i, id) in ids.iter().enumerate() {
            if shared[*id as usize] {
                let p = w.at[i] as usize;
                w.stuck[p] = true;
            }
        }
        w.ids = ids.clone();
        (w, size)
    }
    fn look_around(&mut self) {
        let n = self.points.len();
        self.first.clear();
        self.first.resize(n + 1, 0);
        for i in self.triangles.iter().flatten() {
            self.first[self.at[*i as usize] as usize + 1] += 1;
        }
        for i in 0..n {
            self.first[i + 1] += self.first[i];
        }
        let mut next = self.first.clone();
        self.around.clear();
        self.around.resize(self.triangles.len() * 3, 0);
        for (t, v) in self.triangles.iter().enumerate() {
            for i in v {
                let p = self.at[*i as usize] as usize;
                self.around[next[p] as usize] = t as u32;
                next[p] += 1;
            }
        }
    }
    fn ring(&self, p: u32) -> impl Iterator<Item = &[u32; 3]> {
        self.around[self.first[p as usize] as usize..self.first[p as usize + 1] as usize].iter().map(|t| &self.triangles[*t as usize])
    }
    fn has(&self, t: &[u32; 3], p: u32) -> bool {
        t.iter().any(|i| self.at[*i as usize] == p)
    }
    /// How many triangles have both.
    fn shared(&self, a: u32, b: u32) -> usize {
        self.ring(a).filter(|t| self.has(t, b)).count()
    }
    fn traits(&self, v: u32) -> &[f32] {
        &self.traits[v as usize * self.kinds..(v as usize + 1) * self.kinds]
    }
    fn unlike(&self, a: u32, b: u32) -> f32 {
        self.traits(a).iter().zip(self.traits(b)).map(|(a, b)| (a - b) * (a - b)).sum::<f32>()
    }
    /// Which vertex of `q` each vertex of `p` turns into when `p` moves there.
    fn pairs(&self, p: u32, q: u32, out: &mut Vec<(u32, u32, bool)>) -> bool {
        out.clear();
        for t in self.ring(p) {
            let mine = *t.iter().find(|i| self.at[**i as usize] == p).unwrap();
            let Some(theirs) = t.iter().find(|i| self.at[**i as usize] == q) else { continue };
            match out.iter().find(|o| o.0 == mine) {
                Some(o) if o.1 != *theirs => return false,
                Some(_) => {}
                None => out.push((mine, *theirs, true)),
            }
        }
        // Across a crease from there: take whichever is most like it.
        for t in self.ring(p) {
            let mine = *t.iter().find(|i| self.at[**i as usize] == p).unwrap();
            if out.iter().any(|o| o.0 == mine) {
                continue;
            }
            let there = self.ring(q).map(|t| *t.iter().find(|i| self.at[**i as usize] == q).unwrap());
            let Some(best) = there.min_by(|a, b| self.unlike(*a, mine).total_cmp(&self.unlike(*b, mine))) else { return false };
            out.push((mine, best, false));
        }
        true
    }
    /// What it costs to move `p` to `q`, in lengths; nothing if that would tear or fold the surface.
    fn cost(&self, p: u32, q: u32, far: f32, pairs: &mut Vec<(u32, u32, bool)>) -> Option<f32> {
        let shared = self.shared(p, q);
        if shared == 0 || shared > 2 || self.edge[p as usize] && !(self.edge[q as usize] && shared == 1) {
            return None;
        }
        // Neighbours of both that aren't on a shared triangle: joining the two would pinch the surface there.
        let mut both = 0;
        let mut seen: [u32; 32] = [u32::MAX; 32];
        let mut n = 0;
        for i in self.ring(p).flatten() {
            let x = self.at[*i as usize];
            if x == p || x == q || seen[..n].contains(&x) {
                continue;
            }
            if n == seen.len() {
                return None;
            }
            seen[n] = x;
            n += 1;
            both += self.ring(q).any(|t| self.has(t, x)) as usize;
        }
        if both != shared || !self.pairs(p, q, pairs) {
            return None;
        }
        let (from, to) = (self.points[p as usize], self.points[q as usize]);
        let length = from.distance(to);
        // Where the old point ends up on the new surface, and what is painted there compared with what was.
        let mut near = (f32::MAX, 0.0f32);
        for t in self.ring(p).filter(|t| !self.has(t, q)) {
            let old = t.map(|i| self.points[self.at[i as usize] as usize]);
            let k = t.iter().position(|i| self.at[*i as usize] == p).unwrap();
            let mut new = old;
            new[k] = to;
            let (n0, n1) = ((old[1] - old[0]).cross(old[2] - old[0]), (new[1] - new[0]).cross(new[2] - new[0]));
            // Nor may it fold over, bit by bit, until it faces away from what was there to begin with.
            let away = |i: u32| n1.dot(self.out[self.at[i as usize] as usize]) <= 0.0 && n0.dot(self.out[self.at[i as usize] as usize]) > 0.0;
            if n0.dot(n1) <= 0.35 * n0.len() * n1.len() || n1.dot(self.out[q as usize]) <= 0.0 && n0.dot(self.out[p as usize]) > 0.0 || t.iter().any(|i| self.at[*i as usize] != p && away(*i)) {
                return None;
            }
            let pair = pairs.iter().find(|x| x.0 == t[k]).unwrap();
            let [a, b, c] = weights(from, &new);
            let spot = new[0] * a + new[1] * b + new[2] * c;
            let away = spot.distance(from);
            if away < near.0 {
                let mut ids = *t;
                ids[k] = pair.1;
                let [x, y, z] = ids.map(|i| self.traits(i));
                let was = self.traits(t[k]);
                let off = (0..self.kinds).map(|i| x[i] * a + y[i] * b + z[i] * c - was[i]).map(|d| d * d).sum::<f32>().sqrt();
                near = (away, off);
            }
        }
        let mut off = if near.0 == f32::MAX { 0.0 } else { near.1 };
        for (mine, theirs, joined) in pairs.iter() {
            if !joined {
                off = off.max(self.unlike(*mine, *theirs).sqrt());
            }
        }
        Some(far + off * length)
    }
    /// The cheapest way for a point to go.
    fn best_way(&self, p: u32, pairs: &mut Vec<(u32, u32, bool)>) -> Way {
        if self.stuck[p as usize] || self.first[p as usize] == self.first[p as usize + 1] {
            return Way::None;
        }
        // Distances are quick to work out and never more than the whole cost, so they say where to look first.
        let mut near = [(f32::MAX, u32::MAX); 24];
        let mut n = 0;
        for q in self.ring(p).flatten().map(|i| self.at[*i as usize]) {
            if q == p || n == near.len() || near[..n].iter().any(|x| x.1 == q) {
                continue;
            }
            let mut both = self.quadrics[p as usize];
            both.add(&self.quadrics[q as usize]);
            near[n] = (both.error(self.points[q as usize]), q);
            n += 1;
        }
        near[..n].sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut best = Way::None;
        for (far, q) in &near[..n] {
            if matches!(best, Way::To(c, _) if c <= *far) {
                break;
            }
            if let Some(c) = self.cost(p, *q, *far, pairs)
                && !matches!(best, Way::To(b, _) if b <= c)
            {
                best = Way::To(c, *q);
            }
        }
        best
    }
    /// One round of collapses that don't touch each other, cheapest first, down to `target` triangles. Returns the worst one.
    fn round(&mut self, target: usize) -> Option<f32> {
        self.look_around();
        let mut pairs = Vec::new();
        let mut wanted: Vec<(f32, u32, u32)> = Vec::new();
        for p in 0..self.points.len() as u32 {
            if self.ways[p as usize] == Way::Unknown {
                self.ways[p as usize] = self.best_way(p, &mut pairs);
            }
            if let Way::To(c, q) = self.ways[p as usize] {
                wanted.push((c, p, q));
            }
        }
        if wanted.is_empty() {
            return None;
        }
        wanted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        // Only the cheaper part of them: a dear one now may have a cheaper way next round.
        let need = (self.triangles.len() - target).div_ceil(2);
        let dear = wanted[(need * 3 / 2).min(wanted.len() - 1)].0.max(1e-7);
        let mut touched = vec![false; self.points.len()];
        let mut to: Vec<u32> = (0..self.at.len() as u32).collect();
        let (mut worst, mut gone) = (0.0f32, 0);
        for (cost, p, q) in wanted {
            if cost > dear || gone >= self.triangles.len() - target {
                break;
            }
            if touched[p as usize] || touched[q as usize] || self.ring(p).flatten().any(|i| touched[self.at[*i as usize] as usize]) {
                continue;
            }
            self.pairs(p, q, &mut pairs);
            pairs.iter().for_each(|(a, b, _)| to[*a as usize] = *b);
            gone += self.shared(p, q);
            for i in self.around[self.first[p as usize] as usize..self.first[p as usize + 1] as usize].iter().flat_map(|t| self.triangles[*t as usize]) {
                touched[self.at[i as usize] as usize] = true;
            }
            let moved = self.quadrics[p as usize];
            self.quadrics[q as usize].add(&moved);
            worst = worst.max(cost);
        }
        if gone == 0 {
            return None;
        }
        // Whoever is next to a change has to think again.
        for t in &self.triangles {
            let ids = t.map(|i| self.at[i as usize] as usize);
            if ids.iter().any(|i| touched[*i]) {
                ids.iter().for_each(|i| self.ways[*i] = Way::Unknown);
            }
        }
        let at = &self.at;
        self.triangles.iter_mut().for_each(|t| *t = t.map(|i| to[i as usize]));
        self.triangles.retain(|t| {
            let [a, b, c] = t.map(|i| at[i as usize]);
            a != b && b != c && c != a
        });
        Some(worst)
    }
}

/// How much of each corner there is at the spot of a triangle nearest to `p`, close enough.
fn weights(p: Vec3, [a, b, c]: &[Vec3; 3]) -> [f32; 3] {
    let (u, v, w) = (*b - *a, *c - *a, p - *a);
    let (uu, uv, vv, wu, wv) = (u.dot(u), u.dot(v), v.dot(v), w.dot(u), w.dot(v));
    let d = (uu * vv - uv * uv).max(1e-20);
    let (y, z) = (((vv * wu - uv * wv) / d).clamp(0.0, 1.0), ((uu * wv - uv * wu) / d).clamp(0.0, 1.0));
    let over = (y + z).max(1.0);
    [1.0 - (y + z) / over, y / over, z / over]
}

/// Simpler and simpler versions of a patch, until it can't be told any more simply.
fn simpler(mesh: &Mesh, spot: &[u32], mine: &[[u32; 3]], shared: &[bool]) -> Vec<Level> {
    let (mut w, size) = Work::new(mesh, spot, mine, shared);
    let mut out: Vec<Level> = Vec::new();
    let mut error = 0.0f32;
    let mut last = w.triangles.len();
    while out.len() < MOST_LEVELS && last > FEWEST {
        let target = (last / 2).max(FEWEST);
        while w.triangles.len() > target {
            let Some(e) = w.round(target) else { break };
            error = error.max(e);
        }
        // Not worth a level of its own, and it won't get better.
        if w.triangles.len() * 5 > last * 4 {
            break;
        }
        last = w.triangles.len();
        // What was added up is an average over the faces around a point. The deepest dent is about twice that.
        let indices = w.triangles.iter().flatten().map(|i| w.ids[*i as usize]).collect();
        out.push(Level { indices, error: error * size * 2.0 });
    }
    out
}

/// Vertices in the same place get the same number: that of the first of them. Where a surface meets itself, rounding can
/// leave a gap far too small to see, so nearly the same will do.
fn spots(mesh: &Mesh) -> Vec<u32> {
    let far = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    let (lo, hi) = mesh.vertices.iter().fold(far, |(l, h), v| (l.min(v.pos), h.max(v.pos)));
    let size = (hi - lo).max_element().max(1e-9);
    let mut known: FxMap<[i32; 3], u32> = FxMap::default();
    let one = |(i, v): (usize, &Vertex)| {
        let p = (v.pos - lo) / size;
        *known.entry([p.x, p.y, p.z].map(|x| (x * 2e5).round() as i32)).or_insert(i as u32)
    };
    mesh.vertices.iter().enumerate().map(one).collect()
}

/// Cut triangles into patches of neighbours. Small separate things (a lantern, a flower) stay whole.
fn cut(mesh: &Mesh, spot: &[u32]) -> Vec<Vec<[u32; 3]>> {
    let triangles: Vec<[u32; 3]> = mesh.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    if triangles.len() <= PATCH {
        return vec![triangles];
    }
    // What hangs together, by the vertices triangles share, and those in the same spot.
    let mut root: Vec<u32> = (0..mesh.vertices.len() as u32).collect(); // of spots
    fn find(r: &mut [u32], mut i: u32) -> u32 {
        while r[i as usize] != i {
            r[i as usize] = r[r[i as usize] as usize];
            i = r[i as usize];
        }
        i
    }
    for t in &triangles {
        for i in &t[1..] {
            let (a, b) = (find(&mut root, spot[t[0] as usize]), find(&mut root, spot[*i as usize]));
            root[a as usize] = b;
        }
    }
    let mut things: FxMap<u32, Vec<[u32; 3]>> = FxMap::default();
    triangles.iter().for_each(|t| things.entry(find(&mut root, spot[t[0] as usize])).or_default().push(*t));
    let mut things: Vec<_> = things.into_iter().collect();
    things.sort_unstable_by_key(|t| t.0);
    let middle = |ts: &[[u32; 3]]| ts.iter().flatten().fold(Vec3::ZERO, |m, i| m + mesh.vertices[*i as usize].pos) / (ts.len() * 3) as f32;
    let mut units: Vec<(Vec3, Vec<[u32; 3]>)> = Vec::new();
    for (_, ts) in things {
        if ts.len() <= PATCH / 4 {
            units.push((middle(&ts), ts));
        } else {
            units.extend(ts.into_iter().map(|t| (middle(&[t]), vec![t])));
        }
    }
    // Halve them, across the longest side, until each lot is small enough.
    let (mut todo, mut out) = (vec![units], Vec::new());
    while let Some(mut u) = todo.pop() {
        let total: usize = u.iter().map(|u| u.1.len()).sum();
        if total <= PATCH || u.len() < 2 {
            out.push(u.into_iter().flat_map(|u| u.1).collect());
            continue;
        }
        let far = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let (lo, hi) = u.iter().fold(far, |(l, h), u| (l.min(u.0), h.max(u.0)));
        let d = hi - lo;
        let side = |p: Vec3| if d.x >= d.y && d.x >= d.z { p.x } else if d.y >= d.z { p.y } else { p.z };
        u.sort_by(|a, b| side(a.0).total_cmp(&side(b.0)));
        let (mut n, mut at) = (0, 0);
        while at + 1 < u.len() && n * 2 < total {
            n += u[at].1.len();
            at += 1;
        }
        let rest = u.split_off(at.max(1));
        todo.extend([rest, u]);
    }
    out
}

/// Cut a mesh into patches and make the simpler versions of each. Nothing if it isn't worth it.
pub fn detail(mesh: &Mesh) -> Detail {
    let whole = mesh.indices.len() / 3;
    if whole < WORTH_IT {
        return Detail::default();
    }
    let spot = spots(mesh);
    let flat = |t: &[u32]| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| spot[i as usize]);
        a == b || b == c || c == a
    };
    // Triangles without a size: a few come with round things, but many mean that a shader gives them one.
    if mesh.indices.chunks_exact(3).filter(|t| flat(t)).count() * 10 > whole {
        return Detail::default();
    }
    let patches = cut(mesh, &spot);
    // Points that more than one patch uses hold still, or gaps would open between them.
    let mut shared = vec![false; mesh.vertices.len()];
    if patches.len() > 1 {
        const NOBODY: u32 = u32::MAX;
        const MANY: u32 = u32::MAX - 1;
        let mut owner = vec![NOBODY; mesh.vertices.len()];
        for (k, p) in patches.iter().enumerate() {
            for i in p.iter().flatten() {
                let o = &mut owner[spot[*i as usize] as usize];
                *o = if *o == NOBODY || *o == k as u32 { k as u32 } else { MANY };
            }
        }
        (0..shared.len()).for_each(|i| shared[i] = owner[spot[i] as usize] == MANY);
    }
    let made: Vec<Vec<Level>> = patches.iter().map(|p| simpler(mesh, &spot, p, &shared)).collect();
    let most = made.iter().map(|m| m.len()).max().unwrap_or(0);
    // Things in the wind reach a little further than their vertices say.
    let loose = if mesh.data[0].is_empty() { 0.0 } else { 0.4 };
    let mut out = Detail::default();
    for p in &patches {
        let far = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let spots = || p.iter().flatten().map(|i| mesh.vertices[*i as usize].pos);
        let (lo, hi) = spots().fold(far, |(l, h), p| (l.min(p), h.max(p)));
        let center = (lo + hi) * 0.5;
        out.patches.push(Patch { center, radius: spots().fold(0.0f32, |r, p| r.max(p.distance(center))) + loose, levels: Vec::new() });
    }
    for level in 0..=most {
        let first = out.indices.len() as u32;
        let mut worst = 0.0f32;
        for (k, p) in patches.iter().enumerate() {
            let start = out.indices.len() as u32;
            let error = match made[k].get(..level).and_then(|m| m.last()).or(made[k].last()).filter(|_| level > 0) {
                Some(l) => {
                    out.indices.extend_from_slice(&l.indices);
                    l.error
                }
                None => {
                    out.indices.extend(p.iter().flatten());
                    0.0
                }
            };
            worst = worst.max(error);
            out.patches[k].levels.push(Part { first: start, count: out.indices.len() as u32 - start, error });
        }
        if level <= AS_ONE || patches.len() == 1 {
            out.levels.push(Part { first, count: out.indices.len() as u32 - first, error: worst });
        }
    }
    // From there on without borders.
    if patches.len() > 1 {
        let so_far = *out.levels.last().unwrap();
        let start: Vec<[u32; 3]> = out.indices[so_far.first as usize..].iter().take(so_far.count as usize).copied().collect::<Vec<_>>().chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
        shared.fill(false);
        for l in simpler(mesh, &spot, &start, &shared) {
            let first = out.indices.len() as u32;
            out.indices.extend_from_slice(&l.indices);
            out.levels.push(Part { first, count: l.indices.len() as u32, error: so_far.error + l.error });
        }
    }
    out
}

/// A mesh as bytes, for the worker that makes its levels.
pub(crate) fn pack(m: &Mesh) -> Vec<u8> {
    let (n, has) = (m.vertices.len(), |d: usize| (d > 0) as u32);
    let head = [n as u32, m.indices.len() as u32, has(m.uv.len()), has(m.data[0].len()), has(m.data[1].len()), has(m.data[2].len())];
    let mut out = bytes(&head).to_vec();
    out.extend_from_slice(bytes(&m.vertices));
    out.extend_from_slice(bytes(&m.uv));
    m.data.iter().for_each(|d| out.extend_from_slice(bytes(d)));
    out.extend_from_slice(bytes(&m.indices));
    out
}
fn unpack(b: &[u8]) -> Mesh {
    let word = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
    let float = |i: usize| f32::from_bits(word(i));
    let (n, count) = (word(0) as usize, word(1) as usize);
    let mut at = 6;
    let mut m = Mesh::default();
    for i in 0..n {
        let k = at + i * 5;
        m.vertices.push(Vertex { pos: vec3(float(k), float(k + 1), float(k + 2)), normal: word(k + 3).to_le_bytes().map(|x| x as i8), color: word(k + 4).to_le_bytes() });
    }
    at += n * 5;
    if word(2) > 0 {
        m.uv = (0..n).map(|i| [float(at + i * 2), float(at + i * 2 + 1)]).collect();
        at += n * 2;
    }
    for k in 0..3 {
        if word(3 + k) > 0 {
            m.data[k] = (0..n).map(|i| [0, 1, 2, 3].map(|c| float(at + i * 4 + c))).collect();
            at += n * 4;
        }
    }
    m.indices = (at..at + count).map(word).collect();
    m
}
/// What the worker does: a packed mesh in, its packed detail out. The page may keep the indices, which come last and are most
/// of it, and pass on the rest: `noodle.js` counts on the fourth word being how many there are.
pub fn work(b: &[u8]) -> Vec<u8> {
    let d = detail(&unpack(b));
    let each = d.patches.first().map_or(0, |p| p.levels.len());
    let mut out = bytes(&[d.patches.len() as u32, d.levels.len() as u32, each as u32, d.indices.len() as u32]).to_vec();
    out.extend_from_slice(bytes(&d.levels));
    for p in &d.patches {
        out.extend_from_slice(bytes(&[p.center.x, p.center.y, p.center.z, p.radius]));
        out.extend_from_slice(bytes(&p.levels));
    }
    out.extend_from_slice(bytes(&d.indices));
    out
}
pub(crate) fn read(b: &[u8]) -> Detail {
    let words: Vec<u32> = b.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
    if words.len() < 4 {
        return Detail::default();
    }
    let (patches, levels, each) = (words[0], words[1] as usize, words[2] as usize);
    let mut at = 4;
    let mut take = |n: usize| {
        at += n;
        &words[at - n..at]
    };
    let part = |w: &[u32]| Part { first: w[0], count: w[1], error: f32::from_bits(w[2]) };
    let mut out = Detail { levels: take(levels * 3).chunks_exact(3).map(part).collect(), ..Default::default() };
    for _ in 0..patches {
        let [x, y, z, radius] = [0, 1, 2, 3].map(|_| f32::from_bits(take(1)[0]));
        out.patches.push(Patch { center: vec3(x, y, z), radius, levels: take(each * 3).chunks_exact(3).map(part).collect() });
    }
    out.indices = words[at..].to_vec();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meshes_survive_the_post() {
        let mut m = Mesh::unit_sphere(40);
        m.uv = (0..m.vertices.len()).map(|i| [i as f32, 0.5]).collect();
        m.data[1] = (0..m.vertices.len()).map(|i| [i as f32, 1.0, 2.0, 3.0]).collect();
        let (there, here) = (read(&work(&pack(&m))), detail(&m));
        assert!(here.levels.len() > 3 && there.levels == here.levels && there.indices == here.indices && here.patches.len() > 1 && here.patches.iter().zip(&there.patches).all(|(a, b)| a.levels == b.levels && a.center == b.center));
    }

    fn levels(m: &Mesh) -> Vec<Level> {
        let d = detail(m);
        d.levels.iter().skip(1).map(|l| Level { indices: d.indices[l.first as usize..][..l.count as usize].to_vec(), error: l.error }).collect()
    }

    /// Patches at any mix of levels still fit each other, and each patch holds what it says.
    #[test]
    fn patches_fit_together() {
        let m = Mesh::icosphere(5);
        let d = detail(&m);
        println!("{} patches, {} levels", d.patches.len(), d.levels.len());
        assert!(d.patches.len() >= 10 && d.levels.len() > 4);
        for mix in 0..20 {
            let mut edges = std::collections::HashSet::new();
            let mut n = 0;
            for (k, p) in d.patches.iter().enumerate() {
                let l = p.levels[(k * 7 + mix * 3) % p.levels.len()];
                for t in d.indices[l.first as usize..][..l.count as usize].chunks_exact(3) {
                    for i in 0..3 {
                        assert!(m.vertices[t[i] as usize].pos.distance(p.center) <= p.radius + 1e-5);
                        n += edges.insert((t[i], t[(i + 1) % 3])) as usize;
                    }
                }
            }
            assert!(n == edges.len() && edges.iter().all(|(a, b)| edges.contains(&(*b, *a))), "a gap opened");
        }
    }

    /// Every version of a ball stays as close to round as it says, closed, and facing out.
    #[test]
    fn simpler_balls_are_still_balls() {
        for m in [Mesh::unit_sphere(71), Mesh::icosphere(5)] {
            let all = levels(&m);
            println!("from {} triangles", m.indices.len() / 3);
            assert!(all.len() >= 5, "{}", all.len());
            for l in &all {
                let mut off = 0.0f32;
                let mut edges = std::collections::HashMap::new();
                let bits = |i: u32| { let p = m.vertices[i as usize].pos; [p.x, p.y, p.z].map(|x| (x * 5e4).round() as i32) };
                for t in l.indices.chunks_exact(3) {
                    let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize].pos);
                    let n = (b - a).cross(c - a).normalize();
                    assert!(n.dot(a + b + c) > 0.0, "a triangle faces in: {} left, {a:?} {b:?} {c:?}", l.indices.len() / 3);
                    off = off.max(1.0 - ((a + b + c) / 3.0).len());
                    (0..3).for_each(|k| *edges.entry((bits(t[k]), bits(t[(k + 1) % 3]))).or_insert(0) += 1);
                }
                println!("{:6} triangles, says {:.5}, deepest dent {off:.5}", l.indices.len() / 3, l.error);
                assert!(edges.iter().all(|((a, b), n)| *n == 1 && edges.contains_key(&(*b, *a))), "there is a hole");
                assert!(off < l.error * 1.6 + 1e-4);
            }
        }
    }

    /// Flat ground goes down to nearly nothing without moving its edges; paint on it is kept.
    #[test]
    fn flat_things_keep_their_outline_and_their_paint() {
        let grid = |paint: &dyn Fn(usize, usize) -> [u8; 4]| {
            let mut m = Mesh::default();
            for r in 0..=40 {
                for c in 0..=40 {
                    let i = m.vertex(vec3(c as f32 * 0.1, 0.0, r as f32 * -0.1), Vec3::Y) as usize;
                    m.vertices[i].color = paint(r, c);
                    m.uv.push([c as f32 / 40.0, r as f32 / 40.0]);
                }
            }
            for r in 0..40 {
                for c in 0..40 {
                    let a = r * 41 + c;
                    m.indices.extend([a, a + 1, a + 41, a + 1, a + 42, a + 41]);
                }
            }
            m
        };
        let area = |m: &Mesh, l: &Level| -> f32 {
            l.indices.chunks_exact(3).map(|t| { let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize].pos); (b - a).cross(c - a).y * 0.5 }).sum()
        };
        let plain = grid(&|_, _| [255; 4]);
        let last = levels(&plain).pop().unwrap();
        println!("plain: {} triangles, error {}", last.indices.len() / 3, last.error);
        assert!(last.indices.len() / 3 <= 48 && last.error < 1e-3 && (area(&plain, &last) - 16.0).abs() < 1e-3);
        let spotted = grid(&|r, c| if (r / 8 + c / 8) % 2 == 0 { [255; 4] } else { [30, 30, 30, 255] });
        for l in levels(&spotted) {
            println!("spotted: {} triangles, error {}", l.indices.len() / 3, l.error);
            assert!((area(&spotted, &l) - 16.0).abs() < 1e-2 + l.error * 16.0);
            assert!(l.indices.len() / 3 > 200 || l.error > 0.02, "the pattern went without a word");
        }
    }

    /// Odd meshes: loose triangles, doubled ones, needles, everything in one spot.
    #[test]
    fn broken_meshes_do_no_harm() {
        let mut seed = 5u32;
        let mut r = move || { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; seed };
        for kind in 0..60 {
            let mut m = Mesh::default();
            let n = 40 + r() % 400;
            for _ in 0..n {
                let p = vec3((r() % 7) as f32, (r() % 7) as f32, if kind % 3 == 0 { 0.0 } else { (r() % 7) as f32 }) * if kind % 5 == 0 { 0.0 } else { 1e-3 };
                m.vertex(p, Vec3::Y);
            }
            m.indices = (0..900 + r() % 900).map(|_| r() % n).collect();
            m.indices.truncate(m.indices.len() / 3 * 3);
            for l in levels(&m) {
                assert!(l.error.is_finite() && l.indices.len().is_multiple_of(3) && l.indices.iter().all(|i| *i < n));
            }
        }
        assert!(levels(&Mesh::default()).is_empty());
    }

    /// `cargo test --release -- --ignored --nocapture how_long`
    #[test]
    #[ignore]
    fn how_long() {
        for d in [20, 71, 220] {
            let m = Mesh::unit_sphere(d);
            let t = std::time::Instant::now();
            let n = detail(&m).levels.len();
            println!("{} triangles: {n} levels in {:.1} ms", m.indices.len() / 3, t.elapsed().as_secs_f64() * 1e3);
        }
    }
}
