//! Rigid bodies.
//!
//! Collision runs once per step, then a soft-constraint solver runs several small substeps. That is far
//! steadier per unit of work than iterating one big step. Steps are locked to the headset's display rate, so
//! motion needs no interpolation and no extra frame of latency. Resting groups go to sleep and cost nothing.

use crate::ecs::{Entity, FxMap};
use crate::math::*;
use crate::shape::*;

pub type BodyId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    Static,
    /// Moves by its velocity; pushes others and is never pushed.
    Kinematic,
    Dynamic,
}

/// How to make a body. `Body::dynamic(Shape::Sphere(0.1)).mass(0.5)`.
#[derive(Clone, Debug)]
pub struct Body {
    pub kind: BodyKind,
    pub shape: Shape,
    pub mass: Option<f32>,
    pub friction: f32,
    pub restitution: f32,
    pub velocity: Vec3,
    pub angular: Vec3,
}

impl Body {
    pub fn new(kind: BodyKind, shape: Shape) -> Body {
        Body { kind, shape, mass: None, friction: 0.6, restitution: 0.0, velocity: Vec3::ZERO, angular: Vec3::ZERO }
    }
    pub fn dynamic(shape: Shape) -> Body {
        Body::new(BodyKind::Dynamic, shape)
    }
    pub fn fixed(shape: Shape) -> Body {
        Body::new(BodyKind::Static, shape)
    }
    pub fn mass(mut self, kg: f32) -> Body {
        self.mass = Some(kg);
        self
    }
    pub fn velocity(mut self, v: Vec3) -> Body {
        self.velocity = v;
        self
    }
    pub fn bounce(mut self, restitution: f32) -> Body {
        self.restitution = restitution;
        self
    }
}

pub struct BodyState {
    pub entity: Option<Entity>,
    pub kind: BodyKind,
    pub shape: Shape,
    pub pos: Vec3,
    pub rot: Quat,
    pub vel: Vec3,
    pub ang: Vec3,
    pub friction: f32,
    pub restitution: f32,
    pub gravity: f32,
    pub inv_mass: f32,
    inv_inertia_local: Vec3,
    pub asleep: bool,
    /// Never sleeps while set (held objects).
    pub keep_awake: bool,
    still: f32,
    size: f32,
    used: bool,
    // Derived each step.
    r: Mat3,
    aabb: (Vec3, Vec3),
}

#[derive(Clone, Copy, Default)]
struct SolverBody {
    vel: Vec3,
    ang: Vec3,
    // Motion since collision detection.
    dp: Vec3,
    dq: Vec3,
    inv_mass: f32,
    inv_i: Mat3,
}

/// One direction in which a pair of bodies is constrained: the angular halves, already multiplied out.
#[derive(Clone, Copy, Default)]
struct Row {
    ra: Vec3,
    rb: Vec3,
    ia: Vec3,
    ib: Vec3,
    mass: f32,
    impulse: f32,
}
#[derive(Clone, Copy, Default)]
struct PointRow {
    row: Row,
    sep: f32,
    approach: f32,
    peak: f32,
}
/// Everything between one pair of bodies. Each corner pushes on its own, but friction acts once, at the middle, plus a
/// resistance to twisting. That is about half the work of giving every corner its own friction, and looks the same.
#[derive(Clone, Copy)]
struct Touch {
    a: u32,
    b: u32,
    n: Vec3,
    t: [Vec3; 2],
    count: usize,
    points: [PointRow; 4],
    tangent: [Row; 2],
    twist_mass: f32,
    twist: f32,
    /// How far the corners are from the middle: the lever that twisting friction works with.
    spread: f32,
    friction: f32,
    restitution: f32,
}

/// What is remembered about a pair from one step to the next.
#[derive(Clone, Copy, Default)]
struct Cached {
    stamp: u32,
    count: usize,
    /// B's pose as seen from A when the contact points were found.
    rel: Transform,
    /// In A's frame.
    normal: Vec3,
    /// The touching spots on each body, in that body's own frame, and the push at each.
    points: [(Vec3, Vec3, f32); 4],
    /// Friction, in the world.
    drag: Vec3,
    twist: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct RayHit {
    pub body: BodyId,
    pub entity: Option<Entity>,
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

/// A notable impact this frame, for sounds and effects.
#[derive(Clone, Copy, Debug)]
pub struct Impact {
    pub a: BodyId,
    pub b: BodyId,
    pub point: Vec3,
    pub speed: f32,
}

pub struct Physics {
    pub bodies: Vec<BodyState>,
    free: Vec<BodyId>,
    /// Removed since the last step.
    dead: Vec<BodyId>,
    pub gravity: Vec3,
    /// Solver steps per second. Higher is stiffer and costs more; the default holds tall stacks.
    pub substep_rate: f32,
    pub impacts: Vec<Impact>,
    order: Vec<BodyId>,
    cache: FxMap<u64, Cached>,
    touches: Vec<Touch>,
    solver: Vec<SolverBody>,
    pairs: Vec<(BodyId, BodyId)>,
    islands: Vec<u32>,
    woken: Vec<BodyId>,
    stamp: u32,
}

const SLEEP_AFTER: f32 = 0.5;
const SLOP: f32 = 0.001;

impl Default for Physics {
    fn default() -> Self {
        Physics {
            bodies: Vec::new(),
            free: Vec::new(),
            dead: Vec::new(),
            gravity: vec3(0.0, -9.81, 0.0),
            substep_rate: 240.0,
            impacts: Vec::new(),
            order: Vec::new(),
            cache: Default::default(),
            touches: Vec::new(),
            solver: Vec::new(),
            pairs: Vec::new(),
            islands: Vec::new(),
            woken: Vec::new(),
            stamp: 0,
        }
    }
}

impl Physics {
    pub fn add(&mut self, body: &Body, pos: Vec3, rot: Quat, entity: Option<Entity>) -> BodyId {
        let dynamic = body.kind == BodyKind::Dynamic;
        let mass = body.mass.unwrap_or_else(|| body.shape.volume() * 1000.0).max(1e-3);
        let i = body.shape.unit_inertia() * mass;
        let mut state = BodyState {
            entity,
            kind: body.kind,
            shape: body.shape.clone(),
            pos,
            rot,
            vel: body.velocity,
            ang: body.angular,
            friction: body.friction,
            restitution: body.restitution,
            gravity: 1.0,
            inv_mass: if dynamic { 1.0 / mass } else { 0.0 },
            inv_inertia_local: if dynamic { vec3(1.0 / i.x, 1.0 / i.y, 1.0 / i.z) } else { Vec3::ZERO },
            asleep: false,
            keep_awake: false,
            still: 0.0,
            size: body.shape.world_half(&Mat3::from_quat(Quat::IDENTITY)).max_element(),
            used: true,
            r: Mat3::ZERO,
            aabb: (Vec3::ZERO, Vec3::ZERO),
        };
        state.refresh(0.0);
        let id = match self.free.pop() {
            Some(id) => {
                self.bodies[id as usize] = state;
                id
            }
            None => {
                self.bodies.push(state);
                self.bodies.len() as u32 - 1
            }
        };
        self.order.push(id);
        id
    }
    pub fn remove(&mut self, id: BodyId) {
        if !self.bodies[id as usize].used {
            return;
        }
        let aabb = self.bodies[id as usize].aabb;
        self.wake_near(aabb.0, aabb.1);
        self.bodies[id as usize].used = false;
        self.bodies[id as usize].entity = None;
        self.dead.push(id);
    }
    /// Tidy up after removals, all at once.
    fn bury(&mut self) {
        if self.dead.is_empty() {
            return;
        }
        let bodies = &self.bodies;
        self.order.retain(|o| bodies[*o as usize].used);
        self.cache.retain(|k, _| bodies[(k >> 32) as usize].used && bodies[*k as u32 as usize].used);
        self.free.append(&mut self.dead);
        let keep = self.bodies.iter().rposition(|b| b.used).map_or(0, |i| i + 1);
        self.bodies.truncate(keep);
        self.free.retain(|f| (*f as usize) < keep);
    }
    fn wake_near(&mut self, lo: Vec3, hi: Vec3) {
        let pad = Vec3::splat(0.05);
        for b in &mut self.bodies {
            if b.used && b.asleep && overlap((lo - pad, hi + pad), b.aabb) {
                b.wake();
            }
        }
    }
    pub fn body(&self, id: BodyId) -> &BodyState {
        &self.bodies[id as usize]
    }
    pub fn body_mut(&mut self, id: BodyId) -> &mut BodyState {
        let b = &mut self.bodies[id as usize];
        b.wake();
        b
    }
    pub fn teleport(&mut self, id: BodyId, pos: Vec3, rot: Quat) {
        let (lo, hi) = self.bodies[id as usize].aabb;
        self.wake_near(lo, hi);
        let b = self.body_mut(id);
        (b.pos, b.rot) = (pos, rot);
        b.refresh(0.0);
    }
    pub fn contacts(&self) -> usize {
        self.touches.iter().map(|t| t.count).sum()
    }
    /// Bodies in total, and moving ones that are awake.
    pub fn count(&self) -> (usize, usize) {
        let used = self.bodies.iter().filter(|b| b.used).count();
        (used, self.bodies.iter().filter(|b| b.used && b.kind == BodyKind::Dynamic && !b.asleep).count())
    }

    /// Nearest hit along unit `dir`.
    pub fn raycast(&self, o: Vec3, dir: Vec3, max: f32, skip: Option<BodyId>) -> Option<RayHit> {
        let inv = vec3(1.0 / dir.x, 1.0 / dir.y, 1.0 / dir.z);
        let mut best: Option<RayHit> = None;
        for (i, b) in self.bodies.iter().enumerate() {
            if !b.used || Some(i as u32) == skip {
                continue;
            }
            let limit = best.map_or(max, |h| h.distance);
            let (t0, t1) = ((b.aabb.0 - o) * inv, (b.aabb.1 - o) * inv);
            let (lo, hi) = (t0.min(t1), t0.max(t1));
            if lo.max_element().max(0.0) > hi.x.min(hi.y).min(hi.z).min(limit) {
                continue;
            }
            if let Some((t, n)) = b.shape.raycast(b.r.tmul(o - b.pos), b.r.tmul(dir), limit) {
                best = Some(RayHit { body: i as u32, entity: b.entity, distance: t, point: o + dir * t, normal: b.r * n });
            }
        }
        best
    }
    /// Bodies within `radius` of a point, nearest first.
    pub fn overlap_sphere(&self, p: Vec3, radius: f32) -> Vec<(BodyId, f32)> {
        let r = Vec3::splat(radius);
        let mut out: Vec<_> = self
            .bodies
            .iter()
            .enumerate()
            .filter(|(_, b)| b.used && overlap((p - r, p + r), b.aabb))
            .map(|(i, b)| (i as u32, b.shape.distance(b.r.tmul(p - b.pos)).0))
            .filter(|(_, d)| *d <= radius)
            .collect();
        out.sort_by(|a, b| a.1.total_cmp(&b.1));
        out
    }

    pub fn step(&mut self, dt: f32) {
        self.bury();
        self.stamp = self.stamp.wrapping_add(1);
        for b in self.bodies.iter_mut().filter(|b| b.used && b.kind != BodyKind::Static && !b.asleep) {
            b.refresh(dt);
        }
        self.broadphase();
        self.collide(dt);
        self.solve(dt);
        self.sleep(dt);
    }

    fn broadphase(&mut self) {
        // Sort along X. The order barely changes between frames, so insertion sort is nearly free.
        for i in 1..self.order.len() {
            let id = self.order[i];
            let key = self.bodies[id as usize].aabb.0.x;
            let mut j = i;
            while j > 0 && self.bodies[self.order[j - 1] as usize].aabb.0.x > key {
                self.order[j] = self.order[j - 1];
                j -= 1;
            }
            self.order[j] = id;
        }
        self.pairs.clear();
        for (i, &ia) in self.order.iter().enumerate() {
            let a = &self.bodies[ia as usize];
            let idle_a = a.kind == BodyKind::Static || a.asleep;
            for &ib in &self.order[i + 1..] {
                let b = &self.bodies[ib as usize];
                if b.aabb.0.x > a.aabb.1.x {
                    break;
                }
                if (idle_a && (b.kind == BodyKind::Static || b.asleep)) || a.inv_mass + b.inv_mass == 0.0 {
                    continue;
                }
                if overlap(a.aabb, b.aabb) {
                    self.pairs.push((ia.min(ib), ia.max(ib)));
                }
            }
        }
        // A stable order keeps the solver deterministic.
        self.pairs.sort_unstable();
    }

    fn collide(&mut self, dt: f32) {
        self.touches.clear();
        self.solver.clear();
        let solver_body = |b: &BodyState| SolverBody {
            vel: b.vel,
            ang: b.ang,
            inv_mass: b.inv_mass,
            inv_i: Mat3::rotated_diag(&b.r, b.inv_inertia_local),
            ..Default::default()
        };
        // A sleeping body acts as a wall until something wakes it.
        self.solver.extend(self.bodies.iter().map(|b| if b.inv_mass > 0.0 && b.used && !b.asleep { solver_body(b) } else {
            SolverBody { vel: b.vel, ang: b.ang, ..Default::default() }
        }));
        for &(ia, ib) in &self.pairs {
            let (a, b) = (&self.bodies[ia as usize], &self.bodies[ib as usize]);
            let key = (ia as u64) << 32 | ib as u64;
            let old = self.cache.get(&key).copied().unwrap_or_default();
            let rel = Transform { pos: a.r.tmul(b.pos - a.pos), rot: a.rot.conj() * b.rot, scale: Vec3::ONE };
            let mut new = Cached { rel, stamp: self.stamp, drag: old.drag, twist: old.twist, ..Default::default() };
            let turn = rel.rot.x * old.rel.rot.x + rel.rot.y * old.rel.rot.y + rel.rot.z * old.rel.rot.z + rel.rot.w * old.rel.rot.w;
            if old.count > 0 && (rel.pos - old.rel.pos).len2() < 0.001 * 0.001 && turn.abs() > 0.999_99 {
                // The pair has barely moved against each other: the same spots are touching.
                new = Cached { stamp: self.stamp, ..old };
            } else {
                // Look ahead by the approach speed so fast things can't pass through thin ones.
                let margin = 0.01 + (a.vel - b.vel).len() * dt;
                let (pa, pb) = (Pose { p: a.pos, r: a.r }, Pose { p: b.pos, r: b.r });
                let Some(m) = collide(&a.shape, &pa, &b.shape, &pb, margin) else { continue };
                new.count = m.count;
                new.normal = a.r.tmul(m.normal);
                for (p, out) in m.points[..m.count].iter().zip(&mut new.points) {
                    let half = m.normal * (p.sep * 0.5);
                    let la = a.r.tmul(p.pos - half - a.pos);
                    // Start from last step's answer for the same point.
                    let push = old.points[..old.count].iter().find(|o| (o.0 - la).len2() < 0.0004).map_or(0.0, |o| o.2);
                    *out = (la, b.r.tmul(p.pos + half - b.pos), push);
                }
            }

            let n = a.r * new.normal;
            let t0 = n.any_perp();
            for (id, x, other) in [(ia, a, b), (ib, b, a)] {
                let s = &mut self.solver[id as usize];
                if x.asleep && s.inv_mass == 0.0 && (other.vel.len2() > 0.01 || other.keep_awake) {
                    *s = solver_body(x);
                    self.woken.push(id);
                }
            }
            let (sa, sb) = (self.solver[ia as usize], self.solver[ib as usize]);
            let row = |arm_a: Vec3, arm_b: Vec3, axis: Vec3, impulse: f32| {
                let (ra, rb) = (arm_a.cross(axis), arm_b.cross(axis));
                let (ia, ib) = (sa.inv_i * ra, sb.inv_i * rb);
                let k = sa.inv_mass + sb.inv_mass + ia.dot(ra) + ib.dot(rb);
                Row { ra, rb, ia, ib, mass: if k > 0.0 { 1.0 / k } else { 0.0 }, impulse }
            };
            let mut points = [PointRow::default(); 4];
            let mut mid = Vec3::ZERO;
            for (p, out) in new.points[..new.count].iter().zip(&mut points) {
                let (on_a, on_b) = (a.pos + a.r * p.0, b.pos + b.r * p.1);
                let at = (on_a + on_b) * 0.5;
                mid += at;
                let (arm_a, arm_b) = (at - a.pos, at - b.pos);
                *out = PointRow {
                    row: row(arm_a, arm_b, n, p.2),
                    sep: (on_b - on_a).dot(n),
                    approach: ((b.vel + b.ang.cross(arm_b)) - (a.vel + a.ang.cross(arm_a))).dot(n),
                    peak: 0.0,
                };
            }
            mid *= 1.0 / new.count as f32;
            let t = [t0, n.cross(t0)];
            let k = n.dot(sa.inv_i * n) + n.dot(sb.inv_i * n);
            self.touches.push(Touch {
                a: ia,
                b: ib,
                n,
                t,
                count: new.count,
                points,
                tangent: t.map(|t| row(mid - a.pos, mid - b.pos, t, new.drag.dot(t))),
                twist_mass: if k > 0.0 { 1.0 / k } else { 0.0 },
                twist: new.twist,
                spread: new.points[..new.count].iter().map(|p| (a.pos + a.r * p.0 - mid).len()).sum::<f32>() / new.count as f32,
                friction: (a.friction * b.friction).sqrt(),
                restitution: a.restitution.max(b.restitution),
            });
            self.cache.insert(key, new);
        }
        for id in self.woken.drain(..) {
            self.bodies[id as usize].wake();
        }
    }

    fn solve(&mut self, dt: f32) {
        // Fewer substeps per frame at higher frame rates: what matters is how many there are each second.
        let substeps = (dt * self.substep_rate - 0.01).ceil().clamp(2.0, 8.0);
        let h = dt / substeps;
        // Soft contact: a stiff, heavily damped spring that eases out overlap without popping.
        let omega = std::f32::consts::TAU * (0.25 / h).min(60.0);
        let a1 = 20.0 + h * omega;
        let a2 = h * omega * a1;
        let soft = (omega / a1, a2 / (1.0 + a2), 1.0 / (1.0 + a2));
        let inv_h = 1.0 / h;

        for _ in 0..substeps as u32 {
            for (s, b) in self.solver.iter_mut().zip(&self.bodies) {
                if s.inv_mass > 0.0 {
                    s.vel += self.gravity * (b.gravity * h);
                    s.ang *= 1.0 / (1.0 + h * 0.5);
                }
            }
            for t in &self.touches {
                let (mut a, mut b) = (self.solver[t.a as usize], self.solver[t.b as usize]);
                for p in &t.points[..t.count] {
                    push(&mut a, &mut b, t.n, &p.row, p.row.impulse);
                }
                for k in 0..2 {
                    push(&mut a, &mut b, t.t[k], &t.tangent[k], t.tangent[k].impulse);
                }
                a.ang -= a.inv_i * (t.n * t.twist);
                b.ang += b.inv_i * (t.n * t.twist);
                store(&mut self.solver, t, &a, &b);
            }
            Self::iterate(&mut self.touches, &mut self.solver, Some(soft), inv_h);
            for (s, b) in self.solver.iter_mut().zip(&self.bodies) {
                if b.kind != BodyKind::Static {
                    s.dp += s.vel * h;
                    s.dq += s.ang * h;
                }
            }
            // Second pass without the push-out spring, so it never adds energy.
            Self::iterate(&mut self.touches, &mut self.solver, None, inv_h);
        }

        for t in &mut self.touches {
            if t.restitution == 0.0 {
                continue;
            }
            let (mut a, mut b) = (self.solver[t.a as usize], self.solver[t.b as usize]);
            for p in &mut t.points[..t.count] {
                if p.approach < -0.6 && p.peak > 0.0 {
                    let vn = t.n.dot(b.vel - a.vel) + p.row.rb.dot(b.ang) - p.row.ra.dot(a.ang);
                    let add = (-p.row.mass * (vn + t.restitution * p.approach)).max(-p.row.impulse);
                    p.row.impulse += add;
                    push(&mut a, &mut b, t.n, &p.row, add);
                }
            }
            store(&mut self.solver, t, &a, &b);
        }

        // Remember impulses for the next step, and note hard hits.
        for t in &self.touches {
            let c = self.cache.get_mut(&((t.a as u64) << 32 | t.b as u64)).unwrap();
            for (p, out) in t.points[..t.count].iter().zip(&mut c.points) {
                out.2 = p.row.impulse;
            }
            c.drag = t.t[0] * t.tangent[0].impulse + t.t[1] * t.tangent[1].impulse;
            c.twist = t.twist;
            let hit = t.points[..t.count].iter().enumerate().filter(|(_, p)| p.peak > 0.0).min_by(|x, y| x.1.approach.total_cmp(&y.1.approach));
            if let Some((i, p)) = hit
                && p.approach < -0.8
            {
                let a = &self.bodies[t.a as usize];
                self.impacts.push(Impact { a: t.a, b: t.b, point: a.pos + a.r * c.points[i].0, speed: -p.approach });
            }
        }
        let (bodies, stamp) = (&self.bodies, self.stamp);
        self.cache.retain(|k, c| {
            c.stamp == stamp || {
                let idle = |i: u32| bodies[i as usize].asleep || bodies[i as usize].kind == BodyKind::Static;
                idle((k >> 32) as u32) && idle(*k as u32)
            }
        });

        for (s, b) in self.solver.iter().zip(&mut self.bodies) {
            if b.used && b.kind != BodyKind::Static && !b.asleep {
                b.pos += s.dp;
                b.rot = b.rot.integrate(s.dq);
                if b.kind == BodyKind::Dynamic {
                    b.vel = s.vel;
                    b.ang = s.ang;
                }
                if !b.pos.is_finite() {
                    (b.pos, b.vel, b.ang) = (Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
                }
                b.refresh(0.0);
            }
        }
    }

    #[inline]
    fn iterate(touches: &mut [Touch], bodies: &mut [SolverBody], soft: Option<(f32, f32, f32)>, inv_h: f32) {
        for t in touches {
            let (mut a, mut b) = (bodies[t.a as usize], bodies[t.b as usize]);
            let (mut dv, slid) = (b.vel - a.vel, t.n.dot(b.dp - a.dp));
            let mut total = 0.0;
            for p in &mut t.points[..t.count] {
                let r = &mut p.row;
                let sep = p.sep + slid + r.rb.dot(b.dq) - r.ra.dot(a.dq);
                let (mut bias, mut ms, mut is) = (0.0, 1.0, 0.0);
                if sep > 0.0 {
                    bias = sep * inv_h; // Not touching yet: allow closing the gap this substep, no more.
                } else if let Some((rate, m, i)) = soft {
                    bias = (rate * (sep + SLOP).min(0.0)).max(-3.0);
                    (ms, is) = (m, i);
                }
                let vn = t.n.dot(dv) + r.rb.dot(b.ang) - r.ra.dot(a.ang);
                let new = (r.impulse - r.mass * ms * (vn + bias) - is * r.impulse).max(0.0);
                let d = new - r.impulse;
                total += new;
                if d != 0.0 {
                    r.impulse = new;
                    p.peak = p.peak.max(new);
                    push(&mut a, &mut b, t.n, r, d);
                    dv = b.vel - a.vel;
                }
            }
            let limit = t.friction * total;
            if limit > 0.0 || t.tangent[0].impulse != 0.0 || t.tangent[1].impulse != 0.0 {
                for k in 0..2 {
                    let (axis, r) = (t.t[k], &mut t.tangent[k]);
                    let vt = axis.dot(b.vel - a.vel) + r.rb.dot(b.ang) - r.ra.dot(a.ang);
                    let new = (r.impulse - r.mass * vt).clamp(-limit, limit);
                    let d = new - r.impulse;
                    r.impulse = new;
                    push(&mut a, &mut b, axis, r, d);
                }
                let most = limit * t.spread;
                let new = (t.twist - t.twist_mass * t.n.dot(b.ang - a.ang)).clamp(-most, most);
                let d = t.n * (new - t.twist);
                t.twist = new;
                a.ang -= a.inv_i * d;
                b.ang += b.inv_i * d;
            }
            store(bodies, t, &a, &b);
        }
    }

    /// Bodies touching each other fall asleep together, once all of them have been still for a while.
    fn sleep(&mut self, dt: f32) {
        self.islands.clear();
        self.islands.extend(0..self.bodies.len() as u32);
        fn root(p: &mut [u32], mut i: u32) -> u32 {
            while p[i as usize] != i {
                p[i as usize] = p[p[i as usize] as usize];
                i = p[i as usize];
            }
            i
        }
        for t in &self.touches {
            let free = |id: u32| self.bodies[id as usize].kind == BodyKind::Dynamic;
            if t.points[..t.count].iter().any(|p| p.peak > 0.0) && free(t.a) && free(t.b) {
                let (x, y) = (root(&mut self.islands, t.a), root(&mut self.islands, t.b));
                self.islands[x as usize] = y;
            }
        }
        let mut least = vec![f32::MAX; self.bodies.len()];
        for i in 0..self.bodies.len() {
            let b = &mut self.bodies[i];
            if !b.used || b.kind != BodyKind::Dynamic || b.asleep {
                continue;
            }
            // Judge by how fast the surface moves, so a small ball turning slowly still counts as resting.
            let spin = b.ang.len() * b.size;
            if spin < 0.03 {
                // Real materials don't roll forever: without this a ball on a stack creeps until the stack falls.
                b.ang *= 1.0 / (1.0 + 8.0 * dt);
            }
            let calm = b.vel.len() + spin < 0.06 && !b.keep_awake;
            b.still = if calm { b.still + dt } else { 0.0 };
            let r = root(&mut self.islands, i as u32) as usize;
            least[r] = least[r].min(b.still);
        }
        for i in 0..self.bodies.len() {
            let r = root(&mut self.islands, i as u32) as usize;
            let b = &mut self.bodies[i];
            if b.used && b.kind == BodyKind::Dynamic && !b.asleep && least[r] > SLEEP_AFTER {
                b.asleep = true;
                (b.vel, b.ang) = (Vec3::ZERO, Vec3::ZERO);
            }
        }
    }
}

#[inline]
fn push(a: &mut SolverBody, b: &mut SolverBody, axis: Vec3, r: &Row, impulse: f32) {
    a.vel -= axis * (impulse * a.inv_mass);
    a.ang -= r.ia * impulse;
    b.vel += axis * (impulse * b.inv_mass);
    b.ang += r.ib * impulse;
}
#[inline]
fn store(bodies: &mut [SolverBody], t: &Touch, a: &SolverBody, b: &SolverBody) {
    (bodies[t.a as usize].vel, bodies[t.a as usize].ang) = (a.vel, a.ang);
    (bodies[t.b as usize].vel, bodies[t.b as usize].ang) = (b.vel, b.ang);
}

fn overlap(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> bool {
    a.0.x <= b.1.x && b.0.x <= a.1.x && a.0.y <= b.1.y && b.0.y <= a.1.y && a.0.z <= b.1.z && b.0.z <= a.1.z
}

impl BodyState {
    pub fn wake(&mut self) {
        self.asleep = false;
        self.still = 0.0;
    }
    /// World bounds as (min, max).
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.aabb
    }
    fn refresh(&mut self, dt: f32) {
        self.r = Mat3::from_quat(self.rot);
        let h = self.shape.world_half(&self.r) + Vec3::splat(0.01);
        let sweep = self.vel * dt;
        self.aabb = (self.pos - h + sweep.min(Vec3::ZERO), self.pos + h + sweep.max(Vec3::ZERO));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn floor() -> Physics {
        let mut p = Physics::default();
        p.add(&Body::fixed(Shape::cuboid(vec3(50.0, 1.0, 50.0))), vec3(0.0, -0.5, 0.0), Quat::IDENTITY, None);
        p
    }
    fn run(p: &mut Physics, seconds: f32) {
        for _ in 0..(seconds * 72.0) as usize {
            p.step(1.0 / 72.0);
        }
    }
    #[test]
    fn tower_stands_and_sleeps() {
        let mut p = floor();
        let ids: Vec<_> = (0..10)
            .map(|i| p.add(&Body::dynamic(Shape::cuboid(Vec3::splat(0.2))), vec3(0.0, 0.1 + 0.2 * i as f32, 0.0), Quat::IDENTITY, None))
            .collect();
        run(&mut p, 4.0);
        for (i, id) in ids.iter().enumerate() {
            let b = p.body(*id);
            println!("{i} {:?} {:?} {:?} {}", b.pos, b.vel, b.ang, b.asleep);
            let want = vec3(0.0, 0.1 + 0.2 * i as f32, 0.0);
            assert!(b.pos.distance(want) < 0.02, "box {i} moved to {:?}", b.pos);
            assert!(b.asleep, "box {i} still awake, v={:?}", b.vel);
        }
    }
    /// Same stack, every refresh rate a Quest offers: the number of substeps changes with it.
    #[test]
    fn tower_stands_at_every_refresh_rate() {
        for hz in [72.0, 80.0, 90.0, 120.0] {
            let mut p = floor();
            let top = (0..8).map(|i| p.add(&Body::dynamic(Shape::cuboid(Vec3::splat(0.2))), vec3(0.0, 0.11 + 0.205 * i as f32, 0.0), Quat::rot_y(i as f32 * 0.1), None)).last().unwrap();
            (0..(hz * 5.0) as usize).for_each(|_| p.step(1.0 / hz));
            let b = p.body(top);
            assert!(b.asleep && b.pos.distance(vec3(0.0, 1.5, 0.0)) < 0.03, "{hz} Hz: {:?}", b.pos);
        }
    }
    #[test]
    fn spinning_box_is_stopped_by_friction() {
        let mut p = floor();
        let mut top = Body::dynamic(Shape::cuboid(vec3(0.4, 0.1, 0.4)));
        top.angular = vec3(0.0, 8.0, 0.0);
        let id = p.add(&top, vec3(0.0, 0.05, 0.0), Quat::IDENTITY, None);
        run(&mut p, 2.0);
        assert!(p.body(id).asleep && p.body(id).pos.flat().len() < 0.02);
    }
    #[test]
    fn ball_balanced_on_a_stack_rests() {
        let mut p = floor();
        for i in 0..5 {
            p.add(&Body::dynamic(Shape::cuboid(Vec3::splat(0.2))), vec3(0.0, 0.11 + 0.2 * i as f32, 0.0), Quat::IDENTITY, None);
        }
        let ball = p.add(&Body::dynamic(Shape::Sphere(0.1)), vec3(0.0, 1.11, 0.0), Quat::IDENTITY, None);
        run(&mut p, 10.0);
        assert!(p.body(ball).asleep && p.body(ball).pos.y > 1.08, "{:?}", p.body(ball).pos);
    }
    #[test]
    fn bouncing_ball_comes_back_up() {
        let mut p = floor();
        let b = p.add(&Body::dynamic(Shape::Sphere(0.1)).bounce(0.7), vec3(0.0, 1.1, 0.0), Quat::IDENTITY, None);
        let mut top = 0.0f32;
        let mut hit = false;
        for _ in 0..100 {
            p.step(1.0 / 72.0);
            hit |= p.body(b).vel.y > 0.5;
            if hit {
                top = top.max(p.body(b).pos.y - 0.1);
            }
        }
        // 0.7 restitution returns about half the height.
        assert!((0.38..0.6).contains(&top), "{top}");
    }
    #[test]
    fn fast_ball_does_not_tunnel() {
        let mut p = Physics::default();
        p.add(&Body::fixed(Shape::cuboid(vec3(2.0, 2.0, 0.02))), Vec3::ZERO, Quat::IDENTITY, None);
        let b = p.add(&Body::dynamic(Shape::Sphere(0.03)).velocity(vec3(0.0, 0.0, -60.0)), vec3(0.0, 0.0, 3.0), Quat::IDENTITY, None);
        run(&mut p, 0.3);
        assert!(p.body(b).pos.z > 0.0);
    }
    #[test]
    fn friction_holds_on_a_slope_and_ice_slides() {
        for (friction, holds) in [(0.8, true), (0.05, false)] {
            let mut p = Physics::default();
            let q = Quat::rot_z(0.35);
            let mut ramp = Body::fixed(Shape::cuboid(vec3(20.0, 0.2, 4.0)));
            ramp.friction = friction;
            p.add(&ramp, Vec3::ZERO, q, None);
            let mut c = Body::dynamic(Shape::cuboid(Vec3::splat(0.2)));
            c.friction = friction;
            let id = p.add(&c, q * vec3(0.0, 0.2, 0.0), q, None);
            let start = p.body(id).pos;
            run(&mut p, 1.0);
            assert_eq!(p.body(id).pos.distance(start) < 0.05, holds, "friction {friction}");
        }
    }
    #[test]
    fn knocking_a_sleeping_stack_wakes_it() {
        let mut p = floor();
        let a = p.add(&Body::dynamic(Shape::cuboid(Vec3::splat(0.2))), vec3(0.0, 0.1, 0.0), Quat::IDENTITY, None);
        let b = p.add(&Body::dynamic(Shape::cuboid(Vec3::splat(0.2))), vec3(0.0, 0.3, 0.0), Quat::IDENTITY, None);
        run(&mut p, 2.0);
        assert!(p.body(a).asleep && p.body(b).asleep);
        p.add(&Body::dynamic(Shape::Sphere(0.1)).mass(5.0).velocity(vec3(6.0, 0.0, 0.0)), vec3(-1.0, 0.15, 0.0), Quat::IDENTITY, None);
        run(&mut p, 1.0);
        assert!(p.body(a).pos.x > 0.05, "{:?}", p.body(a).pos);
        // Taking away a support wakes what rested on it.
        run(&mut p, 5.0);
        let mut p = floor();
        let a = p.add(&Body::dynamic(Shape::cuboid(Vec3::splat(0.2))), vec3(0.0, 0.1, 0.0), Quat::IDENTITY, None);
        let b = p.add(&Body::dynamic(Shape::cuboid(Vec3::splat(0.2))), vec3(0.0, 0.3, 0.0), Quat::IDENTITY, None);
        run(&mut p, 2.0);
        p.remove(a);
        run(&mut p, 1.0);
        assert!((p.body(b).pos.y - 0.1).abs() < 0.01);
    }
    #[test]
    fn mixed_pile_settles() {
        let mut p = floor();
        for i in 0..60 {
            let s = match i % 4 {
                0 => Shape::cuboid(vec3(0.2, 0.15, 0.3)),
                1 => Shape::Sphere(0.1),
                2 => Shape::cylinder(0.1, 0.2),
                _ => Shape::Capsule { half: 0.1, radius: 0.07 },
            };
            let f = i as f32;
            p.add(&Body::dynamic(s), vec3((f * 1.7).sin() * 0.4, 0.3 + f * 0.12, (f * 2.3).cos() * 0.4), Quat::rot_x(f), None);
        }
        run(&mut p, 10.0);
        for b in &p.bodies[1..] {
            assert!(b.pos.y > 0.03 && b.pos.y < 2.0, "{:?} {:?}", b.shape, b.pos);
            assert!(b.vel.len() < 1.2, "{:?} {:?} v={:?} w={:?}", b.shape, b.pos, b.vel, b.ang);
        }
    }

    /// Where the time goes in a heap that never sleeps:
    /// `cargo test -p anvil --profile web-fast heap_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn heap_cost() {
        for n in [500usize, 1000, 2000, 4000] {
            let mut p = heap(n);
            run(&mut p, 1.5);
            let mut t = [0.0f64; 5];
            let steps = 60;
            for _ in 0..steps {
                let mut clock = std::time::Instant::now();
                let mut lap = |i: usize| {
                    t[i] += clock.elapsed().as_secs_f64() * 1000.0 / steps as f64;
                    clock = std::time::Instant::now();
                };
                let dt = 1.0 / 72.0;
                p.stamp += 1;
                p.bodies.iter_mut().filter(|b| b.kind != BodyKind::Static).for_each(|b| b.refresh(dt));
                lap(0);
                p.broadphase();
                lap(1);
                p.collide(dt);
                lap(2);
                p.solve(dt);
                lap(3);
                p.sleep(dt);
                lap(4);
            }
            println!("{n}: total {:.2} ms | refresh {:.2} broad {:.2} narrow {:.2} solve {:.2} sleep {:.2} | {} pairs {} contacts", t.iter().sum::<f64>(), t[0], t[1], t[2], t[3], t[4], p.pairs.len(), p.contacts());
        }
    }
    /// Boxes about five deep, kept awake.
    fn heap(n: usize) -> Physics {
        let mut p = floor();
        let side = (n as f32 / 5.0).sqrt().ceil() as usize;
        for i in 0..n {
            let (layer, k) = (i / (side * side), i % (side * side));
            let j = (i as f32 * 1.7).sin() * 0.03;
            let at = vec3((k % side) as f32 * 0.23 + j, 0.12 + layer as f32 * 0.24, (k / side) as f32 * 0.23 + j);
            let id = p.add(&Body::dynamic(Shape::cuboid(Vec3::splat(0.2))).mass(1.0), at, Quat::rot_y(j * 9.0), None);
            p.body_mut(id).keep_awake = true;
        }
        p
    }
}
