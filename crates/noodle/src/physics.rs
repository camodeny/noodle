//! Rigid bodies.
//!
//! Collision runs once per step, then a soft-constraint solver runs several small substeps. That is far
//! steadier per unit of work than iterating one big step. Steps are locked to the headset's display rate, so
//! motion needs no interpolation and no extra frame of latency. Resting groups go to sleep and cost nothing.

use crate::ecs::Entity;
use crate::heights::*;
use crate::math::*;
use crate::shape::*;
use crate::simd::*;

mod joints;
mod queries;
pub use joints::*;
pub use queries::*;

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
    /// How strongly gravity pulls on it: 0 floats, 1 is normal.
    pub gravity: f32,
    /// How quickly moving and turning die away on their own: the share lost per second, roughly.
    pub drag: f32,
    pub spin_drag: f32,
    pub sensor: bool,
}

impl Body {
    pub fn new(kind: BodyKind, shape: Shape) -> Body {
        Body {
            kind,
            shape,
            mass: None,
            friction: 0.6,
            restitution: 0.0,
            velocity: Vec3::ZERO,
            angular: Vec3::ZERO,
            gravity: 1.0,
            drag: 0.0,
            spin_drag: 0.5,
            sensor: false,
        }
    }
    pub fn dynamic(shape: Shape) -> Body {
        Body::new(BodyKind::Dynamic, shape)
    }
    pub fn fixed(shape: Shape) -> Body {
        Body::new(BodyKind::Static, shape)
    }
    pub fn kinematic(shape: Shape) -> Body {
        Body::new(BodyKind::Kinematic, shape)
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
    pub fn friction(mut self, friction: f32) -> Body {
        self.friction = friction;
        self
    }
    pub fn gravity(mut self, scale: f32) -> Body {
        self.gravity = scale;
        self
    }
    pub fn drag(mut self, moving: f32, turning: f32) -> Body {
        (self.drag, self.spin_drag) = (moving, turning);
        self
    }
    /// Seen by rays and overlap tests, but nothing bumps into it.
    pub fn sensor(mut self) -> Body {
        self.sensor = true;
        self
    }
}

/// What a body does for a player standing on it (see `Player`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Footing {
    /// Feet go straight through.
    None,
    /// Holds the player up, but moves on without them. For things that follow the player, which would otherwise carry each
    /// other off.
    Holds,
    /// Holds the player up and takes them along.
    #[default]
    Carries,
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
    pub drag: f32,
    pub spin_drag: f32,
    pub footing: Footing,
    /// In a hand: weightless, and steered by it.
    pub(crate) held: bool,
    /// Change it with `Physics::set_sensor`.
    pub(crate) sensor: bool,
    mass: f32,
    pub inv_mass: f32,
    /// Everything that can't be pushed (floors, walls, kinematic things) gave it this much momentum this frame, when
    /// `Physics::track_outside` is on.
    pub outside: Vec3,
    inv_inertia_local: Vec3,
    pub asleep: bool,
    /// Never sleeps while set.
    pub keep_awake: bool,
    still: f32,
    size: f32,
    used: bool,
    /// How many welds it is part of.
    bonds: u32,
    /// Just added or teleported: whatever sleeps where it landed has to take notice.
    fresh: bool,
    // Derived each step.
    r: Mat3,
    aabb: (Vec3, Vec3),
}

/// What the solver changes, laid out so four bodies can be swapped into lanes quickly:
/// velocity (and inverse mass), spin, and movement and turn since collision detection.
#[derive(Clone, Copy, Default)]
struct Motion([F4; 4]);

/// One direction in which pairs of bodies are constrained: the angular halves, already multiplied out.
#[derive(Clone, Copy, Default)]
struct Row {
    ra: V4,
    rb: V4,
    ia: V4,
    ib: V4,
    mass: F4,
    impulse: F4,
}
#[derive(Clone, Copy, Default)]
struct PointRow {
    row: Row,
    sep: F4,
    approach: F4,
    peak: F4,
}
/// Four touching pairs, solved together. No moving body appears twice, so the lanes can't disagree; unused lanes point
/// at an extra, immovable body. Each corner pushes on its own, but friction acts once, at the middle, plus a resistance
/// to twisting. That is about half the work of giving every corner its own friction, and looks the same.
#[derive(Clone, Copy, Default)]
struct Block {
    a: [u32; 4],
    b: [u32; 4],
    /// Where each lane's memory lives in `cache`.
    slot: [u32; 4],
    lanes: usize,
    n: V4,
    t: [V4; 2],
    /// The most corners any lane has.
    count: usize,
    points: [PointRow; 4],
    tangent: [Row; 2],
    twist_ia: V4,
    twist_ib: V4,
    twist_mass: F4,
    twist: F4,
    /// Friction times how far the corners are from the middle: the lever that twisting friction works with.
    twist_grip: F4,
    friction: F4,
    restitution: F4,
    bouncy: bool,
}

/// What is remembered about a pair from one step to the next.
#[derive(Clone, Copy, Default)]
struct Cached {
    /// Both body numbers. The list stays sorted by this.
    key: u64,
    /// Whether `rel` can be trusted.
    known: bool,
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
    /// Did they push on each other last step?
    pressed: bool,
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
    /// Keep `BodyState::outside` up to date. Costs a little, so it is off unless asked for.
    pub track_outside: bool,
    joints: Vec<Joint>,
    last_joint: JointId,
    /// Where kinematic bodies are being taken this frame, and which ones were last frame.
    goals: Vec<(BodyId, Vec3, Quat)>,
    driven: Vec<BodyId>,
    order: Vec<BodyId>,
    cache: Vec<Cached>,
    cache_old: Vec<Cached>,
    blocks: Vec<Block>,
    motion: Vec<Motion>,
    drift: Vec<[F4; 4]>,
    /// Inverse inertia, one column to a register.
    inertia: Vec<[F4; 3]>,
    pairs: Vec<u64>,
    sweep: Vec<Bounds>,
    sides: Vec<[F4; 4]>,
    islands: Vec<u32>,
    woken: Vec<BodyId>,
    seen: Vec<bool>,
    stamp: u32,
    /// Something is under a much heavier thing, which takes finer steps to hold up.
    strained: bool,
}

/// The little of each body that finding pairs needs, packed together.
#[derive(Clone, Copy)]
struct Bounds {
    /// Extent along X.
    from: f32,
    to: f32,
    id: BodyId,
    idle: bool,
    /// Can't be pushed at all.
    fixed: bool,
}

/// Pairs waiting for company before a block is closed. More means fuller blocks but more searching.
const OPEN: usize = 12;
const SLEEP_AFTER: f32 = 0.5;
const SLOP: f32 = 0.001;
/// Slower than this, in m/s, counts as lying still: it may fall asleep, and wakes nobody.
pub const RESTING: f32 = 0.06;
/// Speed limits, in m/s and rad/s. Past these a number is a mistake, and one mistake would spread to everything it touches.
const FASTEST: f32 = 1000.0;
const FASTEST_SPIN: f32 = 250.0;

impl Default for Physics {
    fn default() -> Self {
        Physics {
            bodies: Vec::new(),
            free: Vec::new(),
            dead: Vec::new(),
            gravity: vec3(0.0, -9.81, 0.0),
            substep_rate: 240.0,
            impacts: Vec::new(),
            track_outside: false,
            joints: Vec::new(),
            last_joint: 0,
            goals: Vec::new(),
            driven: Vec::new(),
            order: Vec::new(),
            cache: Vec::new(),
            cache_old: Vec::new(),
            blocks: Vec::new(),
            motion: Vec::new(),
            drift: Vec::new(),
            inertia: Vec::new(),
            pairs: Vec::new(),
            sweep: Vec::new(),
            sides: Vec::new(),
            islands: Vec::new(),
            woken: Vec::new(),
            seen: Vec::new(),
            stamp: 0,
            strained: false,
        }
    }
}

impl Physics {
    pub fn add(&mut self, body: &Body, pos: Vec3, rot: Quat, entity: Option<Entity>) -> BodyId {
        let mut body = body.clone();
        let turn = body.shape.unit_inertia();
        let size = body.shape.world_half(&Mat3::from_quat(Quat::IDENTITY));
        if !(turn.is_finite() && size.is_finite() && size.x.min(size.y).min(size.z) > 0.0) {
            crate::error!("a body with an impossible size was made 1 cm small: {:?}", body.shape);
            body.shape = Shape::Sphere(0.01);
        }
        if matches!(body.shape, Shape::Heights(_)) && body.kind == BodyKind::Dynamic {
            crate::error!("a landscape can't be pushed around, so it was made static");
            body.kind = BodyKind::Static;
        }
        let mass = body.mass.unwrap_or_else(|| body.shape.volume() * 1000.0).max(1e-3);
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
            gravity: body.gravity,
            drag: body.drag,
            spin_drag: body.spin_drag,
            footing: Footing::default(),
            held: false,
            sensor: body.sensor,
            mass,
            inv_mass: 0.0,
            inv_inertia_local: Vec3::ZERO,
            outside: Vec3::ZERO,
            asleep: false,
            keep_awake: false,
            still: 0.0,
            size: 0.0,
            used: true,
            bonds: 0,
            fresh: true,
            r: Mat3::ZERO,
            aabb: (Vec3::ZERO, Vec3::ZERO),
        };
        state.weigh();
        state.sanitise();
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
        if !body.sensor {
            self.order.push(id);
        }
        id
    }
    pub fn remove(&mut self, id: BodyId) {
        if !self.bodies[id as usize].used {
            return;
        }
        let aabb = self.bodies[id as usize].aabb;
        self.wake_near(aabb.0, aabb.1);
        self.unweld_all(id);
        self.goals.retain(|g| g.0 != id);
        self.driven.retain(|d| *d != id);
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
        self.cache.retain(|c| bodies[(c.key >> 32) as usize].used && bodies[c.key as u32 as usize].used);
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
        (b.pos, b.rot, b.fresh) = (pos, rot, true);
        b.sanitise();
        b.refresh(0.0);
    }
    /// The body, unless it has been removed.
    pub fn get(&self, id: BodyId) -> Option<&BodyState> {
        self.bodies.get(id as usize).filter(|b| b.used)
    }
    /// Something about it is about to change: wake it and its neighbours, and drop what was remembered about its contacts.
    fn disturb(&mut self, id: BodyId) -> &mut BodyState {
        let (lo, hi) = self.bodies[id as usize].aabb;
        self.wake_near(lo, hi);
        self.forget(id);
        self.relax_welds(id);
        let b = self.body_mut(id);
        b.fresh = true;
        b
    }
    fn forget(&mut self, id: BodyId) {
        self.cache.retain(|c| (c.key >> 32) as u32 != id && c.key as u32 != id);
    }
    /// Turn a body static, kinematic or dynamic. Making a dynamic body kinematic freezes it where it is, and making it
    /// dynamic again lets go.
    pub fn set_kind(&mut self, id: BodyId, kind: BodyKind) {
        let b = &self.bodies[id as usize];
        if b.kind == kind || matches!(b.shape, Shape::Heights(_)) && kind == BodyKind::Dynamic {
            return;
        }
        let b = self.disturb(id);
        b.kind = kind;
        if kind != BodyKind::Dynamic {
            (b.vel, b.ang) = (Vec3::ZERO, Vec3::ZERO);
        }
        b.weigh();
    }
    /// Give a body another shape. Its mass stays the same.
    pub fn set_shape(&mut self, id: BodyId, shape: Shape) {
        let half = shape.world_half(&Mat3::from_quat(Quat::IDENTITY));
        if !(half.is_finite() && half.x.min(half.y).min(half.z) > 0.0) {
            return crate::error!("a body was given an impossible size, so it kept the old one: {shape:?}");
        }
        if matches!(shape, Shape::Heights(_)) && self.bodies[id as usize].kind == BodyKind::Dynamic {
            return crate::error!("a landscape can't be pushed around, so a dynamic body kept its old shape");
        }
        let b = self.disturb(id);
        b.shape = shape;
        b.weigh();
        b.refresh(0.0);
        let (lo, hi) = b.aabb;
        self.wake_near(lo, hi);
    }
    /// Read it back with `BodyState::mass`.
    pub fn set_mass(&mut self, id: BodyId, kg: f32) {
        self.relax_welds(id);
        let b = self.body_mut(id);
        if kg.is_finite() {
            b.mass = kg.max(1e-3);
            b.weigh();
        }
    }
    /// Make a body solid, or something that is only noticed.
    pub fn set_sensor(&mut self, id: BodyId, sensor: bool) {
        if self.bodies[id as usize].sensor == sensor {
            return;
        }
        self.disturb(id).sensor = sensor;
        if sensor { self.order.retain(|o| *o != id) } else { self.order.push(id) }
    }
    /// Take a kinematic body to this pose over the coming frame, carrying and pushing whatever is in the way. Call it every
    /// frame while it should move: it stops when the calls do.
    pub fn move_to(&mut self, id: BodyId, pos: Vec3, rot: Quat) {
        self.goals.retain(|g| g.0 != id);
        self.goals.push((id, pos, rot));
    }
    /// Give everything with somewhere to be the speed that gets it there in time. Call before each step.
    pub(crate) fn steer(&mut self, time_left: f32) {
        for (id, pos, rot) in &self.goals {
            let b = &mut self.bodies[*id as usize];
            if !b.used || b.kind != BodyKind::Kinematic {
                continue;
            }
            let (go, turn) = (*pos - b.pos, (*rot * b.rot.conj()).to_rotation_vector());
            // Close enough is there: creeping the last hair would keep everything on top of it awake.
            b.vel = if go.len2() > 1e-10 { (go / time_left).clamp_len(60.0) } else { Vec3::ZERO };
            b.ang = if turn.len2() > 1e-8 { (turn / time_left).clamp_len(60.0) } else { Vec3::ZERO };
        }
    }
    /// The frame's steps are about to begin: what nobody moves any more comes to a stop.
    pub(crate) fn begin_frame(&mut self) {
        for id in std::mem::take(&mut self.driven) {
            let b = &mut self.bodies[id as usize];
            if b.used && b.kind == BodyKind::Kinematic && !self.goals.iter().any(|g| g.0 == id) {
                (b.vel, b.ang) = (Vec3::ZERO, Vec3::ZERO);
            }
        }
        self.driven.extend(self.goals.iter().map(|g| g.0));
    }
    pub(crate) fn end_frame(&mut self) {
        self.goals.clear();
    }
    pub fn contacts(&self) -> usize {
        self.cache.iter().filter(|c| c.stamp == self.stamp).map(|c| c.count).sum()
    }
    /// Bodies in total, and moving ones that are awake.
    pub fn count(&self) -> (usize, usize) {
        let used = self.bodies.iter().filter(|b| b.used).count();
        (used, self.bodies.iter().filter(|b| b.used && b.kind == BodyKind::Dynamic && !b.asleep).count())
    }

    pub fn step(&mut self, dt: f32) {
        self.bury();
        if !self.joints.is_empty() {
            self.wake_welded();
        }
        self.stamp = self.stamp.wrapping_add(1);
        for b in self.bodies.iter_mut().filter(|b| b.used && b.kind != BodyKind::Static && !b.asleep) {
            b.sanitise();
            b.refresh(dt);
        }
        self.broadphase();
        if self.rouse() {
            self.broadphase();
        }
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
        self.sweep.clear();
        self.sweep.extend(self.order.iter().map(|&id| {
            let b = &self.bodies[id as usize];
            Bounds { from: b.aabb.0.x, to: b.aabb.1.x, id, idle: b.idle(), fixed: b.inv_mass == 0.0 }
        }));
        // The other two axes, four bodies to a register: low Y, high Y, low Z, high Z.
        self.sides.clear();
        self.sides.extend(self.order.chunks(4).map(|c| {
            // Nothing overlaps an empty lane.
            let mut out = [F4::splat(f32::MAX), F4::splat(f32::MIN), F4::splat(f32::MAX), F4::splat(f32::MIN)];
            for (l, id) in c.iter().enumerate() {
                let (lo, hi) = self.bodies[*id as usize].aabb;
                [lo.y, hi.y, lo.z, hi.z].into_iter().zip(&mut out).for_each(|(v, o)| o.set(l, v));
            }
            out
        }));
        self.pairs.clear();
        for (i, a) in self.sweep.iter().enumerate() {
            let (lo, hi) = self.bodies[a.id as usize].aabb;
            let [ly, hy, lz, hz] = [lo.y, hi.y, lo.z, hi.z].map(F4::splat);
            let mut group = (i + 1) / 4;
            // In the first group, only those after `a`.
            let mut wanted = 0xf << ((i + 1) % 4) & 0xf;
            while let Some(first) = self.sweep.get(group * 4) {
                if first.from > a.to && group * 4 > i {
                    break;
                }
                let [bly, bhy, blz, bhz] = self.sides[group];
                let apart = (ly - bhy).max(bly - hy).max((lz - bhz).max(blz - hz));
                let mut hits = apart.not_positive() & wanted;
                while hits != 0 {
                    let b = self.sweep.get(group * 4 + hits.trailing_zeros() as usize);
                    hits &= hits - 1;
                    let Some(b) = b else { break };
                    if b.from <= a.to && !(a.idle && b.idle) && !(a.fixed && b.fixed) {
                        self.pairs.push((a.id.min(b.id) as u64) << 32 | a.id.max(b.id) as u64);
                    }
                }
                group += 1;
                wanted = 0xf;
            }
        }
        // Sorted, so last step's results can be matched up by walking both lists once.
        self.pairs.sort_unstable();
    }

    /// Wake what is about to be hit, and what that leans on, before anything is solved: whatever still slept would be a
    /// wall for this step and swallow the blow. Stops after a few dozen, so a tap doesn't wake a whole mountain.
    fn rouse(&mut self) -> bool {
        const MOST: usize = 64;
        if !self.bodies.iter().any(|b| b.used && b.asleep) {
            return false;
        }
        let moves = |b: &BodyState| b.fresh || b.drives() || b.inv_mass > 0.0 && !b.asleep && (b.vel.len2() > RESTING * RESTING || b.restless());
        // Things at rest pass a blow on whether or not they have dozed off yet.
        let rests = |b: &BodyState| b.inv_mass > 0.0 && !moves(b);
        let bodies = &self.bodies;
        let mut seen = std::mem::take(&mut self.seen);
        seen.clear();
        seen.resize(bodies.len(), false);
        let mut hit = std::mem::take(&mut self.woken);
        for key in &self.pairs {
            let (a, b) = ((key >> 32) as u32, *key as u32);
            for (x, y) in [(a, b), (b, a)] {
                if !seen[x as usize] && hit.len() < MOST && moves(&bodies[y as usize]) && rests(&bodies[x as usize]) {
                    seen[x as usize] = true;
                    hit.push(x);
                }
            }
        }
        // Outwards one neighbour at a time, through last step's contacts.
        let mut from = 0;
        while from < hit.len() && hit.len() < MOST {
            let edge = hit.len();
            for c in self.cache.iter().filter(|c| c.count > 0) {
                let (a, b) = ((c.key >> 32) as u32, c.key as u32);
                for (x, y) in [(a, b), (b, a)] {
                    if seen[y as usize] && !seen[x as usize] && hit.len() < MOST && rests(&bodies[x as usize]) {
                        seen[x as usize] = true;
                        hit.push(x);
                    }
                }
            }
            from = edge;
        }
        let mut any = false;
        for id in hit.drain(..) {
            let b = &mut self.bodies[id as usize];
            if b.asleep {
                b.wake();
                any = true;
            }
        }
        (self.woken, self.seen) = (hit, seen);
        // One end of a weld can't take a blow without the other.
        any | (any && !self.joints.is_empty() && self.wake_welded())
    }

    // Kept apart from the rest: one huge function is more than the browser's compiler optimises well.
    #[inline(never)]
    fn collide(&mut self, dt: f32) {
        self.motion.clear();
        self.inertia.clear();
        let lane = |v: Vec3, w: f32| F4::new([v.x, v.y, v.z, w]);
        let inertia = |b: &BodyState| {
            let m = Mat3::rotated_diag(&b.r, b.inv_inertia_local);
            [lane(m.x, 0.0), lane(m.y, 0.0), lane(m.z, 0.0)]
        };
        for b in &self.bodies {
            // A sleeping body acts as a wall until something wakes it.
            let free = b.used && b.inv_mass > 0.0 && !b.asleep;
            self.motion.push(Motion([lane(b.vel, if free { b.inv_mass } else { 0.0 }), lane(b.ang, 0.0), F4::default(), F4::default()]));
            self.inertia.push(if free { inertia(b) } else { Default::default() });
        }
        let nobody = self.bodies.len() as u32;
        self.motion.push(Motion::default());
        self.inertia.push(Default::default());

        std::mem::swap(&mut self.cache, &mut self.cache_old);
        self.cache.clear();
        self.blocks.clear();
        let mut open = [0usize; OPEN];
        let mut open_count = 0;
        let olds = &self.cache_old;
        let mut next = 0;
        let unknown = Cached::default();
        self.strained = false;
        // Pairs asleep together aren't looked at, but their memory is kept for when they wake.
        let keep = |c: &Cached, bodies: &[BodyState]| bodies[(c.key >> 32) as usize].idle() && bodies[c.key as u32 as usize].idle();

        for &key in &self.pairs {
            while let Some(o) = olds.get(next).filter(|o| o.key < key) {
                if keep(o, &self.bodies) {
                    self.cache.push(*o);
                }
                next += 1;
            }
            let first = next;
            while olds.get(next).is_some_and(|o| o.key == key) {
                next += 1;
            }
            let mine = &olds[first..next];
            let old = mine.first().unwrap_or(&unknown);
            let (ia, ib) = ((key >> 32) as u32, key as u32);
            let (a, b) = (&self.bodies[ia as usize], &self.bodies[ib as usize]);
            if a.bonds > 0 && b.bonds > 0 && self.welded(ia, ib) {
                continue;
            }
            // Look ahead by the approach speed so fast things can't pass through thin ones.
            let reach = ((a.vel - b.vel).len() + a.ang.len() * a.size + b.ang.len() * b.size) * dt;
            let rel = Transform { pos: a.r.tmul(b.pos - a.pos), rot: a.rot.conj() * b.rot, scale: Vec3::ONE };
            let turn = rel.rot.x * old.rel.rot.x + rel.rot.y * old.rel.rot.y + rel.rot.z * old.rel.rot.z + rel.rot.w * old.rel.rot.w;
            let same = old.known && (rel.pos - old.rel.pos).len2() < 0.001 * 0.001 && turn.abs() > 0.999_99;
            // What was worked out at rest says little about something that has just been set moving.
            let same = same && reach < 0.01 && (a.vel - b.vel).dot(a.r * old.normal) < 0.1;
            // Still apart, and no closer than before.
            if same && old.count == 0 && reach < 0.005 {
                self.cache.push(Cached { stamp: self.stamp, ..*old });
                continue;
            }
            // Contact found with the two at these poses, matched up with what was there before.
            let recall = |m: &Manifold, pa: &Pose, pb: &Pose, old: &Cached| {
                let mut new = Cached { key, known: true, rel, stamp: self.stamp, drag: old.drag, twist: old.twist, count: m.count, ..Default::default() };
                new.normal = a.r.tmul(m.normal);
                for (p, out) in m.points[..m.count].iter().zip(&mut new.points) {
                    let half = m.normal * (p.sep * 0.5);
                    // Corners turn with the body. The round part of a ball doesn't: whatever its spin, it touches
                    // straight along the push.
                    let own = |x: &BodyState, at: &Pose, spot: Vec3, out: Vec3| {
                        let round = out * x.shape.roundness();
                        at.r.tmul(spot - round - at.p) + x.r.tmul(round)
                    };
                    let la = own(a, pa, p.pos - half, m.normal);
                    // Start from last step's answer for the same point.
                    let push = mine.iter().flat_map(|o| &o.points[..o.count]).find(|o| (o.0 - la).len2() < 0.0004).map_or(0.0, |o| o.2);
                    *out = (la, own(b, pb, p.pos + half, -m.normal), push);
                }
                new
            };
            // Nearly always one patch of contact. Ground can touch on several sides at once.
            let first = self.cache.len();
            if same && old.count > 0 {
                // The pair has barely moved against each other: the same spots are touching.
                for old in mine {
                    self.cache.push(Cached { stamp: self.stamp, pressed: false, ..*old });
                }
            } else if matches!(a.shape, Shape::Heights(_)) || matches!(b.shape, Shape::Heights(_)) {
                let ((ground, x), flip) = if matches!(a.shape, Shape::Heights(_)) { ((a, b), false) } else { ((b, a), true) };
                let (patches, pg, px) = land(ground, x, dt, reach);
                if patches.count == 0 {
                    self.cache.push(Cached { key, known: true, rel, stamp: self.stamp, ..unknown });
                }
                let mut taken = [false; MOST_SIDES];
                for m in patches.iter() {
                    let (m, pa, pb) = if flip { (m.flipped(), &px, &pg) } else { (*m, &pg, &px) };
                    // Each side of a ditch remembers its own push, and only one side may take it up again.
                    let n = a.r.tmul(m.normal);
                    let alike = |i: usize| mine[i].normal.dot(n);
                    let old = (0..mine.len()).filter(|i| !taken[*i] && mine[*i].count > 0 && alike(*i) > 0.9).max_by(|x, y| alike(*x).total_cmp(&alike(*y)));
                    let old = old.map(|i| {
                        taken[i] = true;
                        &mine[i]
                    });
                    self.cache.push(recall(&m, pa, pb, old.unwrap_or(&unknown)));
                }
            } else {
                let mut at = (a.pose(0.0), b.pose(0.0));
                let mut hit = collide(&a.shape, &at.0, &b.shape, &at.1, 0.01 + reach);
                // Fast and not touching yet: which way will they meet, if at all?
                if reach > 0.01 && hit.is_some_and(|m| m.gap() > 0.005) {
                    hit = meet(a, b, dt, reach, hit.unwrap()).map(|(m, pa, pb)| {
                        at = (pa, pb);
                        m
                    });
                }
                // Running into the side of something it is already on top of isn't running into it.
                hit = hit.map(|m| {
                    if (a.vel - b.vel).dot(m.normal) < 0.002 {
                        return m;
                    }
                    let over = |ground: &BodyState, pg: &Pose, x: &BodyState, px: &Pose| {
                        let fixed = ground.inv_mass == 0.0;
                        fixed.then(|| riding(&ground.shape, pg, &x.shape, px, m.normal, x.vel - ground.vel, (x.size * 0.1).min(0.003))).flatten()
                    };
                    over(a, &at.0, b, &at.1).or_else(|| over(b, &at.1, a, &at.0).map(Manifold::flipped)).unwrap_or(m)
                });
                self.cache.push(match hit {
                    Some(m) => recall(&m, &at.0, &at.1, old),
                    None => Cached { key, known: true, rel, stamp: self.stamp, drag: old.drag, twist: old.twist, ..unknown },
                });
            }
            for slot in first..self.cache.len() {
                let new = &self.cache[slot];
                // Neighbours that aren't pushing and are too far apart to meet this step have nothing to solve.
                let n = a.r * new.normal;
                let mut seps = [0.0; 4];
                let mut near = false;
                for (p, sep) in new.points[..new.count].iter().zip(&mut seps) {
                    *sep = (b.pos + b.r * p.1 - a.pos - a.r * p.0).dot(n);
                    near |= *sep < 0.003 + reach || p.2 > 0.0;
                }
                if !near {
                    continue;
                }
                for (id, x, other) in [(ia, a, b), (ib, b, a)] {
                    if x.asleep && (other.vel.len2() > RESTING * RESTING || other.restless() || other.fresh || other.drives()) && !self.woken.contains(&id) {
                        self.motion[id as usize].0[0] = lane(x.vel, x.inv_mass);
                        self.inertia[id as usize] = inertia(x);
                        self.woken.push(id);
                    }
                }

                let (over, under) = if n.y > 0.0 { (b, a) } else { (a, b) };
                self.strained |= n.y.abs() > 0.5 && over.inv_mass > 0.0 && under.inv_mass > over.inv_mass * 30.0;

                // Join a block that doesn't involve either body yet. Things that can't move may appear any number of times.
                let clash = |k: &Block, id: u32| self.bodies[id as usize].inv_mass > 0.0 && (k.a.contains(&id) || k.b.contains(&id));
                let found = open[..open_count].iter().position(|&k| !clash(&self.blocks[k], ia) && !clash(&self.blocks[k], ib));
                let at = found.unwrap_or_else(|| {
                    if open_count == OPEN {
                        open.copy_within(1.., 0);
                        open_count -= 1;
                    }
                    self.blocks.push(Block { a: [nobody; 4], b: [nobody; 4], ..Default::default() });
                    open[open_count] = self.blocks.len() - 1;
                    open_count += 1;
                    open_count - 1
                });
                let k = &mut self.blocks[open[at]];
                let l = k.lanes;
                k.lanes += 1;
                if k.lanes == 4 {
                    open.copy_within(at + 1..open_count, at);
                    open_count -= 1;
                }

                (k.a[l], k.b[l], k.slot[l]) = (ia, ib, slot as u32);
                k.count = k.count.max(new.count);
                let t0 = n.any_perp();
                let t = [t0, n.cross(t0)];
                k.n.set(l, n);
                // Each body is pushed at the spot on its own surface. A point halfway between would do when they touch, but
                // something fast is still far off, and would be spun rather than stopped.
                let (mut mid_a, mut mid_b) = (Vec3::ZERO, Vec3::ZERO);
                for (i, p) in new.points[..new.count].iter().enumerate() {
                    let (arm_a, arm_b) = (a.r * p.0, b.r * p.1);
                    mid_a += arm_a;
                    mid_b += arm_b;
                    let r = &mut k.points[i];
                    // The arms sit in `ra` and `rb` until `prepare` turns them into the real thing.
                    r.row.ra.set(l, arm_a);
                    r.row.rb.set(l, arm_b);
                    r.row.impulse.set(l, p.2);
                    r.sep.set(l, seps[i]);
                    r.approach.set(l, ((b.vel + b.ang.cross(arm_b)) - (a.vel + a.ang.cross(arm_a))).dot(n));
                }
                mid_a *= 1.0 / new.count as f32;
                mid_b *= 1.0 / new.count as f32;
                for (i, t) in t.iter().enumerate() {
                    k.t[i].set(l, *t);
                    k.tangent[i].ra.set(l, mid_a);
                    k.tangent[i].rb.set(l, mid_b);
                    k.tangent[i].impulse.set(l, new.drag.dot(*t));
                }
                let spread = new.points[..new.count].iter().map(|p| (a.r * p.0 - mid_a).len()).sum::<f32>() / new.count as f32;
                let (friction, bounce) = ((a.friction * b.friction).sqrt(), a.restitution.max(b.restitution));
                k.twist.set(l, new.twist);
                k.twist_grip.set(l, friction * spread);
                k.friction.set(l, friction);
                k.restitution.set(l, bounce);
                k.bouncy |= bounce > 0.0;
            }
        }
        for o in &olds[next..] {
            if keep(o, &self.bodies) {
                self.cache.push(*o);
            }
        }
        for id in self.woken.drain(..) {
            self.bodies[id as usize].wake();
        }
        self.prepare();
    }

    /// Work out how each pair responds to a push, four at a time.
    #[inline(never)]
    fn prepare(&mut self) {
        let (motion, inertia) = (&self.motion, &self.inertia);
        for k in &mut self.blocks {
            let load = |ids: &[u32; 4]| {
                let col = |c: usize| {
                    let [x, y, z, _] = F4::transpose(ids.map(|i| inertia[i as usize][c]));
                    V4 { x, y, z }
                };
                let mass = F4::transpose(ids.map(|i| motion[i as usize].0[0]))[3];
                (mass, [col(0), col(1), col(2)])
            };
            let ((ma, ina), (mb, inb)) = (load(&k.a), load(&k.b));
            let turn = |m: &[V4; 3], v: V4| V4::default().add_scaled(m[0], v.x).add_scaled(m[1], v.y).add_scaled(m[2], v.z);
            let one = F4::splat(1.0);
            // Zero where neither side can move.
            let invert = |k: F4| k.positive(one / k.max(F4::splat(1e-12)), F4::default());
            let finish = |r: &mut Row, axis: V4| {
                (r.ra, r.rb) = (r.ra.cross(axis), r.rb.cross(axis));
                (r.ia, r.ib) = (turn(&ina, r.ra), turn(&inb, r.rb));
                r.mass = invert(ma + mb + r.ia.dot(r.ra) + r.ib.dot(r.rb));
            };
            for p in &mut k.points[..k.count] {
                finish(&mut p.row, k.n);
            }
            for (r, t) in k.tangent.iter_mut().zip(k.t) {
                finish(r, t);
            }
            (k.twist_ia, k.twist_ib) = (turn(&ina, k.n), turn(&inb, k.n));
            k.twist_mass = invert(k.twist_ia.dot(k.n) + k.twist_ib.dot(k.n));
        }
        // Lanes with fewer corners than the block's most have zero arms there: with no gap and no push they would act
        // as a contact at the body's centre, so give them no mass.
        for k in &mut self.blocks {
            for l in 0..4 {
                let count = if l < k.lanes { self.cache[k.slot[l] as usize].count } else { 0 };
                for p in &mut k.points[count.min(k.count)..k.count] {
                    p.row.mass.set(l, 0.0);
                }
            }
        }
    }

    #[inline(never)]
    fn solve(&mut self, dt: f32) {
        // Fewer substeps per frame at higher frame rates: what matters is how many there are each second.
        // Holding up something far heavier takes smaller, stiffer steps.
        let finer = if self.strained { 2.0 } else { 1.0 };
        let substeps = (dt * self.substep_rate - 0.01).ceil().clamp(2.0, 8.0) * finer;
        let h = dt / substeps;
        // Soft contact: a stiff, heavily damped spring that eases out overlap without popping.
        let omega = std::f32::consts::TAU * (0.25 / h).min(60.0 * finer);
        let a1 = 20.0 + h * omega;
        let a2 = h * omega * a1;
        let soft = [omega / a1, a2 / (1.0 + a2), 1.0 / (1.0 + a2)];
        let inv_h = 1.0 / h;
        // What each part of the step does to a body on its own, worked out once: gravity to add, how much of its speed and
        // spin it keeps, and for how long it moves.
        let mut drift = std::mem::take(&mut self.drift);
        drift.clear();
        drift.extend(self.bodies.iter().map(|b| {
            let time = F4::splat(if b.kind == BodyKind::Static { 0.0 } else { h });
            if b.inv_mass == 0.0 || b.asleep {
                return [F4::default(), F4::splat(1.0), F4::splat(1.0), time];
            }
            let g = self.gravity * if b.held { 0.0 } else { b.gravity * h };
            let keep = |drag: f32| 1.0 / (1.0 + h * drag);
            let k = keep(b.drag);
            [F4::new([g.x, g.y, g.z, 0.0]), F4::new([k, k, k, 1.0]), F4::splat(keep(b.spin_drag)), time]
        }));
        let welded = !self.joints.is_empty();

        for _ in 0..substeps as u32 {
            for (m, [pull, keep, keep_spin, _]) in self.motion.iter_mut().zip(&drift) {
                m.0[0] = (m.0[0] + *pull) * *keep;
                m.0[1] = m.0[1] * *keep_spin;
            }
            if welded {
                self.warm_joints();
            }
            for k in &self.blocks {
                let mut p = Pair::load(&self.motion, k);
                for r in &k.points[..k.count] {
                    p.push(k.n, &r.row, r.row.impulse);
                }
                for i in 0..2 {
                    p.push(k.t[i], &k.tangent[i], k.tangent[i].impulse);
                }
                p.twist(k, k.twist);
                p.store(&mut self.motion, k);
            }
            if welded {
                self.solve_joints();
            }
            iterate::<true>(&mut self.blocks, &mut self.motion, soft, inv_h);
            for (m, [.., time]) in self.motion.iter_mut().zip(&drift) {
                m.0[2] = m.0[2] + m.0[0] * *time;
                m.0[3] = m.0[3] + m.0[1] * *time;
            }
            if welded {
                self.close_joints();
            }
            // Second pass without the push-out spring, so it never adds energy.
            iterate::<false>(&mut self.blocks, &mut self.motion, soft, inv_h);
            if welded {
                self.solve_joints();
            }
            if self.track_outside {
                self.note_joints_outside();
                // Each part of a step starts by giving last time's pushes again, so what stands now is what was given.
                for k in &self.blocks {
                    let push = k.points[..k.count].iter().fold(F4::default(), |t, p| t + p.row.impulse);
                    let all = V4::default().add_scaled(k.n, push).add_scaled(k.t[0], k.tangent[0].impulse).add_scaled(k.t[1], k.tangent[1].impulse);
                    note_outside(&mut self.bodies, k, all);
                }
            }
        }

        self.drift = drift;

        let zero = F4::default();
        for k in self.blocks.iter_mut().filter(|k| k.bouncy) {
            let mut m = Pair::load(&self.motion, k);
            let mut bounced = zero;
            for p in &mut k.points[..k.count] {
                let vn = m.speed(k.n, &p.row);
                let add = (zero - p.row.mass * (vn + k.restitution * p.approach)).max(zero - p.row.impulse);
                // Only real hits bounce: fast enough, and touching at some point this step.
                let add = (F4::splat(-0.6) - p.approach).positive(p.peak.positive(k.restitution.positive(add, zero), zero), zero);
                p.row.impulse = p.row.impulse + add;
                bounced = bounced + add;
                m.push(k.n, &p.row, add);
            }
            m.store(&mut self.motion, k);
            if self.track_outside {
                note_outside(&mut self.bodies, k, V4::default().add_scaled(k.n, bounced));
            }
        }

        // Remember impulses for the next step, and note hard hits.
        for k in &self.blocks {
            let pushes = F4::transpose([0, 1, 2, 3].map(|i| k.points[i].row.impulse)).map(F4::array);
            let peaks = F4::transpose([0, 1, 2, 3].map(|i| k.points[i].peak)).map(F4::array);
            let drag = V4::default().add_scaled(k.t[0], k.tangent[0].impulse).add_scaled(k.t[1], k.tangent[1].impulse);
            let drag = F4::transpose([drag.x, drag.y, drag.z, k.twist]).map(F4::array);
            for l in 0..k.lanes {
                let c = &mut self.cache[k.slot[l] as usize];
                (0..c.count).for_each(|i| c.points[i].2 = pushes[l][i]);
                c.drag = vec3(drag[l][0], drag[l][1], drag[l][2]);
                c.twist = drag[l][3];
                c.pressed = peaks[l][..c.count].iter().any(|p| *p > 0.0);
                for i in 0..c.count {
                    let speed = -k.points[i].approach.array()[l];
                    if speed > 0.8 && peaks[l][i] > 0.0 {
                        let a = &self.bodies[k.a[l] as usize];
                        self.impacts.push(Impact { a: k.a[l], b: k.b[l], point: a.pos + a.r * c.points[i].0, speed });
                        break;
                    }
                }
            }
        }

        for (m, b) in self.motion.iter().zip(&mut self.bodies) {
            if b.used && b.kind != BodyKind::Static && !b.asleep {
                let v = |i: usize| {
                    let [x, y, z, _] = m.0[i].array();
                    vec3(x, y, z)
                };
                let (pos, rot) = (b.pos + v(2), b.rot.integrate(v(3)));
                if pos.is_finite() && rot.is_finite() {
                    (b.pos, b.rot) = (pos, rot);
                }
                if b.kind == BodyKind::Dynamic {
                    (b.vel, b.ang) = (v(0), v(1));
                }
                b.sanitise();
                b.refresh(0.0);
            }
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
        for c in self.cache.iter().filter(|c| c.stamp == self.stamp && c.pressed) {
            let (a, b) = ((c.key >> 32) as u32, c.key as u32);
            let free = |id: u32| self.bodies[id as usize].kind == BodyKind::Dynamic;
            if free(a) && free(b) {
                let (x, y) = (root(&mut self.islands, a), root(&mut self.islands, b));
                self.islands[x as usize] = y;
            }
            // Nothing dozes off on a moving lift.
            for (x, y) in [(a, b), (b, a)] {
                if self.bodies[y as usize].drives() {
                    self.bodies[x as usize].still = 0.0;
                    self.bodies[x as usize].fresh = true;
                }
            }
        }
        for j in &self.joints {
            let free = |id: u32| self.bodies[id as usize].kind == BodyKind::Dynamic;
            if free(j.a) && free(j.b) {
                let (x, y) = (root(&mut self.islands, j.a), root(&mut self.islands, j.b));
                self.islands[x as usize] = y;
            }
            for (x, y) in [(j.a, j.b), (j.b, j.a)] {
                if self.bodies[y as usize].drives() {
                    (self.bodies[x as usize].still, self.bodies[x as usize].fresh) = (0.0, true);
                }
            }
        }
        let mut least = vec![f32::MAX; self.bodies.len()];
        let heavy = self.gravity.len();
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
            // Without gravity, slow isn't the same as resting: leave drifting things alone.
            let limit = if heavy * b.gravity.abs() > 0.01 { RESTING } else { 0.001 };
            // `fresh` here means riding on something that moves.
            let calm = b.vel.len() + spin < limit && !b.restless() && !b.fresh;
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
        self.bodies.iter_mut().for_each(|b| b.fresh = false);
    }
}

/// Four pairs' worth of motion, loaded into lanes.
struct Pair {
    va: V4,
    wa: V4,
    vb: V4,
    wb: V4,
    ma: F4,
    mb: F4,
}
impl Pair {
    #[inline(always)]
    fn gather(motion: &[Motion], ids: &[u32; 4], part: usize) -> (V4, F4) {
        let [x, y, z, w] = F4::transpose(ids.map(|i| motion[i as usize].0[part]));
        (V4 { x, y, z }, w)
    }
    #[inline(always)]
    fn load(motion: &[Motion], k: &Block) -> Pair {
        let ((va, ma), (vb, mb)) = (Self::gather(motion, &k.a, 0), Self::gather(motion, &k.b, 0));
        Pair { va, ma, vb, mb, wa: Self::gather(motion, &k.a, 1).0, wb: Self::gather(motion, &k.b, 1).0 }
    }
    #[inline(always)]
    fn store(&self, motion: &mut [Motion], k: &Block) {
        let zero = F4::default();
        for (ids, v, m, w) in [(&k.a, self.va, self.ma, self.wa), (&k.b, self.vb, self.mb, self.wb)] {
            let (v, w) = (F4::transpose([v.x, v.y, v.z, m]), F4::transpose([w.x, w.y, w.z, zero]));
            for l in 0..4 {
                let m = &mut motion[ids[l] as usize].0;
                (m[0], m[1]) = (v[l], w[l]);
            }
        }
    }
    /// How fast the surfaces separate along `axis`.
    #[inline(always)]
    fn speed(&self, axis: V4, r: &Row) -> F4 {
        axis.dot(self.vb - self.va) + r.rb.dot(self.wb) - r.ra.dot(self.wa)
    }
    #[inline(always)]
    fn push(&mut self, axis: V4, r: &Row, d: F4) {
        self.va = self.va.sub_scaled(axis, d * self.ma);
        self.wa = self.wa.sub_scaled(r.ia, d);
        self.vb = self.vb.add_scaled(axis, d * self.mb);
        self.wb = self.wb.add_scaled(r.ib, d);
    }
    #[inline(always)]
    fn twist(&mut self, k: &Block, d: F4) {
        self.wa = self.wa.sub_scaled(k.twist_ia, d);
        self.wb = self.wb.add_scaled(k.twist_ib, d);
    }
}

/// One pass over every contact. `SOFT` adds the gentle push that works overlap out.
#[inline(never)]
fn iterate<const SOFT: bool>(blocks: &mut [Block], motion: &mut [Motion], soft: [f32; 3], inv_h: f32) {
    let (zero, one, inv_h, slop) = (F4::default(), F4::splat(1.0), F4::splat(inv_h), F4::splat(SLOP));
    let [rate, scale, ease] = soft.map(F4::splat);
    let fastest = F4::splat(-3.0);
    for k in blocks {
        let mut m = Pair::load(motion, k);
        let ((pa, _), (pb, _)) = (Pair::gather(motion, &k.a, 2), Pair::gather(motion, &k.b, 2));
        let ((qa, _), (qb, _)) = (Pair::gather(motion, &k.a, 3), Pair::gather(motion, &k.b, 3));
        let slid = k.n.dot(pb - pa);
        let mut total = zero;
        for p in &mut k.points[..k.count] {
            let r = &mut p.row;
            let sep = p.sep + slid + r.rb.dot(qb) - r.ra.dot(qa);
            let vn = m.speed(k.n, r);
            // Not touching yet: allow closing the gap this substep, no more.
            let gap = sep * inv_h;
            let old = r.impulse;
            let new = if SOFT {
                let bias = sep.positive(gap, (rate * (sep + slop).min(zero)).max(fastest));
                old - r.mass * sep.positive(one, scale) * (vn + bias) - sep.positive(zero, ease) * old
            } else {
                old - r.mass * (vn + gap.max(zero))
            }
            .max(zero);
            r.impulse = new;
            p.peak = p.peak.max(new);
            total = total + new;
            m.push(k.n, r, new - old);
        }
        if SOFT {
            // Friction only needs the second pass, where the pushes have settled.
            m.store(motion, k);
            continue;
        }
        let limit = k.friction * total;
        // Friction pulls just as hard whichever way things slide, so limit both directions together.
        let want = [0, 1].map(|i| k.tangent[i].impulse - k.tangent[i].mass * m.speed(k.t[i], &k.tangent[i]));
        let long = (want[0] * want[0] + want[1] * want[1]).sqrt();
        let share = (long - limit).positive(limit / long.max(F4::splat(1e-12)), one);
        for i in 0..2 {
            let r = &mut k.tangent[i];
            let new = want[i] * share;
            let d = new - r.impulse;
            r.impulse = new;
            m.push(k.t[i], r, d);
        }
        let new = (k.twist - k.twist_mass * k.n.dot(m.wb - m.wa)).clamp(k.twist_grip * total);
        let d = new - k.twist;
        k.twist = new;
        m.twist(k, d);
        m.store(motion, k);
    }
}

fn note_outside(bodies: &mut [BodyState], k: &Block, push: V4) {
    let [x, y, z] = [push.x, push.y, push.z].map(F4::array);
    for l in 0..k.lanes {
        let (a, b, p) = (k.a[l] as usize, k.b[l] as usize, vec3(x[l], y[l], z[l]));
        if bodies[a].inv_mass == 0.0 {
            bodies[b].outside += p;
        } else if bodies[b].inv_mass == 0.0 {
            bodies[a].outside -= p;
        }
    }
}

/// Contact between the ground and something that may be flying at it. Follows it down to where it first touches: the slope
/// under it now need not be the one it lands on.
#[inline(never)]
fn land(ground: &BodyState, x: &BodyState, dt: f32, reach: f32) -> (Patches, Pose, Pose) {
    let Shape::Heights(g) = &ground.shape else { return Default::default() };
    let now = (ground.pose(0.0), x.pose(0.0));
    if reach <= 0.01 {
        return (g.collide(&now.0, &x.shape, &now.1, 0.01 + reach), now.0, now.1);
    }
    let speed = reach / dt + 0.8 * x.ang.len() * x.size + 0.1;
    let look = (0.01 + reach).min(1.0);
    let (mut t, mut at) = (0.0, now);
    for _ in 0..24 {
        let m = g.collide(&at.0, &x.shape, &at.1, look);
        let gap = if m.count > 0 { m.gap() } else { look };
        if gap < 0.005 {
            break;
        }
        t += (gap - 0.003) / speed;
        if t > dt {
            return (Patches::default(), now.0, now.1);
        }
        at = (ground.pose(t), x.pose(t));
    }
    // Other corners may land in what is left of the step.
    (g.collide(&at.0, &x.shape, &at.1, look), at.0, at.1)
}

/// Follow two bodies through the coming step to where they first touch. Contact found where they are now would block the
/// whole plane between them, and something flying just past a corner would bounce off thin air.
/// Each jump is never further than they could close, whichever way they turn.
fn meet(a: &BodyState, b: &BodyState, dt: f32, reach: f32, first: Manifold) -> Option<(Manifold, Pose, Pose)> {
    // Turning moves the far corners; gravity and pushes can add a little speed on the way.
    let extra = 1.8 * (a.ang.len() * a.size + b.ang.len() * b.size) + 0.1;
    let (mut t, mut m, mut at) = (0.0, first, (a.pose(0.0), b.pose(0.0)));
    for _ in 0..16 {
        let gap = m.gap();
        if gap < 0.002 {
            break;
        }
        let closing = (a.vel - b.vel).dot(m.normal) + extra;
        if closing <= 0.0 {
            return None;
        }
        t += (gap - 0.001) / closing;
        if t > dt {
            return None;
        }
        at = (a.pose(t), b.pose(t));
        m = collide(&a.shape, &at.0, &b.shape, &at.1, 0.01 + reach)?;
    }
    Some((m, at.0, at.1))
}

fn overlap(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> bool {
    a.0.x <= b.1.x && b.0.x <= a.1.x && a.0.y <= b.1.y && b.0.y <= a.1.y && a.0.z <= b.1.z && b.0.z <= a.1.z
}

impl BodyState {
    pub fn wake(&mut self) {
        self.asleep = false;
        self.still = 0.0;
    }
    fn restless(&self) -> bool {
        self.keep_awake || self.held
    }
    pub fn is_sensor(&self) -> bool {
        self.sensor
    }
    pub fn is_held(&self) -> bool {
        self.held
    }
    pub fn mass(&self) -> f32 {
        self.mass
    }
    /// Work out how hard it is to push and turn, from its kind, mass and shape.
    fn weigh(&mut self) {
        self.size = self.shape.world_half(&Mat3::from_quat(Quat::IDENTITY)).max_element();
        (self.inv_mass, self.inv_inertia_local) = (0.0, Vec3::ZERO);
        if self.kind == BodyKind::Dynamic {
            let i = (self.shape.unit_inertia() * self.mass).max(Vec3::splat(1e-12));
            (self.inv_mass, self.inv_inertia_local) = (1.0 / self.mass, vec3(1.0 / i.x, 1.0 / i.y, 1.0 / i.z));
        }
    }
    /// A kinematic body on the move.
    fn drives(&self) -> bool {
        self.kind == BodyKind::Kinematic && self.vel.len2() + self.ang.len2() > 0.0
    }
    /// Two idle bodies can't have anything to do with each other.
    fn idle(&self) -> bool {
        !self.fresh && (self.asleep || self.inv_mass == 0.0 && !self.drives())
    }
    /// Where it will be in `t` seconds if nothing gets in the way.
    fn pose(&self, t: f32) -> Pose {
        if t == 0.0 {
            return Pose { p: self.pos, r: self.r };
        }
        Pose { p: self.pos + self.vel * t, r: Mat3::from_quat(self.rot.integrate(self.ang * t)) }
    }
    /// Throw out numbers that aren't numbers before they reach anything else.
    fn sanitise(&mut self) {
        if !self.pos.is_finite() {
            let last = (self.aabb.0 + self.aabb.1) * 0.5;
            self.pos = if last.is_finite() { last } else { Vec3::ZERO };
        }
        if !self.rot.is_finite() {
            self.rot = Quat::IDENTITY;
        }
        for (v, most) in [(&mut self.vel, FASTEST), (&mut self.ang, FASTEST_SPIN)] {
            *v = if v.is_finite() { v.clamp_len(most) } else { Vec3::ZERO };
        }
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
    /// The four-at-a-time search must find exactly what checking every pair would.
    #[test]
    fn broadphase_misses_nothing() {
        for n in [1, 2, 3, 4, 5, 9, 60, 203] {
            let mut p = Physics::default();
            for i in 0..n {
                let at = |k: f32| (i as f32 * k).sin() * 1.5;
                let kind = if i % 7 == 3 { BodyKind::Static } else { BodyKind::Dynamic };
                p.add(&Body::new(kind, Shape::cuboid(vec3(0.3 + (i % 3) as f32 * 0.4, 0.3, 0.3))), vec3(at(12.9), at(78.2), at(37.7)), Quat::IDENTITY, None);
            }
            p.broadphase();
            let mut want = Vec::new();
            for a in 0..n as u64 {
                for b in a + 1..n as u64 {
                    let (x, y) = (&p.bodies[a as usize], &p.bodies[b as usize]);
                    if overlap(x.aabb, y.aabb) && x.inv_mass + y.inv_mass > 0.0 {
                        want.push(a << 32 | b);
                    }
                }
            }
            assert_eq!(p.pairs, want, "{n} bodies");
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
    /// `cargo test -p noodle --profile web-fast heap_cost -- --ignored --nocapture`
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
            println!("    {:.2} pairs per block", p.blocks.iter().map(|b| b.lanes).sum::<usize>() as f64 / p.blocks.len() as f64);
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
