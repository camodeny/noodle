//! The Moon Tide (js/tide.js): a migrant whale that always circles beyond the glades, and the sky event a
//! Reveal › Hidden cast into open sky summons. A gate opens in the sky 24 m ahead of the caster onto a second
//! landscape (the Cloudfall gorge, `textures/cloudfall.jpg`, painted onto a relief so its near cliffs and waterfalls
//! parallax against the far peaks as your head moves); a pod of three whales swims out through it, past and over
//! the garden, trailing wakes; gold wind-streak curtains and glitter fill the air, and the sky warms (16.5 s).
//!
//! How it is built:
//! - the migrant is one mesh (body + 4 fins), one draw per eye: the only cost while no tide runs. Its orbit is one
//!   entity's transform (js/tide.js `update`), its swimming the vertex shader's (`drift` clock);
//! - the event is three entities, all hidden between tides: the pod (three whales with their eyes, crowns and
//!   jewels, baked into one mesh: each vertex knows its visitor, and the vertex shader places it on the swim path),
//!   the gorge painting, and one additive mesh for curtains, glitter, gate haze and spark, crown halos and wakes.
//!   Everything moves with the event's age (`globals.time` minus its start) in `assets/shaders/tide.wgsl`: nothing is
//!   written per frame on the CPU except the sky tint;
//! - the portal clip is js/tide.js's: the pod is cut to the opening by a per-fragment test against the gate plane
//!   (`toGate`, `aperture`) and its depth is compressed into a thin slice in front of the gorge, which itself
//!   rasterises at the gate plane (in front of distant garden scenery, behind the swimmers).
//!
//! The light: three.js changes only the sky (and the tide's own shaders, through `tideLight`); scene lights are
//! untouched, so `PaintSky` is too. The sky dome follows through `SkyMaterial::tint_amount`.
//!
//! Not ported: the event's music (js/tide.js `tone` notes; Forge's web build has no audio yet).
//!
//! The trigger: `cast.rs` sets `AimHit::open_sky` only if the aim ray also clears [`sky_blockers`] (js/casting.js
//! raycast against `skyBlockers`); [`summon`] starts the tide on a released Reveal › Hidden into open sky.

use super::{LEDGE, WorldCtx, garden, glades, height, hex};
use crate::CastReleased;
use forge::bevy::asset::RenderAssetUsages;
use forge::bevy::camera::primitives::Aabb;
use forge::bevy::camera::visibility::{NoAutoAabb, NoFrustumCulling};
use forge::bevy::light::{NotShadowCaster, NotShadowReceiver};
use forge::bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues};
use forge::bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use forge::bevy::render::render_resource::{
    AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, RenderPipelineDescriptor, ShaderType,
    SpecializedMeshPipelineError,
};
use forge::bevy::shader::ShaderRef;
use forge::prelude::*;
use forge::scenery::SkyMaterial;
use std::f32::consts::{PI, TAU};
use std::sync::LazyLock;

const SHADER: &str = "shaders/tide.wgsl";
/// js/tide.js: the tide lasts 16.5 s.
const LENGTH: f32 = 16.5;
/// js/tide.js glitter count on the headset (`LOWEND ? 270 : 520`).
const GLITTER: usize = 270;

pub fn plugin(app: &mut App) {
    app.add_plugins(MaterialPlugin::<TideMaterial>::default())
    .init_resource::<MoonTide>()
    .add_systems(Update, (summon, run_tide, swim_migrant).chain());
}

// ------------------------------------------------------------------------------------------------ sky blockers

/// Scenery that stops a Reveal from reaching the open sky (js/orchard.js `skyBlockers`), as spheres (centre,
/// radius). three.js raycast the meshes themselves; spheres are enough for "is the sky open above you".
pub fn sky_blockers() -> &'static [(Vec3, f32)] {
    static BLOCKERS: LazyLock<Vec<(Vec3, f32)>> = LazyLock::new(|| {
        let mut v = Vec::new();
        // garden.rs cottages (js/orchard.js:244): the Cottage model is 3.3 x 3.5 x 3.0 m round (0, 1.2, 0).
        for &(x, z, s) in &garden::COTTAGES {
            v.push((garden::cottage_transform(x, z, s).transform_point(Vec3::new(0.0, 1.2, 0.0)), 2.2 * s));
        }
        // garden.rs causeway gates (js/glades.js:53): the Threshold arch, two posts and a 6.7 m lintel.
        for g in glades() {
            for d in [14.0, 26.0] {
                let p = g.centre - g.dir * d;
                let t = Transform::from_xyz(p.x, height(p.x, p.y), p.y).with_rotation(Quat::from_rotation_y(-g.angle));
                for (x, y, r) in [(-2.1, 1.5, 0.6), (2.1, 1.5, 0.6), (-2.4, 3.9, 0.9), (-0.8, 3.9, 0.9), (0.8, 3.9, 0.9), (2.4, 3.9, 0.9)] {
                    v.push((t.transform_point(Vec3::new(x, y, 0.0)), r));
                }
            }
        }
        // garden.rs lantern house (its collider already stops the aim ray; listed so this list is the whole truth).
        v.push((Vec3::new(LEDGE.x, height(LEDGE.x, LEDGE.y) + 1.5, LEDGE.y), 2.1));
        // MERGE: the area packages' blockers plug in here.
        v.extend(super::glades::sky_blockers()); // gates, village, crowns, canopies, astrolabe
        v.extend(super::orchard::sky_blockers()); // wishing trees: bark and blossom crowns (js/orchard.js:65, 205)
        v.extend(super::wonder::sky_blockers()); // floating islands and rotors (js/wonder.js:173, 176)
        v.extend(super::ridge::sky_blockers()); // ridge sprays and seed heads (js/ridge.js:76)
        v
    });
    &BLOCKERS
}

/// Does a ray from `origin` along `dir` (unit) meet any [`sky_blockers`] sphere ahead of it?
pub fn sky_blocked(origin: Vec3, dir: Vec3) -> bool {
    sky_blockers().iter().any(|&(c, r)| {
        let oc = c - origin;
        let along = oc.dot(dir);
        let d2 = oc.length_squared() - along * along;
        d2 < r * r && along + (r * r - d2).sqrt() > 0.0
    })
}

// ------------------------------------------------------------------------------------------------ materials

#[derive(Clone, Copy, Debug, ShaderType)]
pub struct TideUniform {
    /// gate_from_world, fixed when a tide begins (js/tide.js `toGate`).
    to_gate: Mat4,
    /// x = `globals.time` when the tide began, y = 1 while it runs.
    clock: Vec4,
    /// The pod's path: 7 segments x (x, y, z) cubic coefficients.
    path: [Vec4; 21],
}

impl Default for TideUniform {
    fn default() -> Self {
        let mut path = [Vec4::ZERO; 21];
        for s in 0..7 {
            let c = segment(&PATH, s, Curve::Centripetal);
            path[s * 3..s * 3 + 3].copy_from_slice(&c);
        }
        Self { to_gate: Mat4::IDENTITY, clock: Vec4::new(0.0, 0.0, 0.0, 0.0), path }
    }
}

/// Which part of the tide a [`TideMaterial`] draws (a shader def each, one material type so one set of per-frame
/// material systems).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    /// The whales' skin, fins and beads (migrant and pod), opaque, portal-clipped.
    Whale,
    /// The gorge painting behind the gate, opaque.
    Gorge,
    /// Every additive part of the event.
    Air,
}

/// The tide's material: one look per asset, three assets.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
#[bind_group_data(Look)]
pub struct TideMaterial {
    #[uniform(0)]
    pub tide: TideUniform,
    /// The sky painting (valley.jpg), for the whales' aerial perspective and the gorge's sky.
    #[texture(1)]
    #[sampler(2)]
    pub valley: Option<Handle<Image>>,
    /// The gorge painting (cloudfall.jpg).
    #[texture(3)]
    #[sampler(4)]
    pub cliff: Option<Handle<Image>>,
    pub look: Look,
}

impl From<&TideMaterial> for Look {
    fn from(m: &TideMaterial) -> Self {
        m.look
    }
}

impl Material for TideMaterial {
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        if self.look == Look::Air { AlphaMode::Add } else { AlphaMode::Opaque }
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let look = key.bind_group_data;
        let def = match look {
            Look::Whale => "TIDE_WHALE",
            Look::Gorge => "TIDE_GORGE",
            Look::Air => "TIDE_AIR",
        };
        descriptor.primitive.cull_mode = None;
        descriptor.vertex.shader_defs.push(def.into());
        if let Some(f) = descriptor.fragment.as_mut() {
            f.shader_defs.push(def.into());
        }
        if look == Look::Air {
            if let Some(ds) = descriptor.depth_stencil.as_mut() {
                ds.depth_write_enabled = Some(false);
            }
            // three.js AdditiveBlending (the shader premultiplies).
            let add = BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::One, operation: BlendOperation::Add };
            let keep = BlendComponent { src_factor: BlendFactor::Zero, dst_factor: BlendFactor::One, operation: BlendOperation::Add };
            if let Some(f) = descriptor.fragment.as_mut() {
                for t in f.targets.iter_mut().flatten() {
                    t.blend = Some(BlendState { color: add, alpha: keep });
                }
            }
        }
        Ok(())
    }
}

// ------------------------------------------------------------------------------------------------ the event

/// The running tide, if any.
#[derive(Resource, Default)]
pub struct MoonTide {
    /// `Time::elapsed_secs` when it began (moved forward while held).
    start: Option<f32>,
    /// Dev aid (F7): freeze the tide's clock, to compare a moment with three.js.
    held: bool,
    whale: Handle<TideMaterial>,
    gorge: Handle<TideMaterial>,
    air: Handle<TideMaterial>,
}

impl MoonTide {
    /// Seconds since the tide began.
    pub fn age(&self, time: &Time) -> Option<f32> {
        self.start.map(|s| time.elapsed_secs() - s)
    }
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum TidePart {
    /// In the tide's root frame (the summoning point, facing the cast).
    Root,
    /// In the gate's frame.
    Gate,
}

#[derive(Component)]
struct Migrant;

/// js/tide.js `gate`: in the root frame, 24 m ahead and 10 m up, tilted towards the caster.
fn gate_local() -> Transform {
    Transform::from_xyz(-6.0, 10.0, -22.0).with_rotation(Quat::from_rotation_y(0.26) * Quat::from_rotation_x(0.34))
}

/// Start a tide from a cast (js/tide.js `begin`): Reveal › Hidden into open sky.
#[allow(clippy::too_many_arguments)]
fn summon(
    time: Res<Time>,
    mut casts: MessageReader<CastReleased>,
    mut resets: MessageReader<super::ResetMeadow>,
    mut tide: ResMut<MoonTide>,
    rig: Query<&GlobalTransform, With<XrRig>>,
    head: Query<&GlobalTransform, With<XrHead>>,
    mut parts: Query<(&TidePart, &mut Transform, &mut Visibility)>,
    mut materials: ResMut<Assets<TideMaterial>>,
) {
    if resets.read().count() > 0 && tide.start.is_some() {
        // js/input.js resetYard: tide.stop().
        tide.start = Some(time.elapsed_secs() - LENGTH - 1.0);
    }
    for ev in casts.read() {
        let sky_reveal = ev.steps.len() == 1 && ev.steps[0].verb == "Reveal" && ev.steps[0].form == "Hidden" && ev.aim.open_sky;
        if !sky_reveal || tide.start.is_some() {
            continue;
        }
        let player = rig.single().map(|t| t.translation()).unwrap_or_default();
        // Follow the aiming hand. Directly overhead, use the viewer's heading.
        let mut forward = ev.aim.dir;
        if Vec2::new(forward.x, forward.z).length() < 0.1 {
            forward = head.single().map(|h| *h.forward()).unwrap_or(Vec3::NEG_Z);
        }
        let root = Transform::from_translation(player).with_rotation(Quat::from_rotation_y((-forward.x).atan2(-forward.z)));
        let gate = root * gate_local();
        let to_gate = gate.to_matrix().inverse();
        let clock = Vec4::new(time.elapsed_secs_wrapped(), 1.0, 0.0, 0.0);
        tide.start = Some(time.elapsed_secs());
        tide.held = false;
        set_clock(&tide, &mut materials, Some(to_gate), clock);
        for (part, mut t, mut v) in &mut parts {
            *t = if *part == TidePart::Gate { gate } else { root };
            *v = Visibility::Inherited;
        }
        crate::event!("moon tide begins (aim {:.2}, {:.2}, {:.2})", ev.aim.dir.x, ev.aim.dir.y, ev.aim.dir.z);
    }
}

fn set_clock(
    tide: &MoonTide,
    materials: &mut Assets<TideMaterial>,
    to_gate: Option<Mat4>,
    clock: Vec4,
) {
    let apply = |u: &mut TideUniform| {
        if let Some(m) = to_gate {
            u.to_gate = m;
        }
        u.clock = clock;
    };
    for h in [&tide.whale, &tide.gorge, &tide.air] {
        if let Some(mut m) = materials.get_mut(h) {
            apply(&mut m.tide);
        }
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// js/tide.js `update` while a tide runs: the sky tint, the gate's visibility and the end. Everything else
/// animates in the shader.
#[allow(clippy::too_many_arguments)]
fn run_tide(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut tide: ResMut<MoonTide>,
    mut parts: Query<(&TidePart, &mut Visibility)>,
    skies: Query<&MeshMaterial3d<SkyMaterial>>,
    mut sky_materials: ResMut<Assets<SkyMaterial>>,
    mut materials: ResMut<Assets<TideMaterial>>,
) {
    let Some(age) = tide.age(&time) else { return };
    if keys.just_pressed(KeyCode::F7) {
        tide.held = !tide.held;
        crate::event!("moon tide {} at {age:.3} s", if tide.held { "held" } else { "released" });
    }
    if tide.held {
        let dt = time.delta_secs();
        if let Some(s) = tide.start.as_mut() {
            *s += dt;
        }
        let held = tide.age(&time).unwrap_or(0.0);
        let clock = Vec4::new(time.elapsed_secs_wrapped() - held, 1.0, 0.0, 0.0);
        set_clock(&tide, &mut materials, None, clock);
    }
    let age = tide.age(&time).unwrap_or(0.0);
    let done = age > LENGTH;
    let light = if done { 0.0 } else { smooth(0.0, 1.8, age) * (1.0 - smooth(12.0, 16.5, age)) };
    for m in &skies {
        if let Some(mut sky) = sky_materials.get_mut(&m.0) {
            sky.tint_amount = light;
        }
    }
    // The gate closes at 10.7 s (js/tide.js `gate.visible = open > 0.001`).
    let gate_open = age < 10.7;
    for (part, mut v) in &mut parts {
        let show = !done && (*part == TidePart::Root || gate_open);
        let want = if show { Visibility::Inherited } else { Visibility::Hidden };
        if *v != want {
            *v = want;
        }
    }
    if done {
        tide.start = None;
        tide.held = false;
        set_clock(&tide, &mut materials, None, Vec4::new(0.0, 0.0, 0.0, 0.0));
        crate::event!("moon tide ends");
    }
}

/// js/tide.js `update`: the solitary whale circles beyond the glades at 111 m.
fn swim_migrant(time: Res<Time>, mut q: Query<&mut Transform, With<Migrant>>) {
    let a = 0.008 * time.elapsed_secs() - 0.576;
    for mut t in &mut q {
        t.translation = Vec3::new(-111.0 * a.sin(), 35.0 + 3.0 * (a * 4.0).sin(), -111.0 * a.cos());
        // Euler (x, y, z, "YXZ").
        t.rotation = Quat::from_rotation_y(PI + a) * Quat::from_rotation_x(-0.39 + 0.12 * (a * 5.0).sin()) * Quat::from_rotation_z(0.08 * (a * 4.0).cos());
    }
}

// ------------------------------------------------------------------------------------------------ spawning

pub fn spawn(ctx: &mut WorldCtx) {
    let valley = ctx.textures.load(&ctx.assets, "textures/valley.jpg", false);
    let cloudfall = ctx.textures.load(&ctx.assets, "textures/cloudfall.jpg", false);
    let uniform = TideUniform::default();
    let material = |look, cliff| TideMaterial { tide: uniform, valley: Some(valley.clone()), cliff, look };
    let whale = ctx.assets.add(material(Look::Whale, None));
    let gorge = ctx.assets.add(material(Look::Gorge, Some(cloudfall)));
    let air = ctx.assets.add(material(Look::Air, None));
    ctx.commands.insert_resource(MoonTide { start: None, held: false, whale: whale.clone(), gorge: gorge.clone(), air: air.clone() });

    let shapes = Shapes::new();
    let quiet = || (NotShadowCaster, NotShadowReceiver);

    // The migrant: body and fins, one mesh. Its swimming bends it by up to ~1.5 m: pad the bounds.
    let mut m = Builder::default();
    shapes.whale(&mut m, 3.0, false);
    ctx.commands.spawn((
        Name::new("MigrantWhale"),
        Migrant,
        Mesh3d(ctx.meshes.add(m.mesh())),
        MeshMaterial3d(whale.clone()),
        Transform::from_scale(Vec3::new(4.52, 3.38, 4.07)),
        Aabb::from_min_max(Vec3::new(-6.6, -2.6, -4.6), Vec3::new(5.0, 3.6, 4.6)),
        NoAutoAabb,
        quiet(),
    ));

    // The pod: three visitors (js/tide.js `visitor(1.48 / 0.58 / 0.41)`), placed by the vertex shader.
    let mut pod = Builder::default();
    for i in 0..3 {
        shapes.whale(&mut pod, i as f32, true);
    }
    let hidden = Visibility::Hidden;
    ctx.commands.spawn((Name::new("TidePod"), TidePart::Root, Mesh3d(ctx.meshes.add(pod.mesh())), MeshMaterial3d(whale), Transform::default(), hidden, NoFrustumCulling, quiet()));

    // The gorge painting (js/tide.js `opening`), in the gate's frame.
    let mut g = Builder::default();
    surface(&mut g, 96, 80, 0.0, 0.0, |u, v| {
        let x = (u - 0.5) * 3.6;
        let y = (v - 0.5) * 3.6;
        let west = 1.0 - smooth(-0.52, -0.18, x + 0.11 * y);
        let east = smooth(0.53, 0.91, x - 0.16 * y);
        let cliffs = west.max(east) * (1.0 - smooth(0.23, 0.84, y));
        let cloud = 1.0 - smooth(-0.96, -0.57, y);
        let depth = 135.0 - 93.0 * cliffs.max(cloud);
        // Reference rays from the trailhead projected onto the relief; the margin covers head movement.
        let scale = 1.0 + depth / 24.6;
        Vec3::new(x * 6.32 * scale, y * 6.32 * scale, -depth)
    });
    ctx.commands.spawn((Name::new("TideGorge"), TidePart::Gate, Mesh3d(ctx.meshes.add(g.mesh())), MeshMaterial3d(gorge), Transform::default(), hidden, NoFrustumCulling, quiet()));

    // Everything additive, one mesh in the root frame.
    let mut a = Builder::default();
    // js/tide.js curtains: two wind-streak bands 41 m out.
    for i in 0..2 {
        let fi = i as f32;
        surface(&mut a, 180, 4, 0.0, 0.0, |u, v| Vec3::new(130.0 * (u - 0.5), 10.0 + fi * 10.0 + v * 24.0, -41.0 + 8.0 * (12.0 * u + fi * 4.0).sin()));
    }
    // Glitter: seeds (u, v, h) per point, drawn as pixel-sized quads.
    let mut rng = Lcg(0x7149_de5d);
    for _ in 0..GLITTER {
        let s = Vec3::new(rng.next(), rng.next(), rng.next());
        a.quad(s, 1.0, 0.0, Color::WHITE);
    }
    // The gate's haze and spark sprites.
    let gl = gate_local();
    a.quad(gl.transform_point(Vec3::new(0.0, 0.0, -0.5)), 2.0, 0.0, hex(0xffd080));
    a.quad(gl.transform_point(Vec3::new(0.0, 0.0, 0.1)), 2.0, 1.0, hex(0xffdf91));
    // Crown halos (visitor-local centres).
    for i in 0..3 {
        a.quad(Vec3::new(2.08, 2.26, 0.0), 3.0, i as f32, hex(0xffb747));
    }
    // Wakes: two ribbons of 73 x 2 vertices, (index, row) in the position.
    for side in [-1.0f32, 1.0] {
        let base = a.pos.len() as u32;
        for j in 0..2 {
            for i in 0..=72 {
                a.vertex(Vec3::new(i as f32, if j == 0 { -1.0 } else { 1.0 }, 0.0), Vec3::Y, [i as f32 / 72.0, j as f32], [4.0, side], Color::WHITE);
            }
        }
        grid_indices(&mut a.idx, base, 72, 1);
    }
    ctx.commands.spawn((Name::new("TideAir"), TidePart::Root, Mesh3d(ctx.meshes.add(a.mesh())), MeshMaterial3d(air), Transform::default(), hidden, NoFrustumCulling, quiet()));
}

/// Glitter seeds (three.js used Math.random per load).
struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

// ------------------------------------------------------------------------------------------------ geometry

/// Mesh under construction. Every tide mesh carries POSITION, NORMAL, UV_0, UV_1 (kind, extra) and COLOR.
#[derive(Default)]
struct Builder {
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    uv_b: Vec<[f32; 2]>,
    col: Vec<[f32; 4]>,
    idx: Vec<u32>,
}

impl Builder {
    fn vertex(&mut self, p: Vec3, n: Vec3, uv: [f32; 2], uv_b: [f32; 2], c: Color) {
        self.pos.push(p.to_array());
        self.nor.push(n.to_array());
        self.uv.push(uv);
        self.uv_b.push(uv_b);
        self.col.push(c.to_linear().to_f32_array());
    }

    /// A quad of four corners at one centre (corner in UV_0, -1..1), for camera-facing sprites and points.
    fn quad(&mut self, centre: Vec3, kind: f32, extra: f32, c: Color) {
        let base = self.pos.len() as u32;
        for k in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
            self.vertex(centre, Vec3::Z, k, [kind, extra], c);
        }
        self.idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Append a mesh (positions, normals, indices) under `t`.
    fn add_mesh(&mut self, mesh: &Mesh, t: Transform, kind: f32, extra: f32, c: Color) {
        let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return };
        let n = match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
            Some(VertexAttributeValues::Float32x3(n)) => n.clone(),
            _ => vec![[0.0, 1.0, 0.0]; p.len()],
        };
        let m = t.to_matrix();
        let nm = Mat3::from_mat4(m).inverse().transpose();
        let base = self.pos.len() as u32;
        for (v, nv) in p.iter().zip(&n) {
            self.vertex(m.transform_point3(Vec3::from_array(*v)), (nm * Vec3::from_array(*nv)).normalize_or_zero(), [0.0, 0.0], [kind, extra], c);
        }
        if let Some(ix) = mesh.indices() {
            self.idx.extend(ix.iter().map(|i| base + i as u32));
        }
    }

    fn mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.nor)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.uv_b)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.col)
            .with_inserted_indices(Indices::U32(self.idx))
    }
}

/// js/tide.js `surface` grid indices.
fn grid_indices(idx: &mut Vec<u32>, base: u32, cols: u32, rows: u32) {
    for j in 0..=rows {
        for i in 0..=cols {
            let k = j * (cols + 1) + i;
            if i * j != 0 {
                idx.extend_from_slice(&[base + k - cols - 2, base + k - 1, base + k, base + k - cols - 2, base + k, base + k - cols - 1]);
            }
        }
    }
}

/// js/tide.js `surface(cols, rows, fn)`: a (cols+1) x (rows+1) grid with uv = (i/cols, j/rows) and
/// `computeVertexNormals` (area-weighted face normals, seams not shared).
fn surface(b: &mut Builder, cols: u32, rows: u32, kind: f32, extra: f32, f: impl Fn(f32, f32) -> Vec3) {
    let base = b.pos.len() as u32;
    let mut pts = Vec::new();
    for j in 0..=rows {
        for i in 0..=cols {
            pts.push((f(i as f32 / cols as f32, j as f32 / rows as f32), [i as f32 / cols as f32, j as f32 / rows as f32]));
        }
    }
    let mut idx = Vec::new();
    grid_indices(&mut idx, 0, cols, rows);
    let mut nor = vec![Vec3::ZERO; pts.len()];
    for t in idx.chunks(3) {
        let (a, bb, c) = (pts[t[0] as usize].0, pts[t[1] as usize].0, pts[t[2] as usize].0);
        let n = (c - bb).cross(a - bb);
        for &k in t {
            nor[k as usize] += n;
        }
    }
    for (k, (p, uv)) in pts.iter().enumerate() {
        b.vertex(*p, nor[k].normalize_or_zero(), *uv, [kind, extra], Color::WHITE);
    }
    b.idx.extend(idx.iter().map(|i| base + i));
}

#[derive(Clone, Copy)]
enum Curve {
    Centripetal,
    /// Uniform Catmull-Rom with this tension.
    Uniform(f32),
}

/// THREE.CatmullRomCurve3 (open) segment `s`: per axis the cubic (c0, c1, c2, c3) over the segment's weight 0..1.
fn segment(points: &[Vec3], s: usize, curve: Curve) -> [Vec4; 3] {
    let l = points.len();
    let p0 = if s > 0 { points[s - 1] } else { points[0] * 2.0 - points[1] };
    let p1 = points[s];
    let p2 = points[s + 1];
    let p3 = if s + 2 < l { points[s + 2] } else { points[l - 1] * 2.0 - points[l - 2] };
    let init = |x0: f32, x1: f32, t0: f32, t1: f32| Vec4::new(x0, t0, -3.0 * x0 + 3.0 * x1 - 2.0 * t0 - t1, 2.0 * x0 - 2.0 * x1 + t0 + t1);
    let mut out = [Vec4::ZERO; 3];
    for (k, o) in out.iter_mut().enumerate() {
        let (x0, x1, x2, x3) = (p0[k], p1[k], p2[k], p3[k]);
        *o = match curve {
            Curve::Uniform(tension) => init(x1, x2, tension * (x2 - x0), tension * (x3 - x1)),
            Curve::Centripetal => {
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
                let t1 = ((x1 - x0) / dt0 - (x2 - x0) / (dt0 + dt1) + (x2 - x1) / dt1) * dt1;
                let t2 = ((x2 - x1) / dt1 - (x3 - x1) / (dt1 + dt2) + (x3 - x2) / dt2) * dt1;
                init(x1, x2, t1, t2)
            }
        };
    }
    out
}

/// THREE.CatmullRomCurve3.getPoint(t).
fn curve_point(points: &[Vec3], t: f32, curve: Curve) -> Vec3 {
    let l = points.len();
    let p = (l - 1) as f32 * t;
    let mut s = p.floor();
    let mut w = p - s;
    if w == 0.0 && s as usize == l - 1 {
        s = (l - 2) as f32;
        w = 1.0;
    }
    let c = segment(points, s as usize, curve);
    Vec3::from_array(c.map(|c| c.x + w * (c.y + w * (c.z + w * c.w))))
}

/// js/tide.js `path`: the pod's swim from the gate, past and over the garden (root frame).
const PATH: [Vec3; 8] = [
    Vec3::new(-6.0, 10.0, -22.0),
    Vec3::new(-5.0, 9.0, -17.0),
    Vec3::new(-2.3, 7.7, -12.0),
    Vec3::new(2.0, 7.0, -9.6),
    Vec3::new(8.0, 8.4, -8.4),
    Vec3::new(16.0, 13.0, -12.0),
    Vec3::new(28.0, 19.0, -21.0),
    Vec3::new(49.0, 36.0, -46.0),
];

/// js/tide.js `profile`: cross sections from the tail stock to the broad, rounded forehead.
const PROFILE: [Vec3; 10] = [
    Vec3::new(-4.7, 0.08, 0.12),
    Vec3::new(-4.15, 0.23, 0.23),
    Vec3::new(-3.0, 0.46, 0.46),
    Vec3::new(-1.4, 0.94, 0.98),
    Vec3::new(0.4, 1.38, 1.42),
    Vec3::new(1.9, 1.53, 1.56),
    Vec3::new(3.16, 1.33, 1.47),
    Vec3::new(4.04, 0.85, 1.04),
    Vec3::new(4.37, 0.39, 0.48),
    Vec3::new(4.46, 0.0, 0.0),
];

/// The shared bead shapes (js/tide.js `sphere`, crown torus, jewel octahedron).
struct Shapes {
    sphere: Mesh,
    torus: Mesh,
    octahedron: Mesh,
}

impl Shapes {
    fn new() -> Self {
        Self { sphere: super::ornament::sphere(20, 14), torus: super::ornament::torus(0.88, 0.026, 8, 64), octahedron: super::ornament::octahedron() }
    }

    /// One whale in its own frame: body (kind 0), fins (kind 1) and, for a visitor, eyes, crown and jewel (kind 2).
    /// `who` is the visitor index (0..2), or 3 for the migrant.
    fn whale(&self, b: &mut Builder, who: f32, visitor: bool) {
        surface(b, 86, 52, 0.0, who, |u, v| {
            let p = curve_point(&PROFILE, u, Curve::Uniform(0.46));
            Vec3::new(p.x, p.y * (v * TAU).sin() - 0.12 * (p.x - 2.6).max(0.0), p.z * (v * TAU).cos())
        });
        for side in [-1.0f32, 1.0] {
            surface(b, 32, 18, 1.0, who, |u, v| {
                let w = (u * PI).sin().powf(0.64);
                Vec3::new(
                    1.43 - 3.83 * u + (v - 0.5) * (1.48 * w + 0.55 * (1.0 - u)),
                    -0.48 + 0.38 * w * (PI * v).sin() + 0.41 * u * u,
                    side * (1.02 + 3.68 * u + 0.4 * w),
                )
            });
            surface(b, 32, 16, 1.0, who, |u, v| {
                let w = (u * PI).sin().powf(0.71);
                Vec3::new(-4.44 - 1.55 * u + (v - 0.5) * (1.33 * w + 0.52 * (1.0 - u)), 0.15 * w + 0.22 * u * u, side * 2.48 * u)
            });
        }
        if !visitor {
            return;
        }
        let gold = hex(0xffefb0);
        let dark = hex(0x141538);
        let bead = |b: &mut Builder, frame: Transform, c: Color, pos: Vec3, scale: Vec3| {
            b.add_mesh(&self.sphere, frame * Transform::from_translation(pos).with_scale(scale), 2.0, who, c);
        };
        for s in [-1.0f32, 1.0] {
            let eye = Transform::from_xyz(3.14, -0.09, s * 1.47).with_rotation(Quat::from_rotation_y(s * 0.29));
            bead(b, eye, gold, Vec3::ZERO, Vec3::new(0.225, 0.222, 0.077));
            bead(b, eye, dark, Vec3::new(0.0, 0.0, s * 0.052), Vec3::new(0.19, 0.19, 0.082));
            bead(b, eye, gold, Vec3::new(0.047, 0.066, s * 0.133), Vec3::splat(0.055));
            bead(b, eye, gold, Vec3::new(-0.067, -0.065, s * 0.127), Vec3::splat(0.024));
            for i in 0..4 {
                let fi = i as f32;
                bead(b, Transform::IDENTITY, gold, Vec3::new(2.7 - fi * 0.17, 0.12 + 0.13 * fi.sin(), s * 1.544), Vec3::splat(0.046 - fi * 0.006));
            }
        }
        // A tilted solar crown, with a single suspended wish.
        let crown = Transform::from_xyz(2.08, 1.91, 0.0).with_rotation(Quat::from_rotation_x(1.21) * Quat::from_rotation_z(0.2));
        b.add_mesh(&self.torus, crown, 2.0, who, gold);
        b.add_mesh(&self.octahedron, Transform::from_xyz(2.08, 2.26, 0.0).with_scale(Vec3::new(0.22, 0.22 * 1.56, 0.22)), 2.0, who, gold);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_sky_above_the_spawn_and_cottages_block_it() {
        let eye = Vec3::new(0.0, height(0.0, 0.0) + 1.3, 0.0);
        assert!(!sky_blocked(eye, Vec3::Y));
        assert!(!sky_blocked(eye, Vec3::new(0.0, 0.77, -0.64).normalize()));
        let (x, z, s) = garden::COTTAGES[3];
        let roof = garden::cottage_transform(x, z, s).transform_point(Vec3::new(0.0, 2.0, 0.0));
        assert!(sky_blocked(eye, (roof - eye).normalize()));
    }

    #[test]
    fn curves_pass_through_their_points() {
        for (k, p) in PATH.iter().enumerate() {
            assert!(curve_point(&PATH, k as f32 / 7.0, Curve::Centripetal).distance(*p) < 1e-4, "path point {k}");
        }
        assert!(curve_point(&PROFILE, 1.0, Curve::Uniform(0.46)).distance(PROFILE[9]) < 1e-5);
    }
}
