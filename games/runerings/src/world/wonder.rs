//! Wonders: the floating gardens with their windmills and towers, lantern koi with spark trails, moths on the
//! causeway verges and the blossoms that bloom under walking feet. Source: js/wonder.js (all of it).
//!
//! How it is built:
//! - `model()` in wonder.js bakes small primitives into one vertex-coloured geometry with the lighting baked into
//!   the colours; [`Model`] does exactly that here. All 11 islands are merged into one mesh (unlit, double sided).
//! - Everything that moves is a [`Swarm`] (forge::scenery::swarm): one baked mesh per kind whose copies follow
//!   their paths in a vertex shader (`assets/shaders/wonder_*.wgsl`), ported from the JS per-frame functions:
//!   rotors (`rotation.z = -t*0.74 + i`), koi (`swim`), koi sparks (the `motes` of `swim`), moths (`flutterBy`).
//!   No CPU work per copy per frame.
//! - Walking blossoms (`walk`): the CPU only notices steps (as wonder.js did) and writes the two new footprints
//!   into the blossom material's live slots; growth, rise, spin and fade run in the shader.
//! - Whole swarms are hidden when nothing in them can be seen (koi beyond 32 m of every school, moths beyond 16 m
//!   of every home, no live footprint): no draw at all, as three.js skipped them (`count = 0`).
//!
//! Draws per eye: islands 1, rotors 1, koi 1, sparks 1, moths 1 (+ blossoms 1 while walking). No shadows (three.js
//! cast none from this file).

use super::{LanternLights, WorldCtx, glades, height, hex};
use super::ornament::{cylinder, octahedron, sphere, torus};
use crate::fx::rand_range;
use forge::bevy::asset::RenderAssetUsages;
use forge::bevy::light::{NotShadowCaster, NotShadowReceiver};
use forge::bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use forge::bevy::shader::ShaderRef;
use forge::prelude::*;
use forge::scenery::{MergePart, Swarm, SwarmInstance, SwarmMaterial, SwarmMotion, SwarmPlugin, merge_meshes};
use std::f32::consts::{PI, TAU};

const GOLD: u32 = 0xffca61;
const CREAM: u32 = 0xffefbc;
const PLUM: u32 = 0x54305d;
const LEAF: u32 = 0x96a94b;

/// Windmills and hilltop towers (x, z, size): even entries are windmills with a rotor.
pub const ISLANDS: [(f32, f32, f32); 11] = [
    (-19.0, -32.0, 1.41),
    (13.0, -37.0, 0.89),
    (34.0, -9.0, 1.26),
    (28.0, 30.0, 1.69),
    (-18.0, 35.0, 1.54),
    (-38.0, 17.0, 1.21),
    (-40.0, -22.0, 0.84),
    (8.0, -66.0, 1.34),
    (65.0, 15.0, 1.27),
    (-9.0, 67.0, 1.51),
    (-69.0, -14.0, 1.45),
];
/// Where a rotor hangs on its windmill (island space).
const HUB: Vec3 = Vec3::new(0.0, 4.32, 1.72);
/// Footprint pool (wonder.js `prints`).
const PRINTS: usize = 48;
/// Koi per school.
const SCHOOL: usize = 4;
/// Sparks per koi.
const MOTES: usize = 16;

// ------------------------------------------------------------------------------------------------ motions

macro_rules! motion {
    ($name:ident, $path:literal) => {
        #[derive(TypePath, Clone, Debug)]
        pub struct $name;
        impl SwarmMotion for $name {
            fn shader() -> ShaderRef {
                $path.into()
            }
        }
    };
}
motion!(RotorSpin, "shaders/wonder_rotors.wgsl");
motion!(KoiSwim, "shaders/wonder_koi.wgsl");
motion!(KoiSparks, "shaders/wonder_sparks.wgsl");
motion!(MothFlutter, "shaders/wonder_moths.wgsl");
motion!(BlossomBloom, "shaders/wonder_blossoms.wgsl");

pub fn plugin(app: &mut App) {
    app.add_plugins((
        SwarmPlugin::<RotorSpin>::default(),
        SwarmPlugin::<KoiSwim>::default(),
        SwarmPlugin::<KoiSparks>::default(),
        SwarmPlugin::<MothFlutter>::default(),
        SwarmPlugin::<BlossomBloom>::default(),
    ))
    .add_systems(Startup, load_shader_libraries)
    .add_systems(Update, (walk, cull_swarms).chain().run_if(resource_exists::<Wonders>));
}

/// `wonder::koi_path` (shared by the koi and spark shaders) registers its import path once loaded; keep it alive.
#[derive(Resource)]
struct WonderShaderLibraries(#[allow(dead_code)] Handle<Shader>);

fn load_shader_libraries(mut commands: Commands, assets: Res<AssetServer>) {
    commands.insert_resource(WonderShaderLibraries(assets.load("shaders/wonder_koi_path.wgsl")));
}

/// The spawned swarms and the state of the footprint trail.
#[derive(Resource)]
struct Wonders {
    koi: Entity,
    sparks: Entity,
    moths: Entity,
    blossoms: Entity,
    blossom_material: Handle<SwarmMaterial<BlossomBloom>>,
    schools: Vec<Vec2>,
    homes: Vec<Vec2>,
    /// Death time of each footprint on `Time::elapsed_secs`.
    dies: [f32; PRINTS],
    cursor: usize,
    previous: Vec3,
    walking: bool,
}

pub fn spawn(ctx: &mut WorldCtx, _lights: &mut LanternLights) {
    islands(ctx);
    rotors(ctx);
    let (koi, sparks, schools) = koi(ctx);
    let (moths, homes) = moths(ctx);
    let (blossoms, blossom_material) = blossoms(ctx);
    ctx.commands.insert_resource(Wonders {
        koi,
        sparks,
        moths,
        blossoms,
        blossom_material,
        schools,
        homes,
        dies: [f32::NEG_INFINITY; PRINTS],
        cursor: 0,
        previous: Vec3::ZERO,
        walking: false,
    });
}

/// The islands' transforms (wonder.js: `y = surfaceHeight - 0.6`, scale `size`, facing the common).
fn island_transform(x: f32, z: f32, size: f32) -> Transform {
    Transform::from_xyz(x, height(x, z) - 0.6, z).with_rotation(Quat::from_rotation_y((-x).atan2(-z))).with_scale(Vec3::splat(size))
}

/// Spheres that block "open sky" (the Moon Tide cast), for tide.rs: two per island (body, tower) and one per
/// rotor, in world space (centre, radius). three.js pushed the island and rotor meshes into `skyBlockers`.
pub fn sky_blockers() -> Vec<(Vec3, f32)> {
    let mut out = vec![];
    for (i, &(x, z, size)) in ISLANDS.iter().enumerate() {
        let t = island_transform(x, z, size);
        out.push((t.transform_point(Vec3::new(0.0, -0.8, 0.0)), 4.0 * size));
        out.push((t.transform_point(Vec3::new(0.0, 3.8, -0.3)), 3.2 * size));
        if i % 2 == 0 {
            out.push((t.transform_point(HUB), 3.1 * size));
        }
    }
    out
}

// ------------------------------------------------------------------------------------------------ model()

/// wonder.js `model(draw)`: parts baked into one geometry, lighting baked into vertex colours
/// (`light = lit ? 1 : 0.83 + 0.17 n.y - 0.09 n.x`, blue lifted in the shade).
#[derive(Default)]
struct Model {
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
    idx: Vec<u32>,
}

struct Forms {
    ball: Mesh,
    pearl: Mesh,
    post: Mesh,
    brick: Mesh,
    gem: Mesh,
    ring: Mesh,
    cone: Mesh,
    land: Mesh,
}

impl Forms {
    fn new() -> Self {
        Self {
            ball: sphere(12, 8),
            pearl: sphere(8, 5),
            post: cylinder(1.0, 1.0, 1.0, 10, false),
            brick: Cuboid::new(1.0, 1.0, 1.0).mesh().build(),
            gem: octahedron(),
            ring: torus(1.0, 0.065, 6, 32),
            // three.js ConeGeometry(1, 1, 14) is a cylinder with a zero top.
            cone: cylinder(0.0, 1.0, 1.0, 14, false),
            land: cylinder(1.0, 0.26, 1.0, 11, false),
        }
    }
}

fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

impl Model {
    /// `part(geo, color, x, y, z, w, h, d, rz, rx, ry, lit)` (note the rotation argument order of the source).
    #[allow(clippy::too_many_arguments)]
    fn part(&mut self, geo: &Mesh, color: u32, p: Vec3, s: Vec3, rz: f32, rx: f32, ry: f32, lit: bool) {
        let Some(VertexAttributeValues::Float32x3(gp)) = geo.attribute(Mesh::ATTRIBUTE_POSITION) else { return };
        let Some(VertexAttributeValues::Float32x3(gn)) = geo.attribute(Mesh::ATTRIBUTE_NORMAL) else { return };
        let q = Quat::from_euler(EulerRot::YXZ, ry, rx, rz);
        let m = Mat4::from_scale_rotation_translation(s, q, p);
        let c = hex(color).to_srgba();
        let base = self.pos.len() as u32;
        for (v, n) in gp.iter().zip(gn) {
            self.pos.push(m.transform_point3(Vec3::from_array(*v)).to_array());
            let n = q * Vec3::from_array(*n);
            self.nor.push(n.to_array());
            let light = if lit { 1.0 } else { 0.83 + 0.17 * n.y - 0.09 * n.x };
            let rgb = Color::srgb(c.red * light, c.green * light, c.blue * light + (1.0 - light) * 0.24);
            self.col.push(rgb.to_linear().to_f32_array());
        }
        match geo.indices() {
            Some(ix) => self.idx.extend(ix.iter().map(|i| base + i as u32)),
            None => self.idx.extend(base..base + gp.len() as u32),
        }
    }
    /// `part(geo, color, x, y, z, w, h, d)`.
    fn add(&mut self, geo: &Mesh, color: u32, p: Vec3, s: Vec3) {
        self.part(geo, color, p, s, 0.0, 0.0, 0.0, false);
    }
    fn mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.nor)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.col)
            .with_inserted_indices(Indices::U32(self.idx))
    }
}

// ------------------------------------------------------------------------------------------------ islands

/// wonder.js `island(kind)`: kind 0 carries a windmill, kind 1 three towers.
fn island(f: &Forms, kind: usize) -> Mesh {
    let (sin, cos) = (f32::sin, f32::cos);
    let mut m = Model::default();
    m.add(&f.land, 0x736353, v3(0.0, -1.65, 0.0), v3(3.74, 3.3, 3.74));
    for i in 0..15 {
        let fi = i as f32;
        let a = fi * 2.4;
        let s = 0.65 + 0.44 * sin(fi * 47.0);
        let odd = i % 2 == 1;
        m.add(&f.gem, if odd { 0x72548f } else { 0x493763 }, v3(cos(a) * 2.54, -0.88, sin(a) * 2.54), v3(0.91, 1.87 * s, 1.1));
        m.add(&f.pearl, if odd { 0x229892 } else { LEAF }, v3(cos(a) * 2.99, 0.14, sin(a) * 2.99), v3(0.83, 0.47 + 0.19 * s, 0.87));
        if i % 3 == 0 {
            let r = 3.37;
            let drop = 1.6 + s * 2.3;
            m.add(&f.post, GOLD, v3(cos(a) * r, -drop / 2.0, sin(a) * r), v3(0.025, drop, 0.025));
            m.add(&f.gem, CREAM, v3(cos(a) * r, -drop, sin(a) * r), v3(0.23, 0.51, 0.23));
        }
    }
    m.add(&f.pearl, 0x88a14c, v3(0.0, 0.27, 0.0), v3(3.52, 0.59, 3.52));
    m.add(&f.gem, 0xffbb7f, v3(0.0, -3.71, 0.0), v3(0.66, 1.34, 0.66));
    m.part(&f.ring, GOLD, v3(0.0, -3.39, 0.0), Vec3::ONE, 0.0, 1.57, 0.0, false);
    for i in [-1.0f32, 1.0] {
        let x = i * 2.35;
        m.part(&f.post, PLUM, v3(x, 1.5, 0.35), v3(0.16, 2.1, 0.16), -i * 0.14, 0.0, 0.0, false);
        for k in 0..7 {
            let a = k as f32 * 2.4;
            m.add(&f.pearl, [0xadbf54, 0xdabc52, 0x718c38][k % 3], v3(x + 0.68 * cos(a), 2.36 + k as f32 * 0.13, 0.39 + 0.75 * sin(a)), v3(0.94, 0.76, 0.91));
        }
    }
    if kind == 0 {
        m.add(&cylinder(0.83, 1.36, 4.24, 16, false), 0xffddac, v3(0.0, 2.64, -0.49), Vec3::ONE);
        for y in [1.0f32, 3.5, 4.69] {
            let w = 1.39 - y * 0.099;
            m.add(&f.post, PLUM, v3(0.0, y, -0.49), v3(w, 0.16, w));
        }
        m.add(&f.cone, 0xbf562d, v3(0.0, 5.71, -0.49), v3(1.53, 2.29, 1.53));
        m.add(&f.ball, GOLD, v3(0.0, 6.94, -0.49), Vec3::splat(0.19));
        m.add(&f.brick, PLUM, v3(0.0, 1.37, 0.79), v3(0.79, 1.32, 0.13));
        m.add(&f.ball, CREAM, v3(0.0, 1.64, 0.89), v3(0.23, 0.23, 0.06));
        for i in 0..8 {
            let a = i as f32 * PI / 4.0;
            m.add(&f.ball, 0xffad42, v3(1.12 * cos(a), 2.86, 1.12 * sin(a) - 0.49), v3(0.21, 0.34, 0.21));
        }
    } else {
        for i in [-1.0f32, 0.0, 1.0] {
            let x = i * 1.23;
            let y = if i != 0.0 { 2.35 } else { 3.78 };
            let z = if i != 0.0 { 0.12 } else { -0.95 };
            m.add(&f.post, 0xe2bf92, v3(x, y * 0.5 + 0.33, z), v3(0.73, y, 0.73));
            m.add(&f.cone, 0x486570, v3(x, y + 1.35, z), v3(1.12, 2.25, 1.12));
            m.add(&f.gem, GOLD, v3(x, y + 2.67, z), v3(0.15, 0.39, 0.15));
            for j in 0..6 {
                let a = j as f32 * PI / 3.0;
                m.add(&f.ball, CREAM, v3(x + 0.73 * cos(a), y - 0.22, z + 0.73 * sin(a)), v3(0.15, 0.27, 0.15));
            }
        }
    }
    m.mesh()
}

/// All 11 islands in one mesh, unlit vertex colour, double sided, fogged (wonder.js `paint`).
fn islands(ctx: &mut WorldCtx) {
    let f = Forms::new();
    let lands = [island(&f, 0), island(&f, 1)];
    let parts: Vec<MergePart> =
        ISLANDS.iter().enumerate().map(|(i, &(x, z, s))| MergePart::new(&lands[i % 2], island_transform(x, z, s), Color::WHITE)).collect();
    let mesh = ctx.meshes.add(merge_meshes(&parts));
    let mat = ctx.mats.unlit_double.clone();
    ctx.commands.spawn((Name::new("FloatingIslands"), Mesh3d(mesh), MeshMaterial3d(mat), NotShadowCaster, NotShadowReceiver));
}

/// wonder.js `sails`, turning on every windmill (`rotation.z = -t * 0.74 + i`) in the shader.
fn rotors(ctx: &mut WorldCtx) {
    let f = Forms::new();
    let mut m = Model::default();
    for i in 0..4 {
        let a = i as f32 * PI / 2.0;
        let (s, c) = a.sin_cos();
        m.part(&f.brick, PLUM, v3(-s * 1.5, c * 1.5, 0.0), v3(0.11, 3.08, 0.11), a, 0.0, 0.0, false);
        m.part(&f.brick, CREAM, v3(-s * 1.98 + 0.31 * c, c * 1.98 + 0.31 * s, 0.0), v3(0.56, 2.12, 0.067), a, 0.0, 0.0, false);
        m.part(&f.brick, 0xf07770, v3(-s * 2.76 + 0.31 * c, c * 2.76 + 0.31 * s, 0.05), v3(0.57, 0.21, 0.052), a, 0.0, 0.0, false);
    }
    m.add(&f.ball, GOLD, v3(0.0, 0.0, 0.1), Vec3::splat(0.39));
    m.add(&f.ball, CREAM, v3(0.0, 0.0, 0.36), Vec3::splat(0.2));
    let sails = m.mesh();
    let mut swarm = Swarm::new();
    for (k, &(x, z, size)) in ISLANDS.iter().step_by(2).enumerate() {
        let t = island_transform(x, z, size);
        let yaw = (-x).atan2(-z);
        swarm.add(
            &sails,
            SwarmInstance::new(t.translation.extend(size), Vec4::new(yaw, k as f32, 0.0, 0.0)).reach(t.transform_point(HUB), 3.2 * size),
        );
    }
    let mat = ctx.paints_swarm::<RotorSpin>(SwarmMaterial::default().double_sided());
    swarm.spawn(&mut ctx.commands, &mut ctx.meshes, mat, "WindmillRotors");
}

// ------------------------------------------------------------------------------------------------ koi

/// The lantern koi model: the spine bends from the gills to the long tail in the shader.
fn koi_model(f: &Forms) -> Mesh {
    let mut m = Model::default();
    m.add(&sphere(32, 18), 0xffecc2, Vec3::ZERO, v3(0.88, 0.39, 0.364));
    m.add(&f.ball, 0xff8750, v3(-0.65, 0.0, 0.0), v3(0.43, 0.2, 0.16));
    for side in [-1.0f32, 1.0] {
        m.part(&f.ball, 0xff9b60, v3(-1.14, 0.21 * side, 0.0), v3(0.57, 0.163, 0.069), -side * 0.54, 0.0, 0.0, false);
        m.part(&f.ball, 0xffdb87, v3(-1.22, 0.145 * side, 0.0), v3(0.54, 0.09, 0.05), -side * 0.35, 0.0, 0.0, false);
        m.part(&f.ball, 0xff9d64, v3(-0.19, -0.16, 0.42 * side), v3(0.43, 0.057, 0.21), -0.04, side * 0.33, -side * 0.4, false);
        m.add(&f.ball, 0xffc24d, v3(0.53, 0.05, side * 0.29), v3(0.117, 0.123, 0.065));
        m.add(&f.ball, 0x281942, v3(0.54, 0.055, side * 0.325), v3(0.092, 0.103, 0.054));
        m.add(&f.pearl, CREAM, v3(0.574, 0.088, side * 0.37), Vec3::splat(0.029));
        m.part(&f.ball, GOLD, v3(0.84, -0.12, side * 0.154), v3(0.027, 0.024, 0.18), 0.0, side * 0.48, 0.0, false);
    }
    m.part(&f.ball, 0xffbf69, v3(-0.18, 0.34, 0.0), v3(0.39, 0.115, 0.05), 0.25, 0.0, 0.0, false);
    m.mesh()
}

/// A unit quad for sprites (corners in position xy).
fn sprite() -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0f32]])
        .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]))
}

/// Five schools of four koi (one by the common, one per glade), and their spark trails.
fn koi(ctx: &mut WorldCtx) -> (Entity, Entity, Vec<Vec2>) {
    // (x, z, r, y)
    let mut schools = vec![(-10.0f32, 5.0f32, 3.8f32, 3.24f32)];
    for (i, g) in glades().iter().enumerate() {
        // Keep the village school in the clearing in front of the roofs.
        let offset = if i == 2 { 3.4 } else { 0.0 };
        let c = g.centre - g.dir * offset;
        schools.push((c.x, c.y, [6.34, 7.2, 2.86, 5.6][i], [4.6, 6.1, 4.23, 4.6][i]));
    }
    let f = Forms::new();
    let model = koi_model(&f);
    let quad = sprite();
    let (mut fish, mut motes) = (Swarm::new(), Swarm::new());
    for (i, &(x, z, r, y)) in schools.iter().enumerate() {
        for j in 0..SCHOOL {
            let fj = j as f32;
            let size = if j == 0 { 0.53 } else { 0.32 + 0.12 * (fj * 2.0).cos() };
            let a = Vec4::new(x, y, z, r);
            let reach = (v3(x, y, z), r + 2.6);
            fish.add(&model, SwarmInstance::new(a, Vec4::new(i as f32, fj, size, 0.0)).reach(reach.0, reach.1));
            for k in 0..MOTES {
                motes.add(&quad, SwarmInstance::new(a, Vec4::new(i as f32, fj, size, k as f32)).reach(reach.0, reach.1));
            }
        }
    }
    // ShaderMaterial (no fog), double sided. Fade by eye distance 25-32 m from the school.
    let fade = [Vec4::new(25.0, 32.0, 0.0, 0.0), Vec4::ZERO, Vec4::ZERO, Vec4::ZERO];
    let koi_mat = ctx.paints_swarm::<KoiSwim>(SwarmMaterial::default().double_sided().without_fog().with_params(fade));
    // PointsMaterial: dotTex, #ffcf70, size 0.12, additive, fogged.
    let spark_mat = ctx.paints_swarm::<KoiSparks>(SwarmMaterial::default().additive().with_params(fade));
    let koi = fish.spawn(&mut ctx.commands, &mut ctx.meshes, koi_mat, "LanternKoi");
    let sparks = motes.spawn(&mut ctx.commands, &mut ctx.meshes, spark_mat, "KoiSparks");
    (koi, sparks, schools.iter().map(|s| Vec2::new(s.0, s.1)).collect())
}

// ------------------------------------------------------------------------------------------------ moths

/// three.js `ShapeGeometry(wing, 7)`: the wing outline sampled as three.js samples its curves, then triangulated
/// (the wing is flat and folds linearly, so any triangulation of the outline draws the same).
fn wing() -> Mesh {
    let cubic = |p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, t: f32| {
        let k = 1.0 - t;
        p0 * k * k * k + p1 * 3.0 * k * k * t + p2 * 3.0 * k * t * t + p3 * t * t * t
    };
    let quad = |p0: Vec2, p1: Vec2, p2: Vec2, t: f32| {
        let k = 1.0 - t;
        p0 * k * k + p1 * 2.0 * k * t + p2 * t * t
    };
    let v = Vec2::new;
    let mut pts: Vec<Vec2> = vec![];
    let mut push = |p: Vec2| {
        if pts.last().is_none_or(|l| l.distance(p) > 1e-6) {
            pts.push(p);
        }
    };
    for d in 0..=7 {
        push(cubic(v(0.0, 0.0), v(0.17, 0.61), v(0.83, 0.76), v(0.68, 0.33), d as f32 / 7.0));
    }
    for d in 0..=7 {
        push(quad(v(0.68, 0.33), v(0.61, 0.04), v(0.36, -0.01), d as f32 / 7.0));
    }
    for d in 0..=7 {
        push(cubic(v(0.36, -0.01), v(0.7, -0.36), v(0.27, -0.69), v(0.1, -0.26), d as f32 / 7.0));
    }
    if pts.first().unwrap().distance(*pts.last().unwrap()) < 1e-6 {
        pts.pop();
    }
    // Ear clipping on the (simple) outline.
    let area: f32 = (0..pts.len()).map(|i| pts[i].perp_dot(pts[(i + 1) % pts.len()])).sum();
    let ccw = area > 0.0;
    let mut ring: Vec<u32> = (0..pts.len() as u32).collect();
    let mut idx = vec![];
    let inside = |p: Vec2, a: Vec2, b: Vec2, c: Vec2| {
        let s = |u: Vec2, v: Vec2, w: Vec2| (v - u).perp_dot(w - u);
        let (d1, d2, d3) = (s(a, b, p), s(b, c, p), s(c, a, p));
        !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
    };
    let mut guard = 0;
    while ring.len() > 3 && guard < 10_000 {
        guard += 1;
        let n = ring.len();
        let mut clipped = false;
        for i in 0..n {
            let (ia, ib, ic) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
            let (a, b, c) = (pts[ia as usize], pts[ib as usize], pts[ic as usize]);
            let turn = (b - a).perp_dot(c - b);
            if (turn > 0.0) != ccw || turn.abs() < 1e-9 {
                continue;
            }
            if ring.iter().any(|&k| k != ia && k != ib && k != ic && inside(pts[k as usize], a, b, c)) {
                continue;
            }
            idx.extend_from_slice(&[ia, ib, ic]);
            ring.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if ring.len() == 3 {
        idx.extend_from_slice(&ring);
    }
    let pos: Vec<[f32; 3]> = pts.iter().map(|p| [p.x, p.y, 0.0]).collect();
    let n = pos.len();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; n])
        .with_inserted_indices(Indices::U32(idx))
}

/// 84 moths, 21 on the verges of each causeway, tinted per home.
fn moths(ctx: &mut WorldCtx) -> (Entity, Vec<Vec2>) {
    let f = Forms::new();
    let wing = wing();
    let mut m = Model::default();
    // The moth shader colours by instance tint and the wing pattern only: white parts, lit (no baked shade).
    for side in [-1.0f32, 1.0] {
        m.part(&wing, 0xffffff, Vec3::ZERO, v3(side, 1.0, 1.0), 0.0, 0.0, 0.0, true);
    }
    m.part(&f.pearl, 0xffffff, Vec3::ZERO, v3(0.052, 0.32, 0.04), 0.0, 0.0, 0.0, true);
    let model = m.mesh();
    let mut swarm = Swarm::new();
    let mut homes = vec![];
    for g in glades() {
        for j in 0..21 {
            let fj = j as f32;
            let dist = 3.0 + fj * 2.11;
            let w = (if j % 2 == 1 { -1.0 } else { 1.0 }) * (1.16 + 0.47 * (fj * 3.7).sin());
            let x = g.dir.x * dist - g.dir.y * w;
            let z = g.dir.y * dist + g.dir.x * w;
            let y = height(x, z);
            let i = homes.len() as f32;
            let size = 0.16 + 0.045 * (i * 31.0).cos();
            let hue = hex([0x55ffe2, 0xff9d46, 0xff81d3, 0x9d98ff][j % 4]);
            swarm.add(&model, SwarmInstance::new(Vec4::new(x, y, z, size), Vec4::new(i, 0.0, 0.0, 0.0)).tint(hue).reach(v3(x, y + 1.1, z), 2.4));
            homes.push(Vec2::new(x, z));
        }
    }
    let mat = ctx.paints_swarm::<MothFlutter>(SwarmMaterial::default().double_sided().without_fog());
    (swarm.spawn(&mut ctx.commands, &mut ctx.meshes, mat, "Moths"), homes)
}

// ------------------------------------------------------------------------------------------------ blossoms

/// The footprint blossom: six petals and a cream centre.
fn blossoms(ctx: &mut WorldCtx) -> (Entity, Handle<SwarmMaterial<BlossomBloom>>) {
    let f = Forms::new();
    let mut m = Model::default();
    for i in 0..6 {
        let a = i as f32 * TAU / 6.0;
        m.part(&f.pearl, if i % 2 == 1 { 0xff8ebb } else { 0xffcbc2 }, v3(0.089 * a.cos(), 0.035, 0.089 * a.sin()), v3(0.087, 0.036, 0.054), 0.24, 0.0, -a, false);
    }
    m.add(&f.pearl, CREAM, v3(0.0, 0.078, 0.0), v3(0.068, 0.055, 0.068));
    let model = m.mesh();
    let mut swarm = Swarm::new();
    for _ in 0..PRINTS {
        swarm.add(&model, SwarmInstance::new(Vec4::ZERO, Vec4::ZERO));
    }
    let mut mat = SwarmMaterial::<BlossomBloom>::default().double_sided();
    // slot i = (footprint position, born on globals.time), slot 64 + i = (scale, ..). All start long dead.
    for i in 0..PRINTS {
        mat.slots[i] = Vec4::new(0.0, -100.0, 0.0, -1.0e6);
    }
    let handle = ctx.paints_swarm::<BlossomBloom>(mat);
    let e = swarm.spawn(&mut ctx.commands, &mut ctx.meshes, handle.clone(), "WalkingBlossoms");
    ctx.commands.entity(e).insert(Visibility::Hidden);
    (e, handle)
}

fn head_world(rig: &Transform, head: &Transform) -> Vec3 {
    rig.transform_point(head.translation)
}

/// wonder.js `walk`: every 0.32 m walked on the ground leaves two blossoms 1.18 m ahead, either side of the path.
fn walk(
    time: Res<Time>,
    mut wonders: ResMut<Wonders>,
    mut materials: ResMut<Assets<SwarmMaterial<BlossomBloom>>>,
    rig: Query<&Transform, With<XrRig>>,
    head: Query<&Transform, (With<XrHead>, Without<XrRig>)>,
) {
    let (Ok(rig), Ok(head)) = (rig.single(), head.single()) else { return };
    let eye = head_world(rig, head);
    let w = &mut *wonders;
    let (dx, dz) = (eye.x - w.previous.x, eye.z - w.previous.z);
    let d = dx.hypot(dz);
    if !w.walking || d > 1.6 {
        w.previous = eye;
        w.walking = true;
        return;
    }
    if d <= 0.32 {
        return;
    }
    w.previous = eye;
    if (rig.translation.y - height(eye.x, eye.z)).abs() >= 0.22 {
        return;
    }
    let Some(mut mat) = materials.get_mut(&w.blossom_material) else { return };
    let born = time.elapsed_secs_wrapped();
    for side in [-1.0f32, 1.0] {
        let slot = w.cursor % PRINTS;
        w.cursor += 1;
        let width = side * rand_range(0.24, 0.52);
        let u = eye.x + dz / d * width + dx / d * 1.18;
        let v = eye.z - dx / d * width + dz / d * 1.18;
        mat.slots[slot] = Vec4::new(u, height(u, v), v, born);
        mat.slots[64 + slot] = Vec4::new(rand_range(0.61, 1.12), 0.0, 0.0, 0.0);
        w.dies[slot] = time.elapsed_secs() + 2.65;
    }
}

/// Hide whole swarms that can't be seen: koi and sparks past 32 m of every school, moths past 16 m of every home,
/// blossoms with no footprint alive.
fn cull_swarms(
    time: Res<Time>,
    wonders: Res<Wonders>,
    rig: Query<&Transform, With<XrRig>>,
    head: Query<&Transform, (With<XrHead>, Without<XrRig>)>,
    mut vis: Query<&mut Visibility>,
) {
    let (Ok(rig), Ok(head)) = (rig.single(), head.single()) else { return };
    let eye = head_world(rig, head).xz();
    let near = |list: &[Vec2], r: f32| list.iter().any(|p| p.distance_squared(eye) < r * r);
    let koi = near(&wonders.schools, 32.0);
    let moths = near(&wonders.homes, 16.0);
    let now = time.elapsed_secs();
    let blossoms = wonders.dies.iter().any(|&d| d > now);
    for (e, on) in [(wonders.koi, koi), (wonders.sparks, koi), (wonders.moths, moths), (wonders.blossoms, blossoms)] {
        if let Ok(mut v) = vis.get_mut(e) {
            v.set_if_neq(if on { Visibility::Inherited } else { Visibility::Hidden });
        }
    }
}

// ------------------------------------------------------------------------------------------------ plumbing

trait SwarmAssets {
    fn paints_swarm<M: SwarmMotion>(&mut self, m: SwarmMaterial<M>) -> Handle<SwarmMaterial<M>>;
}

impl SwarmAssets for WorldCtx<'_, '_> {
    /// Swarm materials live in their own asset collection, which `WorldCtx` doesn't carry: add through the server.
    fn paints_swarm<M: SwarmMotion>(&mut self, m: SwarmMaterial<M>) -> Handle<SwarmMaterial<M>> {
        self.assets.add(m)
    }
}
