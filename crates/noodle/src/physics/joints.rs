//! Welds: two bodies held rigidly at the pose they had when they were joined.

use super::*;

pub type JointId = u32;

#[derive(Clone, Debug)]
pub struct Joint {
    pub id: JointId,
    pub a: BodyId,
    pub b: BodyId,
    /// The spot they are joined at, in each body's own frame, and B's turn as A sees it.
    arm_a: Vec3,
    arm_b: Vec3,
    turn: Quat,
    /// The push and twist that hold them together, carried from step to step.
    push: Vec3,
    twist: Vec3,
}

/// One end of a joint, unpacked.
struct End {
    v: Vec3,
    w: Vec3,
    mass: f32,
    inertia: Mat3,
    pos: Vec3,
    rot: Quat,
    arm: Vec3,
}

impl Physics {
    /// Fix two bodies together exactly as they are now. They stop colliding with each other until the weld is cut or one of
    /// them is removed.
    pub fn weld(&mut self, a: BodyId, b: BodyId) -> JointId {
        assert_ne!(a, b, "a body can't be welded to itself");
        self.forget(a);
        for id in [a, b] {
            let b = self.body_mut(id);
            b.bonds += 1;
            b.fresh = true;
        }
        let (x, y) = (self.body(a), self.body(b));
        // Join them at their shared centre of mass: a push there turns neither against the other.
        let share = if x.inv_mass + y.inv_mass > 0.0 { x.inv_mass / (x.inv_mass + y.inv_mass) } else { 0.5 };
        let at = x.pos.lerp(y.pos, share);
        let joint = Joint {
            id: self.last_joint + 1,
            a,
            b,
            arm_a: x.rot.conj() * (at - x.pos),
            arm_b: y.rot.conj() * (at - y.pos),
            turn: (x.rot.conj() * y.rot).normalize(),
            push: Vec3::ZERO,
            twist: Vec3::ZERO,
        };
        self.joints.push(joint);
        self.last_joint += 1;
        self.last_joint
    }
    /// Cut one weld. Says whether it was still there.
    pub fn unweld(&mut self, id: JointId) -> bool {
        self.cut(|j| j.id == id) > 0
    }
    /// Cut every weld on a body, and say how many there were.
    pub fn unweld_all(&mut self, body: BodyId) -> usize {
        self.cut(|j| j.a == body || j.b == body)
    }
    /// Every weld there is.
    pub fn joints(&self) -> &[Joint] {
        &self.joints
    }
    fn cut(&mut self, gone: impl Fn(&Joint) -> bool) -> usize {
        let before = self.joints.len();
        let bodies = &mut self.bodies;
        self.joints.retain(|j| {
            if gone(j) {
                for id in [j.a, j.b] {
                    let b = &mut bodies[id as usize];
                    b.bonds -= 1;
                    b.wake();
                }
            }
            !gone(j)
        });
        before - self.joints.len()
    }
    /// The pushes that held it say nothing about what it is now.
    pub(super) fn relax_welds(&mut self, id: BodyId) {
        self.joints.iter_mut().filter(|j| j.a == id || j.b == id).for_each(|j| (j.push, j.twist) = (Vec3::ZERO, Vec3::ZERO));
    }
    pub(super) fn welded(&self, a: BodyId, b: BodyId) -> bool {
        self.joints.iter().any(|j| (j.a, j.b) == (a, b) || (j.a, j.b) == (b, a))
    }
    /// What is welded together wakes together.
    pub(super) fn wake_welded(&mut self) -> bool {
        let mut any = false;
        loop {
            let mut more = false;
            for j in &self.joints {
                for (x, y) in [(j.a, j.b), (j.b, j.a)] {
                    let x = &self.bodies[x as usize];
                    let stirs = x.drives() || x.fresh || x.kind == BodyKind::Dynamic && !x.asleep;
                    if stirs && self.bodies[y as usize].asleep {
                        self.bodies[y as usize].wake();
                        more = true;
                    }
                }
            }
            any |= more;
            if !more {
                return any;
            }
        }
    }

    fn end(&self, id: BodyId, arm: Vec3) -> End {
        let (m, b) = (&self.motion[id as usize].0, &self.bodies[id as usize]);
        let v = |f: F4| {
            let [x, y, z, _] = f.array();
            vec3(x, y, z)
        };
        let i = &self.inertia[id as usize];
        // Turned the same way the step will turn it in the end, however fast it spins.
        let rot = b.rot.integrate(v(m[3]));
        End { v: v(m[0]), w: v(m[1]), mass: m[0].array()[3], inertia: Mat3 { x: v(i[0]), y: v(i[1]), z: v(i[2]) }, pos: b.pos + v(m[2]), rot, arm: rot * arm }
    }
    fn put(&mut self, id: BodyId, e: &End) {
        let m = &mut self.motion[id as usize].0;
        m[0] = F4::new([e.v.x, e.v.y, e.v.z, e.mass]);
        m[1] = F4::new([e.w.x, e.w.y, e.w.z, 0.0]);
    }
    /// Start each part of the step with the pushes the last one ended with.
    pub(super) fn warm_joints(&mut self) {
        for k in 0..self.joints.len() {
            let j = self.joints[k].clone();
            let (mut a, mut b) = (self.end(j.a, j.arm_a), self.end(j.b, j.arm_b));
            if a.mass + b.mass > 0.0 {
                shove(&mut a, &mut b, j.push, j.twist);
                self.put(j.a, &a);
                self.put(j.b, &b);
            }
        }
    }
    /// Match the two ends' speeds. A chain needs a few rounds to agree.
    pub(super) fn solve_joints(&mut self) {
        for round in 0..ROUNDS {
            let mut worst = 0.0f32;
            for k in there_and_back(round, self.joints.len()) {
                let mut j = self.joints[k].clone();
                let (mut a, mut b) = (self.end(j.a, j.arm_a), self.end(j.b, j.arm_b));
                if a.mass + b.mass == 0.0 {
                    continue;
                }
                // Twist first: matching the spots is what shows most, so it gets the last word.
                let turn = b.w - a.w;
                // Some things can't be had, like one body fixed to two that part. Without a limit the pushes would grow for ever.
                let most = STRONGEST / (a.mass + b.mass);
                let twist = (j.twist - solve3(&k_turn(&a, &b), turn)).clamp_len(most) - j.twist;
                shove(&mut a, &mut b, Vec3::ZERO, twist);
                let slip = b.v + b.w.cross(b.arm) - a.v - a.w.cross(a.arm);
                let push = (j.push - solve3(&k_push(&a, &b), slip)).clamp_len(most) - j.push;
                shove(&mut a, &mut b, push, Vec3::ZERO);
                j.twist += twist;
                j.push += push;
                self.put(j.a, &a);
                self.put(j.b, &b);
                self.joints[k] = j;
                worst = worst.max(turn.len2()).max(slip.len2());
            }
            if worst < 1e-8 {
                return;
            }
        }
    }
    /// Moving in straight lines pulls spinning things apart a little. Put them back by moving them, lighter ones further,
    /// without touching their speed, so it can't add any.
    pub(super) fn close_joints(&mut self) {
        for round in 0..ROUNDS {
            let mut worst = 0.0f32;
            for k in there_and_back(round, self.joints.len()) {
                let j = self.joints[k].clone();
                let (a, b) = (self.end(j.a, j.arm_a), self.end(j.b, j.arm_b));
                if a.mass + b.mass == 0.0 {
                    continue;
                }
                let turn = (b.rot * (a.rot * j.turn).conj()).to_rotation_vector();
                let twist = -solve3(&k_turn(&a, &b), turn);
                self.nudge(&j, &a, &b, Vec3::ZERO, twist);
                let (a, b) = (self.end(j.a, j.arm_a), self.end(j.b, j.arm_b));
                let slip = b.pos + b.arm - a.pos - a.arm;
                let push = -solve3(&k_push(&a, &b), slip);
                self.nudge(&j, &a, &b, push, Vec3::ZERO);
                worst = worst.max(turn.len2()).max(slip.len2());
            }
            if worst < 1e-10 {
                break;
            }
        }
    }
    fn nudge(&mut self, j: &Joint, a: &End, b: &End, push: Vec3, twist: Vec3) {
        for (id, e, s) in [(j.a, a, -1.0), (j.b, b, 1.0)] {
            let (go, turn) = (push * (e.mass * s), e.inertia * (e.arm.cross(push) + twist) * s);
            let m = &mut self.motion[id as usize].0;
            m[2] = m[2] + F4::new([go.x, go.y, go.z, 0.0]);
            m[3] = m[3] + F4::new([turn.x, turn.y, turn.z, 0.0]);
        }
    }
    pub(super) fn note_joints_outside(&mut self) {
        for j in &self.joints {
            for (still, other, push) in [(j.a, j.b, j.push), (j.b, j.a, -j.push)] {
                if self.bodies[still as usize].inv_mass == 0.0 {
                    self.bodies[other as usize].outside += push;
                }
            }
        }
    }
}

/// How hard a weld may push, as the change in speed it gives in one part of a step.
const STRONGEST: f32 = 20.0;
/// At most; it stops once everything agrees.
const ROUNDS: usize = 8;
/// Every joint in turn, starting from the other end each time, so a pull runs along a whole chain at once.
fn there_and_back(round: usize, n: usize) -> impl Iterator<Item = usize> {
    (0..n).map(move |k| if round % 2 == 0 { k } else { n - 1 - k })
}

fn each(f: impl Fn(Vec3) -> Vec3) -> Mat3 {
    Mat3 { x: f(Vec3::X), y: f(Vec3::Y), z: f(Vec3::Z) }
}
/// How much the two ends turn, and how much the joined spots part, for each unit of twist or push.
fn k_turn(a: &End, b: &End) -> Mat3 {
    each(|v| a.inertia * v + b.inertia * v)
}
fn k_push(a: &End, b: &End) -> Mat3 {
    let give = |e: &End, v: Vec3| v * e.mass + (e.inertia * e.arm.cross(v)).cross(e.arm);
    each(|v| give(a, v) + give(b, v))
}

fn shove(a: &mut End, b: &mut End, push: Vec3, twist: Vec3) {
    a.v -= push * a.mass;
    a.w -= a.inertia * (a.arm.cross(push) + twist);
    b.v += push * b.mass;
    b.w += b.inertia * (b.arm.cross(push) + twist);
}

/// Solve `m * x = v`; nothing where there is no answer.
fn solve3(m: &Mat3, v: Vec3) -> Vec3 {
    let c = m.y.cross(m.z);
    let det = m.x.dot(c);
    if det.abs() < 1e-20 {
        return Vec3::ZERO;
    }
    vec3(v.dot(c), m.x.dot(v.cross(m.z)), m.x.dot(m.y.cross(v))) * (1.0 / det)
}
