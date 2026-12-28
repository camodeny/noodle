//! The rendering example: one of everything the painted looks can do, set out in a small garden.
//!
//! The page's first knob picks a view for tools: 1 is the still life `tools/webtest/noodle-paint.mjs` compares with
//! three.js, 2 the garden with its clock stopped.

use noodle::prelude::*;

noodle::game!(Gallery);

const TOYS: &str = "models/toys.glb";

struct Gallery {
    models: Option<Models>,
    lit: LookId,
    unlit: LookId,
    toon: LookId,
    flowers: LookId,
    moths: LookId,
    panel: TextureId,
    far: GroupId,
    /// Things of the still life, and everything else.
    still: GroupId,
    garden: GroupId,
    windmill: Option<Entity>,
    seconds: u32,
}

/// Rolls the same numbers every time.
struct Dice(u32);
impl Dice {
    fn roll(&mut self, from: f32, to: f32) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        from + (to - from) * (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

fn hill(x: f32, z: f32) -> f32 {
    let d = (x * x + z * z).sqrt();
    0.35 * (x * 0.21).sin() * (z * 0.17).cos() * ((d - 14.0) / 20.0).clamp(0.0, 1.0) * 6.0
}

impl Game for Gallery {
    fn new(engine: &mut Engine) -> Self {
        engine.assets.load(TOYS);
        let r = &mut engine.render;
        r.env.sun_dir = vec3(-27.0, 24.0, 17.0).normalize();
        r.shadows = Shadows { size: 2048, half: 16.0, depth: 70.0, nudge: 0.03, ..r.shadows };
        let painting = r.load_texture("textures/sky.jpg", Wrap::Clamp);
        r.dome = Some(r.add_look(SkyDome::new(painting).look()));
        let (still, garden) = (r.add_group(Group { shown: false, near: None }), r.add_group(Group::default()));
        let far = r.add_group(Group { shown: true, near: Some((vec3(14.0, 0.0, -14.0), 16.0)) });
        let cards = r.load_texture_array(&["textures/reeds.png", "textures/poppy.png", "textures/daisy.png"], Wrap::Clamp);
        let flowers = Look { blend: Blend::Cutout(0.43), double_sided: true, ..Look::custom(&["shaders/flowers.glsl"]) };
        let (lit, unlit, toon) = (r.add_look(Look::lambert()), r.add_look(Look::unlit()), r.add_look(Look::toon(0.32)));
        let mut slots = vec![[0.0; 4]; 4 + 128];
        slots[0][0] = 0.07;
        let g = Gallery {
            models: None,
            lit,
            unlit,
            toon,
            flowers: r.add_look(flowers.texture(cards).uniforms(&[[-9.0, 0.0, 0.0, 0.0]])),
            moths: r.add_look(Look::custom(&["shaders/moths.glsl"]).double_sided().uniforms(&slots)),
            panel: r.add_canvas(&Canvas::new(8, 8)),
            far,
            still,
            garden,
            windmill: None,
            seconds: u32::MAX,
        };
        engine.input.rig.pos = vec3(0.0, 0.0, 3.0);
        g.ground(engine);
        g.meadow(engine);
        g.glass_and_signs(engine);
        g.small_lights(engine);
        g
    }

    fn update(&mut self, engine: &mut Engine) {
        if self.models.is_none() || engine.assets.arrived.iter().any(|a| a == TOYS) {
            let Some(file) = engine.assets.get(TOYS) else { return };
            match Models::read(file, Colors::Screen) {
                Ok(m) => self.models(engine, m),
                Err(e) => error!("{TOYS}: {e}"),
            }
        }
        let view = engine.knobs[0];
        let r = &mut engine.render;
        r.group_mut(self.still).shown = view == 1.0;
        r.group_mut(self.garden).shown = view != 1.0;
        engine.show_hands = view == 0.0;
        if view != 0.0 {
            engine.input.rig = Transform::at(vec3(0.0, 0.0, 3.0));
        }
        if view == 1.0 {
            engine.render.paint_sky.wind = 0.0;
            return;
        }
        self.busy_things(engine);
    }
}

impl Gallery {
    /// A hill of 90,000 vertices, painted in its vertex colours.
    fn ground(&self, engine: &mut Engine) {
        let (n, size) = (300u32, 90.0);
        let mut m = Mesh::default();
        let at = |i: u32| (i as f32 / (n - 1) as f32 - 0.5) * size;
        for z in 0..n {
            for x in 0..n {
                let (x, z) = (at(x), at(z));
                let i = m.vertex(vec3(x, hill(x, z), z), Vec3::Y);
                let k = 0.5 + 0.5 * (x * 0.9).sin() * (z * 0.7).cos();
                m.vertices[i as usize].color = pack_shade(hex(0x8fae5a).lerp(hex(0xc9b56a), k), 1.0);
            }
        }
        for z in 0..n - 1 {
            for x in 0..n - 1 {
                let a = z * n + x;
                m.indices.extend([a, a + n, a + 1, a + 1, a + n, a + n + 1]);
            }
        }
        let mesh = engine.render.add_painted(&m.smooth_shaded());
        engine.world.spawn((Transform::default(), Painted::new(mesh, self.lit).group(self.garden).casts(Casts::No)));
        // The still life stands on something simpler.
        let flat = engine.render.add_painted(&Mesh::plane(60.0, 60.0).tinted(hex(0x9db86a)));
        let down = Transform { rot: Quat::rot_x(-std::f32::consts::FRAC_PI_2), ..Default::default() };
        engine.world.spawn((down, Painted::new(flat, self.lit).group(self.still).casts(Casts::No)));
    }

    /// Cards of grass that sway, merged by patch; flowers in one draw from a texture array.
    fn meadow(&self, engine: &mut Engine) {
        let clump = engine.render.load_texture("textures/clump.png", Wrap::Clamp);
        let grass = engine.render.add_look(Look::unlit().texture(clump).cutout(0.38).swaying(Sway::MEADOW));
        let mut card = Mesh::default();
        card.merge(&Mesh::plane(0.61, 0.38), &Transform::xyz(0.0, 0.19, 0.0), Vec3::ONE);
        let mut dice = Dice(7);
        let mut spread = |s: &mut Scenery, n: usize, near: f32, far: f32, x: f32, z: f32| {
            for i in 0..n {
                let (a, d) = (i as f32 * 2.4, dice.roll(near, far));
                let p = vec3(x + a.sin() * d, 0.0, z + a.cos() * d);
                let tint = hex(0xffdc67).lerp(hex(0x77aa45), 0.5 + 0.5 * (p.x * 0.6 + p.z).sin()) * dice.roll(0.55, 1.0);
                let t = Transform { pos: vec3(p.x, hill(p.x, p.z) - 0.03, p.z), rot: Quat::rot_y(a * 3.7), scale: Vec3::splat(dice.roll(0.5, 1.3)) };
                s.plant(&card, &t, tint, Flex::Height(1.0), 0.0);
            }
        };
        let mut wide = Scenery::new(20.0);
        spread(&mut wide, 12_000, 9.0, 24.0, 0.0, 0.0);
        wide.spawn(engine, Painted::new(MeshId::NONE, grass).group(self.garden));
        // A tuft big enough to see its shadow sway.
        let mut tuft = Scenery::new(0.0);
        for i in 0..14 {
            let t = Transform { pos: vec3(-4.6 + 0.09 * i as f32, 0.0, -2.2), rot: Quat::rot_y(i as f32 * 2.0), scale: Vec3::splat(2.6) };
            tuft.plant(&card, &t, hex(0xa8d060), Flex::Height(1.0), 0.0);
        }
        tuft.spawn(engine, Painted::new(MeshId::NONE, grass).group(self.garden).casts(Casts::Yes));
        // The same picture standing still, for the still life.
        let mut row = Scenery::new(0.0);
        for i in 0..40 {
            let p = vec3((i % 20) as f32 * 0.45 - 4.3, 0.0, -2.6 - (i / 20) as f32 * 0.5);
            let t = Transform { pos: p, rot: Quat::rot_y(i as f32 * 0.7), scale: Vec3::splat(0.9) };
            row.add(&card, &t, hex(0xffdc67).lerp(hex(0x77aa45), i as f32 / 39.0));
        }
        row.spawn(engine, Painted::new(MeshId::NONE, grass).group(self.still));

        let mut bed = Mesh::default();
        for i in 0..900 {
            let layer = if i % 5 == 0 { 1.0 + (i % 2) as f32 } else { 0.0 };
            let (x, z) = (dice.roll(-7.5, -3.0), dice.roll(-8.0, -4.0));
            let t = Transform { pos: vec3(x, 0.17, z), rot: Quat::rot_y(dice.roll(0.0, 6.28)), scale: Vec3::splat(dice.roll(0.3, 0.5)) };
            bed.merge(&Mesh::plane(1.0, 1.0), &t, if layer == 0.0 { hex(0xd8e07a) } else { Vec3::ONE });
            bed.data[0].truncate(i * 4);
            bed.data[0].extend([[x, z, 0.12, layer]; 4]);
        }
        let mesh = engine.render.add_painted(&bed);
        engine.world.spawn((Transform::default(), Painted::new(mesh, self.flowers).group(self.garden)));
    }

    fn models(&mut self, engine: &mut Engine, m: Models) {
        // A changed file: take away what the old one put there.
        let old: Vec<_> = engine.world.query::<(&Name,)>().filter(|(_, (n,))| n.0 == "model").map(|(e, _)| e).collect();
        old.into_iter().for_each(|e| engine.despawn(e));
        let name = || Name("model".into());
        let get = |n: &str| m.get(n).or(m.meshes.first().map(|m| &m.1)).expect("a file of models has models in it");
        // The still life: the first six models in every shading, made to stand about as tall as each other.
        for (i, (_, mesh)) in m.meshes.iter().take(6).enumerate() {
            let (lo, hi) = mesh.extent();
            let s = 1.5 / (hi - lo).max_element();
            let id = engine.render.add_painted(mesh);
            for (z, aside, look) in [(-5.0f32, 0.0, self.toon), (-9.0, 1.0, self.lit), (-14.0, 0.5, self.unlit)] {
                let x = (i as f32 * 2.0 - 5.0 + aside) * (z / -7.0).max(1.0);
                let t = Transform { pos: vec3(x, -lo.y * s, z), rot: Quat::rot_y(0.4), scale: Vec3::splat(s) };
                engine.world.spawn((t, Painted::new(id, look).group(self.still), name()));
            }
        }
        // A village and its trees, merged: one draw.
        let mut village = Scenery::new(0.0);
        for (i, (x, z)) in [(-9.0, -14.0), (-3.0, -17.0), (3.5, -18.0), (10.0, -15.0), (15.0, -8.0), (-15.0, -6.0)].into_iter().enumerate() {
            let t = Transform { pos: vec3(x, hill(x, z), z), rot: Quat::rot_y((-x).atan2(-z) * 0.7), scale: Vec3::splat(1.3 + 0.1 * i as f32) };
            village.add(get("House"), &t, Vec3::ONE);
            for k in 0..4 {
                let (x, z) = (x + 3.0 * (k as f32 * 1.7 + x).sin(), z - 2.0 * k as f32);
                village.add(get("Tree"), &Transform::xyz(x, hill(x, z) - 0.05, z).scaled(Vec3::splat(1.2 + 0.3 * k as f32)), hex(0xffffff).lerp(hex(0xffe0a0), k as f32 / 3.0));
            }
        }
        village.spawn(engine, Painted::new(MeshId::NONE, self.unlit).group(self.garden)).into_iter().for_each(|e| engine.world.insert(e, name()));
        // Skittles: copies of one mesh in different colours, still one draw. One glows.
        let bright = engine.render.add_look(Look::lambert().color(Vec3::splat(1.2)));
        let skittle = engine.render.add_painted(get("Skittle"));
        for i in 0..5 {
            let tint = [0xffffff, 0xe0b13a, 0x9fd0ff, 0xffa0c0, 0xffffff][i];
            let glow = if i == 4 { vec3(0.3, 0.15, 0.0) } else { Vec3::ZERO };
            let painted = Painted::new(skittle, bright).tint(hex(tint)).glow(glow).group(self.garden);
            engine.world.spawn((Transform::xyz(i as f32 * 0.8 - 1.6, 0.0, -4.2), painted, name()));
        }
        // Toadstools only come into sight close by.
        let toadstool = engine.render.add_painted(get("Toadstool"));
        for i in 0..6 {
            let (x, z) = (14.0 + (i as f32).sin() * 2.0, -14.0 + (i as f32).cos() * 2.0);
            engine.world.spawn((Transform::xyz(x, hill(x, z), z), Painted::new(toadstool, self.toon).group(self.far), name()));
        }
        // A sail turns, and so does its shadow. Its own shape is seen only by the sun: a disc stands in for it.
        let ball = engine.render.add_painted(&Mesh::icosphere(2));
        let sail = Transform::xyz(3.2, 1.7, -3.4).scaled(vec3(0.9, 0.12, 0.04));
        self.windmill = Some(engine.world.spawn((sail, Painted::new(engine.render.cube, self.toon).tint(hex(0xd0603a)).group(self.garden), name())));
        engine.world.spawn((Transform::xyz(5.2, 2.2, -3.4).scaled(vec3(0.6, 0.1, 0.6)), Painted::new(ball, self.toon).casts(Casts::Only).group(self.garden), name()));
        self.models = Some(m);
    }

    /// Alpha, additive, order, on-top, pixels, labels and a panel.
    fn glass_and_signs(&self, engine: &mut Engine) {
        let r = &mut engine.render;
        let (pane, plane) = (r.add_painted(&Mesh::plane(0.5, 0.7)), r.add_painted(&Mesh::plane(1.0, 1.0)));
        let glass = r.add_look(Look::unlit().blend(Blend::Alpha).double_sided());
        for (i, c) in [0xff4040u32, 0x40ff60, 0x4070ff].into_iter().enumerate() {
            let t = Transform::at(vec3(1.9 + i as f32 * 0.18, 1.0, -1.6 - i as f32 * 0.25));
            engine.world.spawn((t, Painted::new(pane, glass).tint(hex(c)).alpha(0.45).group(self.garden)));
        }
        // Square pixels, made here. Repeated twice across.
        let dots: Vec<u8> = (0..16).flat_map(|i| if (i + i / 4) % 2 == 0 { [255, 240, 200, 255] } else { [60, 90, 120, 255] }).collect();
        let dots = r.add_texture(4, 4, &dots, Sampling { wrap: Wrap::Repeat, blocky: true, ..Default::default() });
        let tiles = r.add_look(Look { uv_scale: [2.0, 2.0], ..Look::lambert().texture(dots) });
        engine.world.spawn((Transform::xyz(2.6, 0.55, -1.2).scaled(Vec3::splat(0.35)), Painted::new(plane, tiles).group(self.garden)));

        // Words: one sheet, one draw however many are up.
        let words = ["Apple", "Bramble", "Clover", "Damson", "Elder", "Foxglove"];
        let labels = Labels::new(r, &words, 256, 64, |c, word| {
            c.fill("rgba(18, 33, 28, 0.78)").round_rect(4.0, 4.0, 248.0, 56.0, 26.0);
            c.font("500 40px system-ui").fill("#fff").text(word, 128.0, 34.0, Align::Center);
        });
        let (sheet, card) = (r.add_look(Look::sheet(labels.texture)), r.add_painted(&Mesh::plane(labels.aspect, 1.0)));
        for (i, w) in words.iter().enumerate() {
            let t = Transform::at(vec3(-2.6 + (i % 2) as f32 * 0.5, 1.75 - (i / 2) as f32 * 0.15, -1.8)).scaled(Vec3::splat(0.11));
            let c = [hex(0xffd070), hex(0x9fd8ff), hex(0xffa0a0)][i / 2];
            engine.world.spawn((t, Painted::new(card, sheet).uv(labels.uv(w).unwrap()).tint(c).group(self.garden).order(10)));
        }
        let board = r.add_look(Look::sheet(self.panel));
        engine.world.spawn((Transform::xyz(0.0, 2.35, -3.0).scaled(vec3(1.6, 0.4, 1.0)), Painted::new(plane, board).group(self.garden).order(9)));
        // Behind the glass, but on top of everything.
        let cross = r.add_look(Look::unlit().color(hex(0xffee55)).no_fog().on_top());
        engine.world.spawn((Transform::xyz(3.05, 1.0, -4.0).scaled(Vec3::splat(0.05)), Painted::new(r.sphere, cross).group(self.garden).order(20)));
    }

    fn small_lights(&self, engine: &mut Engine) {
        let mut dice = Dice(3);
        let mut spot = |y: (f32, f32)| vec3(dice.roll(-9.0, 9.0), dice.roll(y.0, y.1), dice.roll(-14.0, -3.0));
        let glows: Vec<_> = (0..60).map(|_| Glow { at: spot((0.3, 2.5)), size: 0.9, color: hex(0xff873a), opacity: 0.4 }).collect();
        let field = engine.render.add_glows(&glows, &GlowLook { twinkle: 0.4, pulse: 0.15, ..Default::default() });
        engine.world.spawn((Transform::default(), field.group(self.garden)));
        let motes: Vec<_> = (0..80)
            .map(|i| {
                let drift = if i % 2 == 0 {
                    Drift::Orbit { radius: 0.4, bob: 0.2, blink: 0.02 }
                } else {
                    Drift::Rise { speed: 0.25, floor: 0.0, ceiling: 3.0, sway: 0.1 }
                };
                Mote { at: spot((0.2, 2.8)), radius: 0.006, color: hex(if i % 2 == 0 { 0xfff0a0 } else { 0xff9ad0 }), drift }
            })
            .collect();
        let motes = engine.render.add_motes(&motes);
        engine.world.spawn((Transform::default(), motes.group(self.garden)));
        // The still life has three glows over the grass.
        let row = [-1.5f32, 0.0, 1.5].map(|x| Glow { at: vec3(x, 1.9, -4.0), size: 1.2, color: hex(0xff873a), opacity: 0.8 });
        let row = engine.render.add_glows(&row, &GlowLook::default());
        engine.world.spawn((Transform::default(), row.group(self.still)));

        let wing = Mesh { bounds: Some((vec3(-4.5, -0.5, -5.0), vec3(-1.5, 3.0, -2.0))), ..Mesh::quad() };
        let moths: Vec<_> = (0..128)
            .map(|i| {
                let (a, y) = (i as f32 * 2.4, 1.0 + (i % 9) as f32 * 0.09);
                SwarmCopy::new([-3.0, y, -3.6, 0.3 + (i % 7) as f32 * 0.07], [1.0 + a.sin() * 0.4, 0.0, 0.0, 0.0]).tint(hex([0xff9a60, 0x80c0ff, 0xc890ff][i % 3]))
            })
            .collect();
        let mesh = engine.render.add_swarm(&wing, &moths);
        engine.world.spawn((Transform::default(), Painted::new(mesh, self.moths).group(self.garden)));
    }

    fn busy_things(&mut self, engine: &mut Engine) {
        let (now, clock) = (engine.time as f32, engine.render.clock());
        if let Some(t) = self.windmill.and_then(|e| engine.world.get_mut::<Transform>(e)) {
            t.rot = Quat::rot_z(now * 0.8);
        }
        // Once a second: new words on the panel, a gust through the flowers, a shower of sparks, frightened moths.
        let second = engine.time as u32;
        if second != self.seconds {
            self.seconds = second;
            let mut c = Canvas::new(512, 128);
            c.fill("rgba(23, 41, 33, 0.88)").round_rect(4.0, 4.0, 504.0, 120.0, 26.0).line("#e6bd78", 3.0).round_rect_line(4.0, 4.0, 504.0, 120.0, 26.0);
            c.font("600 44px Georgia").fill("#ffd985").text("Painted things", 256.0, 44.0, Align::Center);
            c.font("26px system-ui").fill("#fff2d0").text(&format!("drawn again {second} s in"), 256.0, 92.0, Align::Center);
            engine.render.set_canvas(self.panel, &c);
            if second % 4 == 0 {
                engine.render.set_uniform(self.flowers, 0, [clock, -5.2, -6.0, 0.0]);
            }
            for i in 0..8 {
                engine.render.set_uniform(self.moths, 4 + (second as usize * 8 + i) % 128, [0.0, 0.0, 0.0, clock]);
            }
            for i in 0..60 {
                let a = i as f32 * 2.4;
                let up = 1.0 - i as f32 / 30.0;
                let v = vec3(a.cos(), up, a.sin()) * 0.9;
                engine.particles.spark(&Spark { drag: 2.2, ..Spark::new(vec3(1.0, 1.5, -2.6), v, 0.9, 0.014, hex(0xffb050)) });
            }
        }
        // Lines, drawn anew every frame.
        let ring = Transform { pos: vec3(-1.0, 1.35, -2.0), rot: Quat::rot_y(now * 0.5), scale: Vec3::ONE };
        engine.render.stroke_circle(&ring, 0.22, 0.004, [0.95, 0.8, 0.5, 0.8]);
        let wave: Vec<_> = (0..40).map(|i| vec3(-1.25 + i as f32 * 0.0125, 1.35 + 0.04 * (i as f32 * 0.4 + now * 3.0).sin(), -2.0)).collect();
        engine.render.stroke(&wave, 0.003, [0.5, 0.9, 1.0, 1.0]);
        // And something painted for this frame only.
        let bob = Transform::xyz(-1.0, 1.35 + 0.05 * (now * 2.0).sin(), -2.0).scaled(Vec3::splat(0.03));
        engine.render.paint(Painted::new(engine.render.sphere, self.toon).tint(hex(0x70ffdd)), &bob);
    }
}
