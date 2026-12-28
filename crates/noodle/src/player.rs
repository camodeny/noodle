//! The player's body: standing, falling, leaping, riding lifts and platforms, and flying along a line (a grapple).
//!
//! Off until a game sets `engine.player.on_foot`; without it the rig stays at whatever height it was put. This runs after
//! physics, so a platform and the player on it move in the same frame.

use crate::app::*;
use crate::interact::Holding;
use crate::math::*;
use crate::physics::*;

pub struct Player {
    /// Feet follow the ground and fall without it. Any static or kinematic body that isn't a sensor holds the player up;
    /// `BodyState::footing` changes that.
    pub on_foot: bool,
    /// Which of the engine's own ways to move work. Turn them off to move `engine.input.rig` yourself.
    pub walk: bool,
    pub turn: bool,
    pub teleport: bool,
    pub gravity: f32,
    /// The highest step the player just walks up, in metres.
    pub step: f32,
    /// Speed upwards, in m/s. Set it to leap, or call `leap`.
    pub rise: f32,
    pub grounded: bool,
    pub standing_on: Option<BodyId>,
    /// How the player is moving through the world, in m/s: walking, riding and falling, but not jumps like a teleport.
    /// What a hand lets go of keeps this speed.
    pub velocity: Vec3,
    glide: Option<Glide>,
    /// How far standing and falling took the player last frame.
    pub(crate) carried: Vec3,
    /// How far the ground pushed the feet up or down since `velocity` was last worked out: a step up isn't a launch.
    pub(crate) stepped: f32,
}

struct Glide {
    from: Option<Vec3>,
    to: Vec3,
    t: f32,
    seconds: f32,
}

impl Default for Player {
    fn default() -> Player {
        Player {
            on_foot: false,
            walk: true,
            turn: true,
            teleport: true,
            gravity: 9.8,
            step: 0.7,
            rise: 0.0,
            grounded: false,
            standing_on: None,
            velocity: Vec3::ZERO,
            glide: None,
            carried: Vec3::ZERO,
            stepped: 0.0,
        }
    }
}

impl Player {
    /// Jump just high enough to reach this many metres up.
    pub fn leap(&mut self, metres: f32) {
        self.rise = (2.0 * self.gravity * metres.max(0.0)).sqrt();
    }
    /// Fly to a spot, fast at first and easing in. The player's feet, not the middle of their room, end up there. Works
    /// with or without `on_foot`; walking waits until it is over.
    pub fn glide_to(&mut self, feet: Vec3, seconds: f32) {
        self.glide = Some(Glide { from: None, to: feet, t: 0.0, seconds: seconds.max(0.01) });
        self.rise = 0.0;
    }
    pub fn gliding(&self) -> bool {
        self.glide.is_some()
    }
    /// Stop falling, flying and riding.
    pub fn halt(&mut self) {
        (self.rise, self.glide, self.standing_on, self.grounded) = (0.0, None, None, false);
    }
}

impl Engine {
    /// Where the player's feet are: under the head, at the height of the rig.
    pub fn feet(&self) -> Vec3 {
        let (head, rig) = (self.input.rig.point(self.input.head_local.pos), self.input.rig.pos);
        vec3(head.x, rig.y, head.z)
    }
    /// The pose of what the player stands on, before it moves this frame.
    pub(crate) fn mark_footing(&self) -> Option<Transform> {
        let b = self.physics.get(self.player.standing_on?)?;
        (b.footing == Footing::Carries && self.player.on_foot).then(|| Transform::new(b.pos, b.rot))
    }

    pub(crate) fn stand(&mut self, was: Option<Transform>) {
        let dt = self.dt.min(0.05);
        self.player.carried = Vec3::ZERO;
        let feet = self.feet();
        if let Some(g) = &mut self.player.glide {
            let from = *g.from.get_or_insert(feet);
            g.t = (g.t + dt / g.seconds).min(1.0);
            let to = from.lerp(g.to, 1.0 - (1.0 - g.t).powi(3));
            if g.t >= 1.0 {
                self.player.glide = None;
            }
            (self.player.standing_on, self.player.grounded) = (None, false);
            return self.shift(to - feet, 0.0);
        }
        if !self.player.on_foot {
            return;
        }
        let mut move_by = Vec3::ZERO;
        if let (Some(was), Some(b)) = (was, self.player.standing_on.and_then(|id| self.physics.get(id))) {
            // Turning takes the player round with it, but never turns their view: that makes people sick.
            let d = b.rot * was.rot.conj();
            let yaw = Quat { x: 0.0, y: d.y, z: 0.0, w: d.w }.normalize();
            move_by = b.pos + yaw * (feet - was.pos) - feet;
        }
        let at = feet + move_by;
        let held = self.focus.map(|f| f.holding.as_ref().and_then(|h: &Holding| self.world.get::<Rigid>(h.entity)).map(|r| r.0));
        let knee = at + Vec3::Y * self.player.step;
        let solid = |b: &BodyState| b.kind != BodyKind::Dynamic && !b.is_sensor() && !b.is_held() && b.footing != Footing::None;
        let floor = self.physics.raycast_where(knee, -Vec3::Y, 500.0, solid).filter(|h| !held.contains(&Some(h.body)));

        let p = &mut self.player;
        let gap = floor.map_or(f32::MAX, |h| at.y - h.point.y);
        // Walking downhill follows the slope rather than falling down it bit by bit.
        let follows = p.grounded && p.rise <= 0.0 && gap < 0.3;
        // Held up by the simulator's fly key.
        let hovers = self.input.fly > 0.0;
        if hovers {
            p.rise = 0.0;
        } else if (gap > 0.01 && !follows) || p.rise > 0.0 {
            p.rise = (p.rise - p.gravity * dt).max(-30.0);
            move_by.y += p.rise * dt;
        }
        let gap = floor.map_or(f32::MAX, |h| (feet + move_by).y - h.point.y);
        p.grounded = !hovers && p.rise <= 0.0 && (gap <= 0.01 || follows);
        let snap = if gap <= 0.0 || p.grounded { -gap } else { 0.0 };
        if p.grounded {
            p.rise = 0.0;
        }
        p.standing_on = floor.filter(|_| p.grounded).map(|h| h.body);
        self.shift(move_by, snap);
    }

    fn shift(&mut self, by: Vec3, snap: f32) {
        self.player.carried = by;
        self.player.stepped += snap;
        self.input.rig.pos += by + Vec3::Y * snap;
        self.input.place();
    }

    /// Work out how fast the player is going, leaving out jumps. Returns whether this was too far in one
    /// frame to steer held things along: they have to be put there.
    pub(crate) fn note_travel(&mut self, was: &Transform) -> bool {
        let now = self.input.rig;
        let turned = (now.rot * was.rot.conj()).to_rotation_vector().len();
        let went = now.pos - was.pos - Vec3::Y * self.player.stepped;
        // Falling, riding and gliding are travel however fast they are.
        let jumped = (went - self.player.carried).len() >= 0.3 || turned >= 0.1;
        self.player.velocity = if jumped { Vec3::ZERO } else { went / self.dt };
        self.player.stepped = 0.0;
        was.pos.distance(now.pos) >= 0.3 || turned >= 0.1
    }
}
