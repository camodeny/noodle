//! Ground as a grid of heights: what a landscape collides with. A ray or a body only looks at the grid squares under it,
//! so the size of the landscape costs nothing.

use crate::math::*;
use crate::shape::*;

/// A grid of heights around the body's position, `cell` metres apart, stored row by row: X runs fastest, then Z.
/// Each square is two flat triangles, cut from its +X corner to its +Z corner. A mesh drawn the same way fits exactly.
/// Everything below the surface is solid.
#[derive(Debug)]
pub struct Heights {
    pub cols: usize,
    pub rows: usize,
    pub cell: f32,
    pub heights: Vec<f32>,
    pub low: f32,
    pub high: f32,
}

/// Where a body and the ground come together, in the ground's frame.
#[derive(Clone, Copy, Default)]
struct Spot {
    on: Vec3,
    n: Vec3,
    sep: f32,
}
/// The deepest few dozen spots.
struct Spots {
    list: [Spot; 48],
    count: usize,
}
impl Spots {
    fn new() -> Spots {
        Spots { list: [Spot::default(); 48], count: 0 }
    }
    fn push(&mut self, s: Spot) {
        // Several ridges meet at a peak and all find it.
        let twin = self.list[..self.count].iter_mut().find(|o| (o.on - s.on).len2() < 0.003 * 0.003 && o.n.dot(s.n) > 0.97);
        if let Some(o) = twin {
            if s.sep < o.sep {
                *o = s;
            }
        } else if self.count < self.list.len() {
            self.list[self.count] = s;
            self.count += 1;
        } else if let Some(worst) = self.list.iter_mut().max_by(|a, b| a.sep.total_cmp(&b.sep)).filter(|w| w.sep > s.sep) {
            *worst = s;
        }
    }
    /// Take out the spot with the smallest gap.
    fn pop_deepest(&mut self) -> Option<Spot> {
        let i = (0..self.count).min_by(|a, b| self.list[*a].sep.total_cmp(&self.list[*b].sep))?;
        self.count -= 1;
        self.list.swap(i, self.count);
        Some(self.list[self.count])
    }
    fn retain(&mut self, keep: impl Fn(&Spot) -> bool) {
        let mut n = 0;
        for i in 0..self.count {
            if keep(&self.list[i]) {
                self.list[n] = self.list[i];
                n += 1;
            }
        }
        self.count = n;
    }
}

/// A body can touch the ground on this many differently sloping sides at once.
pub const MOST_SIDES: usize = 4;

/// Contact patches with the ground, each with its own slope.
#[derive(Clone, Copy, Default)]
pub struct Patches {
    pub list: [Manifold; MOST_SIDES],
    pub count: usize,
}
impl Patches {
    pub fn iter(&self) -> std::slice::Iter<'_, Manifold> {
        self.list[..self.count].iter()
    }
    /// The smallest gap.
    pub fn gap(&self) -> f32 {
        self.iter().fold(f32::MAX, |m, p| m.min(p.gap()))
    }
}

impl Heights {
    pub fn new(heights: Vec<f32>, cols: usize, cell: f32) -> Heights {
        assert!(cols > 1 && heights.len() >= cols * 2 && heights.len().is_multiple_of(cols), "ground needs at least 2 x 2 heights, in whole rows");
        assert!(cell > 0.0 && heights.iter().all(|h| h.is_finite()), "ground needs real heights and a real spacing");
        let (low, high) = heights.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        Heights { cols, rows: heights.len() / cols, cell, heights, low, high }
    }
    /// Half the size of the smallest box centred on the body that holds it all.
    pub fn half(&self) -> Vec3 {
        let side = |n: usize| (n - 1) as f32 * self.cell * 0.5;
        vec3(side(self.cols), self.low.abs().max(self.high.abs()).max(0.01), side(self.rows))
    }
    fn at(&self, i: usize, j: usize) -> Vec3 {
        let mid = |n: usize| (n - 1) as f32 * 0.5;
        vec3((i as f32 - mid(self.cols)) * self.cell, self.heights[j * self.cols + i], (j as f32 - mid(self.rows)) * self.cell)
    }
    /// One half of a square, counter-clockwise from above.
    fn triangle(&self, i: usize, j: usize, far: bool) -> [Vec3; 3] {
        if far { [self.at(i + 1, j + 1), self.at(i + 1, j), self.at(i, j + 1)] } else { [self.at(i, j), self.at(i, j + 1), self.at(i + 1, j)] }
    }
    fn normal([a, b, c]: &[Vec3; 3]) -> Vec3 {
        (*b - *a).cross(*c - *a).normalize()
    }
    /// How many squares in from the first corner.
    fn grid(&self, x: f32, z: f32) -> (f32, f32) {
        let mid = |n: usize| (n - 1) as f32 * 0.5;
        (x / self.cell + mid(self.cols), z / self.cell + mid(self.rows))
    }
    /// The triangle above or below a point.
    fn under(&self, x: f32, z: f32) -> Option<[Vec3; 3]> {
        let (u, v) = self.grid(x, z);
        let (w, d) = ((self.cols - 1) as f32, (self.rows - 1) as f32);
        if !(u >= 0.0 && v >= 0.0 && u <= w && v <= d) {
            return None;
        }
        let (i, j) = ((u as usize).min(self.cols - 2), (v as usize).min(self.rows - 2));
        Some(self.triangle(i, j, u - i as f32 + v - j as f32 > 1.0))
    }
    /// Height of the ground and which way it faces, at a spot measured from the body.
    pub fn height(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        let t = self.under(x, z)?;
        let n = Heights::normal(&t);
        Some((t[0].y - (n.x * (x - t[0].x) + n.z * (z - t[0].z)) / n.y, n))
    }
    /// Squares touched by a box: first and last column, first and last row.
    fn squares(&self, lo: Vec3, hi: Vec3) -> Option<[usize; 4]> {
        let ((a, b), (c, d)) = (self.grid(lo.x, lo.z), self.grid(hi.x, hi.z));
        let (w, h) = ((self.cols - 1) as f32, (self.rows - 1) as f32);
        // Written so that anything that isn't a number counts as outside.
        if !(c >= 0.0 && d >= 0.0 && a <= w && b <= h && lo.y <= self.high) {
            return None;
        }
        Some([a.max(0.0).min(w - 1.0) as usize, c.min(w - 1.0) as usize, b.max(0.0).min(h - 1.0) as usize, d.min(h - 1.0) as usize])
    }
    fn top(&self, i: usize, j: usize) -> f32 {
        let k = j * self.cols + i;
        let h = &self.heights;
        h[k].max(h[k + 1]).max(h[k + self.cols]).max(h[k + self.cols + 1])
    }

    /// Distance to the surface, if it is within `reach`, and the way out. Negative below ground.
    pub fn distance(&self, p: Vec3, reach: f32) -> Option<(f32, Vec3)> {
        if let Some((h, n)) = self.height(p.x, p.z)
            && p.y <= h
        {
            return Some(((p.y - h) * n.y, n));
        }
        let r = Vec3::splat(reach);
        let [i0, i1, j0, j1] = self.squares(p - r, p + r)?;
        let mut best: Option<(f32, Vec3)> = None;
        for j in j0..=j1 {
            for i in i0..=i1 {
                let near = best.map_or(reach, |b| b.0);
                if self.top(i, j) < p.y - near {
                    continue;
                }
                for far in [false, true] {
                    let t = self.triangle(i, j, far);
                    let d = p - closest_on_triangle(p, &t);
                    let l = d.len();
                    if l <= best.map_or(reach, |b| b.0) {
                        best = Some((l, if l > 1e-6 { d / l } else { Heights::normal(&t) }));
                    }
                }
            }
        }
        best
    }

    /// Walk the squares along the ray until one is hit. Only from above: rays that start below pass out freely.
    pub fn raycast(&self, o: Vec3, dir: Vec3, max: f32) -> Option<(f32, Vec3)> {
        let half = self.half();
        let (mut t0, mut t1) = (0.0f32, max);
        for (o, d, lo, hi) in [(o.x, dir.x, -half.x, half.x), (o.y, dir.y, self.low - 0.01, self.high + 0.01), (o.z, dir.z, -half.z, half.z)] {
            if d.abs() < 1e-9 {
                if o < lo || o > hi {
                    return None;
                }
                continue;
            }
            let (a, b) = ((lo - o) / d, (hi - o) / d);
            (t0, t1) = (t0.max(a.min(b)), t1.min(a.max(b)));
        }
        if !(t0 <= t1) {
            return None;
        }
        let start = self.grid(o.x + dir.x * t0, o.z + dir.z * t0);
        let (mut i, mut j) = ((start.0.max(0.0) as usize).min(self.cols - 2), (start.1.max(0.0) as usize).min(self.rows - 2));
        // How far along the ray the next column or row starts, and how far apart they are.
        let line = |at: usize, d: f32, o: f32, n: usize| {
            if d.abs() < 1e-9 {
                return (f32::INFINITY, f32::INFINITY);
            }
            let edge = (at as f32 + (d > 0.0) as u32 as f32 - (n - 1) as f32 * 0.5) * self.cell;
            ((edge - o) / d, self.cell / d.abs())
        };
        let ((mut tx, dx), (mut tz, dz)) = (line(i, dir.x, o.x, self.cols), line(j, dir.z, o.z, self.rows));
        let mut from = t0;
        loop {
            let to = tx.min(tz).min(t1);
            // Does it come low enough here?
            if (o.y + dir.y * from).min(o.y + dir.y * to) <= self.top(i, j) + 1e-3 {
                let corner = self.at(i, j);
                let mut best: Option<(f32, Vec3)> = None;
                for far in [false, true] {
                    let t = self.triangle(i, j, far);
                    let n = Heights::normal(&t);
                    let into = dir.dot(n);
                    if into >= -1e-9 {
                        continue;
                    }
                    let hit = (t[0] - o).dot(n) / into;
                    let p = o + dir * hit;
                    // A little overlap, so nothing slips through the joins.
                    let (u, v, e) = ((p.x - corner.x) / self.cell, (p.z - corner.z) / self.cell, 1e-3);
                    let inside = if far { u + v >= 1.0 - e && u <= 1.0 + e && v <= 1.0 + e } else { u + v <= 1.0 + e && u >= -e && v >= -e };
                    if inside && hit >= 0.0 && hit <= max && best.is_none_or(|b| hit < b.0) {
                        best = Some((hit, n));
                    }
                }
                if best.is_some() {
                    return best;
                }
            }
            if to >= t1 {
                return None;
            }
            from = to;
            let (at, d, most, t, step) = if tx < tz { (&mut i, dir.x, self.cols - 2, &mut tx, dx) } else { (&mut j, dir.z, self.rows - 2, &mut tz, dz) };
            if if d > 0.0 { *at == most } else { *at == 0 } {
                return None;
            }
            *at = if d > 0.0 { *at + 1 } else { *at - 1 };
            *t += step;
        }
    }

    /// Contact with a convex shape up to `margin` apart. Normals point out of the ground.
    pub fn collide(&self, ground: &Pose, shape: &Shape, pose: &Pose, margin: f32) -> Patches {
        let turn = |v: Vec3| ground.r.tmul(v);
        let at = Pose { p: turn(pose.p - ground.p), r: Mat3 { x: turn(pose.r.x), y: turn(pose.r.y), z: turn(pose.r.z) } };
        let mut spots = Spots::new();
        let half = shape.world_half(&at.r) + Vec3::splat(margin);
        let mut out = Patches::default();
        let Some([i0, i1, j0, j1]) = self.squares(at.p - half, at.p + half) else { return out };
        let high = (j0..=j1).flat_map(|j| (i0..=i1).map(move |i| (i, j))).fold(f32::MIN, |m, (i, j)| m.max(self.top(i, j)));
        if at.p.y - half.y > high {
            return out;
        }
        match shape {
            Shape::Sphere(r) => self.ball(at.p, *r, margin, &mut spots),
            Shape::Capsule { half, radius } => {
                let (a, b) = (at.p - at.r.y * *half, at.p + at.r.y * *half);
                self.ball(a, *radius, margin, &mut spots);
                self.ball(b, *radius, margin, &mut spots);
                // And wherever a ridge comes closest between the ends.
                let mut near = (radius + margin, None);
                self.ridges([i0, i1, j0, j1], &mut |p, q, _| {
                    let (on, by) = closest_segments((p, q), (a, b));
                    let (d, along) = ((by - on).len(), (by - a).len());
                    if d < near.0 && along > 0.02 && along < half * 2.0 - 0.02 {
                        near = (d, Some(by));
                    }
                });
                if let Some(c) = near.1 {
                    self.ball(c, *radius, margin, &mut spots);
                }
            }
            Shape::Hull(h) => self.hull(h, &at, margin, [i0, i1, j0, j1], &mut spots),
            Shape::Heights(_) => {}
        }
        // Group them by slope, and what touches apart from what only might: four corners stand for each group, and a corner
        // in the air must not take the place of one that carries weight.
        while out.count < MOST_SIDES
            && let Some(first) = spots.pop_deepest()
        {
            let alike = |s: &Spot| s.n.dot(first.n) > 0.97 && s.sep < first.sep + 0.004;
            let mut pts = [Contact::default(); 49];
            let (mut count, mut n) = (0, Vec3::ZERO);
            for s in std::iter::once(&first).chain(spots.list[..spots.count].iter().filter(|s| alike(s))) {
                pts[count] = Contact { pos: ground.p + ground.r * (s.on + s.n * (s.sep * 0.5)), sep: s.sep };
                count += 1;
                n += s.n;
            }
            spots.retain(|s| !alike(s));
            if let Some(m) = reduce(ground.r * n.normalize(), &pts[..count]) {
                out.list[out.count] = m;
                out.count += 1;
            }
        }
        out
    }

    /// Where a ball touches. Neighbouring triangles nearly always share a slope or fold away, and only the nearest of them
    /// counts then: the rest would trip it at every join.
    fn ball(&self, c: Vec3, r: f32, margin: f32, out: &mut Spots) {
        if let Some((h, n)) = self.height(c.x, c.z)
            && c.y <= h
        {
            let d = (c.y - h) * n.y;
            return out.push(Spot { on: c - n * d, n, sep: d - r });
        }
        let reach = Vec3::splat(r + margin);
        let Some([i0, i1, j0, j1]) = self.squares(c - reach, c + reach) else { return };
        let mut near = Spots::new();
        for j in j0..=j1 {
            for i in i0..=i1 {
                if self.top(i, j) < c.y - reach.x {
                    continue;
                }
                for far in [false, true] {
                    let t = self.triangle(i, j, far);
                    let on = closest_on_triangle(c, &t);
                    let d = c - on;
                    let l = d.len();
                    if l - r <= margin {
                        near.push(Spot { on, n: if l > 1e-6 { d / l } else { Heights::normal(&t) }, sep: l - r });
                    }
                }
            }
        }
        while let Some(s) = near.pop_deepest() {
            out.push(s);
            near.retain(|o| (o.on - s.on).dot(s.n) > 0.001);
        }
    }

    /// Where a shape with corners touches: its corners on the slopes, and the ground's ridges against its faces.
    fn hull(&self, h: &Hull, at: &Pose, margin: f32, squares: [usize; 4], out: &mut Spots) {
        for v in &h.verts {
            let p = at.p + at.r * *v;
            if let Some((y, n)) = self.height(p.x, p.z)
                && (p.y - y) * n.y <= margin
            {
                let sep = (p.y - y) * n.y;
                out.push(Spot { on: p - n * sep, n, sep });
            }
        }
        self.ridges(squares, &mut |p, q, up| {
            let (p, q, up) = (at.r.tmul(p - at.p), at.r.tmul(q - at.p), at.r.tmul(up));
            // The stretch of the ridge that the shape would come down on within `margin`.
            let (mut t0, mut t1) = (0.0f32, 1.0f32);
            for f in &h.faces {
                let slack = margin * (-f.n.dot(up)).max(0.0) + 0.002;
                let (from, change) = (f.n.dot(p) - f.d - slack, f.n.dot(q - p));
                if change.abs() < 1e-9 {
                    if from > 0.0 {
                        return;
                    }
                } else if change > 0.0 {
                    t1 = t1.min(-from / change);
                } else {
                    t0 = t0.max(-from / change);
                }
            }
            if t0 > t1 {
                return;
            }
            // Not in yet: the face between them is the one it is furthest outside of. Already in: the quickest way back up,
            // and on an edge the flatter side.
            let mid = p.lerp(q, (t0 + t1) * 0.5);
            let gap = |f: &Face| f.n.dot(mid) - f.d;
            let mut face = h.faces.iter().max_by(|x, y| gap(x).total_cmp(&gap(y))).filter(|f| f.n.dot(up) < -0.1);
            if face.is_none_or(|f| gap(f) < 0.0) {
                let back = |f: &Face| gap(f) / -f.n.dot(up) - 0.01 * f.n.dot(up);
                let inside = h.faces.iter().all(|f| gap(f) < 0.0);
                face = h.faces.iter().filter(|f| inside && f.n.dot(up) < -0.1).max_by(|x, y| back(x).total_cmp(&back(y)));
            }
            let Some(f) = face else { return };
            for t in [t0, t1] {
                let on = p.lerp(q, t);
                // Beside the shape rather than under it, the end is further off than this face says.
                let beside = h.faces.iter().fold(f32::MIN, |m, f| m.max(f.n.dot(on) - f.d)) - 0.005;
                out.push(Spot { on: at.p + at.r * on, n: -(at.r * f.n), sep: (f.n.dot(on) - f.d).max(beside) });
            }
        });
    }

    /// Every edge near these squares that sticks up from both sides, with the way it points.
    fn ridges(&self, [i0, i1, j0, j1]: [usize; 4], each: &mut impl FnMut(Vec3, Vec3, Vec3)) {
        for j in j0..=j1 + 1 {
            for i in i0..=i1 + 1 {
                let (wide, deep) = (i < self.cols - 1, j < self.rows - 1);
                let mut edge = |p: Vec3, q: Vec3, one: [Vec3; 3], two: [Vec3; 3], tip: Vec3| {
                    let n = Heights::normal(&one);
                    // How far the other side falls away below this one.
                    if (tip - p).dot(n) < -0.003 * self.cell {
                        each(p, q, (n + Heights::normal(&two)).normalize());
                    }
                };
                if wide && deep {
                    edge(self.at(i + 1, j), self.at(i, j + 1), self.triangle(i, j, false), self.triangle(i, j, true), self.at(i + 1, j + 1));
                }
                if wide && deep && j > 0 {
                    edge(self.at(i, j), self.at(i + 1, j), self.triangle(i, j, false), self.triangle(i, j - 1, true), self.at(i + 1, j - 1));
                }
                if wide && deep && i > 0 {
                    edge(self.at(i, j), self.at(i, j + 1), self.triangle(i, j, false), self.triangle(i - 1, j, true), self.at(i - 1, j + 1));
                }
            }
        }
    }
}

fn closest_on_triangle(p: Vec3, [a, b, c]: &[Vec3; 3]) -> Vec3 {
    let (ab, ac, ap) = (*b - *a, *c - *a, p - *a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return *a;
    }
    let bp = p - *b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return *b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return *a + ab * (d1 / (d1 - d3));
    }
    let cp = p - *c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return *c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return *a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return *b + (*c - *b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let k = 1.0 / (va + vb + vc);
    *a + ab * (vb * k) + ac * (vc * k)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hills() -> Heights {
        Heights::new((0..41 * 41).map(|k| ((k % 41) as f32 * 0.7).sin() * 0.8 + ((k / 41) as f32 * 0.5).cos()).collect(), 41, 1.0)
    }
    #[test]
    fn rays_land_on_the_surface() {
        let g = hills();
        let mut hits = 0;
        for k in 0..4000 {
            let f = k as f32;
            let o = vec3((f * 1.3).sin() * 25.0, 1.0 + (f * 0.7).sin().abs() * 4.0, (f * 2.1).cos() * 25.0);
            let dir = vec3((f * 0.9).sin(), -0.05 - (f * 0.31).cos().abs() * 0.6, (f * 1.7).cos()).normalize();
            // Step along finely for the answer.
            let below = |t: f32| {
                let p = o + dir * t;
                g.height(p.x, p.z).is_some_and(|(h, _)| p.y < h)
            };
            if below(0.0) {
                continue;
            }
            let edge = |t: f32| (o + dir * t).flat().abs().max_element() > 19.95;
            // Entering through the side of the grid isn't a hit.
            let want = (1..6000).map(|s| s as f32 * 0.01).find(|t| below(*t));
            if want.is_some_and(edge) {
                continue;
            }
            let got = g.raycast(o, dir, 60.0).map(|h| h.0);
            if let (Some(w), Some(t)) = (want, got) {
                assert!((w - t).abs() < 0.05 || t < w, "{k}: want {w}, got {t}");
                let p = o + dir * t;
                assert!((g.height(p.x, p.z).unwrap().0 - p.y).abs() < 0.005, "{k}");
                hits += 1;
            } else if !got.is_some_and(edge) {
                assert_eq!(want.is_some(), got.is_some(), "{k}: {want:?} {got:?}");
            }
        }
        assert!(hits > 1000, "{hits}");
        assert!((g.raycast(vec3(0.3, 50.0, 0.4), -Vec3::Y, 80.0).unwrap().0 - 50.0 + g.height(0.3, 0.4).unwrap().0).abs() < 1e-3);
        assert!(g.raycast(vec3(0.0, 5.0, 0.0), Vec3::Y, 80.0).is_none());
    }
    #[test]
    fn a_ball_in_a_ditch_touches_both_sides() {
        let g = Heights::new((0..25).map(|k| (k as f32 % 5.0 - 2.0).abs()).collect(), 5, 1.0);
        let at = |y: f32| Pose { p: vec3(0.0, y, 0.0), r: Mat3::from_quat(Quat::IDENTITY) };
        let flat = Pose { p: Vec3::ZERO, r: Mat3::from_quat(Quat::IDENTITY) };
        let m = g.collide(&flat, &Shape::Sphere(0.3), &at(0.3 * 2f32.sqrt()), 0.01);
        assert_eq!(m.count, 2);
        assert!(m.iter().all(|m| (m.normal.y - 0.7071).abs() < 1e-3 && m.gap().abs() < 1e-3));
    }
}
