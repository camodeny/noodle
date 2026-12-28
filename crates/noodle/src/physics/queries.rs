//! Asking what is where: rays, moving shapes, overlaps. `keep` says which bodies count, so
//! `|b| !b.is_sensor() && b.kind != BodyKind::Dynamic` finds solid scenery. Everything counts unless it says otherwise,
//! sensors too.

use super::*;

/// What a ray, a moving shape or an overlap test found.
#[derive(Clone, Copy, Debug)]
pub struct RayHit {
    pub body: BodyId,
    pub entity: Option<Entity>,
    /// How far along. For overlaps, the gap: negative when they are inside each other.
    pub distance: f32,
    pub point: Vec3,
    /// Out of what was hit.
    pub normal: Vec3,
}

impl Physics {
    /// Nearest hit along unit `dir`.
    pub fn raycast(&self, o: Vec3, dir: Vec3, max: f32, skip: Option<BodyId>) -> Option<RayHit> {
        self.cast(o, dir, max, |i, _| Some(i) != skip)
    }
    /// Nearest hit along unit `dir`, among the bodies that `keep` accepts.
    pub fn raycast_where(&self, o: Vec3, dir: Vec3, max: f32, keep: impl Fn(&BodyState) -> bool) -> Option<RayHit> {
        self.cast(o, dir, max, |_, b| keep(b))
    }
    fn cast(&self, o: Vec3, dir: Vec3, max: f32, keep: impl Fn(BodyId, &BodyState) -> bool) -> Option<RayHit> {
        let inv = vec3(1.0 / dir.x, 1.0 / dir.y, 1.0 / dir.z);
        let mut best: Option<RayHit> = None;
        for (i, b) in self.bodies.iter().enumerate() {
            if !b.used {
                continue;
            }
            let limit = best.map_or(max, |h| h.distance);
            let (t0, t1) = ((b.aabb.0 - o) * inv, (b.aabb.1 - o) * inv);
            let (lo, hi) = (t0.min(t1), t0.max(t1));
            if lo.max_element().max(0.0) > hi.x.min(hi.y).min(hi.z).min(limit) || !keep(i as u32, b) {
                continue;
            }
            if let Some((t, n)) = b.shape.raycast(b.r.tmul(o - b.pos), b.r.tmul(dir), limit) {
                best = Some(RayHit { body: i as u32, entity: b.entity, distance: t, point: o + dir * t, normal: b.r * n });
            }
        }
        best
    }
    /// Push a shape along unit `dir`: what does it bump into first? A shape that starts out touching something hits it at
    /// distance zero.
    pub fn sweep(&self, shape: &Shape, pos: Vec3, rot: Quat, dir: Vec3, max: f32, keep: impl Fn(&BodyState) -> bool) -> Option<RayHit> {
        let r = Mat3::from_quat(rot);
        let half = shape.world_half(&r);
        let end = pos + dir * max;
        let swept = (pos.min(end) - half, pos.max(end) + half);
        let mut best: Option<RayHit> = None;
        for (i, b) in self.bodies.iter().enumerate() {
            if !b.used || !overlap(swept, b.aabb) || !keep(b) {
                continue;
            }
            let limit = best.map_or(max, |h| h.distance);
            let into = |m: &Manifold| -dir.dot(m.normal);
            let mut t = 0.0;
            // Step forward by no more than is certainly free.
            for _ in 0..256 {
                let at = Pose { p: pos + dir * t, r };
                let (hit, step);
                if let Shape::Heights(g) = &b.shape {
                    // Looking for ground far off means searching a lot of it; closer steps are cheaper. Ground it slides
                    // past isn't hit, but may rise again further on.
                    let found = g.collide(&b.pose(0.0), shape, &at, 1.0);
                    hit = found.iter().find(|m| m.gap() < 0.001 && (into(m) > 1e-4 || t == 0.0 && m.gap() < 0.0)).copied();
                    step = found.gap().clamp(0.002, 1.0);
                } else {
                    let Some(m) = collide(&b.shape, &b.pose(0.0), shape, &at, limit - t + 0.01) else { break };
                    // Past a flat side there is nothing more to hit.
                    if into(&m) <= 1e-4 && !(t == 0.0 && m.gap() < 0.0) {
                        break;
                    }
                    hit = Some(m).filter(|m| m.gap() < 0.001);
                    step = m.gap().max(0.0005) / into(&m);
                }
                if let Some(m) = hit {
                    best = Some(RayHit { body: i as u32, entity: b.entity, distance: t, point: deepest(&m), normal: m.normal });
                    break;
                }
                t += step;
                if t > limit {
                    break;
                }
            }
        }
        best
    }
    /// Everything that a shape held here touches or overlaps, deepest first.
    pub fn overlap(&self, shape: &Shape, pos: Vec3, rot: Quat, keep: impl Fn(&BodyState) -> bool) -> Vec<RayHit> {
        let at = Pose { p: pos, r: Mat3::from_quat(rot) };
        let half = shape.world_half(&at.r);
        let near = self.bodies.iter().enumerate().filter(|(_, b)| b.used && overlap((pos - half, pos + half), b.aabb) && keep(b));
        let mut out: Vec<_> = near
            .filter_map(|(i, b)| {
                let m = collide(&b.shape, &b.pose(0.0), shape, &at, 0.0)?;
                Some(RayHit { body: i as u32, entity: b.entity, distance: m.gap(), point: deepest(&m), normal: m.normal })
            })
            .collect();
        out.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        out
    }
    /// What a body touches or overlaps right now, itself left out. This is how to read a sensor.
    pub fn touching(&self, id: BodyId, keep: impl Fn(&BodyState) -> bool) -> Vec<RayHit> {
        let b = self.body(id);
        let mut out = self.overlap(&b.shape, b.pos, b.rot, keep);
        out.retain(|h| h.body != id);
        out
    }
    /// Bodies within `radius` of a point, nearest first.
    pub fn overlap_sphere(&self, p: Vec3, radius: f32) -> Vec<(BodyId, f32)> {
        self.near(p, radius, |_| true).into_iter().map(|h| (h.body, h.distance)).collect()
    }
    /// Bodies within `radius` of a point that `keep` accepts, nearest first.
    pub fn near(&self, p: Vec3, radius: f32, keep: impl Fn(&BodyState) -> bool) -> Vec<RayHit> {
        let r = Vec3::splat(radius);
        let near = self.bodies.iter().enumerate().filter(|(_, b)| b.used && overlap((p - r, p + r), b.aabb) && keep(b));
        let mut out: Vec<_> = near
            .filter_map(|(i, b)| {
                let (d, n) = b.shape.distance_within(b.r.tmul(p - b.pos), radius)?;
                let normal = b.r * n;
                Some(RayHit { body: i as u32, entity: b.entity, distance: d, point: p - normal * d, normal })
            })
            .collect();
        out.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        out
    }
}

fn deepest(m: &Manifold) -> Vec3 {
    m.points[..m.count].iter().min_by(|a, b| a.sep.total_cmp(&b.sep)).map_or(Vec3::ZERO, |p| p.pos)
}
