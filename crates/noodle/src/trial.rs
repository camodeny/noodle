//! Playing a game without a browser, for its own tests: put the head and hands somewhere, press things, run frames and look
//! at what happened. Everything runs but the drawing. Files arrive when the test gives them.
//!
//! ```ignore
//! let mut t = Trial::<MyGame>::new();
//! t.hands[1].pose = Transform::xyz(0.2, 1.3, -0.4);
//! t.hands[1].trigger = 1.0;
//! t.run(0.5);
//! assert!(t.game().score > 0 && t.engine().player.grounded);
//! ```

use crate::app::*;
use crate::math::*;
use std::cell::{RefCell, RefMut};
use std::rc::Rc;

/// A pretend controller. Poses are in the play space, as a headset reports them.
#[derive(Clone, Copy, Debug)]
pub struct TrialHand {
    pub tracked: bool,
    pub pose: Transform,
    /// The pointing ray, if it isn't the same as `pose`.
    pub aim: Option<Transform>,
    pub trigger: f32,
    pub squeeze: f32,
    /// Right and forward.
    pub stick: [f32; 2],
    pub primary: bool,
    pub secondary: bool,
    pub menu: bool,
}

pub struct Trial<G: Game> {
    runtime: Runtime,
    game: Rc<RefCell<G>>,
    /// In the play space.
    pub head: Transform,
    /// Left, right.
    pub hands: [TrialHand; 2],
    /// Be the desktop simulator rather than a headset.
    pub flat: bool,
    /// Pixels the mouse moves in the next frame, right and down.
    pub mouse: [f32; 2],
    /// Frames per second.
    pub hz: f64,
    now: f64,
}

/// The engine owns its game, and so does the test.
struct Lent<G>(Rc<RefCell<G>>);
impl<G: Game> Game for Lent<G> {
    fn new(_: &mut Engine) -> Self {
        unreachable!()
    }
    fn update(&mut self, engine: &mut Engine) {
        self.0.borrow_mut().update(engine);
    }
    fn after_physics(&mut self, engine: &mut Engine) {
        self.0.borrow_mut().after_physics(engine);
    }
}

impl<G: Game> Trial<G> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Trial<G> {
        let mut engine = Engine::new();
        let game = Rc::new(RefCell::new(G::new(&mut engine)));
        let hand = |x: f32| TrialHand {
            tracked: true,
            pose: Transform::xyz(x, 1.2, -0.3),
            aim: None,
            trigger: 0.0,
            squeeze: 0.0,
            stick: [0.0; 2],
            primary: false,
            secondary: false,
            menu: false,
        };
        Trial {
            runtime: Runtime::with(engine, Box::new(Lent(game.clone()))),
            game,
            head: Transform::xyz(0.0, 1.6, 0.0),
            hands: [hand(-0.25), hand(0.25)],
            flat: false,
            mouse: [0.0; 2],
            hz: 72.0,
            now: 1.0,
        }
    }
    pub fn engine(&mut self) -> &mut Engine {
        &mut self.runtime.engine
    }
    /// The game. Drop it before the next frame.
    pub fn game(&self) -> RefMut<'_, G> {
        self.game.borrow_mut()
    }
    /// Have a file arrive, as if from the game's assets: `t.give("models/village.glb", &std::fs::read(..).unwrap())`.
    pub fn give(&mut self, path: &str, data: &[u8]) {
        self.runtime.engine.asset(path, data);
    }
    /// One frame.
    pub fn step(&mut self) {
        let f = &mut self.runtime.frame;
        let mut put = |at: usize, t: &Transform| {
            f[at..at + 7].copy_from_slice(&[t.pos.x, t.pos.y, t.pos.z, t.rot.x, t.rot.y, t.rot.z, t.rot.w]);
        };
        put(VIEWS, &self.head);
        put(HEAD, &self.head);
        for (i, h) in self.hands.iter().enumerate() {
            put(HANDS + i * 32 + 1, &h.pose);
            put(HANDS + i * 32 + 8, &h.aim.unwrap_or(h.pose));
        }
        for (i, h) in self.hands.iter().enumerate() {
            let on = |b: bool| b as u32 as f32;
            let o = HANDS + i * 32;
            f[o] = on(h.tracked);
            f[o + 15..o + 23].copy_from_slice(&[h.trigger, h.squeeze, h.stick[0], h.stick[1], 0.0, on(h.primary), on(h.secondary), on(h.menu)]);
        }
        (f[0], f[1]) = (1.0, self.flat as u32 as f32);
        f[VIEWS + 7..VIEWS + 23].copy_from_slice(&Mat4::perspective(1.3, 1.0, 0.05, 1000.0).0);
        f[MOUSE..MOUSE + 2].copy_from_slice(&std::mem::take(&mut self.mouse));
        self.now += 1.0 / self.hz;
        self.runtime.tick(self.now);
    }
    /// As many frames as fit in this many seconds, at least one.
    pub fn run(&mut self, seconds: f32) {
        for _ in 0..((seconds as f64 * self.hz).round() as usize).max(1) {
            self.step();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Side;
    use crate::physics::*;
    use crate::shape::Shape;

    /// A lift the player rides, and where the right hand was seen each time.
    struct Lift(Entity, Vec3, Vec3);
    impl Game for Lift {
        fn new(e: &mut Engine) -> Self {
            let lift = e.world.spawn((Transform::xyz(0.0, -0.1, 0.0),));
            e.attach_body(lift, &Body::kinematic(Shape::cuboid(vec3(2.0, 0.2, 2.0))));
            e.player.on_foot = true;
            e.assets.load("words.txt");
            Lift(lift, Vec3::ZERO, Vec3::ZERO)
        }
        fn update(&mut self, e: &mut Engine) {
            self.1 = e.input.hand(Side::Right).grip.pos;
            if e.input.hand(Side::Right).trigger.pressed {
                let id = e.world.get::<Rigid>(self.0).unwrap().0;
                let up = e.physics.body(id).pos + Vec3::Y * 0.02;
                e.physics.move_to(id, up, Quat::IDENTITY);
            }
        }
        fn after_physics(&mut self, e: &mut Engine) {
            self.2 = e.input.hand(Side::Right).grip.pos;
        }
    }

    #[test]
    fn a_game_can_be_played_in_a_test() {
        let mut t = Trial::<Lift>::new();
        t.run(0.5);
        assert!(t.engine().assets.get("words.txt").is_none());
        t.give("words.txt", b"hello");
        assert_eq!(t.engine().assets.get("words.txt"), Some(&b"hello"[..]));
        assert!(t.engine().player.grounded && t.engine().input.rig.pos.y.abs() < 0.01);
        t.hands[1].trigger = 1.0;
        t.run(1.0);
        assert!((t.engine().input.rig.pos.y - 1.44).abs() < 0.03, "{}", t.engine().input.rig.pos.y);
        // What is drawn after physics is where the hand really is by then.
        let hand = t.engine().input.hand(Side::Right).grip.pos;
        let g = t.game();
        assert!(g.2.distance(hand) < 1e-6 && (g.2.y - g.1.y - 0.02).abs() < 1e-3);
    }
}
