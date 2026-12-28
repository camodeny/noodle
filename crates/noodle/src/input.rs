//! Head and hands. The browser runtime fills these for a real headset and for the desktop simulator alike, so the
//! engine and games never need to know which one it is.

use crate::math::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left = 0,
    Right = 1,
}
impl Side {
    pub const BOTH: [Side; 2] = [Side::Left, Side::Right];
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Button {
    pub pressed: bool,
    pub just_pressed: bool,
    pub just_released: bool,
    pub value: f32,
}
impl Button {
    /// Different press and release points, so a finger resting on the edge doesn't flicker.
    pub fn set(&mut self, value: f32) {
        let was = self.pressed;
        self.value = value;
        self.pressed = value > if was { 0.35 } else { 0.65 };
        self.just_pressed = self.pressed && !was;
        self.just_released = !self.pressed && was;
    }
}

const HISTORY: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
pub struct Hand {
    pub tracked: bool,
    /// World pose of the controller grip.
    pub grip: Transform,
    /// World pose of the pointing ray (forward is -Z).
    pub aim: Transform,
    pub trigger: Button,
    pub squeeze: Button,
    pub stick_x: f32,
    /// Forward is positive.
    pub stick_y: f32,
    pub stick_click: Button,
    /// A on the right, X on the left.
    pub primary: Button,
    /// B on the right, Y on the left.
    pub secondary: Button,
    pub menu: Button,
    /// Smoothed world velocity, for throwing.
    pub velocity: Vec3,
    pub angular: Vec3,
    pub(crate) grip_local: Transform,
    pub(crate) aim_local: Transform,
    history: [(f64, Transform); HISTORY],
    recorded: usize,
}

impl Hand {
    /// Velocity over the last 80 ms, in tracking space so teleporting never counts as a throw. The fastest and slowest
    /// thirds are left out: when tracking slips for a frame, the hand seems to jump away and back.
    pub(crate) fn track(&mut self, now: f64, rig: &Transform) {
        (self.velocity, self.angular) = (Vec3::ZERO, Vec3::ZERO);
        if !self.tracked {
            self.recorded = 0;
            return;
        }
        self.history[self.recorded % HISTORY] = (now, self.grip_local);
        self.recorded += 1;
        let mut moves = [[0.0f32; HISTORY]; 6];
        let mut n = 0;
        for i in self.recorded.saturating_sub(HISTORY)..self.recorded - 1 {
            let ((t0, a), (t1, b)) = (self.history[i % HISTORY], self.history[(i + 1) % HISTORY]);
            let dt = (t1 - t0) as f32;
            if now - t0 > 0.08 || dt < 0.001 {
                continue;
            }
            let (v, w) = ((b.pos - a.pos) / dt, (b.rot * a.rot.conj()).to_rotation_vector() / dt);
            [v.x, v.y, v.z, w.x, w.y, w.z].into_iter().zip(&mut moves).for_each(|(x, m)| m[n] = x);
            n += 1;
        }
        if n == 0 {
            return;
        }
        let [x, y, z, a, b, c] = moves.map(|mut m| {
            m[..n].sort_unstable_by(f32::total_cmp);
            let middle = &m[n / 3..n - n / 3];
            middle.iter().sum::<f32>() / middle.len() as f32
        });
        (self.velocity, self.angular) = (rig.rot * vec3(x, y, z), rig.rot * vec3(a, b, c));
    }
}

/// What the mouse did this frame, on the desktop: pixels right and down, and notches of the wheel away from the player.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mouse {
    pub dx: f32,
    pub dy: f32,
    pub wheel: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Input {
    /// Where the tracking space sits in the world. Move this to move the player.
    pub rig: Transform,
    /// World pose of the headset.
    pub head: Transform,
    pub hands: [Hand; 2],
    /// Desktop simulator rather than a headset.
    pub flat: bool,
    pub mouse: Mouse,
    /// Set this to use the mouse yourself: moving it no longer turns the head and the wheel no longer moves the hand, until
    /// you clear it. The buttons stay trigger and grip, and the arrow keys still look around.
    pub take_mouse: bool,
    pub(crate) head_local: Transform,
    pub(crate) fly: f32,
}

impl Input {
    pub fn hand(&self, side: Side) -> &Hand {
        &self.hands[side as usize]
    }
    /// Recompute world poses after the rig moved.
    pub(crate) fn place(&mut self) {
        self.head = self.rig.compose(&self.head_local);
        for h in &mut self.hands {
            h.grip = self.rig.compose(&h.grip_local);
            h.aim = self.rig.compose(&h.aim_local);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn throw_velocity_ignores_teleports() {
        let mut h = Hand { tracked: true, ..Default::default() };
        for i in 0..20 {
            h.grip_local.pos = vec3(0.0, 0.0, -0.05 * i as f32);
            h.track(i as f64 / 72.0, &Transform::at(vec3(if i > 10 { 50.0 } else { 0.0 }, 0.0, 0.0)));
        }
        assert!((h.velocity - vec3(0.0, 0.0, -3.6)).len() < 0.01, "{:?}", h.velocity);
    }
}
