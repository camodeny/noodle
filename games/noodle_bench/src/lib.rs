//! Stress tests. The page's test driver (`web/noodle/bench.js`) picks a test and an amount through the engine's knobs.

use noodle::prelude::*;

noodle::game!(Bench);

struct Bench {
    now: (u32, usize),
    ball: Option<MeshId>,
    many: Vec<MeshId>,
    painted: Vec<MeshId>,
    look: LookId,
}
struct Spin(f32);

impl Game for Bench {
    fn new(engine: &mut Engine) -> Self {
        engine.render.env.sky = srgb(0.52, 0.7, 0.92);
        engine.show_hands = false;
        Bench { now: (99, 0), ball: None, many: Vec::new(), painted: Vec::new(), look: engine.render.add_look(Look::toon(0.3)) }
    }

    fn update(&mut self, engine: &mut Engine) {
        let want = (engine.knobs[0] as u32, engine.knobs[1] as usize);
        if want != self.now {
            self.now = want;
            self.build(engine, want.0, want.1);
        }
        let dt = engine.dt;
        for (_, (t, s)) in engine.world.query::<(&mut Transform, &Spin)>() {
            t.rot = (Quat::rot_y(s.0 * dt) * t.rot).normalize();
        }
        let n = want.1;
        match want.0 {
            // Keep about `n` alive: each lives two seconds.
            6 => {
                let missing = n.saturating_sub(engine.particles.len());
                let spray = Burst { at: vec3(0.0, 0.5, -4.0), velocity: vec3(0.0, 5.0, 0.0), spread: 2.5, size: 0.02, grow: 1.0, seconds: 2.0, ..Default::default() };
                engine.particles.burst(missing.min(n / 60 + 1), &spray);
            }
            // Big, soft, overlapping: the whole view, `n` times over.
            7 if engine.particles.len() < n => {
                let head = engine.input.head;
                let fog = Burst { at: head.pos + head.forward() * 1.5, spread: 0.0, radius: 0.2, size: 6.0, grow: 1.0, seconds: 1e6, gravity: 0.0, color: Vec3::splat(0.02), opacity: 0.02, ..Default::default() };
                engine.particles.burst(n - engine.particles.len(), &fog);
            }
            _ => {}
        }
    }
}

/// Spots in a wedge in front of the player, so nearly everything stays in view.
fn spot(i: usize, n: usize, y: f32) -> Vec3 {
    let side = (n as f32).sqrt().ceil() as usize;
    let gap = 24.0 / side as f32;
    let (r, c) = (i / side, i % side);
    let z = 3.0 + r as f32 * gap;
    vec3((c as f32 / side as f32 - 0.5) * z * 1.4, y, -z)
}

impl Bench {
    fn build(&mut self, engine: &mut Engine, test: u32, n: usize) {
        let all: Vec<_> = engine.world.query::<(&Transform,)>().map(|(e, _)| e).collect();
        all.into_iter().for_each(|e| engine.despawn(e));
        engine.particles.clear();
        engine.particles.max = 1_000_000;
        engine.input.rig.pos = Vec3::ZERO;
        let color = |i: usize| Material::rgb(0.3 + 0.6 * (i % 3) as f32 / 2.0, 0.3 + 0.6 * (i % 5) as f32 / 4.0, 0.3 + 0.6 * (i % 7) as f32 / 6.0);
        let floor = Model { fixed: true, ..Model::new(engine.render.cube, Material::rgb(0.36, 0.42, 0.38)) };
        engine.spawn_solid(Transform::at(vec3(0.0, -0.5, 0.0)).scaled(vec3(80.0, 1.0, 80.0)), floor, &Body::fixed(Shape::cuboid(vec3(80.0, 1.0, 80.0))));
        engine.render.rebake = true;
        let cube = engine.render.cube;
        engine.render.detail = if test == 1 { 0.0 } else { 1.0 };
        match test {
            // Triangles: copies of a ball with about 20,000 of them, `n` thousand triangles in all, holding still. Every one
            // drawn, then only those that show.
            1 | 9 => {
                let ball = *self.ball.get_or_insert_with(|| engine.render.add_mesh(&Mesh::unit_sphere(71)));
                let copies = n / 20;
                for i in 0..copies {
                    let s = 6.0 / (copies as f32).sqrt();
                    engine.world.spawn((Transform::at(spot(i, copies, 1.0)).scaled(Vec3::splat(s.min(0.5))), Model::new(ball, color(i))));
                }
            }
            // Moving objects.
            2 => (0..n).for_each(|i| {
                let t = Transform::at(spot(i, n, 0.5 + (i % 5) as f32 * 0.4)).scaled(Vec3::splat(0.12));
                engine.world.spawn((t, Model::new(cube, color(i)), Spin(1.0 + (i % 4) as f32)));
            }),
            // Different meshes: each needs a draw call of its own.
            3 => {
                while self.many.len() < n {
                    let k = self.many.len() as f32;
                    self.many.push(engine.render.add_mesh(&Mesh::capsule(0.1, 0.05 + k * 1e-4, 6)));
                }
                for i in 0..n {
                    engine.world.spawn((Transform::at(spot(i, n, 1.0)), Model::new(self.many[i], color(i))));
                }
            }
            // Fixed scenery.
            4 => (0..n).for_each(|i| {
                let t = Transform::at(spot(i, n, 0.3)).scaled(vec3(0.1, 0.6, 0.1));
                engine.world.spawn((t, Model { fixed: true, ..Model::new(cube, color(i)) }));
            }),
            // The same for painted things, which keep what the GPU was told.
            8 => {
                while self.painted.len() < n {
                    let k = self.painted.len() as f32;
                    self.painted.push(engine.render.add_painted(&Mesh::capsule(0.1, 0.05 + k * 1e-4, 6)));
                }
                for i in 0..n {
                    engine.world.spawn((Transform::at(spot(i, n, 1.0)), Painted::new(self.painted[i], self.look).tint(hex(0xffcf70))));
                }
            }
            // Boxes in a heap about five deep, never allowed to sleep.
            5 => {
                let side = ((n as f32 / 5.0).sqrt().ceil() as usize).max(1);
                for i in 0..n {
                    let (layer, k) = (i / (side * side), i % (side * side));
                    let j = (i as f32 * 1.7).sin() * 0.03;
                    let p = vec3((k % side) as f32 * 0.23 - side as f32 * 0.115 + j, 0.12 + layer as f32 * 0.24, -2.0 - (k / side) as f32 * 0.23 + j);
                    let e = engine.spawn_solid(
                        Transform { pos: p, rot: Quat::rot_y(j * 9.0), scale: Vec3::splat(0.2) },
                        Model::new(cube, color(i)),
                        &Body::dynamic(Shape::cuboid(Vec3::splat(0.2))).mass(1.0),
                    );
                    let id = engine.world.get::<Rigid>(e).unwrap().0;
                    engine.physics.body_mut(id).keep_awake = true;
                }
            }
            _ => {}
        }
    }
}
