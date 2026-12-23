//! Windseed Ridge: the art direction's reference walk (art/PAINTED_WILDS.md), ported from js/ridge.js.
//!
//! A hillside north-east of the garden (trailhead [`RIDGE`]): weathered stone courses and a stepping-stone trail,
//! five giant dandelion seed heads with their silks, three wind-bent oaks with painted leaf crowns, and a meadow of
//! painted grass cards, poppies and daisies. Casting at a seed head sheds its silks into the valley and sends a gust
//! ring through the grass.
//!
//! **Layout.** js/ridge.js places everything with one seeded generator (`roll`, LCG seed 417) that the canvases
//! share, so [`Layout::build`] replays the whole sequence in the prototype's order, canvas rolls included (skipped,
//! the textures are baked by art/painters/ridge.mjs from the same states), in f64 as JavaScript did. The result
//! matches the prototype's geometry to float precision (checked against a dump of the running prototype).
//!
//! **Draws.** Everything is built in hill-local coordinates (js/ridge.js `hill` group at the trailhead) under one
//! [`RidgeRoot`] entity, hidden beyond 65 m like the prototype:
//! - strokes: stones, seed-head leaves, oak wood (js/ridge.js `pigment`: Lambert, vertex colour, triplanar brush
//!   grain) plus the seed stems and cores (plain Lambert: a per-vertex flag turns the grain off), one mesh,
//!   [`StrokeMaterial`] (`shaders/ridge_stroke.wgsl`), casts shadows;
//! - silks: threads (opaque) and parachute tips (transparent), one mesh each, [`SilkMaterial`]
//!   (`shaders/ridge_silk.wgsl`): the scatter of all 495 seeds is computed in the vertex shader from per-vertex seed
//!   data and one `struck` time (js/ridge.js `scatter`, which wrote 990 matrices per frame on the CPU);
//! - oak crowns: 2,052 leaf-spray cards, `Foliage`-style baked mesh with a swaying, cut-out [`PaintMaterial`]
//!   (the ridge `windMaterial` at breeze 0.065 is exactly a `Sway`). Their shadow
//!   is the prototype's: js/ridge.js never put the leaf cards in the shadow map, it cast 171 low-poly
//!   icosahedra instead (`shadeMass`, colour and depth writes off). Here that is one merged mesh on
//!   [`SHADE_LAYER`], a render layer only the sun sees: one shadow draw, no eye draws;
//! - ground cover: 14,913 grass cards, 326 poppies, 419 daisies in one mesh with [`MeadowMaterial`]
//!   (`shaders/ridge_meadow.wgsl`: the ridge wind, the gust ring from a strike, and the prototype's distance
//!   thinning of the card spiral, all in the vertex shader; the three canvases are layers of one texture array).
//!   Hidden entirely beyond 39 m (where the prototype's density reaches zero), so it costs nothing at the spawn.
//!
//! Gameplay: the five seed heads get static sensor spheres (the prototype's invisible aim targets) so a cast stops
//! on them; [`GardenWake`] then strikes the head (js/ridge.js `strike`).

use super::{GardenWake, RIDGE, WorldCtx, height};
use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoAutoAabb, RenderLayers};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::math::{DMat4, DQuat, DVec3, EulerRot};
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, TextureDimension,
    TextureViewDescriptor, TextureViewDimension,
};
use bevy::shader::ShaderRef;
use forge::prelude::*;
use forge::scenery::{Foliage, MergePart, PaintMaterial, PaintSky, Sway, merge_meshes, with_mipmaps};
use std::f64::consts::PI;

pub fn plugin(app: &mut App) {
    app.add_plugins((
        MaterialPlugin::<StrokeMaterial>::default(),
        MaterialPlugin::<MeadowMaterial>::default(),
        MaterialPlugin::<SilkMaterial>::default(),
    ))
    .add_systems(Update, (finish_textures, follow_sky, review_strike.before(strike_seed_heads), strike_seed_heads, ridge_visibility, sun_sees_shade_layer));
}

/// The hill group's origin (js/ridge.js `hill.position = (ridgeX, 0, ridgeZ)`): all ridge geometry is local to it.
pub fn origin() -> Vec3 {
    Vec3::new(RIDGE.x, 0.0, RIDGE.y)
}

/// js/ridge.js `floor`: ground height at hill-local (x, z).
fn floor(x: f64, z: f64) -> f64 {
    height(RIDGE.x + x as f32, RIDGE.y + z as f32) as f64
}

/// js/ridge.js `path`: the trail's x at hill-local z.
fn path(z: f64) -> f64 {
    -1.18 + 0.71 * (z * 0.57).sin() - 0.13 * z
}

/// js/terrain.js `smoothGarden`.
fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hex3(h: u32) -> DVec3 {
    DVec3::new(((h >> 16) & 255) as f64 / 255.0, ((h >> 8) & 255) as f64 / 255.0, (h & 255) as f64 / 255.0)
}

/// Seed heads shed when a cast lands within `radius + 0.14` of the head (js/ridge.js `strike`).
const STRIKE_REACH: f32 = 0.14;
/// Seconds before another strike can shed again (the silks regrow).
const STRIKE_REST: f32 = 7.0;
/// The ridge is drawn within this distance of the trailhead (js/ridge.js `update`).
const HILL_RANGE: f32 = 65.0;
/// Ground cover thins from full at 16 m to nothing at 39 m (js/ridge.js `update` `density`).
const COVER_NEAR: f32 = 16.0;
const COVER_FAR: f32 = 39.0;
/// Seeds per head (js/ridge.js `LOWEND ? 99 : 142`: the headset count).
const SEEDS: usize = 99;
/// Leaf cards per crown spray (`LOWEND ? 12 : 19`).
const SPRAY_CARDS: usize = 12;
/// Grass cards (`LOWEND ? 15500 : 29000`).
const GRASS: usize = 15_500;

/// js/ridge.js `windMaterial(leaves, 0.065)` as a paint sway: `p.xz += (1, 0.34) * breeze * uv.y^2 * (wave +
/// 0.32 ripple)` (the breeze and uv.y^2 are baked into each vertex's flex). The gust pulse is off at this breeze.
pub const CROWN_SWAY: Sway = Sway {
    wave_speed: 1.83,
    ripple_speed: 3.6,
    wave_dir: Vec2::new(0.81, 0.36),
    ripple_dir: Vec2::new(-1.34, 0.62),
    bias: 0.0,
    wave_amp: 1.0,
    ripple_amp: 0.32,
    cross: 0.34,
    cross_ripple: 0.0,
    droop: 0.0,
};
const CROWN_BREEZE: f64 = 0.065;

// ------------------------------------------------------------------------------------------------ layout

/// js/ridge.js `roll`: LCG, seed 417, shared by the layout and the canvases.
struct Roll(u32);

impl Roll {
    fn roll(&mut self, a: f64, b: f64) -> f64 {
        self.0 = 1664525u32.wrapping_mul(self.0).wrapping_add(1013904223);
        a + (b - a) * self.0 as f64 / 4294967296.0
    }
    fn unit(&mut self) -> f64 {
        self.roll(0.0, 1.0)
    }
    /// Rolls a canvas painter made (art/painters/ridge.mjs paints from the state reached here).
    fn skip(&mut self, n: usize) {
        for _ in 0..n {
            self.unit();
        }
    }
}

/// js/ridge.js `vertex`/`quad`/`flush`: the merged strokes (positions, display colours, indices).
#[derive(Default)]
struct Strokes {
    pos: Vec<[f32; 3]>,
    col: Vec<[f32; 3]>,
    idx: Vec<u32>,
}

impl Strokes {
    fn vertex(&mut self, p: DVec3, c: DVec3, k: f64) -> u32 {
        self.pos.push(p.as_vec3().to_array());
        self.col.push((c * k).as_vec3().to_array());
        (self.pos.len() - 1) as u32
    }
    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.idx.extend_from_slice(&[a, b, c, a, c, d]);
    }
    fn len(&self) -> u32 {
        self.pos.len() as u32
    }
}

/// A smooth part with its own normals (seed stems, cores): js/ridge.js gave these their own Lambert materials.
#[derive(Default)]
struct Lit {
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    col: Vec<[f32; 3]>,
    idx: Vec<u32>,
}

/// One seed of a head (js/ridge.js `seeds`), hill-local.
#[derive(Clone, Copy, Debug)]
pub struct Seed {
    pub dir: DVec3,
    pub length: f64,
    pub delay: f64,
    pub phase: f64,
    pub speed: f64,
    /// Tip colour factor: `0xfff9e4 * (0.94 + 0.23 y)`.
    pub tint: f64,
}

#[derive(Clone, Debug)]
pub struct Head {
    pub centre: DVec3,
    pub radius: f64,
    pub seeds: Vec<Seed>,
}

/// A card (js/ridge.js `stamp`): position, scale (w, h), Euler YXZ rotation, display colour.
#[derive(Clone, Copy, Debug)]
pub struct Card {
    pub pos: DVec3,
    pub w: f64,
    pub h: f64,
    pub yaw: f64,
    pub rx: f64,
    pub rz: f64,
    pub color: DVec3,
}

impl Card {
    fn matrix(&self) -> DMat4 {
        DMat4::from_scale_rotation_translation(
            DVec3::new(self.w, self.h, 1.0),
            DQuat::from_euler(EulerRot::YXZ, self.yaw, self.rx, self.rz),
            self.pos,
        )
    }
}

/// The whole ridge, hill-local, as js/ridge.js builds it.
pub struct Layout {
    strokes: Strokes,
    /// Vertex count after each prototype flush (stones, seed leaves, oaks).
    #[cfg_attr(not(test), allow(dead_code))]
    flushes: [u32; 3],
    lit: Lit,
    pub heads: Vec<Head>,
    /// Leaf-spray centres (js/ridge.js `sprays`: point, oak scale, brightness).
    pub sprays: Vec<(DVec3, f64, f64)>,
    pub crown: Vec<Card>,
    /// Ground cover: grass, poppies, daisies (js/ridge.js `field` calls), with each field's breeze.
    pub fields: [(Vec<Card>, f64); 3],
    /// Generator state at the end (the prototype's: 1991319537).
    pub seed_end: u32,
}

impl Layout {
    pub fn build() -> Self {
        let mut r = Roll(417);
        let mut s = Strokes::default();
        let mut lit = Lit::default();
        r.skip(12_000 * 5); // grain canvas (js/ridge.js:22-34)
        for _ in 0..220 {
            let x = r.roll(-12.0, 13.0);
            let z = r.roll(-11.0, 3.0);
            if (x - path(z)).abs() < 1.14 {
                continue;
            }
            let rr = r.roll(0.09, 0.45) * if x.abs() > 4.0 { 1.75 } else { 1.0 };
            let angle = r.roll(-3.0, 3.0);
            let tilt = r.roll(-0.44, 0.44);
            stone(&mut r, &mut s, DVec3::new(x, floor(x, z), z), DVec3::new(rr * 1.5, rr, rr * 1.31), angle, tilt, true);
        }
        for j in 0..24 {
            let z = 1.0 - j as f64 * 0.52;
            let x = path(z) + r.roll(-0.25, 0.25);
            let w = r.roll(0.94, 1.51);
            let angle = r.roll(-0.42, 0.42);
            let tilt = r.roll(-0.09, 0.09);
            stone(&mut r, &mut s, DVec3::new(x, floor(x, z) - 0.08, z), DVec3::new(w, 0.23, 0.66), angle, tilt, false);
        }
        let f0 = s.len();
        r.skip(72 * 2); // fluff canvas
        let mut heads = vec![];
        for (x, z, h, lean, radius) in [
            (-3.63, -7.4, 3.54, 0.69, 0.88),
            (-2.16, -7.08, 2.22, 0.78, 0.55),
            (-4.43, -6.36, 2.12, -0.26, 0.59),
            (-1.66, -5.68, 1.18, 0.16, 0.33),
            (-5.42, -9.65, 2.48, 0.22, 0.57),
        ] {
            heads.push(seed_head(&mut r, &mut s, &mut lit, x, z, h, lean, radius));
        }
        let f1 = s.len();
        let mut sprays = vec![];
        for (x, z, sc) in [(-6.01, -3.56, 1.05), (11.84, -5.1, 0.62), (-10.0, 2.0, 0.94)] {
            oak(&mut r, &mut s, &mut sprays, x, z, sc);
        }
        let f2 = s.len();
        r.skip(420 * 5); // leaves canvas
        let mut crown = vec![];
        for &(p, sc, k) in &sprays {
            for j in 0..SPRAY_CARDS {
                let a = j as f64 * 2.4;
                let dy = r.roll(-1.0, 1.0);
                let rr = sc * 1.45 * (1.0 - dy * dy).sqrt();
                let c = hex3(0x416349).lerp(hex3(0xf8d149), 0.51 + 0.46 * dy) * k;
                let w = sc * r.roll(1.52, 2.45);
                let rz = r.roll(-0.6, 0.6);
                crown.push(Card {
                    pos: DVec3::new(p.x + rr * a.cos(), p.y + dy * sc, p.z + rr * a.sin()),
                    w,
                    h: sc * 1.62,
                    yaw: PI / 2.0 - a,
                    rx: -dy * 1.35,
                    rz,
                    color: c,
                });
            }
        }
        r.skip(58 * 4); // grass canvas
        let grass = field(&mut r, GRASS, false);
        r.skip(3 * 2); // poppy canvas
        let poppies = field(&mut r, 650, true);
        r.skip(3 * 2); // daisy canvas
        let daisies = field(&mut r, 940, true);
        Self {
            strokes: s,
            flushes: [f0, f1, f2],
            lit,
            heads,
            sprays,
            crown,
            fields: [(grass, 0.09), (poppies, 0.135), (daisies, 0.12)],
            seed_end: r.0,
        }
    }
}

/// js/ridge.js `stone`: a weathered block with chipped corners, darker feet and (optionally) lichen on the lip.
fn stone(r: &mut Roll, s: &mut Strokes, at: DVec3, size: DVec3, angle: f64, tilt: f64, moss: bool) {
    let palette = [0xbaa787, 0xcbb692, 0xc1b59b, 0xada58e, 0xc3ae91];
    let col = hex3(palette[r.roll(0.0, 5.0).floor() as usize]);
    let green = hex3(0x888439);
    let outline = [(-0.43, -0.5), (-0.5, -0.41), (-0.5, 0.41), (-0.4, 0.5), (0.42, 0.5), (0.5, 0.39), (0.5, -0.43), (0.4, -0.5)];
    let (w, h, d) = (size.x, size.y, size.z);
    let start = s.len();
    for (level, k) in [(-0.5, 0.9), (-0.39, 1.0), (0.41, 1.0), (0.5, 0.93)] {
        for (u, v) in outline {
            let a = w * (u * k + r.roll(-0.04, 0.04));
            let b = d * (v * k + r.roll(-0.04, 0.04));
            let c = h * (level + r.roll(-0.046, 0.046));
            let dx = a * tilt.cos() - c * tilt.sin();
            let p = DVec3::new(
                at.x + dx * angle.cos() + b * angle.sin(),
                at.y + c * tilt.cos() + a * tilt.sin(),
                at.z + b * angle.cos() - dx * angle.sin(),
            );
            let color = if moss && level > r.roll(0.15, 0.49) { green } else { col };
            let kk = r.roll(0.89, 1.04) * (0.93 + 0.18 * level);
            s.vertex(p, color, kk);
        }
    }
    for j in 0..24 {
        let a = start + j;
        let b = start + 8 * (j / 8) + (j + 1) % 8;
        s.quad(a, b, b + 8, a + 8);
    }
    for j in 1..7 {
        s.idx.extend_from_slice(&[start, start + j + 1, start + j, start + 24, start + 24 + j, start + 25 + j]);
    }
}

/// js/ridge.js `seedHead`: tube stem, nine leaves (strokes), core, and the seeds' parameters.
#[allow(clippy::too_many_arguments)]
fn seed_head(r: &mut Roll, s: &mut Strokes, lit: &mut Lit, x: f64, z: f64, height: f64, lean: f64, radius: f64) -> Head {
    let root = DVec3::new(x, floor(x, z) - 0.09, z);
    let centre = root + DVec3::new(lean, height, 0.07);
    let stalk = CatmullRom::new(vec![
        root,
        root + DVec3::new(-lean * 0.24, height * 0.34, 0.12),
        centre + DVec3::new(-lean * 0.26, -height * 0.3, -0.12),
        centre,
    ]);
    tube(lit, &stalk, 18, 0.038 * height / 3.0, 7, hex3(0x92a343));
    for j in 0..9 {
        let a = j as f64 * 2.4;
        let l = r.roll(0.45, 1.1);
        let point = stalk.point(0.06 + j as f64 * 0.02);
        let green = hex3(if j % 2 == 1 { 0x778f34 } else { 0x99a943 });
        for k in 0..=10 {
            let u = k as f64 / 10.0;
            let w = 0.155 * (PI * u).sin() * if k % 2 == 1 { 0.67 } else { 1.0 };
            for side in -1..=1 {
                let sd = side as f64;
                let id = s.vertex(
                    DVec3::new(
                        point.x + u * l * a.cos() + sd * w * a.sin(),
                        point.y + l * (1.9 * u - 1.65 * u * u) + sd.abs() * w * 0.36,
                        point.z + u * l * a.sin() - sd * w * a.cos(),
                    ),
                    green,
                    0.62 + 0.42 * u,
                );
                if k > 0 && side != -1 {
                    s.quad(id - 4, id - 3, id, id - 1);
                }
            }
        }
    }
    sphere(lit, centre, 0.19 * radius, hex3(0xce8033));
    let seeds = (0..SEEDS)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f64 + 0.5) / SEEDS as f64;
            let rr = (1.0 - y * y).sqrt();
            let a = i as f64 * 2.4;
            let dir = DVec3::new(rr * a.cos(), y, rr * a.sin());
            let length = radius * r.roll(0.87, 1.08);
            let delay = r.roll(0.02, 1.58);
            let phase = r.roll(0.0, PI * 2.0);
            let speed = r.roll(0.64, 1.72);
            Seed { dir, length, delay, phase, speed, tint: 0.94 + 0.23 * y }
        })
        .collect();
    Head { centre, radius, seeds }
}

/// js/ridge.js `oak`: a wind-bent oak of fluted bark sweeps; the last forks' tips become leaf sprays.
fn oak(r: &mut Roll, s: &mut Strokes, sprays: &mut Vec<(DVec3, f64, f64)>, x: f64, z: f64, sc: f64) {
    let h = floor(x, z) - 0.23;
    let point = |u: f64, y: f64, v: f64| DVec3::new(x + sc * u, h + sc * y, z + sc * v);
    let limb = |r: &mut Roll, s: &mut Strokes, controls: Vec<DVec3>, radius: f64, end: f64| {
        let steps = controls.len() * 3;
        let curve = CatmullRom::new(controls);
        let (normals, binormals) = curve.frenet_frames(steps);
        let start = s.len();
        let flutes: Vec<f64> = (0..11).map(|_| r.roll(0.78, 1.16)).collect();
        for i in 0..=steps {
            let p = curve.point_at(i as f64 / steps as f64);
            let rad = sc * (end + (radius - end) * (1.0 - i as f64 / steps as f64).powf(1.45));
            for j in 0..11u32 {
                let a = (j as f64 * 2.0 * PI) / 11.0 + i as f64 * 0.059;
                let fl = flutes[j as usize];
                let v = p + normals[i] * (rad * a.cos() * fl) + binormals[i] * (rad * a.sin() * fl);
                let n = s.vertex(v, hex3(if j % 3 != 0 { 0x775239 } else { 0x503d32 }), fl * r.roll(0.89, 1.18));
                if i > 0 {
                    let b = start + i as u32 * 11 + (j + 1) % 11;
                    s.quad(n - 11, b - 11, b, n);
                }
            }
        }
    };
    limb(
        r,
        s,
        vec![point(0.0, 0.0, 0.0), point(0.35, 1.5, 0.0), point(0.16, 2.65, 0.23), point(1.27, 4.46, 0.0), point(1.04, 6.9, -0.68)],
        1.08,
        0.15,
    );
    for j in 0..9 {
        let a = j as f64 * 2.4;
        limb(
            r,
            s,
            vec![
                point(0.26, 1.59, 0.0),
                point(0.8 * a.cos(), 0.58, 0.8 * a.sin()),
                point(1.8 * a.cos(), 0.29, 1.8 * a.sin()),
                point(3.0 * a.cos(), -0.23, 3.0 * a.sin()),
            ],
            0.38,
            0.025,
        );
    }
    for j in 0..19 {
        let a = j as f64 * 2.4;
        let l = r.roll(2.3, 4.8);
        let (dx, dz) = (l * a.cos(), l * a.sin());
        let y = 6.37 + j as f64 * 0.15;
        let joint = point(0.86 + dx * 0.73, y - 0.84, dz * 0.67);
        let tip = point(1.52 + dx, y, dz);
        limb(
            r,
            s,
            vec![point(if j < 6 { 0.22 } else { 1.0 }, 2.6 + j as f64 * 0.14, 0.06), point(0.63 + dx * 0.38, y - 1.18, dz * 0.43), joint, tip],
            0.34,
            0.042,
        );
        for _ in 0..3 {
            let ox = r.roll(-1.4, 1.36);
            let oy = r.roll(-0.52, 1.18);
            let oz = r.roll(-1.28, 1.28);
            let to = tip + DVec3::new(ox, oy, oz) * sc;
            limb(r, s, vec![joint, tip.lerp(to, 0.43), to], 0.11, 0.014);
            sprays.push((to, sc, r.roll(0.92, 1.25)));
        }
    }
}

/// js/ridge.js `field`: a seeded spiral of cards over a 15 m disc round (0, -3), clear of the trail.
fn field(r: &mut Roll, total: usize, flowers: bool) -> Vec<Card> {
    let mut out = vec![];
    for j in 0..total {
        let a = j as f64 * 2.4;
        let rr = 15.0 * r.unit().sqrt();
        let x = rr * a.cos();
        let z = rr * a.sin() - 3.0;
        let lane = (x - path(z)).abs();
        if lane < r.roll(0.44, 0.81) && z > -11.0 {
            continue;
        }
        let tuft = 0.48 + 0.24 * (x * 1.42 + z * 0.8).sin() + 0.27 * (x * 0.61 - z * 1.27).sin();
        if flowers && tuft < 0.5 {
            continue;
        }
        let size = r.roll(0.55, 1.22) * (0.6 + 0.64 * tuft);
        let c = if flowers { hex3(0xfff9e9) } else { hex3(0x72a84b).lerp(hex3(0xf5d964), tuft) };
        let shade = 1.0 - 0.41 * (1.0 - smooth(1.0, 5.0, (x + 4.0).hypot(z + 3.0))) * (0.77 + 0.22 * (x * 3.0 + z * 4.0).cos());
        let c = c * (r.roll(0.82, 1.17) * shade);
        let (w, h) = if flowers { (0.36, 0.64) } else { (0.67, 0.45) };
        let yaw = r.roll(-PI, PI);
        out.push(Card { pos: DVec3::new(x, floor(x, z) - 0.046, z), w: size * w, h: size * h, yaw, rx: 0.0, rz: 0.0, color: c });
    }
    out
}

// ------------------------------------------------------------------------------------------------ three.js curves

/// three.js r128 `CatmullRomCurve3` (centripetal, open), with `Curve`'s arc-length tables (200 divisions),
/// `getPointAt` and `computeFrenetFrames`, ported operation for operation so the sweeps keep their shape.
struct CatmullRom {
    pts: Vec<DVec3>,
    lengths: Vec<f64>,
}

impl CatmullRom {
    fn new(pts: Vec<DVec3>) -> Self {
        assert!(pts.len() >= 3);
        let mut c = Self { pts, lengths: vec![] };
        let mut last = c.point(0.0);
        let mut sum = 0.0;
        c.lengths.push(0.0);
        for p in 1..=200 {
            let cur = c.point(p as f64 / 200.0);
            sum += cur.distance(last);
            c.lengths.push(sum);
            last = cur;
        }
        c
    }

    fn point(&self, t: f64) -> DVec3 {
        let pts = &self.pts;
        let l = pts.len();
        let p = (l - 1) as f64 * t;
        let mut ip = p.floor() as usize;
        let mut weight = p - ip as f64;
        if weight == 0.0 && ip == l - 1 {
            ip = l - 2;
            weight = 1.0;
        }
        let p0 = if ip > 0 { pts[ip - 1] } else { pts[0] - pts[1] + pts[0] };
        let p1 = pts[ip];
        let p2 = pts[ip + 1];
        let p3 = if ip + 2 < l { pts[ip + 2] } else { pts[l - 1] - pts[l - 2] + pts[l - 1] };
        let mut dt0 = p0.distance_squared(p1).powf(0.25);
        let mut dt1 = p1.distance_squared(p2).powf(0.25);
        let mut dt2 = p2.distance_squared(p3).powf(0.25);
        if dt1 < 1e-4 {
            dt1 = 1.0;
        }
        if dt0 < 1e-4 {
            dt0 = dt1;
        }
        if dt2 < 1e-4 {
            dt2 = dt1;
        }
        let poly = |x0: f64, x1: f64, x2: f64, x3: f64| {
            let mut t1 = (x1 - x0) / dt0 - (x2 - x0) / (dt0 + dt1) + (x2 - x1) / dt1;
            let mut t2 = (x2 - x1) / dt1 - (x3 - x1) / (dt1 + dt2) + (x3 - x2) / dt2;
            t1 *= dt1;
            t2 *= dt1;
            let (c0, c1, c2, c3) = (x1, t1, -3.0 * x1 + 3.0 * x2 - 2.0 * t1 - t2, 2.0 * x1 - 2.0 * x2 + t1 + t2);
            let w2 = weight * weight;
            let w3 = w2 * weight;
            c0 + c1 * weight + c2 * w2 + c3 * w3
        };
        DVec3::new(poly(p0.x, p1.x, p2.x, p3.x), poly(p0.y, p1.y, p2.y, p3.y), poly(p0.z, p1.z, p2.z, p3.z))
    }

    /// `Curve.getUtoTmapping`.
    fn u_to_t(&self, u: f64) -> f64 {
        let a = &self.lengths;
        let il = a.len() as isize;
        let target = u * a[(il - 1) as usize];
        let (mut low, mut high) = (0isize, il - 1);
        while low <= high {
            let i = low + (high - low) / 2;
            let cmp = a[i as usize] - target;
            if cmp < 0.0 {
                low = i + 1;
            } else if cmp > 0.0 {
                high = i - 1;
            } else {
                high = i;
                break;
            }
        }
        let i = high as usize;
        if a[i] == target {
            return i as f64 / (il - 1) as f64;
        }
        let before = a[i];
        let after = a[i + 1];
        (i as f64 + (target - before) / (after - before)) / (il - 1) as f64
    }

    fn point_at(&self, u: f64) -> DVec3 {
        self.point(self.u_to_t(u))
    }

    /// `Curve.getTangent`: a finite difference, normalised as three.js does (`divideScalar(length || 1)`).
    fn tangent(&self, t: f64) -> DVec3 {
        let t1 = (t - 0.0001).max(0.0);
        let t2 = (t + 0.0001).min(1.0);
        norm(self.point(t2) - self.point(t1))
    }

    /// `Curve.computeFrenetFrames(segments, false)`: (normals, binormals).
    fn frenet_frames(&self, segments: usize) -> (Vec<DVec3>, Vec<DVec3>) {
        let tangents: Vec<DVec3> =
            (0..=segments).map(|i| norm(self.tangent(self.u_to_t(i as f64 / segments as f64)))).collect();
        let t0 = tangents[0];
        let mut min = f64::MAX;
        let mut normal = DVec3::ZERO;
        let (tx, ty, tz) = (t0.x.abs(), t0.y.abs(), t0.z.abs());
        if tx <= min {
            min = tx;
            normal = DVec3::X;
        }
        if ty <= min {
            min = ty;
            normal = DVec3::Y;
        }
        if tz <= min {
            normal = DVec3::Z;
        }
        let vec = norm(t0.cross(normal));
        let mut normals = vec![t0.cross(vec)];
        let mut binormals = vec![t0.cross(normals[0])];
        for i in 1..=segments {
            let mut n = normals[i - 1];
            let v = tangents[i - 1].cross(tangents[i]);
            if v.length() > f64::EPSILON {
                let axis = norm(v);
                let theta = tangents[i - 1].dot(tangents[i]).clamp(-1.0, 1.0).acos();
                n = rotate_axis(n, axis, theta);
            }
            normals.push(n);
            binormals.push(tangents[i].cross(n));
        }
        (normals, binormals)
    }
}

fn norm(v: DVec3) -> DVec3 {
    let l = v.length();
    if l == 0.0 { v } else { v / l }
}

/// `Matrix4.makeRotationAxis(axis, angle)` applied to `v`.
fn rotate_axis(v: DVec3, axis: DVec3, angle: f64) -> DVec3 {
    let (c, s) = (angle.cos(), angle.sin());
    let t = 1.0 - c;
    let (x, y, z) = (axis.x, axis.y, axis.z);
    let (tx, ty) = (t * x, t * y);
    DVec3::new(
        (tx * x + c) * v.x + (tx * y - s * z) * v.y + (tx * z + s * y) * v.z,
        (tx * y + s * z) * v.x + (ty * y + c) * v.y + (ty * z - s * x) * v.z,
        (tx * z - s * y) * v.x + (ty * z + s * x) * v.y + (t * z * z + c) * v.z,
    )
}

/// three.js r128 `TubeGeometry(path, tubular, radius, radial, false)` into `lit`.
fn tube(lit: &mut Lit, path: &CatmullRom, tubular: usize, radius: f64, radial: usize, color: DVec3) {
    let (normals, binormals) = path.frenet_frames(tubular);
    let base = lit.pos.len() as u32;
    for i in 0..=tubular {
        let p = path.point_at(i as f64 / tubular as f64);
        for j in 0..=radial {
            let v = j as f64 / radial as f64 * PI * 2.0;
            let (sin, cos) = (v.sin(), -v.cos());
            let n = norm(normals[i] * cos + binormals[i] * sin);
            lit.nor.push(n.as_vec3().to_array());
            lit.pos.push((p + n * radius).as_vec3().to_array());
            lit.col.push(color.as_vec3().to_array());
        }
    }
    let r1 = radial as u32 + 1;
    for j in 1..=tubular as u32 {
        for i in 1..=radial as u32 {
            let a = base + r1 * (j - 1) + (i - 1);
            let b = base + r1 * j + (i - 1);
            let c = base + r1 * j + i;
            let d = base + r1 * (j - 1) + i;
            lit.idx.extend_from_slice(&[a, b, d, b, c, d]);
        }
    }
}

/// three.js r128 `SphereGeometry(1, 16, 12)`, scaled by `r` at `at`, into `lit`.
fn sphere(lit: &mut Lit, at: DVec3, r: f64, color: DVec3) {
    let (ws, hs) = (16u32, 12u32);
    let base = lit.pos.len() as u32;
    for iy in 0..=hs {
        let v = iy as f64 / hs as f64;
        for ix in 0..=ws {
            let u = ix as f64 / ws as f64;
            let p = DVec3::new(-(u * PI * 2.0).cos() * (v * PI).sin(), (v * PI).cos(), (u * PI * 2.0).sin() * (v * PI).sin());
            lit.nor.push(norm(p).as_vec3().to_array());
            lit.pos.push((at + p * r).as_vec3().to_array());
            lit.col.push(color.as_vec3().to_array());
        }
    }
    let g = |iy: u32, ix: u32| base + iy * (ws + 1) + ix;
    for iy in 0..hs {
        for ix in 0..ws {
            let (a, b, c, d) = (g(iy, ix + 1), g(iy, ix), g(iy + 1, ix), g(iy + 1, ix + 1));
            if iy != 0 {
                lit.idx.extend_from_slice(&[a, b, d]);
            }
            if iy != hs - 1 {
                lit.idx.extend_from_slice(&[b, c, d]);
            }
        }
    }
}

/// three.js `computeVertexNormals` (area-weighted face normals summed per vertex).
fn vertex_normals(pos: &[[f32; 3]], idx: &[u32]) -> Vec<[f32; 3]> {
    let mut acc = vec![DVec3::ZERO; pos.len()];
    let p = |i: u32| Vec3::from_array(pos[i as usize]).as_dvec3();
    for t in idx.chunks_exact(3) {
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        let n = (c - b).cross(a - b);
        for &i in t {
            acc[i as usize] += n;
        }
    }
    acc.into_iter().map(|n| norm(n).as_vec3().to_array()).collect()
}

/// three.js `PlaneGeometry(1, 1, 1, rows)` positions and uvs (uv.y = 1 at the top), translated by `lift` in y.
fn plane(rows: u32, lift: f64) -> (Vec<DVec3>, Vec<[f64; 2]>, Vec<u32>) {
    let (mut p, mut uv, mut idx) = (vec![], vec![], vec![]);
    for iy in 0..=rows {
        for ix in 0..=1 {
            p.push(DVec3::new(ix as f64 - 0.5, 0.5 - iy as f64 / rows as f64 + lift, 0.0));
            uv.push([ix as f64, 1.0 - iy as f64 / rows as f64]);
        }
    }
    for iy in 0..rows {
        let (a, b, c, d) = (2 * iy, 2 * (iy + 1), 1 + 2 * (iy + 1), 1 + 2 * iy);
        idx.extend_from_slice(&[a, b, d, b, c, d]);
    }
    (p, uv, idx)
}

// ------------------------------------------------------------------------------------------------ meshes

impl Layout {
    /// Strokes (grain on, vertex alpha 1) plus the lit stems and cores (grain off, alpha 0), with normals.
    fn stroke_mesh(&self) -> Mesh {
        let s = &self.strokes;
        let mut pos = s.pos.clone();
        let mut nor = vertex_normals(&s.pos, &s.idx);
        let mut col: Vec<[f32; 4]> = s.col.iter().map(|c| [c[0], c[1], c[2], 1.0]).collect();
        let mut idx = s.idx.clone();
        let base = pos.len() as u32;
        pos.extend_from_slice(&self.lit.pos);
        nor.extend_from_slice(&self.lit.nor);
        col.extend(self.lit.col.iter().map(|c| [c[0], c[1], c[2], 0.0]));
        idx.extend(self.lit.idx.iter().map(|i| i + base));
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
            .with_inserted_indices(Indices::U32(idx))
    }

    /// Ground cover: every field's cards in one mesh. Per vertex: POSITION (hill-local, at rest), UV_0 (texture,
    /// flipped as three.js uploaded canvases), TANGENT (card root x, z, breeze, prefix fraction), COLOR (display
    /// colour, texture layer). See `shaders/ridge_meadow.wgsl`.
    fn cover_mesh(&self) -> Mesh {
        let (cp, cuv, cidx) = plane(2, 0.5);
        let (mut pos, mut uv, mut tan, mut col, mut idx) = (vec![], vec![], vec![], vec![], vec![]);
        for (layer, (cards, breeze)) in self.fields.iter().enumerate() {
            let n = cards.len() as f64;
            for (i, c) in cards.iter().enumerate() {
                let m = c.matrix();
                let base = pos.len() as u32;
                let frac = (i as f64 + 1.0) / n;
                for (p, u) in cp.iter().zip(&cuv) {
                    pos.push(m.transform_point3(*p).as_vec3().to_array());
                    uv.push([u[0] as f32, 1.0 - u[1] as f32]);
                    tan.push([c.pos.x as f32, c.pos.z as f32, *breeze as f32, frac as f32]);
                    col.push([c.color.x as f32, c.color.y as f32, c.color.z as f32, layer as f32]);
                }
                idx.extend(cidx.iter().map(|i| base + i));
            }
        }
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
            .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, tan)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
            .with_inserted_indices(Indices::U32(idx))
    }

    /// Oak crowns as foliage for a swaying paint material: root = card centre (hill-local, as the prototype's
    /// wind phase used), flex = breeze * uv.y^2. One mesh for all three oaks (one draw).
    fn crown_mesh(&self) -> Mesh {
        let (cp, cuv, cidx) = plane(1, 0.0);
        let mut f = Foliage::new(64.0);
        for c in &self.crown {
            let m = c.matrix();
            let normal = m.transform_vector3(DVec3::Z).normalize().as_vec3();
            let color = Color::srgb(c.color.x as f32, c.color.y as f32, c.color.z as f32).to_linear();
            let root = c.pos.xz().as_vec2();
            let chunk = f.chunk_at(root);
            let ids: Vec<u32> = cp
                .iter()
                .zip(&cuv)
                .map(|(p, u)| {
                    let flex = CROWN_BREEZE * u[1] * u[1];
                    chunk.vert(
                        m.transform_point3(*p).as_vec3(),
                        normal,
                        color,
                        Vec2::new(u[0] as f32, 1.0 - u[1] as f32),
                        root,
                        flex as f32,
                        0.0,
                    )
                })
                .collect();
            for t in cidx.chunks_exact(3) {
                chunk.tri(ids[t[0] as usize], ids[t[1] as usize], ids[t[2] as usize]);
            }
            chunk.count();
        }
        let chunks = f.into_meshes();
        merge_meshes(&chunks.iter().map(|m| MergePart::new(m, Transform::IDENTITY, Color::WHITE)).collect::<Vec<_>>())
    }

    /// js/ridge.js `shadeMass`: an icosahedron per leaf spray, scaled (1.04, 0.79, 1.08) x the oak's scale, that
    /// only the shadow map sees.
    fn shade_mass(&self) -> Mesh {
        let t = (1.0 + 5f32.sqrt()) / 2.0;
        let v: Vec<[f32; 3]> = [
            [-1.0, t, 0.0], [1.0, t, 0.0], [-1.0, -t, 0.0], [1.0, -t, 0.0], [0.0, -1.0, t], [0.0, 1.0, t],
            [0.0, -1.0, -t], [0.0, 1.0, -t], [t, 0.0, -1.0], [t, 0.0, 1.0], [-t, 0.0, -1.0], [-t, 0.0, 1.0],
        ]
        .map(|p| Vec3::from_array(p).normalize().to_array())
        .to_vec();
        let idx: Vec<u32> = vec![
            0, 11, 5, 0, 5, 1, 0, 1, 7, 0, 7, 10, 0, 10, 11, 1, 5, 9, 5, 11, 4, 11, 10, 2, 10, 7, 6, 7, 1, 8, 3, 9, 4, 3,
            4, 2, 3, 2, 6, 3, 6, 8, 3, 8, 9, 4, 9, 5, 2, 4, 11, 6, 2, 10, 8, 6, 7, 9, 8, 1,
        ];
        let ico = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, v.clone())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, v)
            .with_inserted_indices(Indices::U32(idx));
        let parts: Vec<MergePart> = self
            .sprays
            .iter()
            .map(|&(p, s, _)| {
                let s = s as f32;
                MergePart::new(
                    &ico,
                    Transform::from_translation(p.as_vec3()).with_scale(Vec3::new(s * 1.04, s * 0.79, s * 1.08)),
                    Color::WHITE,
                )
            })
            .collect();
        merge_meshes(&parts)
    }

    /// Silk threads (`tips = false`) or parachutes (`tips = true`) of all heads at rest. Per vertex: POSITION
    /// (the piece's own geometry), NORMAL (the seed's direction), UV_0, UV_1 (length, delay), TANGENT (head centre,
    /// radius), COLOR (phase, speed, tint, -). `shaders/ridge_silk.wgsl` places and scatters each seed.
    fn silk_mesh(&self, tips: bool) -> Mesh {
        let (gp, guv, gidx) = if tips { silk_geometry() } else { thread_geometry() };
        let (mut pos, mut nor, mut uv, mut uv1, mut tan, mut col, mut idx) = (vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
        for h in &self.heads {
            for s in &h.seeds {
                let base = pos.len() as u32;
                for (p, u) in gp.iter().zip(&guv) {
                    pos.push(*p);
                    nor.push(s.dir.as_vec3().to_array());
                    uv.push(*u);
                    uv1.push([s.length as f32, s.delay as f32]);
                    tan.push([h.centre.x as f32, h.centre.y as f32, h.centre.z as f32, h.radius as f32]);
                    col.push([s.phase as f32, s.speed as f32, s.tint as f32, 0.0]);
                }
                idx.extend(gidx.iter().map(|i| base + i));
            }
        }
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, uv1)
            .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, tan)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
            .with_inserted_indices(Indices::U32(idx))
    }

    /// Bounds of the silks wherever they drift (hill-local): the heads plus the farthest a seed flies.
    fn silk_bounds(&self) -> Aabb {
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for h in &self.heads {
            let c = h.centre.as_vec3();
            let r = h.radius as f32 * 3.2;
            lo = lo.min(c - Vec3::splat(r));
            hi = hi.max(c + Vec3::splat(r));
        }
        // fly <= 4.15 s: x += 4.15 * 1.72 * 1.62 + 1.6, y += 4.15 * 0.82 + 1.6, z += 4.15 * (-1.85) - 1.
        Aabb::from_min_max(lo - Vec3::new(1.6, 1.0, 9.0), hi + Vec3::new(13.2, 5.0, 1.0))
    }
}

/// js/ridge.js `silk`: `PlaneGeometry(0.235, 0.235, 4, 4).rotateX(-PI/2)`, each vertex lifted to the parachute
/// `y = 0.27 + 2.8 (x^2 + z^2)`.
fn silk_geometry() -> (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>) {
    let (n, size) = (4u32, 0.235f64);
    let (mut p, mut uv, mut idx) = (vec![], vec![], vec![]);
    for iy in 0..=n {
        let y = iy as f64 * size / n as f64 - size / 2.0;
        for ix in 0..=n {
            let x = ix as f64 * size / n as f64 - size / 2.0;
            // (x, -y, 0) rotated by -PI/2 about x: (x, 0, y).
            let z = y;
            p.push([x as f32, (0.27 + 2.8 * (x * x + z * z)) as f32, z as f32]);
            // three.js uv (ix/4, 1 - iy/4), flipped for a top-left image origin.
            uv.push([ix as f32 / n as f32, iy as f32 / n as f32]);
        }
    }
    for iy in 0..n {
        for ix in 0..n {
            let a = ix + (n + 1) * iy;
            let b = ix + (n + 1) * (iy + 1);
            let c = ix + 1 + (n + 1) * (iy + 1);
            let d = ix + 1 + (n + 1) * iy;
            idx.extend_from_slice(&[a, b, d, b, c, d]);
        }
    }
    (p, uv, idx)
}

/// js/ridge.js `thread`: `CylinderGeometry(0.003, 0.005, 0.28, 4).translate(0, 0.14, 0)` (torso and caps).
fn thread_geometry() -> (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>) {
    let (top, bottom, height, radial) = (0.003f64, 0.005f64, 0.28f64, 4u32);
    let half = height / 2.0;
    let (mut p, mut idx) = (vec![], vec![]);
    let push = |p: &mut Vec<[f32; 3]>, x: f64, y: f64, z: f64| p.push([x as f32, (y + 0.14) as f32, z as f32]);
    for y in 0..=1 {
        let v = y as f64;
        let r = v * (bottom - top) + top;
        for x in 0..=radial {
            let theta = x as f64 / radial as f64 * PI * 2.0;
            push(&mut p, r * theta.sin(), -v * height + half, r * theta.cos());
        }
    }
    for x in 0..radial {
        let (a, b, c, d) = (x, radial + 1 + x, radial + 1 + x + 1, x + 1);
        idx.extend_from_slice(&[a, b, d, b, c, d]);
    }
    for top_cap in [true, false] {
        let r = if top_cap { top } else { bottom };
        let sign = if top_cap { 1.0 } else { -1.0 };
        let centre = p.len() as u32;
        for _ in 0..radial {
            push(&mut p, 0.0, half * sign, 0.0);
        }
        let ring = p.len() as u32;
        for x in 0..=radial {
            let theta = x as f64 / radial as f64 * PI * 2.0;
            push(&mut p, r * theta.sin(), half * sign, r * theta.cos());
        }
        for x in 0..radial {
            let (c, i) = (centre + x, ring + x);
            if top_cap {
                idx.extend_from_slice(&[i, i + 1, c]);
            } else {
                idx.extend_from_slice(&[i + 1, i, c]);
            }
        }
    }
    let uv = vec![[0.5, 0.5]; p.len()];
    (p, uv, idx)
}

/// Tide hook: spheres that block "open sky" (js/ridge.js pushed the merged strokes into `skyBlockers`): the oak
/// crowns' leaf sprays and the seed heads, in world space.
pub fn sky_blockers() -> Vec<(Vec3, f32)> {
    let l = Layout::build();
    let o = origin();
    l.sprays
        .iter()
        .map(|&(p, s, _)| (o + p.as_vec3(), (s * 1.45) as f32))
        .chain(l.heads.iter().map(|h| (o + h.centre.as_vec3(), h.radius as f32)))
        .collect()
}

// ------------------------------------------------------------------------------------------------ materials

/// sRGB-encoded components (the space three.js r128 lit in).
fn enc(c: Color) -> Vec3 {
    let s = c.to_srgba();
    Vec3::new(s.red, s.green, s.blue)
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct StrokeLight {
    sky: Vec4,
    ground: Vec4,
    sun: Vec4,
}

impl From<&PaintSky> for StrokeLight {
    fn from(s: &PaintSky) -> Self {
        Self {
            sky: (enc(s.sky) * s.hemi_intensity).extend(0.0),
            ground: (enc(s.ground) * s.hemi_intensity).extend(0.0),
            sun: (enc(s.sun) * s.sun_intensity).extend(0.0),
        }
    }
}

/// js/ridge.js `pigment`: double-sided Lambert with vertex colours and the triplanar brush grain
/// (`diffuse *= clamp(1.09 + 1.06 (g - 0.71), 0.76, 1.29)`, planes weighted by the screen-space face normal), lit
/// by [`PaintSky`] and the sun like the paint material's Lambert. Vertex alpha 0 turns the grain off.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct StrokeMaterial {
    #[uniform(0)]
    light: StrokeLight,
    #[texture(1)]
    #[sampler(2)]
    grain: Handle<Image>,
}

impl Material for StrokeMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/ridge_stroke.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/ridge_stroke.wgsl".into()
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct MeadowParams {
    /// x = strike time (shader clock), yz = gust centre (hill-local xz).
    gust: Vec4,
    /// xy = hill origin (world xz), z, w = thinning range (m from the trailhead).
    hill: Vec4,
}

/// js/ridge.js `windMaterial` for the ground cover: unlit premultiplied cut-out cards (texture array: grass,
/// poppy, daisy), the ridge wind, the gust ring after a strike and the distance thinning, all in the vertex shader.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct MeadowMaterial {
    #[uniform(0)]
    params: MeadowParams,
    #[texture(1, dimension = "2d_array")]
    #[sampler(2)]
    cards: Handle<Image>,
}

impl Material for MeadowMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/ridge_meadow.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/ridge_meadow.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Mask(0.43)
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct SilkParams {
    /// Display colour, opacity.
    color: Vec4,
    /// x = strike time (shader clock), y = 1 to use the fluff texture.
    mode: Vec4,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SilkKey {
    double_sided: bool,
}

impl From<&SilkMaterial> for SilkKey {
    fn from(m: &SilkMaterial) -> Self {
        Self { double_sided: m.double_sided }
    }
}

/// js/ridge.js `sail` (tips: basic + fluff, opacity 0.76, double-sided, transparent) and `straw` (threads:
/// basic 0xffdda0), with `scatter` moved into the vertex shader.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
#[bind_group_data(SilkKey)]
pub struct SilkMaterial {
    #[uniform(0)]
    params: SilkParams,
    #[texture(1)]
    #[sampler(2)]
    fluff: Handle<Image>,
    alpha: AlphaMode,
    double_sided: bool,
}

impl Material for SilkMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/ridge_silk.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/ridge_silk.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        self.alpha
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = if key.bind_group_data.double_sided { None } else { Some(Face::Back) };
        Ok(())
    }
}

// ------------------------------------------------------------------------------------------------ spawning

/// The hill group: every ridge mesh is its child, in hill-local coordinates. Hidden beyond 65 m.
#[derive(Component)]
pub struct RidgeRoot;

/// The ground cover entity: hidden where the prototype's density is zero (39 m and beyond).
#[derive(Component)]
pub struct RidgeCover;

/// Render layer seen only by the sun's shadow map (the crowns' shadow volumes): eye cameras stay on layer 0.
pub const SHADE_LAYER: usize = 7;

/// Let the sun's shadow map see [`SHADE_LAYER`] as well as the default layer (it lights everything regardless).
fn sun_sees_shade_layer(mut commands: Commands, suns: Query<(Entity, Option<&RenderLayers>), With<super::sky::Sun>>) {
    for (e, layers) in &suns {
        let have = layers.cloned().unwrap_or_default();
        if !have.intersects(&RenderLayers::layer(SHADE_LAYER)) {
            commands.entity(e).insert(have.with(SHADE_LAYER));
        }
    }
}

/// A seed head's aim target (js/ridge.js invisible `target` sphere): a static sensor, so a cast stops on it.
#[derive(Component, Clone, Copy, Debug)]
pub struct SeedHead(pub usize);

#[derive(Resource)]
struct RidgeState {
    heads: Vec<(Vec3, f32)>,
    meadow: Handle<MeadowMaterial>,
    silks: [Handle<SilkMaterial>; 2],
    strokes: Handle<StrokeMaterial>,
    /// Single textures waiting for their mip chain.
    pending: Vec<Handle<Image>>,
    /// Card layers (grass, poppy, daisy) and the array image they become.
    layers: Vec<Handle<Image>>,
    cards: Handle<Image>,
    cards_done: bool,
    /// `GardenWake::at` already looked at, and the last strike (game clock).
    seen: f32,
    struck: f32,
}

/// Load a painted texture as stored (display values, like three.js canvas uploads: filtered without sRGB decode).
fn load_raw(assets: &AssetServer, path: &'static str, repeat: bool) -> Handle<Image> {
    assets
        .load_builder()
        .with_settings(move |s: &mut ImageLoaderSettings| {
            let mode = if repeat { ImageAddressMode::Repeat } else { ImageAddressMode::ClampToEdge };
            s.is_srgb = false;
            s.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                address_mode_u: mode,
                address_mode_v: mode,
                mag_filter: ImageFilterMode::Linear,
                min_filter: ImageFilterMode::Linear,
                mipmap_filter: ImageFilterMode::Linear,
                anisotropy_clamp: 4,
                ..default()
            });
        })
        .load(path)
}

pub fn spawn(ctx: &mut WorldCtx) {
    let layout = Layout::build();
    let strokes = ctx.meshes.add(layout.stroke_mesh());
    let cover = ctx.meshes.add(layout.cover_mesh());
    let threads = ctx.meshes.add(layout.silk_mesh(false));
    let tips = ctx.meshes.add(layout.silk_mesh(true));
    let crowns = ctx.meshes.add(layout.crown_mesh());
    let silk_bounds = layout.silk_bounds();
    let shade = ctx.meshes.add(layout.shade_mass());
    let shade_mat = ctx.mats.unlit.clone();
    let leaves = ctx.textures.load(&ctx.assets, "textures/ridge_leaves.png", false);
    let crown_mat = ctx.paints.add(PaintMaterial::unlit().with_texture(leaves).cutout(0.43).swaying(CROWN_SWAY));
    let o = origin();
    let heads: Vec<(Vec3, f32)> = layout.heads.iter().map(|h| (h.centre.as_vec3(), h.radius as f32)).collect();
    let triangles = layout.strokes.idx.len() / 3 + layout.lit.idx.len() / 3;
    crate::event!(
        "ridge layout: {} stroke tris, {} crown cards, cover {}+{}+{}, seed {}",
        triangles,
        layout.crown.len(),
        layout.fields[0].0.len(),
        layout.fields[1].0.len(),
        layout.fields[2].0.len(),
        layout.seed_end
    );

    ctx.commands.queue(move |world: &mut World| {
        let assets = world.resource::<AssetServer>().clone();
        let grain = load_raw(&assets, "textures/ridge_grain.png", true);
        let fluff = load_raw(&assets, "textures/ridge_fluff.png", false);
        let layers =
            ["textures/ridge_grass.png", "textures/ridge_poppy.png", "textures/ridge_daisy.png"].map(|p| load_raw(&assets, p, false));
        let cards = world.resource::<Assets<Image>>().reserve_handle();
        let light = StrokeLight::from(world.resource::<PaintSky>());
        let stroke_mat = world.resource_mut::<Assets<StrokeMaterial>>().add(StrokeMaterial { light, grain: grain.clone() });
        let meadow = world.resource_mut::<Assets<MeadowMaterial>>().add(MeadowMaterial {
            params: MeadowParams {
                gust: Vec4::new(-30.0, 0.0, 0.0, 0.0),
                hill: Vec4::new(o.x, o.z, COVER_NEAR, COVER_FAR),
            },
            cards: cards.clone(),
        });
        let mut silk_mats = world.resource_mut::<Assets<SilkMaterial>>();
        let thread_mat = silk_mats.add(SilkMaterial {
            params: SilkParams { color: enc(super::hex(0xffdda0)).extend(1.0), mode: Vec4::new(-30.0, 0.0, 0.0, 0.0) },
            fluff: fluff.clone(),
            alpha: AlphaMode::Opaque,
            double_sided: false,
        });
        let tip_mat = silk_mats.add(SilkMaterial {
            params: SilkParams { color: enc(super::hex(0xfff9e4)).extend(0.76), mode: Vec4::new(-30.0, 1.0, 0.0, 0.0) },
            fluff: fluff.clone(),
            alpha: AlphaMode::Blend,
            double_sided: true,
        });

        let root = world.spawn((Name::new("WindseedRidge"), RidgeRoot, Transform::from_translation(o), Visibility::default())).id();
        world.spawn((Name::new("RidgeStrokes"), Mesh3d(strokes), MeshMaterial3d(stroke_mat.clone()), ChildOf(root)));
        world.spawn((
            Name::new("RidgeCover"),
            RidgeCover,
            Mesh3d(cover),
            MeshMaterial3d(meadow.clone()),
            NotShadowCaster,
            NotShadowReceiver,
            Visibility::default(),
            ChildOf(root),
        ));
        for (name, mesh, mat) in [("RidgeSilkThreads", threads, thread_mat.clone()), ("RidgeSilkTips", tips, tip_mat.clone())] {
            world.spawn((
                Name::new(name),
                Mesh3d(mesh),
                MeshMaterial3d(mat),
                silk_bounds,
                NoAutoAabb,
                NotShadowCaster,
                NotShadowReceiver,
                ChildOf(root),
            ));
        }
        world.spawn((Name::new("RidgeCrowns"), Mesh3d(crowns), MeshMaterial3d(crown_mat), ChildOf(root)));
        world.spawn((
            Name::new("RidgeCrownShade"),
            Mesh3d(shade),
            MeshMaterial3d(shade_mat),
            RenderLayers::layer(SHADE_LAYER),
            NotShadowReceiver,
            ChildOf(root),
        ));
        for (i, (c, r)) in heads.iter().enumerate() {
            world.spawn((
                Name::new("SeedHead"),
                SeedHead(i),
                Transform::from_translation(o + *c),
                RigidBody::Static,
                Collider::sphere(r * 0.93),
                Sensor,
            ));
        }
        world.insert_resource(RidgeState {
            heads,
            meadow,
            silks: [thread_mat, tip_mat],
            strokes: stroke_mat,
            pending: vec![grain, fluff],
            layers: layers.to_vec(),
            cards,
            cards_done: false,
            seen: f32::NEG_INFINITY,
            struck: -30.0,
        });
    });
}

// ------------------------------------------------------------------------------------------------ systems

/// Mip chains for the raw-loaded textures, and the card texture array once its three layers have loaded.
fn finish_textures(state: Option<ResMut<RidgeState>>, mut images: ResMut<Assets<Image>>) {
    let Some(mut st) = state else { return };
    if st.pending.is_empty() && st.cards_done {
        return;
    }
    st.pending.retain(|h| {
        let Some(img) = images.get(h) else { return true };
        if img.texture_descriptor.mip_level_count == 1
            && let Some(m) = with_mipmaps(img)
        {
            let _ = images.insert(h, m);
        }
        false
    });
    if !st.cards_done && st.layers.iter().all(|h| images.get(h).is_some()) {
        let mipped: Vec<Image> = st.layers.iter().filter_map(|h| with_mipmaps(images.get(h).unwrap())).collect();
        if mipped.len() != st.layers.len() {
            error!("ridge: card textures must be RGBA8");
            st.cards_done = true;
            return;
        }
        let first = &mipped[0];
        let mut data = vec![];
        for m in &mipped {
            data.extend_from_slice(m.data.as_ref().unwrap());
        }
        let mut array = Image::new_uninit(
            Extent3d { width: first.width(), height: first.height(), depth_or_array_layers: mipped.len() as u32 },
            TextureDimension::D2,
            first.texture_descriptor.format,
            RenderAssetUsages::RENDER_WORLD,
        );
        array.data = Some(data);
        array.texture_descriptor.mip_level_count = first.texture_descriptor.mip_level_count;
        array.sampler = first.sampler.clone();
        array.texture_view_descriptor =
            Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() });
        let id = st.cards.id();
        let _ = images.insert(id, array);
        st.cards_done = true;
    }
}

/// Keep the strokes' light equal to [`PaintSky`] (the Moon Tide warms it).
fn follow_sky(sky: Res<PaintSky>, state: Option<Res<RidgeState>>, mut mats: ResMut<Assets<StrokeMaterial>>) {
    let Some(st) = state else { return };
    if !sky.is_changed() {
        return;
    }
    if let Some(mut m) = mats.get_mut(&st.strokes) {
        m.light = StrokeLight::from(&*sky);
    }
}

/// js/ridge.js `strike`: a cast landing on a seed head sheds the silks of every head and sends a gust ring
/// through the grass from that head. Writes three material uniforms once per strike; nothing per frame.
fn strike_seed_heads(
    wake: Res<GardenWake>,
    time: Res<Time>,
    state: Option<ResMut<RidgeState>>,
    mut meadows: ResMut<Assets<MeadowMaterial>>,
    mut silks: ResMut<Assets<SilkMaterial>>,
) {
    let Some(mut st) = state else { return };
    if !wake.is_changed() || wake.at <= st.seen {
        return;
    }
    st.seen = wake.at;
    if wake.at - st.struck < STRIKE_REST {
        return;
    }
    let local = wake.point - origin();
    let Some(&(centre, _)) = st.heads.iter().find(|(c, r)| local.distance(*c) <= r + STRIKE_REACH) else { return };
    st.struck = wake.at;
    // The shaders run on `globals.time` (Time::elapsed_secs_wrapped).
    let t = time.elapsed_secs_wrapped() - (time.elapsed_secs() - wake.at);
    if let Some(mut m) = meadows.get_mut(&st.meadow) {
        m.params.gust = Vec4::new(t, centre.x, centre.z, 0.0);
    }
    for h in &st.silks {
        if let Some(mut m) = silks.get_mut(h) {
            m.params.mode.x = t;
        }
    }
    crate::event!("ridge: seed head struck at {:.2} {:.2} {:.2}", wake.point.x, wake.point.y, wake.point.z);
}

/// Art-review shortcut (F9): land a cast on the tallest seed head, as if a spell hit it, so the shedding and the
/// gust can be checked without casting (the browser harness presses it). Goes through [`GardenWake`] like a cast.
fn review_strike(keys: Res<ButtonInput<KeyCode>>, time: Res<Time>, state: Option<Res<RidgeState>>, mut wake: ResMut<GardenWake>) {
    if keys.just_pressed(KeyCode::F9)
        && let Some(st) = state
    {
        *wake = GardenWake { point: origin() + st.heads[0].0, at: time.elapsed_secs() };
    }
}

/// js/ridge.js `update`: the hill shows within 65 m of the trailhead, its ground cover within 39 m (the shader
/// thins the cards from 16 m). Only writes when a threshold is crossed.
fn ridge_visibility(
    head: Query<&GlobalTransform, With<XrHead>>,
    mut roots: Query<&mut Visibility, (With<RidgeRoot>, Without<RidgeCover>)>,
    mut covers: Query<&mut Visibility, (With<RidgeCover>, Without<RidgeRoot>)>,
) {
    let Some(eye) = head.iter().next().map(|g| g.translation()) else { return };
    let d = (eye.x - RIDGE.x).hypot(eye.z - RIDGE.y);
    let vis = |on: bool| if on { Visibility::Inherited } else { Visibility::Hidden };
    for mut v in &mut roots {
        v.set_if_neq(vis(d < HILL_RANGE));
    }
    for mut v in &mut covers {
        v.set_if_neq(vis(d < COVER_FAR));
    }
}

// ------------------------------------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    /// The prototype's generator state after building the ridge (read from js/ridge.js running with LOWEND).
    #[test]
    fn roll_sequence_matches_prototype() {
        let l = Layout::build();
        assert_eq!(l.seed_end, 1991319537);
        assert_eq!(l.flushes, [7168, 7168 + 1485, 7168 + 1485 + 31350]);
        assert_eq!(l.crown.len(), 2052);
        assert_eq!([l.fields[0].0.len(), l.fields[1].0.len(), l.fields[2].0.len()], [14913, 326, 419]);
    }

    /// `RIDGE_DUMP=path cargo test -p runerings ridge_dump`: write the layout for comparison with the prototype.
    #[test]
    fn ridge_dump() {
        let Ok(path) = std::env::var("RIDGE_DUMP") else { return };
        let l = Layout::build();
        let f = |v: &[f32]| v.iter().map(|x| format!("{x}")).collect::<Vec<_>>().join(",");
        let flat3 = |v: &[[f32; 3]]| f(&v.iter().flatten().copied().collect::<Vec<_>>());
        let mats = |cards: &[Card]| {
            f(&cards.iter().flat_map(|c| c.matrix().as_mat4().to_cols_array()).collect::<Vec<_>>())
        };
        let cols = |cards: &[Card]| f(&cards.iter().flat_map(|c| c.color.as_vec3().to_array()).collect::<Vec<_>>());
        let heads = l
            .heads
            .iter()
            .map(|h| {
                let seeds: Vec<f32> = h
                    .seeds
                    .iter()
                    .flat_map(|s| [s.dir.x, s.dir.y, s.dir.z, s.length, s.delay, s.phase, s.speed].map(|x| x as f32))
                    .collect();
                format!("{{\"centre\":[{}],\"radius\":{},\"seeds\":[{}]}}", f(&h.centre.as_vec3().to_array()), h.radius, f(&seeds))
            })
            .collect::<Vec<_>>()
            .join(",");
        let json = format!(
            "{{\"verts\":[{}],\"hues\":[{}],\"indices\":[{}],\"flushes\":[{}],\"lit\":[{}],\"heads\":[{}],\"crown\":{{\"m\":[{}],\"c\":[{}]}},\"fields\":[{}]}}",
            flat3(&l.strokes.pos),
            flat3(&l.strokes.col),
            l.strokes.idx.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(","),
            l.flushes.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(","),
            flat3(&l.lit.pos),
            heads,
            mats(&l.crown),
            cols(&l.crown),
            l.fields.iter().map(|(c, _)| format!("{{\"m\":[{}],\"c\":[{}]}}", mats(c), cols(c))).collect::<Vec<_>>().join(","),
        );
        std::fs::write(path, json).unwrap();
    }
}
