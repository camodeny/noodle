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

#[derive(Clone, Copy, Default)]
struct Row {
    ra: Vec3,
    rb: Vec3,
    ia: Vec3,
    ib: Vec3,
    mass: f32,
    impulse: f32,
}
#[derive(Clone, Copy)]
struct ContactRow {
    a: u32,
    b: u32,
    n: Vec3,
    t: [Vec3; 2],
    normal: Row,
    tangent: [Row; 2],
    sep: f32,
    friction: f32,
    restitution: f32,
    approach: f32,
    peak: f32,
}

#[derive(Clone, Copy, Default)]
struct Cached {
    count: usize,
    /// Contact position in body A's frame, normal impulse and world friction impulse.
    points: [(Vec3, f32, Vec3); 4],
    stamp: u32,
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
    pub gravity: Vec3,
    pub substeps: u32,
    pub impacts: Vec<Impact>,
    order: Vec<BodyId>,
    cache: FxMap<u64, Cached>,
    rows: Vec<ContactRow>,
    solver: Vec<SolverBody>,
    pairs: Vec<(BodyId, BodyId)>,
    islands: Vec<u32>,
    stamp: u32,
}

const SLEEP_AFTER: f32 = 0.5;
const SLOP: f32 = 0.001;

impl Default for Physics {
    fn default() -> Self {
        Physics {
            bodies: Vec::new(),
            free: Vec::new(),
            gravity: vec3(0.0, -9.81, 0.0),
            substeps: 4,
            impacts: Vec::new(),
            order: Vec::new(),
            cache: Default::default(),
            rows: Vec::new(),
            solver: Vec::new(),
            pairs: Vec::new(),
            islands: Vec::new(),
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
        self.order.retain(|o| *o != id);
        self.cache.retain(|k, _| (k >> 32) as u32 != id && *k as u32 != id);
        self.free.push(id);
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
        self.rows.len()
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
        self.rows.clear();
        self.solver.clear();
        self.solver.extend(self.bodies.iter().map(|b| SolverBody {
            vel: b.vel,
            ang: b.ang,
            inv_mass: b.inv_mass,
            inv_i: if b.used && b.inv_mass > 0.0 && !b.asleep { Mat3::rotated_diag(&b.r, b.inv_inertia_local) } else { Mat3::ZERO },
            ..Default::default()
        }));
        let mut woken = Vec::new();
        for &(ia, ib) in &self.pairs {
            let (a, b) = (&self.bodies[ia as usize], &self.bodies[ib as usize]);
            // Look ahead by the approach speed so fast things can't pass through thin ones.
            let margin = 0.01 + (a.vel - b.vel).len() * dt;
            let (pa, pb) = (Pose { p: a.pos, r: a.r }, Pose { p: b.pos, r: b.r });
            let Some(m) = collide(&a.shape, &pa, &b.shape, &pb, margin) else { continue };
            for (id, x, other) in [(ia, a, b), (ib, b, a)] {
                if x.asleep && (other.vel.len2() > 0.01 || other.keep_awake) {
                    woken.push(id);
                }
            }
            let key = (ia as u64) << 32 | ib as u64;
            let old = self.cache.get(&key).copied().unwrap_or_default();
            let t0 = m.normal.any_perp();
            let t = [t0, m.normal.cross(t0)];
            // A sleeping body acts as a wall until it is woken.
            let mass_of = |id: u32, x: &BodyState| {
                if x.asleep && !woken.contains(&id) { (0.0, Mat3::ZERO) } else { (x.inv_mass, Mat3::rotated_diag(&x.r, x.inv_inertia_local)) }
            };
            let ((ma, ina), (mb, inb)) = (mass_of(ia, a), mass_of(ib, b));
            self.solver[ia as usize].inv_mass = ma;
            self.solver[ia as usize].inv_i = ina;
            self.solver[ib as usize].inv_mass = mb;
            self.solver[ib as usize].inv_i = inb;
            for p in &m.points[..m.count] {
                let (ra, rb) = (p.pos - a.pos, p.pos - b.pos);
                let row = |axis: Vec3| {
                    let (xa, xb) = (ra.cross(axis), rb.cross(axis));
                    let (ia, ib) = (ina * xa, inb * xb);
                    let k = ma + mb + ia.dot(xa) + ib.dot(xb);
                    Row { ra: xa, rb: xb, ia, ib, mass: if k > 0.0 { 1.0 / k } else { 0.0 }, impulse: 0.0 }
                };
                let (mut normal, mut tangent) = (row(m.normal), [row(t[0]), row(t[1])]);
                // Start from last step's answer for the same point.
                let local = a.r.tmul(ra);
                if let Some(c) = old.points[..old.count].iter().find(|c| (c.0 - local).len2() < 0.0004) {
                    normal.impulse = c.1;
                    tangent[0].impulse = c.2.dot(t[0]);
                    tangent[1].impulse = c.2.dot(t[1]);
                }
                let rel = (b.vel + b.ang.cross(rb)) - (a.vel + a.ang.cross(ra));
                self.rows.push(ContactRow {
                    a: ia,
                    b: ib,
                    n: m.normal,
                    t,
                    normal,
                    tangent,
                    sep: p.sep,
                    friction: (a.friction * b.friction).sqrt(),
                    restitution: a.restitution.max(b.restitution),
                    approach: rel.dot(m.normal),
                    peak: 0.0,
                });
            }
        }
        for id in woken {
            self.bodies[id as usize].wake();
        }
    }

    fn solve(&mut self, dt: f32) {
        let h = dt / self.substeps as f32;
        // Soft contact: a stiff, heavily damped spring that eases out overlap without popping.
        let omega = std::f32::consts::TAU * (0.25 / h).min(60.0);
        let a1 = 20.0 + h * omega;
        let a2 = h * omega * a1;
        let (bias_rate, mass_scale, impulse_scale) = (omega / a1, a2 / (1.0 + a2), 1.0 / (1.0 + a2));
        let inv_h = 1.0 / h;

        for _ in 0..self.substeps {
            for (s, b) in self.solver.iter_mut().zip(&self.bodies) {
                if s.inv_mass > 0.0 && !b.asleep {
                    s.vel += self.gravity * (b.gravity * h);
                    s.ang *= 1.0 / (1.0 + h * 0.5);
                }
            }
            for r in &self.rows {
                let p = r.n * r.normal.impulse + r.t[0] * r.tangent[0].impulse + r.t[1] * r.tangent[1].impulse;
                let ga = r.normal.ia * r.normal.impulse + r.tangent[0].ia * r.tangent[0].impulse + r.tangent[1].ia * r.tangent[1].impulse;
                let gb = r.normal.ib * r.normal.impulse + r.tangent[0].ib * r.tangent[0].impulse + r.tangent[1].ib * r.tangent[1].impulse;
                let a = &mut self.solver[r.a as usize];
                a.vel -= p * a.inv_mass;
                a.ang -= ga;
                let b = &mut self.solver[r.b as usize];
                b.vel += p * b.inv_mass;
                b.ang += gb;
            }
            Self::iterate(&mut self.rows, &mut self.solver, Some((bias_rate, mass_scale, impulse_scale)), inv_h);
            for (s, b) in self.solver.iter_mut().zip(&self.bodies) {
                if b.kind != BodyKind::Static && !b.asleep {
                    s.dp += s.vel * h;
                    s.dq += s.ang * h;
                }
            }
            // Second pass without the push-out spring, so it never adds energy.
            Self::iterate(&mut self.rows, &mut self.solver, None, inv_h);
        }

        for r in &mut self.rows {
            if r.restitution == 0.0 || r.approach > -0.6 || r.peak == 0.0 {
                continue;
            }
            let (a, b) = (self.solver[r.a as usize], self.solver[r.b as usize]);
            let vn = r.n.dot(b.vel - a.vel) + r.normal.rb.dot(b.ang) - r.normal.ra.dot(a.ang);
            let add = (-r.normal.mass * (vn + r.restitution * r.approach)).max(-r.normal.impulse);
            r.normal.impulse += add;
            apply(&mut self.solver, r.a, r.b, r.n, &r.normal, add);
        }

        // Remember impulses for the next step, and note hard hits.
        let stamp = self.stamp;
        let mut last = u64::MAX;
        for r in &self.rows {
            let key = (r.a as u64) << 32 | r.b as u64;
            let c = self.cache.entry(key).or_default();
            if key != last {
                *c = Cached { stamp, ..Default::default() };
                if r.approach < -0.8 && r.peak > 0.0 {
                    let a = &self.bodies[r.a as usize];
                    let point = a.pos + r.n * a.shape.world_half(&a.r).max_element().min(0.2);
                    self.impacts.push(Impact { a: r.a, b: r.b, point, speed: -r.approach });
                }
            }
            last = key;
            if c.count < 4 {
                let a = &self.bodies[r.a as usize];
                // `ra x n` alone can't give the arm back, so it is stored via the contact position below.
                c.points[c.count] = (a.r.tmul(arm(r)), r.normal.impulse, r.t[0] * r.tangent[0].impulse + r.t[1] * r.tangent[1].impulse);
                c.count += 1;
            }
        }
        let bodies = &self.bodies;
        self.cache.retain(|k, c| {
            c.stamp == stamp || {
                let (a, b) = (&bodies[(k >> 32) as usize], &bodies[*k as u32 as usize]);
                let idle = |b: &BodyState| b.asleep || b.kind == BodyKind::Static;
                idle(a) && idle(b)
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
    fn iterate(rows: &mut [ContactRow], bodies: &mut [SolverBody], soft: Option<(f32, f32, f32)>, inv_h: f32) {
        for r in rows {
            let (mut a, mut b) = (bodies[r.a as usize], bodies[r.b as usize]);
            let sep = r.sep + r.n.dot(b.dp - a.dp) + r.normal.rb.dot(b.dq) - r.normal.ra.dot(a.dq);
            let (mut bias, mut ms, mut is) = (0.0, 1.0, 0.0);
            if sep > 0.0 {
                bias = sep * inv_h; // Not touching yet: allow closing the gap this substep, no more.
            } else if let Some((rate, m, i)) = soft {
                bias = (rate * (sep + SLOP).min(0.0)).max(-3.0);
                (ms, is) = (m, i);
            }
            let vn = r.n.dot(b.vel - a.vel) + r.normal.rb.dot(b.ang) - r.normal.ra.dot(a.ang);
            let new = (r.normal.impulse - r.normal.mass * ms * (vn + bias) - is * r.normal.impulse).max(0.0);
            let d = new - r.normal.impulse;
            r.normal.impulse = new;
            r.peak = r.peak.max(new);
            push(&mut a, &mut b, r.n, &r.normal, d);
            let limit = r.friction * new;
            for k in 0..2 {
                let (t, row) = (r.t[k], &mut r.tangent[k]);
                let vt = t.dot(b.vel - a.vel) + row.rb.dot(b.ang) - row.ra.dot(a.ang);
                let new = (row.impulse - row.mass * vt).clamp(-limit, limit);
                let d = new - row.impulse;
                row.impulse = new;
                push(&mut a, &mut b, t, row, d);
            }
            (bodies[r.a as usize].vel, bodies[r.a as usize].ang) = (a.vel, a.ang);
            (bodies[r.b as usize].vel, bodies[r.b as usize].ang) = (b.vel, b.ang);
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
        for r in &self.rows {
            let free = |id: u32| self.bodies[id as usize].kind == BodyKind::Dynamic;
            if r.peak > 0.0 && free(r.a) && free(r.b) {
                let (x, y) = (root(&mut self.islands, r.a), root(&mut self.islands, r.b));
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

/// Recover the arm (up to its component along the normal, which matching tolerates) from three cross products.
fn arm(r: &ContactRow) -> Vec3 {
    // x = r·t0 etc: r×n·t1 = r·(n×t1) = -r·t0, r×n·t0 = r·(n×t0) = r·t1, r×t0·t1 = r·(t0×t1) = r·n.
    let (t0, t1) = (r.t[0], r.t[1]);
    t0 * -r.normal.ra.dot(t1) + t1 * r.normal.ra.dot(t0) + r.n * r.tangent[0].ra.dot(t1)
}

#[inline]
fn push(a: &mut SolverBody, b: &mut SolverBody, axis: Vec3, r: &Row, impulse: f32) {
    a.vel -= axis * (impulse * a.inv_mass);
    a.ang -= r.ia * impulse;
    b.vel += axis * (impulse * b.inv_mass);
    b.ang += r.ib * impulse;
}
fn apply(bodies: &mut [SolverBody], ia: u32, ib: u32, axis: Vec3, r: &Row, impulse: f32) {
    let (mut a, mut b) = (bodies[ia as usize], bodies[ib as usize]);
    push(&mut a, &mut b, axis, r, impulse);
    bodies[ia as usize] = a;
    bodies[ib as usize] = b;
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
}
