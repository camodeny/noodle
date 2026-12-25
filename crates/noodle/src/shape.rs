//! Collision shapes and the geometry between them: closest points, contact points, ray hits.

use crate::heights::*;
use crate::math::*;
use std::rc::Rc;

/// A convex solid: boxes, cylinders, anything with flat faces.
#[derive(Debug)]
pub struct Hull {
    pub verts: Vec<Vec3>,
    /// Outward normal, plane distance, and the vertex loop (counter-clockwise from outside).
    pub faces: Vec<Face>,
    pub edges: Vec<(u16, u16)>,
    /// Distinct edge directions (parallel edges only need testing once).
    pub edge_dirs: Vec<Vec3>,
    /// Set when the hull is an axis-aligned box, for the fast paths.
    pub half: Option<Vec3>,
    pub half_extent: Vec3,
    pub volume: f32,
    /// The mean square distance of its insides from the middle, along each axis.
    pub spread: Vec3,
}
#[derive(Debug)]
pub struct Face {
    pub n: Vec3,
    pub d: f32,
    pub loop_: Vec<u16>,
}

impl Hull {
    fn build(verts: Vec<Vec3>, loops: Vec<Vec<u16>>, half: Option<Vec3>, volume: f32, spread: Vec3) -> Hull {
        let mut edges: Vec<(u16, u16)> = Vec::new();
        let mut edge_dirs: Vec<Vec3> = Vec::new();
        let faces = loops
            .into_iter()
            .map(|l| {
                let v = |i: usize| verts[l[i % l.len()] as usize];
                let n = (v(1) - v(0)).cross(v(2) - v(1)).normalize();
                for i in 0..l.len() {
                    let (a, b) = (l[i], l[(i + 1) % l.len()]);
                    if !edges.contains(&(b, a)) {
                        edges.push((a, b));
                        let d = (verts[b as usize] - verts[a as usize]).normalize();
                        if !edge_dirs.iter().any(|e| e.dot(d).abs() > 0.9999) {
                            edge_dirs.push(d);
                        }
                    }
                }
                Face { n, d: n.dot(v(0)), loop_: l }
            })
            .collect();
        let half_extent = verts.iter().fold(Vec3::ZERO, |m, v| m.max(v.abs()));
        Hull { verts, faces, edges, edge_dirs, half, half_extent, volume, spread }
    }
    pub fn cuboid(h: Vec3) -> Hull {
        let verts = (0..8)
            .map(|i| {
                let s = |b: i32| if i & b != 0 { 1.0 } else { -1.0 };
                vec3(h.x * s(1), h.y * s(2), h.z * s(4))
            })
            .collect();
        let loops = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
        Hull::build(verts, loops.iter().map(|l| l.to_vec()).collect(), Some(h), 8.0 * h.x * h.y * h.z, h * h * (1.0 / 3.0))
    }
    pub fn cylinder(radius: f32, height: f32, sides: u16) -> Hull {
        let mut verts = Vec::new();
        for i in 0..sides {
            let a = i as f32 / sides as f32 * std::f32::consts::TAU;
            verts.push(vec3(a.cos() * radius, -height * 0.5, -a.sin() * radius));
            verts.push(vec3(a.cos() * radius, height * 0.5, -a.sin() * radius));
        }
        let mut loops: Vec<Vec<u16>> =
            (0..sides).map(|i| (i * 2, (i + 1) % sides * 2)).map(|(a, b)| vec![a, b, b + 1, a + 1]).collect();
        loops.push((0..sides).map(|i| i * 2 + 1).collect());
        loops.push((0..sides).rev().map(|i| i * 2).collect());
        let r2 = radius * radius;
        Hull::build(verts, loops, None, std::f32::consts::PI * r2 * height, vec3(r2 / 4.0, height * height / 12.0, r2 / 4.0))
    }
    /// A ball stretched to these half sizes, in 40 flat pieces.
    pub fn ellipsoid(half: Vec3) -> Hull {
        const SIDES: u16 = 10;
        let mut verts = vec![vec3(0.0, half.y, 0.0), vec3(0.0, -half.y, 0.0)];
        for ring in 1..4 {
            let (r, y) = (ring as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            for i in 0..SIDES {
                let (s, c) = (i as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
                verts.push(vec3(c * r, y, -s * r) * half);
            }
        }
        let at = |ring: u16, i: u16| 2 + ring * SIDES + i % SIDES;
        let mut loops = Vec::new();
        for i in 0..SIDES {
            loops.push(vec![at(0, i), at(0, i + 1), 0]);
            loops.push(vec![1, at(2, i + 1), at(2, i)]);
            loops.extend([0, 1].map(|r| vec![at(r + 1, i), at(r + 1, i + 1), at(r, i + 1), at(r, i)]));
        }
        Hull::build(verts, loops, None, 4.0 / 3.0 * std::f32::consts::PI * half.x * half.y * half.z, half * half * 0.2)
    }
    fn scaled(&self, by: Vec3) -> Hull {
        let loops = self.faces.iter().map(|f| f.loop_.clone()).collect();
        Hull::build(self.verts.iter().map(|v| *v * by).collect(), loops, self.half.map(|h| h * by), self.volume * by.x * by.y * by.z, self.spread * by * by)
    }
}

#[derive(Clone, Debug)]
pub enum Shape {
    Sphere(f32),
    /// Along Y; `half` is half the length between the end-sphere centres.
    Capsule { half: f32, radius: f32 },
    Hull(Rc<Hull>),
    /// A landscape. Only for bodies that nothing pushes.
    Heights(Rc<Heights>),
}

impl Shape {
    pub fn cuboid(size: Vec3) -> Shape {
        Shape::Hull(Rc::new(Hull::cuboid(size * 0.5)))
    }
    pub fn cylinder(radius: f32, height: f32) -> Shape {
        Shape::Hull(Rc::new(Hull::cylinder(radius, height, 12)))
    }
    /// A ball stretched to this size. Has corners, so it rolls a little less smoothly than a true ball.
    pub fn ellipsoid(size: Vec3) -> Shape {
        Shape::Hull(Rc::new(Hull::ellipsoid(size * 0.5)))
    }
    /// Ground made of heights `cell` metres apart, centred on the body: `cols` of them along X, then the next row along Z.
    /// Each square is cut in two from its +X corner to its +Z corner.
    pub fn heights(heights: Vec<f32>, cols: usize, cell: f32) -> Shape {
        Shape::Heights(Rc::new(Heights::new(heights, cols, cell)))
    }
    /// The same shape at another size. Balls and capsules pulled out of shape come back as the nearest thing: a ball turns
    /// into an ellipsoid, and a capsule takes its thickness from the wider side.
    pub fn scaled(&self, by: Vec3) -> Shape {
        let by = by.abs().max(Vec3::splat(1e-4));
        let even = (by.x - by.y).abs().max((by.x - by.z).abs()) < 1e-3 * by.x;
        match self {
            Shape::Sphere(r) if even => Shape::Sphere(r * by.x),
            Shape::Sphere(r) => Shape::ellipsoid(by * (2.0 * r)),
            Shape::Capsule { half, radius } => {
                let r = radius * by.x.max(by.z);
                Shape::Capsule { half: ((half + radius) * by.y - r).max(0.0), radius: r }
            }
            Shape::Hull(h) => Shape::Hull(Rc::new(h.scaled(by))),
            Shape::Heights(g) => {
                let heights = g.heights.iter().map(|h| h * by.y).collect();
                Shape::heights(heights, g.cols, g.cell * by.x)
            }
        }
    }
    /// How thick the skin around the ball's centre or the capsule's line is; nothing for things with corners.
    pub fn roundness(&self) -> f32 {
        match self {
            Shape::Sphere(r) | Shape::Capsule { radius: r, .. } => *r,
            Shape::Hull(_) | Shape::Heights(_) => 0.0,
        }
    }
    pub fn volume(&self) -> f32 {
        let pi = std::f32::consts::PI;
        match self {
            Shape::Sphere(r) => 4.0 / 3.0 * pi * r * r * r,
            Shape::Capsule { half, radius: r } => pi * r * r * (2.0 * half + 4.0 / 3.0 * r),
            Shape::Hull(h) => h.volume,
            Shape::Heights(_) => 1.0,
        }
    }
    /// Diagonal inertia for a mass of 1.
    pub fn unit_inertia(&self) -> Vec3 {
        match self {
            Shape::Sphere(r) => Vec3::splat(0.4 * r * r),
            Shape::Capsule { half, radius: r } => {
                let h = 2.0 * (half + r * 0.6);
                let side = (3.0 * r * r + h * h) / 12.0;
                vec3(side, 0.5 * r * r, side)
            }
            Shape::Hull(h) => {
                let s = h.half_extent * 2.0;
                if h.half.is_some() {
                    vec3(s.y * s.y + s.z * s.z, s.x * s.x + s.z * s.z, s.x * s.x + s.y * s.y) * (1.0 / 12.0)
                } else {
                    let d = h.spread;
                    vec3(d.y + d.z, d.x + d.z, d.x + d.y)
                }
            }
            Shape::Heights(_) => Vec3::ONE,
        }
    }
    /// Half size of the world bounding box.
    pub fn world_half(&self, r: &Mat3) -> Vec3 {
        match self {
            Shape::Sphere(rad) => Vec3::splat(*rad),
            Shape::Capsule { half, radius } => r.y.abs() * *half + Vec3::splat(*radius),
            Shape::Hull(h) => {
                let e = h.half_extent;
                r.x.abs() * e.x + r.y.abs() * e.y + r.z.abs() * e.z
            }
            Shape::Heights(g) => {
                let e = g.half();
                r.x.abs() * e.x + r.y.abs() * e.y + r.z.abs() * e.z
            }
        }
    }
    /// Signed distance from a local point to the surface, and the outward direction there.
    pub fn distance(&self, p: Vec3) -> (f32, Vec3) {
        let round = |q: Vec3, r: f32| {
            let l = q.len();
            (l - r, if l > 1e-6 { q / l } else { Vec3::Y })
        };
        match self {
            Shape::Sphere(r) => round(p, *r),
            Shape::Capsule { half, radius } => round(p - vec3(0.0, p.y.clamp(-half, *half), 0.0), *radius),
            Shape::Hull(h) => {
                if let Some(e) = h.half {
                    let c = p.max(-e).min(e);
                    if c != p {
                        return round(p - c, 0.0);
                    }
                }
                let mut best = (f32::MIN, Vec3::Y);
                for f in &h.faces {
                    let s = f.n.dot(p) - f.d;
                    if s > best.0 {
                        best = (s, f.n);
                    }
                }
                if best.0 <= 0.0 {
                    return best;
                }
                // Outside: nearest point over the faces that can see the point.
                let mut near = (f32::MAX, Vec3::Y);
                for f in h.faces.iter().filter(|f| f.n.dot(p) > f.d) {
                    let d = p - closest_on_polygon(h, f, p);
                    if d.len2() < near.0 {
                        near = (d.len2(), d);
                    }
                }
                round(near.1, 0.0)
            }
            // The spot straight above or below is no nearer than the nearest one.
            Shape::Heights(g) => {
                let gap = g.height(p.x, p.z).map_or(g.half().len() + p.len(), |h| (p.y - h.0).abs());
                g.distance(p, gap + 0.01).unwrap_or((f32::MAX, Vec3::Y))
            }
        }
    }
    /// The same, if the surface is within `reach`. Much cheaper over a landscape.
    pub fn distance_within(&self, p: Vec3, reach: f32) -> Option<(f32, Vec3)> {
        match self {
            Shape::Heights(g) => g.distance(p, reach),
            _ => Some(self.distance(p)).filter(|d| d.0 <= reach),
        }
    }
    /// Local ray hit: distance along unit `dir` and the surface normal.
    pub fn raycast(&self, o: Vec3, dir: Vec3, max: f32) -> Option<(f32, Vec3)> {
        match self {
            Shape::Hull(h) => {
                let (mut t0, mut t1, mut n) = (0.0f32, max, Vec3::ZERO);
                for f in &h.faces {
                    let (num, den) = (f.d - f.n.dot(o), f.n.dot(dir));
                    if den.abs() < 1e-8 {
                        if num < 0.0 {
                            return None;
                        }
                    } else if den < 0.0 {
                        if num / den > t0 {
                            t0 = num / den;
                            n = f.n;
                        }
                    } else {
                        t1 = t1.min(num / den);
                    }
                }
                (t0 <= t1 && n != Vec3::ZERO).then_some((t0, n))
            }
            Shape::Sphere(r) => {
                let b = o.dot(dir);
                let disc = b * b - (o.len2() - r * r);
                let t = -b - disc.max(0.0).sqrt();
                (disc >= 0.0 && t >= 0.0 && t <= max).then(|| (t, (o + dir * t).normalize()))
            }
            Shape::Capsule { .. } => {
                // Walk forward by the safe distance until we touch.
                let mut t = 0.0;
                for _ in 0..48 {
                    let (d, n) = self.distance(o + dir * t);
                    if d < 1e-4 {
                        return (t > 0.0).then_some((t, n));
                    }
                    t += d;
                    if t > max {
                        break;
                    }
                }
                None
            }
            Shape::Heights(g) => g.raycast(o, dir, max),
        }
    }
}

fn closest_on_polygon(h: &Hull, f: &Face, p: Vec3) -> Vec3 {
    let mut inside = true;
    let mut best = (f32::MAX, p);
    for i in 0..f.loop_.len() {
        let a = h.verts[f.loop_[i] as usize];
        let e = h.verts[f.loop_[(i + 1) % f.loop_.len()] as usize] - a;
        if e.cross(f.n).dot(p - a) > 0.0 {
            inside = false;
            let c = a + e * ((p - a).dot(e) / e.len2()).clamp(0.0, 1.0);
            let d = (p - c).len2();
            if d < best.0 {
                best = (d, c);
            }
        }
    }
    if inside { p - f.n * (f.n.dot(p) - f.d) } else { best.1 }
}

/// Up to four contact points sharing a normal that points from A to B.
#[derive(Clone, Copy, Debug, Default)]
pub struct Manifold {
    pub normal: Vec3,
    pub points: [Contact; 4],
    pub count: usize,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Contact {
    /// World position, midway between the surfaces.
    pub pos: Vec3,
    /// Gap (negative when overlapping).
    pub sep: f32,
}

impl Manifold {
    fn one(normal: Vec3, pos: Vec3, sep: f32) -> Manifold {
        let mut m = Manifold { normal, count: 1, ..Default::default() };
        m.points[0] = Contact { pos, sep };
        m
    }
    /// The smallest gap.
    pub fn gap(&self) -> f32 {
        self.points[..self.count].iter().fold(f32::MAX, |m, p| m.min(p.sep))
    }
    pub fn flipped(mut self) -> Manifold {
        self.normal = -self.normal;
        self
    }
}

#[derive(Clone, Copy, Default)]
pub struct Pose {
    pub p: Vec3,
    pub r: Mat3,
}
impl Pose {
    fn to_world(&self, v: Vec3) -> Vec3 {
        self.p + self.r * v
    }
    fn to_local(&self, v: Vec3) -> Vec3 {
        self.r.tmul(v - self.p)
    }
}

/// Contact points between two shapes, including near misses up to `margin` apart.
pub fn collide(a: &Shape, pa: &Pose, b: &Shape, pb: &Pose, margin: f32) -> Option<Manifold> {
    use Shape::*;
    match (a, b) {
        (Heights(_), Heights(_)) => None,
        (Heights(g), _) => {
            let patches = g.collide(pa, b, pb, margin);
            patches.iter().min_by(|x, y| x.gap().total_cmp(&y.gap())).copied()
        }
        (_, Heights(_)) => collide(b, pb, a, pa, margin).map(Manifold::flipped),
        (Hull(ha), Hull(hb)) => hull_hull(ha, pa, hb, pb, margin),
        (Hull(_), _) => round_hull(b, pb, a, pa, margin).map(Manifold::flipped),
        (_, Hull(_)) => round_hull(a, pa, b, pb, margin),
        _ => {
            let (sa, ra) = segment(a, pa);
            let (sb, rb) = segment(b, pb);
            let (ca, cb) = closest_segments(sa, sb);
            let d = cb - ca;
            let l = d.len();
            let sep = l - ra - rb;
            if sep > margin {
                return None;
            }
            let n = if l > 1e-6 { d / l } else { Vec3::Y };
            Some(Manifold::one(n, ca + n * (ra + sep * 0.5), sep))
        }
    }
}

fn segment(s: &Shape, p: &Pose) -> ((Vec3, Vec3), f32) {
    match s {
        Shape::Capsule { half, radius } => ((p.p - p.r.y * *half, p.p + p.r.y * *half), *radius),
        Shape::Sphere(r) => ((p.p, p.p), *r),
        Shape::Hull(_) | Shape::Heights(_) => ((p.p, p.p), 0.0),
    }
}

pub(crate) fn closest_segments((p1, q1): (Vec3, Vec3), (p2, q2): (Vec3, Vec3)) -> (Vec3, Vec3) {
    let (d1, d2, r) = (q1 - p1, q2 - p2, p1 - p2);
    let (a, e, f, c, b) = (d1.len2(), d2.len2(), d2.dot(r), d1.dot(r), d1.dot(d2));
    let (s, t);
    if a < 1e-9 {
        s = 0.0;
        t = if e < 1e-9 { 0.0 } else { (f / e).clamp(0.0, 1.0) };
    } else if e < 1e-9 {
        t = 0.0;
        s = (-c / a).clamp(0.0, 1.0);
    } else {
        let den = a * e - b * b;
        let s0 = if den > 1e-9 { ((b * f - c * e) / den).clamp(0.0, 1.0) } else { 0.5 };
        t = ((b * s0 + f) / e).clamp(0.0, 1.0);
        s = ((b * t - c) / a).clamp(0.0, 1.0);
    }
    (p1 + d1 * s, p2 + d2 * t)
}

/// Sphere or capsule against a hull: a sphere at the deepest spot along the capsule, and at both ends of the stretch
/// that lies over the face it rests on.
fn round_hull(a: &Shape, pa: &Pose, hull: &Shape, ph: &Pose, margin: f32) -> Option<Manifold> {
    let ((s0, s1), r) = segment(a, pa);
    let mut m = Manifold::default();
    let mut add = |c: Vec3| {
        let (d, n) = hull.distance(ph.to_local(c));
        let sep = d - r;
        if sep > margin {
            return;
        }
        let n = -(ph.r * n);
        // Keep points that agree with the deepest one's normal.
        if m.count > 0 && n.dot(m.normal) < 0.95 {
            if sep >= m.points[..m.count].iter().fold(f32::MAX, |x, p| x.min(p.sep)) {
                return;
            }
            m.count = 0;
        }
        m.normal = n;
        m.points[m.count] = Contact { pos: c + n * (r + sep * 0.5), sep };
        m.count += 1;
    };
    let (Shape::Hull(h), true) = (hull, s0 != s1) else {
        add(s0);
        return (m.count > 0).then_some(m);
    };
    let (l0, dir) = (ph.to_local(s0), ph.to_local(s1) - ph.to_local(s0));
    let long = dir.len();
    // Distance to a convex solid has a single dip along a line, so its slope says which way the deepest spot lies.
    let slope = |t: f32| hull.distance(l0 + dir * t).1.dot(dir) / long;
    let deepest = if slope(0.0) >= -1e-3 {
        0.0
    } else if slope(1.0) <= 1e-3 {
        1.0
    } else {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..12 {
            let mid = (lo + hi) * 0.5;
            let s = slope(mid);
            if s.abs() < 1e-3 {
                (lo, hi) = (mid, mid);
                break;
            }
            if s < 0.0 { lo = mid } else { hi = mid }
        }
        (lo + hi) * 0.5
    };
    add(s0.lerp(s1, deepest));
    // Two more spots keep it from rocking.
    let n = hull.distance(l0 + dir * deepest).1;
    let face = h.faces.iter().max_by(|x, y| x.n.dot(n).total_cmp(&y.n.dot(n)));
    let (mut from, mut to) = (0.0f32, 1.0f32);
    if let Some(f) = face.filter(|f| f.n.dot(n) > 0.95) {
        for i in 0..f.loop_.len() {
            let v = h.verts[f.loop_[i] as usize];
            let out = (h.verts[f.loop_[(i + 1) % f.loop_.len()] as usize] - v).cross(f.n);
            let (start, change) = (out.dot(l0 - v), out.dot(dir));
            if change > 1e-9 {
                to = to.min(-start / change);
            } else if change < -1e-9 {
                from = from.max(-start / change);
            } else if start > 0.0 {
                to = -1.0;
            }
        }
    }
    if from <= to {
        for t in [from, to] {
            if (t - deepest).abs() * long > 0.005 {
                add(s0.lerp(s1, t));
            }
        }
    }
    (m.count > 0).then_some(m)
}

fn hull_hull(a: &Hull, pa: &Pose, b: &Hull, pb: &Pose, margin: f32) -> Option<Manifold> {
    // Deepest face axis of `x` against the vertices of `y`.
    let face_axis = |x: &Hull, px: &Pose, y: &Hull, py: &Pose| -> Option<(f32, usize)> {
        let mut best = (f32::MIN, 0);
        let off = px.p - py.p;
        for (i, f) in x.faces.iter().enumerate() {
            let nw = px.r * f.n;
            let nl = py.r.tmul(nw);
            let support = match y.half {
                Some(h) => -(nl.x.abs() * h.x + nl.y.abs() * h.y + nl.z.abs() * h.z),
                None => y.verts.iter().fold(f32::MAX, |m, v| m.min(v.dot(nl))),
            };
            let sep = support - nw.dot(off) - f.d;
            if sep > margin {
                return None;
            }
            if sep > best.0 {
                best = (sep, i);
            }
        }
        Some(best)
    };
    let fa = face_axis(a, pa, b, pb)?;
    let fb = face_axis(b, pb, a, pa)?;

    let extent = |h: &Hull, p: &Pose, n: Vec3| {
        let l = p.r.tmul(n);
        match h.half {
            Some(e) => l.x.abs() * e.x + l.y.abs() * e.y + l.z.abs() * e.z,
            None => h.verts.iter().fold(f32::MIN, |m, v| m.max(v.dot(l))),
        }
    };
    let ab = pb.p - pa.p;
    let mut edge: Option<(f32, Vec3, Vec3, Vec3)> = None;
    for da in &a.edge_dirs {
        let wa = pa.r * *da;
        for db in &b.edge_dirs {
            let wb = pb.r * *db;
            let c = wa.cross(wb);
            if c.len2() < 1e-4 {
                continue;
            }
            let mut n = c.normalize();
            if n.dot(ab) < 0.0 {
                n = -n;
            }
            let sep = n.dot(ab) - extent(a, pa, n) - extent(b, pb, -n);
            if sep > margin {
                return None;
            }
            if edge.is_none_or(|e| sep > e.0) {
                edge = Some((sep, n, wa, wb));
            }
        }
    }

    // Faces win unless an edge pair is clearly the better axis: flat contacts keep stacks steady.
    if let Some((sep, n, wa, wb)) = edge
        && sep > fa.0.max(fb.0) + 0.002
    {
        let pick = |h: &Hull, p: &Pose, dir: Vec3, n: Vec3| {
            let mut best = (f32::MIN, (Vec3::ZERO, Vec3::ZERO));
            for &(i, j) in &h.edges {
                let (v, w) = (p.to_world(h.verts[i as usize]), p.to_world(h.verts[j as usize]));
                if (w - v).normalize().dot(dir).abs() > 0.999 {
                    let s = (v + w).dot(n);
                    if s > best.0 {
                        best = (s, (v, w));
                    }
                }
            }
            best.1
        };
        let (ca, cb) = closest_segments(pick(a, pa, wa, n), pick(b, pb, wb, -n));
        return Some(Manifold::one(n, (ca + cb) * 0.5, sep));
    }
    if fb.0 > fa.0 + 0.001 {
        clip_faces(b, pb, fb.1, a, pa, margin).map(Manifold::flipped)
    } else {
        clip_faces(a, pa, fa.1, b, pb, margin)
    }
}

/// `x` is running into this hull along `normal`; is it really sliding along the top of another of its faces? Resting things
/// sit a hair deep, so on a tiled floor the next tile's side looks like a tiny kerb. Returns contact with that face
/// instead, its normal pointing at `x`. `vel` is how `x` moves past the hull, and `tol` how deep still counts.
pub fn riding(hull: &Shape, ph: &Pose, x: &Shape, px: &Pose, normal: Vec3, vel: Vec3, tol: f32) -> Option<Manifold> {
    let Shape::Hull(h) = hull else { return None };
    let mut best: Option<(f32, Vec3, f32)> = None;
    // The face it heads into least, if that is a good deal less than it heads along `normal`, or nearly the same way.
    let toward = vel.dot(normal).abs();
    let mut least = f32::MAX;
    for f in &h.faces {
        let n = ph.r * f.n;
        let (into, alike) = (-vel.dot(n), n.dot(normal).abs());
        if alike > 0.9999 || into >= least || into > toward * if alike > 0.95 { 1.1 } else { 0.5 } {
            continue;
        }
        let l = px.r.tmul(n);
        let lowest = match x {
            Shape::Sphere(r) => -r,
            Shape::Capsule { half, radius } => -l.y.abs() * half - radius,
            Shape::Hull(x) => x.verts.iter().fold(f32::MAX, |m, v| m.min(v.dot(l))),
            Shape::Heights(_) => return None,
        };
        // The plane, as seen from the middle of `x`.
        let plane = f.d - (px.p - ph.p).dot(n);
        if lowest - plane > -tol {
            least = into;
            best = Some((lowest - plane, n, plane));
        }
    }
    let (deepest, n, plane) = best?;
    let mut pts = [Contact::default(); MOST_POINTS];
    let mut count = 0;
    let mut add = |arm: Vec3| {
        let sep = arm.dot(n) - plane;
        if sep < deepest + 0.005 && count < MOST_POINTS {
            // Not pushed out, just carried: the tile it is on already sees to the rest.
            let sep = sep.max(0.0);
            pts[count] = Contact { pos: px.p + arm - n * (sep * 0.5), sep };
            count += 1;
        }
    };
    match x {
        Shape::Hull(x) => x.verts.iter().for_each(|v| add(px.r * *v)),
        _ => {
            let ((p, q), r) = segment(x, px);
            add(p - px.p - n * r);
            if p != q {
                add(q - px.p - n * r);
            }
        }
    }
    reduce(n, &pts[..count])
}

/// Clip the facing polygon of `inc` against the sides of a reference face.
fn clip_faces(refh: &Hull, pr: &Pose, face: usize, inc: &Hull, pi: &Pose, margin: f32) -> Option<Manifold> {
    let f = &refh.faces[face];
    let n = pr.r * f.n;
    let nl = pi.r.tmul(n);
    let fi = inc.faces.iter().min_by(|x, y| x.n.dot(nl).total_cmp(&y.n.dot(nl)))?;

    const MAX: usize = MOST_POINTS;
    let mut poly = [Vec3::ZERO; MAX];
    let mut next = [Vec3::ZERO; MAX];
    let mut len = fi.loop_.len();
    for (i, v) in fi.loop_.iter().enumerate() {
        poly[i] = pi.to_world(inc.verts[*v as usize]);
    }
    for i in 0..f.loop_.len() {
        let a = pr.to_world(refh.verts[f.loop_[i] as usize]);
        let b = pr.to_world(refh.verts[f.loop_[(i + 1) % f.loop_.len()] as usize]);
        let side = (b - a).cross(n);
        let mut out = 0;
        for k in 0..len {
            let (p, q) = (poly[k], poly[(k + 1) % len]);
            let (dp, dq) = (side.dot(p - a), side.dot(q - a));
            if dp <= 0.0 {
                next[out] = p;
                out += 1;
            }
            if (dp < 0.0 && dq > 0.0) || (dp > 0.0 && dq < 0.0) {
                next[out] = p.lerp(q, dp / (dp - dq));
                out += 1;
            }
            if out >= MAX - 2 {
                break;
            }
        }
        std::mem::swap(&mut poly, &mut next);
        len = out;
        if len == 0 {
            return None;
        }
    }

    let origin = pr.to_world(refh.verts[f.loop_[0] as usize]);
    let mut pts = [Contact::default(); MAX];
    let mut count = 0;
    for p in &poly[..len] {
        let sep = n.dot(*p - origin);
        if sep <= margin {
            pts[count] = Contact { pos: *p - n * (sep * 0.5), sep };
            count += 1;
        }
    }
    reduce(n, &pts[..count])
}

/// At most this many corners in one contact patch, before thinning out.
const MOST_POINTS: usize = 40;

/// Thin a contact patch out to four corners.
pub(crate) fn reduce(n: Vec3, pts: &[Contact]) -> Option<Manifold> {
    let count = pts.len();
    let mut m = Manifold { normal: n, ..Default::default() };
    if count <= 4 {
        m.points[..count].copy_from_slice(pts);
        m.count = count;
    } else {
        // Keep four: the deepest, the farthest from it, then the widest spread on both sides.
        let deep = pts.iter().min_by(|x, y| x.sep.total_cmp(&y.sep))?;
        let far = pts.iter().max_by(|x, y| (x.pos - deep.pos).len2().total_cmp(&(y.pos - deep.pos).len2()))?;
        let area = |c: &Contact| (far.pos - deep.pos).cross(c.pos - deep.pos).dot(n);
        let left = pts.iter().max_by(|x, y| area(x).total_cmp(&area(y)))?;
        let right = pts.iter().min_by(|x, y| area(x).total_cmp(&area(y)))?;
        m.points = [*deep, *far, *left, *right];
        m.count = 4;
    }
    (m.count > 0).then_some(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(x: f32, y: f32, z: f32, q: Quat) -> Pose {
        Pose { p: vec3(x, y, z), r: Mat3::from_quat(q) }
    }
    #[test]
    fn hull_normals_point_out() {
        for h in [Hull::cuboid(vec3(1.0, 2.0, 3.0)), Hull::cylinder(1.0, 2.0, 12), Hull::ellipsoid(vec3(1.0, 0.5, 2.0))] {
            for f in &h.faces {
                assert!(f.d > 0.0);
                assert!(h.verts.iter().all(|v| v.dot(f.n) <= f.d + 1e-4));
            }
        }
    }
    #[test]
    fn stacked_boxes_touch_at_four_corners() {
        let s = Shape::cuboid(Vec3::ONE);
        let m = collide(&s, &at(0.0, 0.0, 0.0, Quat::IDENTITY), &s, &at(0.2, 0.99, 0.0, Quat::rot_y(0.3)), 0.01).unwrap();
        assert_eq!(m.count, 4);
        assert!(m.normal.y > 0.999);
        assert!(m.points.iter().all(|p| (p.sep + 0.01).abs() < 1e-4));
        assert!(collide(&s, &at(0.0, 0.0, 0.0, Quat::IDENTITY), &s, &at(0.0, 1.1, 0.0, Quat::IDENTITY), 0.01).is_none());
    }
    #[test]
    fn crossed_edges() {
        let s = Shape::cuboid(Vec3::ONE);
        let q = std::f32::consts::FRAC_PI_4;
        // Two boxes balanced edge on edge, at right angles.
        let h = 2.0f32.sqrt() - 0.01;
        let m = collide(&s, &at(0.0, 0.0, 0.0, Quat::rot_x(q)), &s, &at(0.0, h, 0.0, Quat::rot_z(q)), 0.01).unwrap();
        assert_eq!(m.count, 1);
        assert!(m.normal.y > 0.99 && (m.points[0].sep + 0.01).abs() < 1e-3);
    }
    #[test]
    fn round_shapes() {
        let (b, s) = (Shape::cuboid(Vec3::ONE), Shape::Sphere(0.5));
        let m = collide(&s, &at(0.0, 0.95, 0.0, Quat::IDENTITY), &b, &at(0.0, 0.0, 0.0, Quat::IDENTITY), 0.0).unwrap();
        assert!(m.normal.y < -0.99 && (m.points[0].sep + 0.05).abs() < 1e-4);
        let c = Shape::Capsule { half: 0.5, radius: 0.1 };
        let lying = at(0.0, 0.59, 0.0, Quat::rot_z(std::f32::consts::FRAC_PI_2));
        assert!(collide(&c, &lying, &b, &at(0.0, 0.0, 0.0, Quat::IDENTITY), 0.0).unwrap().count >= 2);
        let (t, n) = c.raycast(vec3(-2.0, 0.2, 0.0), Vec3::X, 5.0).unwrap();
        assert!((t - 1.9).abs() < 1e-3 && n.x < -0.99);
        let (t, n) = Shape::cylinder(0.3, 1.0).raycast(vec3(0.0, 3.0, 0.0), -Vec3::Y, 5.0).unwrap();
        assert!((t - 2.5).abs() < 1e-3 && n.y > 0.99);
    }
}
