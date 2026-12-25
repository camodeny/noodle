//! A player (and a level designer) doing things they shouldn't. See `torture.rs`.

use super::*;

struct Empty;
impl Game for Empty {
    fn new(e: &mut Engine) -> Self {
        e.load_scene("s");
        Empty
    }
    fn update(&mut self, _: &mut Engine) {}
}
const SCENE: &str = "(spawn: (0, 0, 1), entities: [
    (name: \"floor\", shape: Box((40, 1, 40)), pos: (0, -0.5, 0), body: Static),
    (name: \"a\", shape: Box((0.1, 0.1, 0.1)), pos: (0, 1, 0), body: Dynamic, grabbable: true, mass: 0.5),
    (name: \"b\", shape: Sphere(0.05), pos: (1, 1, 0), body: Dynamic, grabbable: true, mass: 0.5),
    (name: \"shelf\", shape: Box((4, 0.1, 1)), pos: (0, 0.9, 0), body: Static, grabbable: true),
])";

struct Play {
    r: Runtime,
    now: f64,
}
impl Play {
    fn new(scene: &str) -> Play {
        let mut r = Runtime::new::<Empty>();
        r.engine.asset("s", scene.as_bytes());
        r.frame[0] = 1.0;
        for o in [VIEWS, HEAD, HANDS + 1, HANDS + 8, HANDS + 33, HANDS + 40] {
            r.frame[o + 6] = 1.0;
        }
        r.frame[HEAD + 1] = 1.6;
        Play { r, now: 1.0 }
    }
    /// Put a hand somewhere in tracking space (the player stands at z = 1).
    fn hand(&mut self, side: Side, p: Vec3, squeeze: f32) {
        let o = HANDS + side as usize * 32;
        self.r.frame[o] = 1.0;
        for k in [1, 8] {
            self.r.frame[o + k..o + k + 3].copy_from_slice(&[p.x, p.y, p.z]);
        }
        self.r.frame[o + 16] = squeeze;
    }
    fn go(&mut self, frames: usize) {
        for _ in 0..frames {
            self.now += 1.0 / 90.0;
            self.r.tick(self.now);
        }
    }
    fn find(&mut self, name: &str) -> Entity {
        self.r.engine.world.query::<(&Name,)>().find(|(_, (n,))| n.0 == name).unwrap().0
    }
    fn body(&mut self, name: &str) -> &BodyState {
        let e = self.find(name);
        let id = self.r.engine.world.get::<Rigid>(e).unwrap().0;
        self.r.engine.physics.body(id)
    }
}

/// Astra: take a second thing in a full hand, then let go of everything.
#[test]
fn both_things_fall() {
    let mut g = Play::new(SCENE);
    g.go(5);
    let (a, b) = (g.find("a"), g.find("b"));
    g.hand(Side::Left, vec3(0.0, 1.0, -1.0), 1.0);
    g.r.engine.grab(Side::Left, a);
    g.r.engine.grab(Side::Left, b);
    g.r.engine.release(Side::Left);
    let (ga, gb) = (g.body("a").gravity, g.body("b").gravity);
    println!("gravity after letting go: first thing {ga}, second {gb}");
    assert_eq!((ga, gb), (1.0, 1.0));
}

/// Press reset a few times, then save code. Everything should stay where it is.
#[test]
fn code_swap_after_resets() {
    let mut worst = 0.0f32;
    for resets in 0..5 {
        let mut old = Play::new(SCENE);
        for _ in 0..resets {
            old.go(30);
            old.r.engine.asset("s", SCENE.as_bytes());
        }
        old.go(60);
        let want = [old.body("a").pos, old.body("b").pos];
        let mut new = Play::new("(entities: [])");
        new.r.engine.restore = Some(old.r.engine.snapshot());
        new.r.engine.asset("s", SCENE.as_bytes());
        let got = [new.body("a").pos, new.body("b").pos];
        let off = want[0].distance(got[0]).max(want[1].distance(got[1]));
        println!("{resets} resets, then a swap: things moved {off:.3} m");
        worst = worst.max(off);
    }
    assert!(worst < 0.001);
}

/// Astra: save a level with two lines swapped.
#[test]
fn code_swap_after_reordering_the_level() {
    let mut old = Play::new(SCENE);
    old.go(60);
    let want = old.body("a").pos;
    let lines: Vec<_> = SCENE.lines().collect();
    let turned = [lines[0], lines[1], lines[3], lines[2], lines[4], lines[5]].join("\n");
    let mut new = Play::new("(entities: [])");
    new.r.engine.restore = Some(old.r.engine.snapshot());
    new.r.engine.asset("s", turned.as_bytes());
    let off = new.body("a").pos.distance(want);
    println!("things moved {off:.3} m");
    assert!(off < 0.001);
}

/// Swap code while carrying something.
#[test]
fn code_swap_while_holding() {
    let mut old = Play::new(SCENE);
    old.hand(Side::Right, vec3(0.0, 1.0, -1.0), 0.0);
    old.go(10);
    old.hand(Side::Right, vec3(0.0, 1.0, -1.0), 1.0);
    old.go(10);
    assert!(old.r.engine.held(Side::Right).is_some());
    let mut new = Play::new("(entities: [])");
    new.r.engine.restore = Some(old.r.engine.snapshot());
    new.r.engine.asset("s", SCENE.as_bytes());
    new.now = old.now;
    new.hand(Side::Right, vec3(0.0, 1.0, -1.0), 1.0);
    new.go(10);
    let held = new.r.engine.held(Side::Right).is_some();
    println!("still held after the swap: {held}");
    assert!(held);
}

/// Astra: numbers too big to be numbers must be refused, leaving the level alone.
#[test]
fn absurd_levels_are_refused() {
    let mut bad = Vec::new();
    for e in [
        "shape: Box((1,1,1)), pos: (1e999, 0, 0), body: Dynamic",
        "shape: Sphere(1e999), body: Dynamic",
        "shape: Box((0,0,0)), pos: (0,3,0), body: Dynamic",
        "shape: Box((-1,1,1)), pos: (0,3,0), body: Dynamic",
        "shape: Sphere(-1), pos: (0,3,0), body: Dynamic",
        "shape: Box((1,1,1)), pos: \"up a bit\", body: Dynamic",
        "shape: Box((1,1,1)), pos: (0,3,0), body: Dynamc",
        "shape: Box((1,1,1)), mass: 0, body: Dynamic",
        "shape: Box((1,1,1)), grabbable: 1, body: Dynamic",
        "light: Sunn(illuminance: 1)",
    ] {
        let mut g = Play::new(SCENE);
        // A neighbour, so there is something to collide with.
        let text = format!("(entities: [({e}), (shape: Box((9,1,9)), body: Static), (shape: Box((1,1,1)), pos: (0,1,0), body: Dynamic)])");
        g.r.engine.asset("s", text.as_bytes());
        let kept = g.r.engine.world.query::<(&FromScene,)>().count() == 4;
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| g.go(90)));
        if ran.is_err() {
            println!("CRASHES THE GAME  {e}");
            bad.push(e);
            continue;
        }
        let sick = g.r.engine.physics.bodies.iter().filter(|b| !b.pos.is_finite() || !(b.rot.x + b.rot.w).is_finite() || !b.vel.is_finite()).count();
        println!("{} {e}  (broken bodies: {sick})", if kept { "refused " } else { "ACCEPTED" });
        if !kept {
            bad.push(e);
        }
    }
    assert!(bad.is_empty(), "{} accepted", bad.len());
}

/// Astra: hover with both hands, take one away.
#[test]
fn highlight_survives_the_other_hand_leaving() {
    for leaves in Side::BOTH {
        let mut g = Play::new(SCENE);
        for s in Side::BOTH {
            g.hand(s, vec3(0.0, 1.0, -1.0), 0.0);
        }
        g.go(5);
        g.hand(leaves, vec3(0.0, 1.0, 5.0), 0.0);
        // Point it away, at the sky behind.
        let o = HANDS + leaves as usize * 32 + 8;
        g.r.frame[o + 3..o + 7].copy_from_slice(&[0.0, 1.0, 0.0, 0.0]);
        g.go(3);
        let e = g.find("a");
        let glow = g.r.engine.world.get::<Model>(e).unwrap().highlight;
        println!("{leaves:?} hand leaves: highlight {glow}");
        assert_eq!(glow, 1.0);
    }
}

/// Astra: the grip pose drops out for one frame and the page falls back to the aim pose, 15 cm away.
#[test]
fn tracking_hiccup_is_not_a_throw() {
    let mut g = Play::new(SCENE);
    let p = vec3(0.0, 1.0, -1.0);
    g.hand(Side::Right, p, 0.0);
    g.go(10);
    g.hand(Side::Right, p, 1.0);
    g.go(90);
    g.hand(Side::Right, p + vec3(0.0, 0.0, -0.15), 1.0);
    g.go(1);
    let mut worst = 0.0f32;
    g.hand(Side::Right, p, 0.0);
    g.go(1);
    worst = worst.max(g.body("a").vel.len());
    println!("let go from a still hand: {worst:.2} m/s");
    // The same, letting go a few frames later as the bad sample leaves the window.
    for late in 1..9 {
        let mut g = Play::new(SCENE);
        g.hand(Side::Right, p, 0.0);
        g.go(10);
        g.hand(Side::Right, p, 1.0);
        g.go(90);
        g.hand(Side::Right, p + vec3(0.0, 0.0, -0.15), 1.0);
        g.go(1);
        g.hand(Side::Right, p, 1.0);
        g.go(late);
        g.hand(Side::Right, p, 0.0);
        g.go(1);
        let v = g.body("a").vel;
        println!("  {late} frames later: {:.2} m/s", v.len());
        worst = worst.max(v.flat().len());
    }
    assert!(worst < 0.5, "{worst}");
}

/// Grab the scenery and swing it.
#[test]
fn grabbing_something_fixed() {
    let mut g = Play::new(SCENE);
    g.go(60);
    let shelf = g.find("shelf");
    let before = g.body("a").pos;
    g.hand(Side::Right, vec3(-1.5, 0.9, -1.0), 1.0);
    g.r.engine.grab(Side::Right, shelf);
    for i in 0..30 {
        g.hand(Side::Right, vec3(-1.5 + i as f32 * 0.02, 0.9, -1.0), 1.0);
        g.go(1);
    }
    g.hand(Side::Right, vec3(-0.9, 0.9, -1.0), 0.0);
    g.go(5);
    // Nudge the cube awake.
    let a = g.find("a");
    let id = g.r.engine.world.get::<Rigid>(a).unwrap().0;
    g.r.engine.physics.body_mut(id).vel = vec3(0.0, 0.3, 0.0);
    g.go(90);
    let (moved, v, shelf_moved) = (g.body("a").pos.distance(before), g.body("shelf").vel.len(), g.body("shelf").pos.distance(vec3(0.0, 0.9, 0.0)));
    println!("shelf moved {shelf_moved:.2} m but is left with speed {v:.2}; the cube on it slid {moved:.2} m");
    assert!(v == 0.0 && moved < 0.05);
}

/// Turn and teleport while carrying something: it should come along, and nothing should be flattened on the way.
#[test]
fn teleport_with_full_hands() {
    let mut scene = SCENE.trim_end().trim_end_matches("])").to_string();
    for i in 0..5 {
        scene += &format!("(name: \"w{i}\", shape: Box((0.3, 0.3, 0.3)), pos: ({}, 0.15, 4), body: Dynamic),", i as f32 * 0.35 - 0.7);
        scene += &format!("(name: \"x{i}\", shape: Box((0.3, 0.3, 0.3)), pos: ({}, 0.45, 4), body: Dynamic),", i as f32 * 0.35 - 0.7);
        scene += &format!("(name: \"y{i}\", shape: Box((0.3, 0.3, 0.3)), pos: ({}, 0.75, 4), body: Dynamic),", i as f32 * 0.35 - 0.7);
        scene += &format!("(name: \"z{i}\", shape: Box((0.3, 0.3, 0.3)), pos: ({}, 1.05, 4), body: Dynamic),", i as f32 * 0.35 - 0.7);
    }
    let mut g = Play::new(&(scene + "])"));
    g.hand(Side::Right, vec3(0.0, 1.0, -1.0), 0.0);
    g.go(90);
    g.hand(Side::Right, vec3(0.0, 1.0, -1.0), 1.0);
    g.go(20);
    assert!(g.r.engine.held(Side::Right).is_some());
    let wall = g.body("z2").pos;
    // The teleport arc ends by moving the rig like this.
    g.r.engine.input.rig.pos.z += 8.0;
    g.go(90);
    let (hand, a) = (g.r.engine.input.hands[1].grip.pos, g.body("a").pos);
    let knocked = g.body("z2").pos.distance(wall);
    println!("held thing is {:.2} m from the hand; the wall it was teleported past moved {knocked:.2} m", hand.distance(a));
    assert!(hand.distance(a) < 0.1 && knocked < 0.05);
}

/// Buttons mashed, hands anywhere, tracking blinking, frame times all over the place, for ten minutes.
#[test]
fn monkey_with_a_headset() {
    let mut seed = 7u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / (1 << 24) as f32
    };
    let mut g = Play::new(SCENE);
    let mut worst = 0.0f32;
    for i in 0..54_000 {
        for s in Side::BOTH {
            let o = HANDS + s as usize * 32;
            if rnd() < 0.1 {
                g.hand(s, vec3(rnd() * 2.0 - 1.0, rnd() * 2.0, rnd() * -2.0), (rnd() > 0.4) as u32 as f32);
                for k in 15..23 {
                    if k != 16 {
                        g.r.frame[o + k] = if rnd() < 0.3 { rnd() * 2.0 - 1.0 } else { 0.0 };
                    }
                }
            }
            if rnd() < 0.01 {
                g.r.frame[o] = 0.0;
            }
        }
        g.now += [1.0 / 90.0, 1.0 / 90.0, 1.0 / 120.0, 0.05, 0.0, 3.0][(rnd() * rnd() * 6.0) as usize] as f64;
        let now = g.now;
        g.r.tick(now);
        // Keep them near the toys.
        if i % 300 == 299 {
            g.r.engine.input.rig = Transform::at(vec3(0.0, 0.0, 1.0));
        }
        if i % 5000 == 4999 {
            g.r.engine.asset("s", SCENE.as_bytes());
        }
        for b in &g.r.engine.physics.bodies {
            assert!(b.pos.is_finite() && b.vel.is_finite() && b.ang.is_finite(), "frame {i}");
            worst = worst.max(b.vel.len());
        }
    }
    let stuck = g.r.engine.physics.bodies.iter().filter(|b| b.gravity == 0.0).count();
    println!("fastest thing {worst:.0} m/s; {stuck} weightless; {} bodies; player at {:?}", g.r.engine.physics.count().0, g.r.engine.input.rig.pos);
    assert!(g.r.engine.input.rig.pos.is_finite());
}
