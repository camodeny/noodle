//! The four outer gardens (js/glades.js): Starfall Court, Bellwood, Buttoncap Village and Lotus Spring, each at
//! the end of a causeway of stepping stones and lantern posts, with its landmark (astrolabe, bell arcade, cottages,
//! lotus pond), a ring of small flowering trees, a glade meadow with flowers, a swarm of embers, and a name plaque
//! over the outer gate. Chimney smoke for every cottage in the world (garden and village) is drawn here too.
//! The Threshold gate models themselves are baked in garden.rs.
//!
//! How it is built (garden.rs is the pattern):
//! - **Causeways** of all four glades are one ornament bake (toon + unlit: 2 draws) and the four plaques one
//!   textured mesh (1 draw): the trails run from 9 m to 43 m off the common, so from the spawn point you see
//!   three of them at once and one merged set is cheaper than one per district.
//! - **Each district** is a root entity (three.js `district`): its landmark and trees (one ornament bake), the
//!   Buttoncap cottages (one baked model mesh, casts shadows) and its moving pieces (one [`MotionMaterial`] mesh:
//!   the astrolabe, bells and ripple rings turn about their pivots in `glades_motion.wgsl`). Under it a
//!   `details` entity (three.js `details`) holds the glade meadow (one `Foliage` mesh), the flower corollas and the
//!   embers (`glades_embers.wgsl`). [`cull_districts`] hides a district beyond 105 m and its details beyond 34 m,
//!   as js/glades.js `updateGlades` did; Bevy's frustum culling does the rest per mesh.
//! - Lantern and window lights go into the shared [`LanternLights`].
//! - Spell reactions: [`GardenWake`] gives each district a pulse (`energy * max(0, 1 - distance / 12)`), uploaded
//!   to the motion and ember materials only when it changes.
//!
//! No colliders: the prototype had none here (the gates and cottages were sky blockers only).

use super::ornament::{Shape, octahedron, shapes, torus};
use super::{GardenWake, LanternLights, Ornaments, WorldCtx, glades, height, hex};
use crate::fx::rand_range;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;
use forge::bevy::asset::RenderAssetUsages;
use forge::bevy::camera::primitives::Aabb;
use forge::bevy::camera::visibility::NoAutoAabb;
use forge::bevy::light::{NotShadowCaster, NotShadowReceiver};
use forge::bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use forge::prelude::*;
use forge::scenery::{Flex, Foliage, MergePart, PaintMaterial, PaintSky, Sway, bake_models, merge_meshes};
use std::f32::consts::PI;

/// js/glades.js `gladeGold`, `bark`.
const GLADE_GOLD: u32 = 0xf5ac5d;
const BARK: u32 = 0x785037;
/// js/glades.js `updateGlades`: whole district hidden beyond this (m, horizontal from the eye).
const DISTRICT_RANGE: f32 = 105.0;
/// Meadow, flowers and embers hidden beyond this.
const DETAIL_RANGE: f32 = 34.0;
/// Glade meadow clumps per glade (the headset count, `LOWEND`).
const CLUMPS: usize = 5800;
const EMBERS: usize = 144;

pub fn plugin(app: &mut App) {
    app.add_plugins((
        MaterialPlugin::<MotionMaterial>::default(),
        MaterialPlugin::<EmberMaterial>::default(),
        MaterialPlugin::<SmokeMaterial>::default(),
    ))
    .add_systems(Startup, setup_materials)
    .add_systems(Update, (cull_districts, pulse_glades, sync_motion_env));
}

/// The hare that sits by each glade's causeway (js/glades.js `meadowHare(home.x, home.z, 1, yaw)`, home =
/// `world(-1.47, 1.08, 6)`), for spirits.rs: `(x, z, scale, facing)` per glade, in glade order.
pub fn hare_homes() -> Vec<(f32, f32, f32, f32)> {
    glades()
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let s = Site::new(i);
            let p = s.world(-1.47, 1.08, 6.0);
            (p.x, p.z, 1.0, s.yaw)
        })
        .collect()
}

/// Chimney tops of the Buttoncap Village cottages (js/orchard.js `chimneys`, pushed by `gardenCottage`).
pub fn village_chimneys() -> Vec<Vec3> {
    village_cottages().iter().map(|(t, _)| t.transform_point(Vec3::new(-0.73, 2.98, -0.23))).collect()
}

// ------------------------------------------------------------------------------------------------ layout

/// One glade in its own frame (js/glades.js `makeGlade`): u across the causeway, v along it (towards the common).
struct Site {
    id: usize,
    x: f32,
    z: f32,
    dx: f32,
    dz: f32,
    yaw: f32,
    tint: u32,
}

impl Site {
    fn new(id: usize) -> Self {
        let g = glades()[id];
        Self { id, x: g.centre.x, z: g.centre.y, dx: g.dir.x, dz: g.dir.y, yaw: -g.angle, tint: g.tint }
    }
    fn world(&self, u: f32, h: f32, v: f32) -> Vec3 {
        Vec3::new(self.x - self.dz * u - self.dx * v, h, self.z + self.dx * u - self.dz * v)
    }
    fn floor(&self, u: f32, v: f32) -> f32 {
        let p = self.world(u, 0.0, v);
        height(p.x, p.z)
    }
    /// js/glades.js `put`: an ornament in glade coordinates, turned with the glade.
    #[allow(clippy::too_many_arguments)]
    fn put(&self, o: &mut Ornaments, shape: Shape, col: u32, u: f32, y: f32, v: f32, size: Vec3, rx: f32, rz: f32, lit: bool) {
        o.add(shape, col, self.world(u, y, v), size, Vec3::new(rx, self.yaw, rz), lit);
    }
    fn light(&self, o: &mut Ornaments, lights: &mut LanternLights, u: f32, y: f32, v: f32, s: f32) {
        lantern(o, lights, self.world(u, y, v), s);
    }
}

fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// js/orchard.js `lantern(x, y, z, s)`.
fn lantern(o: &mut Ornaments, lights: &mut LanternLights, p: Vec3, s: f32) {
    o.add(Shape::Ball, 0xffc663, p, v3(0.17 * s, 0.245 * s, 0.17 * s), Vec3::ZERO, true);
    for side in [-1.0, 1.0] {
        o.add(Shape::Post, 0x8c4a31, p + Vec3::Y * side * 0.22 * s, v3(0.108 * s, 0.071 * s, 0.108 * s), Vec3::ZERO, false);
    }
    o.add(Shape::Gem, 0xf05b42, p - Vec3::Y * 0.35 * s, v3(0.05 * s, 0.132 * s, 0.05 * s), Vec3::ZERO, false);
    lights.0.push(p);
}

/// Buttoncap Village (js/glades.js:124-133): seven cottages facing the lane, transform and unscaled size `s`.
fn village_cottages() -> Vec<(Transform, f32)> {
    let site = Site::new(2);
    (0..7)
        .map(|i| {
            let u = (i as f32 - 3.0) * 2.76;
            let v = -5.1 + (i as f32 - 3.0).abs() * 2.9;
            let s = [1.1, 0.86, 1.1, 1.84, 0.92, 1.34, 0.84][i];
            let p = site.world(u, site.floor(u, v), v);
            let t = Transform::from_translation(p)
                .with_rotation(Quat::from_rotation_y(site.yaw - u * 0.084))
                .with_scale(Vec3::splat(s * 1.06));
            (t, s)
        })
        .collect()
}

// ------------------------------------------------------------------------------------------------ spawning

#[derive(Resource)]
struct Districts {
    sites: [Vec2; 4],
    roots: [Entity; 4],
    details: [Entity; 4],
    shown: [(bool, bool); 4],
}

pub fn spawn(ctx: &mut WorldCtx, lights: &mut LanternLights) {
    let mut trails = Ornaments::new(0.0);
    let mut roots = [Entity::PLACEHOLDER; 4];
    let mut details = [Entity::PLACEHOLDER; 4];
    let tex = ctx.textures.load(&ctx.assets, "textures/meadow_clump.png", false);
    let meadow = ctx.paints.add(PaintMaterial::unlit().with_texture(tex).cutout(0.38).swaying(Sway::MEADOW));
    for id in 0..4 {
        let site = Site::new(id);
        let name = glades()[id].name;
        let root = ctx.commands.spawn((Name::new(name), Transform::default(), Visibility::default())).id();
        let detail = ctx.commands.spawn((Name::new(format!("{name} details")), Transform::default(), Visibility::default(), ChildOf(root))).id();
        roots[id] = root;
        details[id] = detail;

        causeway(&site, &mut trails, lights);
        let mut grove = Ornaments::new(0.0);
        let mut motion = MotionMesh::default();
        landmark(ctx, &site, &mut grove, &mut motion, lights, root);
        trees(&site, &mut grove, lights);
        let mut blooms = Ornaments::new(0.0);
        glade_meadow(ctx, &site, &mut grove, &mut blooms, meadow.clone(), detail);
        for e in grove.bake(ctx, name, None) {
            ctx.commands.entity(e).insert(ChildOf(root));
        }
        for e in blooms.bake(ctx, &format!("{name} flowers"), None) {
            ctx.commands.entity(e).insert(ChildOf(detail));
        }
        if !motion.is_empty() {
            let centre = site.world(0.0, site.floor(0.0, 0.0) + 3.0, 0.0);
            let e = ctx
                .commands
                .spawn((
                    Name::new(format!("{name} motion")),
                    Mesh3d(ctx.meshes.add(motion.into_mesh())),
                    Aabb::from_min_max(centre - Vec3::splat(6.5), centre + Vec3::splat(6.5)),
                    NoAutoAabb,
                    NotShadowCaster,
                    NotShadowReceiver,
                    ChildOf(root),
                ))
                .id();
            ctx.commands.queue(move |w: &mut World| {
                let h = w.resource::<GladeMaterials>().motion.clone();
                w.entity_mut(e).insert(MeshMaterial3d(h));
            });
        }
        embers(ctx, &site, detail);
    }
    trails.bake(ctx, "Causeways", None);
    plaques(ctx);
    smoke(ctx);
    let sites = std::array::from_fn(|i| glades()[i].centre);
    ctx.commands.insert_resource(Districts { sites, roots, details, shown: [(true, true); 4] });
}

/// js/glades.js:34-57: stepping stones and lantern posts back to the common, lanterns on both gates, the gate gem.
fn causeway(s: &Site, o: &mut Ornaments, lights: &mut LanternLights) {
    for j in 0..44 {
        let fj = j as f32;
        let v = 3.0 + fj * 0.78;
        let u = (fj * 1.47).sin() * 0.22;
        let col = if j % 2 == 1 { 0x867961 } else { 0x99866d };
        s.put(o, Shape::Pearl, col, u, s.floor(u, v) - 0.085, v, v3(0.76, 0.14, 0.48), 0.0, 0.0, false);
        if j % 5 == 1 {
            let side = if j % 2 == 0 { 1.0 } else { -1.0 };
            let w = side * 1.48;
            let h = s.floor(w, v);
            s.put(o, Shape::Post, BARK, w, h + 0.51, v, v3(0.07, 1.16, 0.07), 0.0, 0.0, false);
            s.light(o, lights, w, h + 1.36, v, 1.2);
        }
    }
    for v in [14.0, 26.0] {
        let base = s.floor(0.0, v);
        for side in [-1.0, 1.0] {
            s.light(o, lights, side * 1.48, base + 2.54, v + 0.16, 1.2);
        }
        if v == 14.0 {
            s.put(o, Shape::Gem, s.tint, 0.0, base + 3.28, v + 0.21, v3(0.29, 0.5, 0.12), 0.0, 0.0, true);
        }
    }
}

/// js/glades.js:58-162: the landmark of each glade.
fn landmark(ctx: &mut WorldCtx, s: &Site, o: &mut Ornaments, motion: &mut MotionMesh, lights: &mut LanternLights, root: Entity) {
    let y = s.floor(0.0, 0.0);
    match s.id {
        0 => {
            // The astrolabe: three tilted rings and a star turning at different speeds.
            let pivot = s.world(0.0, y + 4.0, 0.0);
            for j in 0..3 {
                let fj = j as f32;
                let ring = torus(3.28 - fj * 0.46, 0.054, 6, 64);
                let col = if j == 1 { s.tint } else { GLADE_GOLD };
                motion.add(&ring, Transform::IDENTITY, col, pivot, s.yaw, 0.18 + fj * 0.14, fj * 0.7, MotionKind::Spin, s.id);
            }
            motion.add(&octahedron(), Transform::from_scale(Vec3::splat(1.21)), 0xffe391, pivot, s.yaw, 0.65, 0.0, MotionKind::Spin, s.id);
            for i in 0..12 {
                let a = i as f32 * PI / 6.0;
                let (u, v) = (a.cos() * 3.84, a.sin() * 3.84);
                if v > 2.8 {
                    continue;
                }
                let h = 1.7 + 0.62 * (a * 4.0).cos();
                s.put(o, Shape::Cap, 0x685283, u, y + h * 0.5, v, v3(0.38, h, 0.38), 0.0, 0.0, false);
                s.put(o, Shape::Gem, s.tint, u, y + h + 0.37, v, v3(0.24, 0.53, 0.24), 0.0, 0.0, true);
            }
        }
        1 => {
            // Bellwood's curved arcade; brass bells hang at different heights and swing about their ropes.
            let sh = shapes();
            for i in 0..7 {
                let a = (i as f32 - 3.0) * 0.46;
                let (u, v) = (a.sin() * 4.8, -a.cos() * 4.8);
                let h = y + 4.8 + 1.6 * a.cos();
                s.put(o, Shape::Post, BARK, u, (h + y) / 2.0, v, v3(0.19, h - y, 0.19), 0.0, 0.0, false);
                s.put(o, Shape::Pearl, 0xb7b345, u, h + 0.13, v, v3(1.84, 1.03, 1.45), 0.0, 0.0, false);
                s.put(o, Shape::Pearl, 0xdacd64, u + 0.72, h + 0.63, v, v3(1.17, 0.85, 1.22), 0.0, 0.0, false);
                s.put(o, Shape::Brick, BARK, u, h - 0.6, v + 1.26, v3(0.23, 0.24, 2.88), 0.0, 0.0, false);
                let drop = 1.21 + (i % 3) as f32 * 0.38;
                let pivot = s.world(u, h - 0.61, v + 2.4);
                let phase = i as f32 * 0.8;
                // js/glades.js `parts`: [shape, material, offset, w, h]; h = 0 means "the rope, as long as the drop".
                let parts = [
                    (Shape::Stem, GLADE_GOLD, MotionKind::BellToon, 0.0, 0.025, 0.0),
                    (Shape::Cap, 0xf5af49, MotionKind::BellToon, 0.34, 0.59, 0.77),
                    (Shape::Loop, 0xffdf8b, MotionKind::BellUnlit, 0.74, 0.62, 0.62),
                    (Shape::Pearl, 0xffe9a2, MotionKind::BellUnlit, 0.89, 0.17, 0.21),
                ];
                for (shape, col, kind, offset, w, ph) in parts {
                    let py = if ph > 0.0 { -drop - offset } else { -drop / 2.0 };
                    let rx = if shape == Shape::Loop { PI / 2.0 } else { 0.0 };
                    let t = Transform::from_xyz(0.0, py, 0.0)
                        .with_rotation(Quat::from_rotation_x(rx))
                        .with_scale(v3(w, if ph > 0.0 { ph } else { drop }, w));
                    motion.add(&sh[shape as usize], t, col, pivot, s.yaw, 0.0, phase, kind, s.id);
                }
            }
        }
        2 => {
            // A cluster of timber cottages facing the lane, each with a lantern by the door.
            let cottage = ctx.model("Cottage");
            let mut placements = vec![];
            for (t, sc) in village_cottages() {
                for wx in [-0.899, 0.899] {
                    lights.0.push(t.transform_point(v3(wx, 0.93, 1.12)));
                }
                let lamp = t.transform_point(v3(0.87, 1.18, 0.94));
                lantern(o, lights, lamp, sc * 0.82);
                placements.push((cottage.clone(), t, Color::WHITE));
            }
            let mesh = bake_models(&ctx.meshes, &placements);
            let unlit = ctx.mats.unlit.clone();
            ctx.commands.spawn((Name::new("Buttoncap cottages"), Mesh3d(ctx.meshes.add(mesh)), MeshMaterial3d(unlit), NotShadowReceiver, ChildOf(root)));
        }
        _ => {
            // Lotus Spring: a shallow pond, ripple rings, lotus, a glowing pearl and lily pads.
            s.put(o, Shape::Post, 0x226b88, 0.0, y + 0.02, 0.0, v3(5.0, 0.055, 5.0), 0.0, 0.0, false);
            let pivot = s.world(0.0, y + 0.085, 0.0);
            for j in 0..4 {
                let ring = torus(1.2 + j as f32 * 0.9, 0.023, 5, 64);
                motion.add(&ring, Transform::IDENTITY, 0x87ffdc, pivot, s.yaw, 0.0, PI / 2.0, MotionKind::Spin, s.id);
            }
            for j in 0..16 {
                let a = j as f32 * 2.4;
                let r = if j < 8 { 1.3 } else { 0.65 };
                let p = s.world(a.cos() * r, y + 0.93, a.sin() * r);
                let col = if j < 8 { 0xfd659b } else { 0xffb2b5 };
                let rz = if j < 8 { -0.98 } else { -0.53 };
                o.add(Shape::Ball, col, p, v3(0.56, 1.52, 0.41), v3(0.0, s.yaw - a, rz), false);
            }
            s.put(o, Shape::Pearl, 0xffed9a, 0.0, y + 2.03, 0.0, Vec3::splat(0.58), 0.0, 0.0, true);
            for i in 0..21 {
                let a = i as f32 * 2.4;
                let r = 3.14 + (i % 5) as f32 * 0.46;
                s.put(o, Shape::Pearl, 0x389b89, r * a.cos(), y + 0.09, r * a.sin(), v3(0.53, 0.06, 0.46), 0.0, 0.0, false);
            }
        }
    }
}

/// The flowering trees of a glade: (u, v, scale) for the 24 spots that are not on the causeway. three.js rolled
/// `Math.random` here; a seeded roll per glade keeps them where `sky_blockers` says they are.
fn tree_spots(s: &Site) -> Vec<(usize, f32, f32, f32)> {
    let mut seed = 0x2545_f491u32.wrapping_mul(s.id as u32 + 1);
    let mut roll = |a: f32, b: f32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        a + (b - a) * (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    let mut out = vec![];
    for i in 0..24 {
        let a = i as f32 * 2.4;
        let r = roll(9.5, 14.7);
        let sc = roll(0.67, 1.54);
        let (u, v) = (a.cos() * r, a.sin() * r);
        if v > 0.0 && u.abs() < 3.0 {
            continue;
        }
        out.push((i, u, v, sc));
    }
    out
}

/// js/glades.js:164-190: small flowering trees round each glade, lanterns on every other one.
fn trees(s: &Site, o: &mut Ornaments, lights: &mut LanternLights) {
    for (i, u, v, sc) in tree_spots(s) {
        let base = s.floor(u, v);
        s.put(o, Shape::Cap, BARK, u, base + 1.16 * sc, v, v3(0.25 * sc, 2.6 * sc, 0.25 * sc), 0.0, 0.0, false);
        for j in 0..6 {
            let k = j as f32 * 2.4;
            let col = [0x788835, 0x9baa44, 0xb6af45, 0xbc913d][(i + j) % 4];
            s.put(
                o,
                Shape::Pearl,
                col,
                u + sc * k.sin(),
                base + (2.24 + j as f32 * 0.24) * sc,
                v + sc * k.cos(),
                v3(1.27 * sc, 0.94 * sc, 1.26 * sc),
                0.0,
                0.0,
                false,
            );
        }
        if i % 2 == 1 {
            s.light(o, lights, u, base + 1.57 * sc, v + sc, sc * 0.88);
        }
    }
}

/// What in the glades blocks the open sky for the Moon Tide cast (three.js `skyBlockers`: the gates, cottages and
/// every ornament batch but stems and corollas), as spheres (centre, radius): the two Threshold gates of each
/// causeway, the village cottages, the tree crowns, Bellwood's canopies and the Starfall pillars.
pub fn sky_blockers() -> Vec<(Vec3, f32)> {
    let mut out = vec![];
    for id in 0..4 {
        let s = Site::new(id);
        let y = s.floor(0.0, 0.0);
        for v in [14.0, 26.0] {
            out.push((s.world(0.0, s.floor(0.0, v) + 2.0, v), 2.3));
        }
        for (_, u, v, sc) in tree_spots(&s) {
            out.push((s.world(u, s.floor(u, v) + 2.85 * sc, v), 1.5 * sc));
        }
        match id {
            0 => out.push((s.world(0.0, y + 2.0, 0.0), 4.2)),
            1 => {
                for i in 0..7 {
                    let a = (i as f32 - 3.0) * 0.46;
                    let h = y + 4.8 + 1.6 * a.cos();
                    out.push((s.world(a.sin() * 4.8 + 0.3, h + 0.3, -a.cos() * 4.8), 1.2));
                }
            }
            2 => {
                for (t, sc) in village_cottages() {
                    out.push((t.transform_point(v3(0.0, 1.4, 0.0)), 1.9 * sc));
                }
            }
            _ => {}
        }
    }
    out
}

/// The meadow card (js/vegetation.js `meadow.geo`, as in garden.rs): PlaneGeometry(0.61, 0.38, 1, 2) standing on
/// its root.
fn meadow_card() -> Mesh {
    let (w, h) = (0.61f32, 0.38f32);
    let mut pos = vec![];
    let mut uv = vec![];
    for iy in 0..3 {
        for ix in 0..2 {
            pos.push([(ix as f32 - 0.5) * w, h - iy as f32 * h / 2.0, 0.0]);
            uv.push([ix as f32, iy as f32 / 2.0]);
        }
    }
    let mut idx = vec![];
    for iy in 0..2u32 {
        let (a, b, c, d) = (2 * iy, 2 * (iy + 1), 1 + 2 * (iy + 1), 1 + 2 * iy);
        idx.extend_from_slice(&[a, b, d, b, c, d]);
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; 6])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

/// js/glades.js:191-221: the glade meadow (5,800 clumps tinted towards the glade colour) and its sparse flowers.
/// Clumps are one swaying `Foliage` mesh under `details`; stems go with the grove (tiny, cheap to keep), corollas
/// into `blooms` (details).
fn glade_meadow(ctx: &mut WorldCtx, s: &Site, grove: &mut Ornaments, blooms: &mut Ornaments, mat: Handle<PaintMaterial>, detail: Entity) {
    let card = meadow_card();
    let low = hex(0x94a22f).to_srgba();
    let top = hex(s.tint).to_srgba();
    let mut f = Foliage::new(1000.0);
    for i in 0..CLUMPS {
        let a = i as f32 * 2.4;
        let r = rand_range(1.28, 14.0);
        let (u, v) = if i % 5 == 0 {
            ((if i % 2 == 1 { 1.0 } else { -1.0 }) * rand_range(1.04, 3.4), rand_range(11.0, 25.0))
        } else {
            (r * a.cos(), r * a.sin())
        };
        let h = s.floor(u, v);
        let clear = (v > 0.0 && u.abs() < 0.8) || (s.id == 3 && u.hypot(v) < 5.0);
        let scale = if clear { 0.01 } else { rand_range(0.8, 1.64) };
        let k = rand_range(0.02, 0.25);
        let color = Color::srgb(
            low.red + (top.red - low.red) * k,
            low.green + (top.green - low.green) * k,
            low.blue + (top.blue - low.blue) * k,
        );
        if !clear {
            let t = Transform::from_translation(s.world(u, h - 0.022, v)).with_rotation(Quat::from_rotation_y(a)).with_scale(Vec3::splat(scale));
            f.add(&card, t, color, Flex::HEIGHT_SQUARED, 0.0);
        }
        if i % 18 == 0 && !clear {
            s.put(grove, Shape::Stem, 0x627532, u, h + 0.2, v, v3(0.013, 0.44, 0.013), 0.0, 0.0, false);
            let col = if i % 36 != 0 { s.tint } else { 0xffefba };
            s.put(blooms, Shape::Bloom, col, u, h + 0.44, v, v3(0.088, 0.062, 0.088), 0.6, a.sin(), true);
        }
    }
    // One mesh per glade (Foliage chunks on a world grid; a glade straddling a grid line would make two).
    let chunks = f.into_meshes();
    let parts: Vec<MergePart> = chunks.iter().map(|m| MergePart::new(m, Transform::IDENTITY, Color::WHITE)).collect();
    let mesh = merge_meshes(&parts);
    ctx.commands.spawn((
        Name::new(format!("{} meadow", glades()[s.id].name)),
        Mesh3d(ctx.meshes.add(mesh)),
        MeshMaterial3d(mat),
        NotShadowCaster,
        ChildOf(detail),
    ));
}

/// js/glades.js:222-244: 144 embers spiralling round the landmark (moved in `glades_embers.wgsl`).
fn embers(ctx: &mut WorldCtx, s: &Site, detail: Entity) {
    let base = Vec3::new(s.x, s.floor(0.0, 0.0), s.z);
    let tint = hex(s.tint).to_linear().to_f32_array();
    let wrap = |x: f64| (x % std::f64::consts::TAU) as f32;
    let (mut pos, mut corner, mut data, mut phase, mut col, mut idx) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    for i in 0..EMBERS {
        let b = pos.len() as u32;
        let ph = [wrap(i as f64 * 2.4), wrap(i as f64 * 13.0), wrap(i as f64 * 71.0), 0.0];
        for k in [[-1.0f32, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
            pos.push(base.to_array());
            corner.push(k);
            data.push([s.id as f32, (i % 5) as f32]);
            phase.push(ph);
            col.push(tint);
        }
        idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, corner)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, data)
        .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, phase)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
        .with_inserted_indices(Indices::U32(idx));
    let c = base + Vec3::Y * 3.6;
    let e = ctx
        .commands
        .spawn((
            Name::new(format!("{} embers", glades()[s.id].name)),
            Mesh3d(ctx.meshes.add(mesh)),
            Aabb::from_min_max(c - v3(7.5, 5.5, 7.5), c + v3(7.5, 5.5, 7.5)),
            NoAutoAabb,
            NotShadowCaster,
            NotShadowReceiver,
            ChildOf(detail),
        ))
        .id();
    ctx.commands.queue(move |w: &mut World| {
        let h = w.resource::<GladeMaterials>().embers.clone();
        w.entity_mut(e).insert(MeshMaterial3d(h));
    });
}

/// js/glades.js:245-269: the name plaque over each outer gate, one atlas (art/painters/glades.mjs), one mesh.
fn plaques(ctx: &mut WorldCtx) {
    let (mut pos, mut nor, mut uv, mut idx) = (vec![], vec![], vec![], vec![]);
    for id in 0..4 {
        let s = Site::new(id);
        let t = Transform::from_translation(s.world(0.0, s.floor(0.0, 26.0) + 3.24, 26.3)).with_rotation(Quat::from_rotation_y(s.yaw));
        let b = pos.len() as u32;
        let (v0, v1) = (id as f32 / 4.0, (id + 1) as f32 / 4.0);
        for (x, y, u, v) in [(-1.18, -0.277, 0.0, v1), (1.18, -0.277, 1.0, v1), (1.18, 0.277, 1.0, v0), (-1.18, 0.277, 0.0, v0)] {
            pos.push(t.transform_point(v3(x, y, 0.0)).to_array());
            nor.push((t.rotation * Vec3::Z).to_array());
            uv.push([u, v]);
        }
        idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx));
    let tex = ctx.textures.load(&ctx.assets, "textures/glades_plaques.png", false);
    // three.js basic(0xffffff, { map, transparent: true }), front side only.
    let mat = ctx.paints.add(PaintMaterial { alpha_mode: AlphaMode::Blend, ..PaintMaterial::unlit().with_texture(tex) });
    ctx.commands.spawn((Name::new("Glade plaques"), Mesh3d(ctx.meshes.add(mesh)), MeshMaterial3d(mat), NotShadowCaster, NotShadowReceiver));
}

/// js/glades.js:280-311: seven drifting puffs over every chimney in the world, one draw.
fn smoke(ctx: &mut WorldCtx) {
    let origins: Vec<Vec3> = super::garden::chimneys().into_iter().chain(village_chimneys()).collect();
    let (mut pos, mut corner, mut data, mut idx) = (vec![], vec![], vec![], vec![]);
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for (i, o) in origins.iter().enumerate() {
        lo = lo.min(*o);
        hi = hi.max(*o);
        for j in 0..7 {
            let b = pos.len() as u32;
            let phase = (j as f32 + i as f32 * 0.618) / 7.0;
            for k in [[-1.0f32, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
                pos.push(o.to_array());
                corner.push(k);
                data.push([phase, 0.0]);
            }
            idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
        }
    }
    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, corner)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, data)
        .with_inserted_indices(Indices::U32(idx));
    let e = ctx
        .commands
        .spawn((
            Name::new("Chimney smoke"),
            Mesh3d(ctx.meshes.add(mesh)),
            // Drift: up to 1.1 m sideways, 2.8 m up, plus the puff size.
            Aabb::from_min_max(lo - v3(1.5, 0.5, 1.5), hi + v3(1.5, 3.5, 1.5)),
            NoAutoAabb,
            NotShadowCaster,
            NotShadowReceiver,
        ))
        .id();
    ctx.commands.queue(move |w: &mut World| {
        let h = w.resource::<GladeMaterials>().smoke.clone();
        w.entity_mut(e).insert(MeshMaterial3d(h));
    });
}

// ------------------------------------------------------------------------------------------------ moving pieces

#[derive(Clone, Copy, PartialEq, Eq)]
enum MotionKind {
    Spin = 0,
    BellToon = 1,
    BellUnlit = 2,
}

/// Pieces that turn rigidly about a pivot, baked into one mesh (see `glades_motion.wgsl` for the layout).
#[derive(Default)]
struct MotionMesh {
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
    tan: Vec<[f32; 4]>,
    ab: Vec<[f32; 2]>,
    kd: Vec<[f32; 2]>,
    idx: Vec<u32>,
}

impl MotionMesh {
    /// `local` places the piece in the pivot's rest frame (before the moving rotation).
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, mesh: &Mesh, local: Transform, col: u32, pivot: Vec3, yaw: f32, a: f32, b: f32, kind: MotionKind, district: usize) {
        let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return };
        let n = match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
            Some(VertexAttributeValues::Float32x3(n)) => Some(n),
            _ => None,
        };
        let m = local.to_matrix();
        let nm = Mat3::from_mat4(m).inverse().transpose();
        let c = hex(col).to_linear().to_f32_array();
        let base = self.pos.len() as u32;
        for (i, v) in p.iter().enumerate() {
            self.pos.push((pivot + m.transform_point3(Vec3::from_array(*v))).to_array());
            let nv = n.map(|n| (nm * Vec3::from_array(n[i])).normalize_or_zero()).unwrap_or(Vec3::Y);
            self.nor.push(nv.to_array());
            self.col.push(c);
            self.tan.push([pivot.x, pivot.y, pivot.z, yaw]);
            self.ab.push([a, b]);
            self.kd.push([kind as u32 as f32, district as f32]);
        }
        match mesh.indices() {
            Some(ix) => self.idx.extend(ix.iter().map(|i| base + i as u32)),
            None => self.idx.extend(base..base + p.len() as u32),
        }
    }
    fn is_empty(&self) -> bool {
        self.idx.is_empty()
    }
    fn into_mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.nor)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.col)
            .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, self.tan)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.ab)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.kd)
            .with_inserted_indices(Indices::U32(self.idx))
    }
}

// ------------------------------------------------------------------------------------------------ materials

/// Uniform of [`MotionMaterial`]: the four district pulses and the paint material's lighting (from [`PaintSky`]).
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct MotionUniform {
    pulse: Vec4,
    sky: Vec4,
    ground: Vec4,
    sun: Vec4,
    haze: Vec4,
    haze_k: Vec4,
    cool: Vec4,
    warm: Vec4,
    rim: Vec4,
}

/// The astrolabe, bells and ripple rings (`assets/shaders/glades_motion.wgsl`).
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub struct MotionMaterial {
    #[uniform(0)]
    pub u: MotionUniform,
}

impl Material for MotionMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/glades_motion.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/glades_motion.wgsl".into()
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
        // three.js drew the rings double-sided.
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// The ember swarms (`assets/shaders/glades_embers.wgsl`): additive glows.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub struct EmberMaterial {
    #[uniform(0)]
    pub pulse: Vec4,
}

impl Material for EmberMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/glades_embers.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/glades_embers.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Add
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

/// Chimney smoke (`assets/shaders/glades_smoke.wgsl`): soft blended puffs.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub struct SmokeMaterial {}

impl Material for SmokeMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/glades_smoke.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/glades_smoke.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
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

#[derive(Resource)]
struct GladeMaterials {
    motion: Handle<MotionMaterial>,
    embers: Handle<EmberMaterial>,
    smoke: Handle<SmokeMaterial>,
}

fn setup_materials(
    mut commands: Commands,
    mut motion: ResMut<Assets<MotionMaterial>>,
    mut embers: ResMut<Assets<EmberMaterial>>,
    mut smoke: ResMut<Assets<SmokeMaterial>>,
) {
    commands.insert_resource(GladeMaterials {
        motion: motion.add(MotionMaterial::default()),
        embers: embers.add(EmberMaterial::default()),
        smoke: smoke.add(SmokeMaterial {}),
    });
}

/// sRGB-encoded components (the space the paint material lights in).
fn enc(c: Color) -> Vec3 {
    let s = c.to_srgba();
    Vec3::new(s.red, s.green, s.blue)
}

/// Keep the motion material's copy of the lighting equal to [`PaintSky`] (as forge's paint material does).
fn sync_motion_env(sky: Res<PaintSky>, mats: Option<Res<GladeMaterials>>, mut motion: ResMut<Assets<MotionMaterial>>, mut done: Local<bool>) {
    let Some(mats) = mats else { return };
    if *done && !sky.is_changed() {
        return;
    }
    *done = true;
    let Some(mut m) = motion.get_mut(&mats.motion) else { return };
    let u = &mut m.u;
    u.sky = (enc(sky.sky) * sky.hemi_intensity).extend(0.0);
    u.ground = (enc(sky.ground) * sky.hemi_intensity).extend(0.0);
    u.sun = (enc(sky.sun) * sky.sun_intensity).extend(sky.shadow_floor);
    u.haze = enc(sky.haze).extend(sky.haze_strength);
    u.haze_k = Vec4::new(sky.haze_start, sky.haze_density, sky.wind, 0.0);
    u.cool = sky.cool.extend(0.0);
    u.warm = sky.warm.extend(0.0);
    u.rim = enc(sky.rim).extend(0.0);
}

/// js/glades.js `updateGlades`: each district's pulse from the last cast, uploaded only when it changes.
fn pulse_glades(
    time: Res<Time>,
    wake: Res<GardenWake>,
    districts: Option<Res<Districts>>,
    mats: Option<Res<GladeMaterials>>,
    mut motion: ResMut<Assets<MotionMaterial>>,
    mut embers: ResMut<Assets<EmberMaterial>>,
    mut last: Local<Vec4>,
) {
    let (Some(d), Some(mats)) = (districts, mats) else { return };
    let energy = wake.energy(time.elapsed_secs());
    let p = Vec4::from_array(std::array::from_fn(|i| energy * (1.0 - d.sites[i].distance(wake.point.xz()) / 12.0).max(0.0)));
    if p == *last {
        return;
    }
    *last = p;
    if let Some(mut m) = motion.get_mut(&mats.motion) {
        m.u.pulse = p;
    }
    if let Some(mut m) = embers.get_mut(&mats.embers) {
        m.pulse = p;
    }
}

/// js/glades.js `updateGlades`: hide a district beyond 105 m and its details (meadow, flowers, embers) beyond
/// 34 m of the eye. Visibility is only written when it changes.
fn cull_districts(head: Query<&GlobalTransform, With<XrHead>>, mut districts: Option<ResMut<Districts>>, mut vis: Query<&mut Visibility>) {
    let Some(d) = districts.as_mut() else { return };
    let Some(eye) = head.iter().next().map(|t| t.translation().xz()) else { return };
    for i in 0..4 {
        let range = d.sites[i].distance(eye);
        let want = (range < DISTRICT_RANGE, range < DETAIL_RANGE);
        if want == d.shown[i] {
            continue;
        }
        d.shown[i] = want;
        for (e, on) in [(d.roots[i], want.0), (d.details[i], want.1)] {
            if let Ok(mut v) = vis.get_mut(e) {
                *v = if on { Visibility::Inherited } else { Visibility::Hidden };
            }
        }
    }
}

