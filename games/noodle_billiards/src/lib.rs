//! Billiards with an honesty meter.
//!
//! Balls can pass momentum around but never make or lose it, except to the cloth, the cushions and the cue. Every frame
//! the meter adds up what the balls carry, and compares it with the frame before plus what those three gave them. If
//! anything is missing or extra, the physics cheated and the board goes red. The CHEAT button makes it cheat, to show the meter is awake.
//!
//! In VR the cue runs through both hands: right hand at the back, left hand as the bridge. It only touches balls while
//! the right trigger is held. On a desktop, aim with the crosshair, hold the button to draw back, let go to shoot.
//! B (or R on a keyboard) sets up the balls again.


use noodle::prelude::*;

noodle::game!(Billiards);

const R: f32 = 0.0286;
const MASS: f32 = 0.17;
/// Playing surface, half sizes, and its height.
const HX: f32 = 0.635;
const HZ: f32 = 1.27;
const TOP: f32 = 0.8;
/// How far each pocket reaches in from the corner (or in from the side, for the middle ones).
const POCKET: f32 = 0.075;
const RAIL: f32 = 0.05;
const GRIP: f32 = 0.2;
const CUE: f32 = 1.45;
const CUE_R: f32 = 0.0065;
const FOOT: f32 = -HZ * 0.5;
const HEAD: f32 = HZ * 0.5;
const COLORS: [(f32, f32, f32); 8] =
    [(0.95, 0.75, 0.1), (0.1, 0.25, 0.8), (0.85, 0.12, 0.1), (0.35, 0.12, 0.5), (0.95, 0.4, 0.08), (0.08, 0.45, 0.22), (0.45, 0.08, 0.1), (0.04, 0.04, 0.05)];

/// Component: 0 is the cue ball, then 1 to 15.
struct Ball;
struct Cheat;

/// A stroke made for a desktop player, who has no second hand to swing with.
#[derive(Clone, Copy)]
enum Stroke {
    Rest,
    /// Drawing back, for this many seconds.
    Draw(f32),
    /// Coming forward: the way the cue points, its speed, and how much further it goes.
    Go(Vec3, f32, f32),
}

#[derive(Default)]
struct Meter {
    /// What every ball carried and where it was, at the end of the last frame.
    before: Vec<(u32, Vec3, Vec3)>,
    hits: u32,
    kept: f32,
    worst: f32,
    /// Seconds left on the red light, and how far off it was.
    alarm: f32,
}

struct Billiards {
    cue: BodyId,
    cue_at: Transform,
    solid: bool,
    stroke: Stroke,
    balls: Vec<(u32, Entity)>,
    potted: Vec<u32>,
    cheating: bool,
    meter: Meter,
    won: f32,
}

impl Game for Billiards {
    fn new(engine: &mut Engine) -> Self {
        engine.render.env = Environment {
            sun_dir: vec3(0.25, 1.0, 0.2).normalize(),
            sun_color: vec3(1.9, 1.75, 1.5),
            sky: vec3(0.10, 0.12, 0.17),
            ground: vec3(0.09, 0.075, 0.06),
            ..Default::default()
        };
        engine.physics.track_outside = true;
        engine.input.rig = Transform::at(vec3(0.0, 0.0, HZ + 0.65));
        build_room(engine);
        let stick = Body::new(BodyKind::Kinematic, Shape::Capsule { half: CUE * 0.5 - CUE_R, radius: CUE_R });
        let cue = engine.physics.add(&stick, vec3(0.0, -20.0, 0.0), Quat::IDENTITY, None);
        let mut game = Billiards {
            cue,
            cue_at: Transform::at(vec3(0.0, -20.0, 0.0)),
            solid: false,
            stroke: Stroke::Rest,
            balls: Vec::new(),
            potted: Vec::new(),
            cheating: false,
            meter: Meter { kept: 100.0, worst: 100.0, ..Default::default() },
            won: 0.0,
        };
        game.rack(engine);
        game
    }

    fn update(&mut self, engine: &mut Engine) {
        engine.show_hands = !engine.input.flat;
        self.check(engine);
        self.sounds(engine);
        for event in engine.events.clone() {
            if let Event::Clicked { entity, side } = event
                && engine.world.has::<Cheat>(entity)
            {
                self.cheating = !self.cheating;
                engine.haptic(side, 0.6, 0.05);
                info!("cheating {}", self.cheating);
            }
        }
        if engine.input.hands.iter().any(|h| h.secondary.just_pressed) {
            self.rack(engine);
        }
        self.pockets(engine);
        self.cloth(engine);
        self.aim(engine);
        self.remember(engine);
        if self.cheating {
            self.cheat(engine);
        }
        self.draw(engine);
    }
}

fn wood() -> Material {
    Material::rgb(0.26, 0.12, 0.05).metal(0.0, 0.35)
}

fn build_room(engine: &mut Engine) {
    let mut block = |lo: Vec3, hi: Vec3, look: Material, friction: Option<f32>| {
        let size = hi - lo;
        let model = Model { fixed: true, ..Model::new(engine.render.cube, look) };
        let t = Transform::at((lo + hi) * 0.5).scaled(size);
        match friction {
            Some(f) => {
                let mut b = Body::fixed(Shape::cuboid(size));
                b.friction = f;
                engine.spawn_solid(t, model, &b)
            }
            None => engine.world.spawn((t, model)),
        }
    };
    block(vec3(-8.0, -0.2, -8.0), vec3(8.0, 0.0, 8.0), Material::rgb(0.2, 0.13, 0.09).metal(0.0, 0.5), Some(0.6));
    for i in 0..16 {
        let x = -8.0 + i as f32;
        block(vec3(x, 0.0, -8.0), vec3(x + 0.015, 0.002, 8.0), Material::rgb(0.1, 0.06, 0.04), None);
    }
    block(vec3(-8.0, 0.0, -5.2), vec3(8.0, 3.4, -5.0), Material::rgb(0.13, 0.17, 0.2), Some(0.6));

    // The bed: a slab down the middle, and strips between the pockets along each side.
    let cloth = Material::rgb(0.02, 0.24, 0.16).metal(0.0, 0.95);
    let (x, z, low) = (HX - POCKET, HZ - POCKET, TOP - 0.05);
    block(vec3(-x, low, -z), vec3(x, TOP, z), cloth, Some(0.2));
    for s in [-1.0f32, 1.0] {
        let mut side = |a: Vec3, b: Vec3, look, f| block(a.min(b), a.max(b), look, f);
        side(vec3(-x, low, s * z), vec3(x, TOP, s * HZ), cloth, Some(0.2));
        for t in [-1.0f32, 1.0] {
            side(vec3(s * x, low, t * POCKET), vec3(s * HX, TOP, t * z), cloth, Some(0.2));
            // Cushions, with the pocket mouths left open.
            let rail = Material::rgb(0.015, 0.17, 0.11).metal(0.0, 0.9);
            side(vec3(s * HX, low, t * POCKET), vec3(s * (HX + RAIL), TOP + 0.042, t * z), rail, Some(0.15));
        }
        side(vec3(-x, low, s * HZ), vec3(x, TOP + 0.042, s * (HZ + RAIL)), Material::rgb(0.015, 0.17, 0.11).metal(0.0, 0.9), Some(0.15));
        // The frame outside stops balls that fly over a pocket.
        let (a, b) = (RAIL + 0.02, RAIL + 0.13);
        side(vec3(s * (HX + a), low - 0.12, -HZ - b), vec3(s * (HX + b), TOP + 0.05, HZ + b), wood(), Some(0.3));
        side(vec3(-HX - b, low - 0.12, s * (HZ + a)), vec3(HX + b, TOP + 0.05, s * (HZ + b)), wood(), Some(0.3));
        for t in [-1.0f32, 1.0] {
            side(vec3(s * (HX - 0.05), 0.0, t * (HZ - 0.05)), vec3(s * (HX + 0.08), low - 0.1, t * (HZ + 0.08)), wood(), None);
        }
    }
    // Dark linings under the pockets.
    block(vec3(-HX - 0.06, low - 0.13, -HZ - 0.06), vec3(HX + 0.06, low - 0.12, HZ + 0.06), Material::rgb(0.01, 0.01, 0.01), None);
    // Spots at the head and foot, and a shelf for the balls that went in.
    block(vec3(-0.006, TOP, FOOT - 0.006), vec3(0.006, TOP + 0.0005, FOOT + 0.006), Material::rgb(0.8, 0.8, 0.75), None);
    block(vec3(-x, TOP, HEAD - 0.002), vec3(x, TOP + 0.0004, HEAD + 0.002), Material::rgb(0.25, 0.5, 0.42), None);
    block(vec3(-0.6, 1.06, -2.22), vec3(0.6, 1.08, -2.1), wood(), None);
    block(vec3(-1.05, 1.15, -2.24), vec3(1.05, 2.15, -2.2), Material::rgb(0.03, 0.035, 0.045).metal(0.0, 0.4), None);
    for s in [-1.0, 1.0] {
        block(vec3(s * 0.95 - 0.03, 0.0, -2.3), vec3(s * 0.95 + 0.03, 1.2, -2.24), wood(), None);
    }
    block(vec3(1.17, 0.0, 0.17), vec3(1.23, 1.0, 0.23), wood(), Some(0.6));

    let button = Transform::at(vec3(1.2, 1.02, 0.2)).scaled(vec3(0.05, 0.04, 0.05));
    let e = engine.world.spawn((button, Model::new(engine.render.cylinder, Material::rgb(0.8, 0.08, 0.06)), Clickable, Cheat));
    engine.attach_body(e, &Body::fixed(Shape::cylinder(0.05, 0.04)));

    for z in [-0.7, 0.7] {
        engine.world.spawn((Transform::at(vec3(0.0, 1.95, z)), PointLight { color: vec3(3.2, 2.7, 2.0), range: 6.0 }));
    }
}

impl Billiards {
    fn rack(&mut self, engine: &mut Engine) {
        self.balls.drain(..).for_each(|(_, e)| engine.despawn(e));
        self.potted.clear();
        self.meter.before.clear();
        self.stroke = Stroke::Rest;
        self.won = 0.0;
        self.place(engine, 0, vec3(0.0, TOP + R, HEAD));
        // The eight goes in the middle; the rest are mixed.
        const ORDER: [u32; 15] = [1, 9, 2, 10, 8, 3, 4, 11, 12, 5, 13, 6, 14, 7, 15];
        let mut next = ORDER.iter();
        for row in 0..5 {
            for k in 0..=row {
                let gap = 2.0 * R + 0.0003;
                let at = vec3((k as f32 - row as f32 * 0.5) * gap, TOP + R, FOOT - row as f32 * gap * 0.866_03);
                self.place(engine, *next.next().unwrap(), at);
            }
        }
        info!("racked; {} hits checked so far", self.meter.hits);
    }

    fn place(&mut self, engine: &mut Engine, n: u32, at: Vec3) {
        let mut b = Body::dynamic(Shape::Sphere(R)).mass(MASS).bounce(0.93);
        b.friction = 0.2;
        let e = engine.world.spawn((Transform::at(at).scaled(Vec3::splat(R)), Model::new(engine.render.sphere, look(n)), Ball));
        engine.attach_body(e, &b);
        self.balls.push((n, e));
    }

    fn body(engine: &Engine, e: Entity) -> BodyId {
        engine.world.get::<Rigid>(e).unwrap().0
    }

    /// Compare what the balls carry now with what they carried before physics ran, plus what the table, the cushions and
    /// the cue gave them since. Balls that could have touched each other are weighed together, so one that lost momentum
    /// can't hide among fifteen that didn't.
    fn check(&mut self, engine: &mut Engine) {
        let dt = engine.dt.min(2.0 / 55.0);
        let m = &mut self.meter;
        m.alarm = (m.alarm - engine.dt).max(0.0);
        if m.before.len() != self.balls.len() || m.before.iter().zip(&self.balls).any(|(b, k)| b.0 != k.0) {
            return;
        }
        struct Seen {
            id: BodyId,
            pos: Vec3,
            was: Vec3,
            is: Vec3,
            given: Vec3,
            /// How far it could have reached.
            reach: f32,
            dozed: bool,
            group: usize,
        }
        let mut seen: Vec<Seen> = Vec::new();
        for (i, ((_, pos, was), (_, e))) in m.before.iter().zip(&self.balls).enumerate() {
            let id = Self::body(engine, *e);
            let b = engine.physics.body(id);
            let reach = R + 0.004 + was.len().max(b.vel.len()) * dt * 1.1;
            seen.push(Seen { id, pos: *pos, was: *was * MASS, is: b.vel * MASS, given: b.outside, reach, dozed: b.asleep, group: i });
        }
        // A handful of balls, so the slow way of grouping them is fine.
        for _ in 0..seen.len() {
            let mut changed = false;
            for i in 0..seen.len() {
                for k in 0..i {
                    let (a, b) = (seen[i].group, seen[k].group);
                    if a != b && seen[i].pos.distance(seen[k].pos) < seen[i].reach + seen[k].reach {
                        (seen[i].group, seen[k].group, changed) = (a.min(b), a.min(b), true);
                    }
                }
            }
            if !changed {
                break;
            }
        }
        for group in 0..seen.len() {
            let balls: Vec<_> = seen.iter().filter(|s| s.group == group).collect();
            // Sideways only: up and down there is gravity.
            let sum = |f: &dyn Fn(&Seen) -> Vec3| balls.iter().fold(Vec3::ZERO, |t, s| t + f(s).flat());
            let (was, is, given) = (sum(&|s| s.was), sum(&|s| s.is), sum(&|s| s.given));
            // How much changed hands altogether, so that a head-on crash adding up to nothing can still be judged.
            let size = balls.iter().map(|s| s.was.flat().len().max(s.is.flat().len())).sum::<f32>();
            // The engine knowingly lets go of a crawl: a ball that slow may doze off, and doesn't wake one that has.
            let crawl = RESTING * MASS + balls.iter().filter(|s| s.dozed).map(|s| s.was.len()).sum::<f32>();
            if size < 0.01 {
                continue;
            }
            let lost = (was + given).distance(is) - crawl;
            let kept = 100.0 - (lost / size * 100.0).max(0.0);
            let cheated = kept < 99.9;
            let hit = engine.physics.impacts.iter().any(|i| [i.a, i.b].iter().all(|id| balls.iter().any(|s| s.id == *id)));
            if hit {
                m.hits += 1;
            }
            if cheated {
                m.alarm = 3.0;
                error!("momentum went from {:.4} to {:.4}, and {lost:.5} of it can't be explained", was.len(), is.len());
            }
            if cheated || hit && m.alarm == 0.0 {
                m.kept = kept;
                m.worst = m.worst.min(kept);
            }
        }
    }

    fn remember(&mut self, engine: &Engine) {
        let of = |(n, e): &(u32, Entity)| {
            let b = engine.physics.body(Self::body(engine, *e));
            (*n, b.pos, b.vel)
        };
        self.meter.before = self.balls.iter().map(of).collect();
    }

    /// After a hit, quietly push a ball. The meter isn't told.
    fn cheat(&mut self, engine: &mut Engine) {
        let id = engine.physics.impacts.iter().filter(|i| i.speed > 0.5).flat_map(|i| [i.a, i.b]).find(|id| self.balls.iter().any(|(_, e)| Self::body(engine, *e) == *id && engine.physics.body(*id).vel.len() > 0.3));
        let balls = |i: &Impact| [i.a, i.b].iter().all(|id| self.balls.iter().any(|(_, e)| Self::body(engine, *e) == *id));
        if let Some(id) = id.filter(|_| engine.physics.impacts.iter().any(balls)) {
            engine.physics.body_mut(id).vel *= 1.3;
        }
    }

    fn sounds(&self, engine: &mut Engine) {
        for i in engine.physics.impacts.iter().take(6) {
            let v = (i.speed / 6.0).min(1.0);
            let ball = |id: BodyId| engine.physics.body(id).entity.is_some_and(|e| engine.world.has::<Ball>(e));
            match (ball(i.a) && ball(i.b), i.a == self.cue || i.b == self.cue) {
                (true, _) => engine.tone(i.point, 2600.0, 1700.0, 0.035, 0.1 + 0.6 * v, 0.15),
                (_, true) => engine.tone(i.point, 900.0, 500.0, 0.05, 0.2 + 0.5 * v, 0.3),
                _ => engine.tone(i.point, 160.0, 90.0, 0.08, 0.3 * v, 0.4),
            }
        }
    }

    fn pockets(&mut self, engine: &mut Engine) {
        let gone: Vec<_> = self.balls.iter().copied().filter(|(_, e)| engine.physics.body(Self::body(engine, *e)).pos.y < TOP - R).collect();
        for (n, e) in gone {
            let p = engine.physics.body(Self::body(engine, e)).pos;
            engine.despawn(e);
            self.balls.retain(|b| b.1 != e);
            engine.tone(p, 220.0, 110.0, 0.25, 0.5, 0.3);
            info!("ball {n} went down");
            if n == 0 {
                // Back on the head spot, or the nearest free place beside it.
                let free = |x: f32| self.balls.iter().all(|(_, e)| engine.physics.body(Self::body(engine, *e)).pos.distance(vec3(x, TOP + R, HEAD)) > 2.1 * R);
                let x = [0.0f32, 0.1, -0.1, 0.2, -0.2, 0.3, -0.3].into_iter().find(|x| free(*x)).unwrap_or(0.4);
                self.place(engine, 0, vec3(x, TOP + R, HEAD));
            } else {
                self.potted.push(n);
                let c = look(n).color;
                engine.particles.burst(60, &Burst { at: p.max(vec3(-9.0, TOP, -9.0)), velocity: vec3(0.0, 1.6, 0.0), spread: 0.8, size: 0.008, color: c * 2.0 + Vec3::splat(0.2), ..Default::default() });
            }
        }
        if self.potted.len() == 15 {
            self.won += engine.dt;
            if (self.won * 4.0).fract() < engine.dt * 4.0 {
                let at = vec3((self.won * 7.0).sin() * 1.2, 2.2, -1.5);
                engine.particles.burst(200, &Burst { at, spread: 2.5, size: 0.015, color: vec3(3.0, 1.5, 0.4), ..Default::default() });
            }
            if self.won > 6.0 {
                self.rack(engine);
            }
        }
    }

    /// Rolling balls slow down, and don't hop much.
    fn cloth(&self, engine: &mut Engine) {
        for (_, e) in &self.balls {
            let id = Self::body(engine, *e);
            if engine.physics.body(id).asleep {
                continue;
            }
            let dt = engine.dt;
            // Not `body_mut`: that would keep the ball from ever falling asleep.
            let b = &mut engine.physics.bodies[id as usize];
            let v = b.vel.flat().len();
            if (b.pos.y - TOP - R).abs() < 0.003 && v > 0.0 {
                let slower = (1.0 - 0.12 * dt / v).max(0.0);
                b.vel = b.vel.flat() * slower + Vec3::Y * b.vel.y;
                b.ang *= slower;
            }
            b.vel.y = b.vel.y.min(0.25);
        }
    }

    fn cue_ball(&self, engine: &Engine) -> Option<Vec3> {
        let (_, e) = self.balls.iter().find(|b| b.0 == 0)?;
        Some(engine.physics.body(Self::body(engine, *e)).pos)
    }

    /// Where the cue is, whether it touches things, and moving its body there.
    fn aim(&mut self, engine: &mut Engine) {
        let Some(ball) = self.cue_ball(engine) else { return };
        let right = engine.input.hands[1];
        let left = engine.input.hands[0];
        // The cue lies along Y: butt at -Y, tip at +Y.
        let along = |tip: Vec3, dir: Vec3| Transform::new(tip - dir * (CUE * 0.5), Quat::from_to(Vec3::Y, dir));
        let (to, solid) = if engine.input.flat {
            let look = right.aim.forward();
            let t = (ball.y - right.aim.pos.y) / look.y.min(-0.02);
            let aimed = (right.aim.pos + look * t - ball).flat();
            let dir = if aimed.len() < 0.02 { vec3(0.0, 0.0, -1.0) } else { aimed.normalize() };
            // Slightly downhill, so the butt clears the cushion.
            let dir = (dir - Vec3::Y * 0.05).normalize();
            let behind = |power: f32| ball - dir * (R + 0.03 + 0.25 * power);
            match self.stroke {
                Stroke::Rest => {
                    if right.trigger.just_pressed && self.pointing_at_ball(engine) {
                        self.stroke = Stroke::Draw(0.0);
                    }
                    (along(behind(0.0), dir), false)
                }
                Stroke::Draw(t) => {
                    let power = (t / 1.2).min(1.0);
                    let further = 0.05 + 0.25 * power;
                    self.stroke = if right.trigger.pressed { Stroke::Draw(t + engine.dt) } else { Stroke::Go(dir, 0.4 + 3.4 * power, further) };
                    (along(behind(power), dir), false)
                }
                Stroke::Go(dir, speed, left) => {
                    let step = speed * engine.dt;
                    self.stroke = if left > step { Stroke::Go(dir, speed, left - step) } else { Stroke::Rest };
                    (Transform { pos: self.cue_at.pos + dir * step, ..self.cue_at }, true)
                }
            }
        } else {
            let dir = if left.tracked { (left.grip.pos - right.grip.pos).normalize() } else { right.aim.forward() };
            (along(right.grip.pos + dir * (CUE - GRIP), dir), right.tracked && right.trigger.pressed)
        };
        let dt = engine.dt.min(2.0 / 55.0);
        if solid && !self.solid {
            engine.physics.teleport(self.cue, self.cue_at.pos, self.cue_at.rot);
        }
        let now = engine.physics.body(self.cue);
        let (pos, rot) = (now.pos, now.rot);
        let b = engine.physics.body_mut(self.cue);
        if solid {
            b.vel = ((to.pos - pos) / dt).clamp_len(8.0);
            b.ang = ((to.rot * rot.conj()).to_rotation_vector() / dt).clamp_len(20.0);
        } else if self.solid {
            (b.vel, b.ang) = (Vec3::ZERO, Vec3::ZERO);
            engine.physics.teleport(self.cue, vec3(0.0, -20.0, 0.0), Quat::IDENTITY);
        }
        if solid && engine.physics.impacts.iter().any(|i| i.a == self.cue || i.b == self.cue) {
            engine.haptic(Side::Right, 0.7, 0.04);
        }
        (self.cue_at, self.solid) = (to, solid);
    }
    /// The trigger also presses buttons; only draw the cue back when it isn't pointing at one.
    fn pointing_at_ball(&self, engine: &Engine) -> bool {
        let hit = engine.physics.raycast(engine.input.hands[1].aim.pos, engine.input.hands[1].aim.forward(), 8.0, None);
        hit.and_then(|h| h.entity).is_none_or(|e| !engine.world.has::<Clickable>(e))
    }

    fn draw(&self, engine: &mut Engine) {
        // Stripes, and a small spot on every ball so you can see it roll.
        for (n, e) in &self.balls {
            let t = *engine.world.get::<Transform>(*e).unwrap();
            decorate(&mut engine.render, *n, &t);
        }
        for (i, n) in self.potted.iter().enumerate() {
            let t = Transform { pos: vec3(-0.525 + i as f32 * 0.075, 1.08 + R, -2.16), rot: Quat::rot_x(0.5), scale: Vec3::splat(R) };
            engine.render.draw(engine.render.sphere, &t, &look(*n));
            decorate(&mut engine.render, *n, &t);
        }

        // The cue: butt, shaft, and a tip that lights up when it can touch.
        let r = &mut engine.render;
        let mut part = |from: f32, to: f32, radius: f32, look: Material| {
            let t = Transform { pos: self.cue_at.point(vec3(0.0, (from + to) * 0.5 - CUE * 0.5, 0.0)), rot: self.cue_at.rot, scale: vec3(radius, to - from, radius) };
            r.draw(r.cylinder, &t, &look);
        };
        part(0.0, 0.45, 0.0125, Material::rgb(0.1, 0.03, 0.03).metal(0.0, 0.25));
        part(0.45, CUE - 0.03, 0.0085, Material::rgb(0.8, 0.62, 0.38).metal(0.0, 0.35));
        part(CUE - 0.03, CUE - 0.01, 0.0068, Material::rgb(0.95, 0.95, 0.9));
        part(CUE - 0.01, CUE, CUE_R, if self.solid { Material::glow(0.2, 1.6, 2.6) } else { Material::rgb(0.15, 0.35, 0.7) });
        self.guide(engine);

        let m = &self.meter;
        let bad = m.alarm > 0.0;
        let lit = if bad { Material::glow(3.0, 0.12, 0.06) } else { Material::glow(0.15, 1.7, 0.6) };
        let dim = Material::glow(0.35, 0.42, 0.5);
        let (bright, faint) = (hex(if bad { 0xff6a55 } else { 0x70ffc0 }), hex(0xa8b4c4));
        let r = &mut engine.render;
        let at = |x: f32, y: f32| Transform::at(vec3(x, y, -2.19));
        r.text(&at(0.0, 2.02), if bad { "THE PHYSICS CHEATED" } else { "MOMENTUM KEPT" }, 0.07, if bad { bright } else { faint });
        r.text(&at(0.0, 1.73), &format!("{:.1}%", m.kept.max(0.0)), 0.3, bright);
        r.text(&at(-0.5, 1.38), &format!("HITS {}", m.hits), 0.06, faint);
        r.text(&at(0.5, 1.38), &format!("WORST {:.1}", m.worst.max(0.0)), 0.06, faint);
        // A bar as long as the share that was kept, with a mark where it should end.
        let full = 1.8;
        let long = (m.kept / 100.0).clamp(0.0, 1.0) * full;
        r.draw(r.cube, &Transform::at(vec3((long - full) * 0.5, 1.24, -2.19)).scaled(vec3(long.max(0.001), 0.035, 0.01)), &lit);
        r.draw(r.cube, &Transform::at(vec3(full * 0.5, 1.24, -2.19)).scaled(vec3(0.008, 0.07, 0.012)), &dim);
        // CHEAT, beside its button.
        let sign = Transform::new(vec3(1.2, 1.12, 0.2), Quat::rot_y(-0.6));
        r.text(&sign, if self.cheating { "CHEAT ON" } else { "CHEAT" }, 0.035, if self.cheating { bright } else { faint });

        // Everything the balls carry together, as one arrow over the table.
        let sum = m.before.iter().fold((Vec3::ZERO, Vec3::ZERO), |s, b| (s.0 + b.2.flat(), s.1 + b.1 * b.2.flat().len()));
        let total: f32 = m.before.iter().map(|b| b.2.flat().len()).sum();
        if sum.0.len() > 0.05 && total > 0.0 {
            let from = vec3(sum.1.x / total, TOP + 0.16, sum.1.z / total);
            let to = from + sum.0 * 0.12;
            let look = if bad { Material::glow(2.5, 0.1, 0.05) } else { Material::glow(0.12, 1.2, 0.45) };
            r.line(from, to, 0.006, &look);
            let (d, side) = (sum.0.normalize(), sum.0.normalize().cross(Vec3::Y));
            for s in [-1.0, 1.0] {
                r.line(to, to - d * 0.04 + side * (0.025 * s), 0.006, &look);
            }
        }
    }

    /// A dotted line from the cue ball to what it would hit, and where that would go.
    fn guide(&self, engine: &mut Engine) {
        let Some(ball) = self.cue_ball(engine) else { return };
        let still = self.meter.before.iter().all(|b| b.2.len() < 0.05);
        let dir = (self.cue_at.rot * Vec3::Y).flat().normalize();
        let tip = self.cue_at.point(vec3(0.0, CUE * 0.5, 0.0));
        if !still || self.solid || from_line(ball, &self.cue_at) > 0.45 || (ball - tip).dot(dir) < 0.0 {
            return;
        }
        // Where two balls would meet: closest approach along the line, less the overlap.
        let mut end = (2.0f32, None);
        for (n, e) in &self.balls {
            let p = engine.physics.body(Self::body(engine, *e)).pos;
            let (t, off) = ((p - ball).dot(dir), ((p - ball).flat() - dir * (p - ball).dot(dir)).len());
            if *n != 0 && t > 0.0 && off < 2.0 * R {
                let at = t - (4.0 * R * R - off * off).sqrt();
                if at < end.0 {
                    end = (at, Some(p));
                }
            }
        }
        for (p, d, h) in [(ball.x, dir.x, HX - R), (ball.z, dir.z, HZ - R)] {
            if d.abs() > 1e-4 {
                let t = (h * d.signum() - p) / d;
                if t < end.0 {
                    end = (t.max(0.0), None);
                }
            }
        }
        let faint = Material::glow(0.5, 0.55, 0.6);
        let r = &mut engine.render;
        let mut t = R + 0.02;
        while t < end.0 {
            r.draw(r.sphere, &Transform::at(ball + dir * t).scaled(Vec3::splat(0.0025)), &faint);
            t += 0.03;
        }
        if let Some(p) = end.1 {
            let ghost = ball + dir * end.0;
            for i in 0..16 {
                let (s, c) = (i as f32 / 16.0 * std::f32::consts::TAU).sin_cos();
                r.draw(r.sphere, &Transform::at(ghost + vec3(c, 0.0, s) * R).scaled(Vec3::splat(0.0018)), &faint);
            }
            let away = (p - ghost).flat().normalize();
            r.line(p + away * R, p + away * (R + 0.12), 0.002, &faint);
        }
    }
}

/// Distance from a point to the cue.
fn from_line(p: Vec3, cue: &Transform) -> f32 {
    let (a, d) = (cue.point(vec3(0.0, -CUE * 0.5, 0.0)), cue.rot * Vec3::Y);
    (p - a - d * (p - a).dot(d).clamp(0.0, CUE)).len()
}

fn look(n: u32) -> Material {
    let shiny = |c: (f32, f32, f32)| Material::rgb(c.0, c.1, c.2).metal(0.0, 0.12);
    match n {
        0 | 9.. => shiny((0.93, 0.91, 0.84)),
        _ => shiny(COLORS[n as usize - 1]),
    }
}

/// Bands on 9 to 15, dots at the poles of the rest.
fn decorate(r: &mut Renderer, n: u32, t: &Transform) {
    let put = |r: &mut Renderer, at: Vec3, size: Vec3, look: &Material| {
        r.draw(r.cylinder, &Transform { pos: t.pos + t.rot * at, rot: t.rot, scale: size }, look);
    };
    if n >= 9 {
        let c = COLORS[n as usize - 9];
        put(r, Vec3::ZERO, vec3(R * 1.012, R * 0.95, R * 1.012), &Material::rgb(c.0, c.1, c.2).metal(0.0, 0.15));
    } else {
        let c = if n == 0 { Material::rgb(0.75, 0.1, 0.1) } else { Material::rgb(0.92, 0.9, 0.84) };
        for s in [-1.0, 1.0] {
            put(r, vec3(0.0, s * R * 0.955, 0.0), vec3(R * 0.35, R * 0.1, R * 0.35), &c);
        }
    }
}
