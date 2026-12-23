//! Batched additive particles: sparks and ambient motes that cost a handful of draws whatever their count.
//!
//! Neither kind is an entity per particle. Both are baked into a few meshes and moved in a vertex shader
//! (`particles/sparks.wgsl`, `particles/motes.wgsl`), so there is no per-particle transform to write,
//! propagate, cull or extract, and no per-particle draw in the (depth-sorted) transparent pass.
//!
//! - **Sparks** ([`Sparks`]): short-lived glows that fly from a start point with a velocity, optionally slowed by
//!   drag, and shrink as they age. Call [`Sparks::emit`] from any `Update` system. Live sparks are kept in
//!   [`SPARK_CHUNKS`] pooled meshes (one draw each while any of their sparks is alive, hidden otherwise); a pool
//!   mesh is only rewritten on frames that add sparks to it. Each spark is drawn as an eye-facing disc, which is
//!   what an unlit, uniformly coloured additive sphere looks like.
//! - **Motes** ([`MoteField`]): a fixed swarm of ambient glows (fireflies, pollen, dust) that loop forever on
//!   the GPU. Spawn one `MoteField` with every mote in it: one mesh, one draw, no per-mote entities.
//!
//! All of it is unlit, additively blended (order independent), unfogged and casts no shadows.

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

/// Most sparks alive at once. [`Sparks::emit`] refuses more.
pub const MAX_SPARKS: usize = 700;
/// Pooled spark meshes, so at most this many draws for all sparks.
pub const SPARK_CHUNKS: usize = 4;
const CHUNK_CAP: usize = MAX_SPARKS.div_ceil(SPARK_CHUNKS) + 1;
/// Corners of a spark's disc.
const SIDES: u16 = 12;

pub struct ParticlesPlugin;

impl Plugin for ParticlesPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "particles/sparks.wgsl");
        embedded_asset!(app, "particles/motes.wgsl");
        app.add_plugins((MaterialPlugin::<SparkMaterial>::default(), MaterialPlugin::<MoteMaterial>::default()))
            .init_resource::<Sparks>()
            .add_systems(Startup, setup_sparks)
            .add_systems(First, tick_spark_clock)
            .add_systems(
                PostUpdate,
                (upload_sparks, build_mote_fields).before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
            );
    }
}

/// The base look shared by sparks and motes: the vertex colour is the colour.
fn glow_base() -> StandardMaterial {
    StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        alpha_mode: AlphaMode::Add,
        fog_enabled: false,
        ..default()
    }
}

// ---------------------------------------------------------------------------------------------- sparks

pub type SparkMaterial = ExtendedMaterial<StandardMaterial, SparkFlight>;

/// Vertex stage that flies sparks from their spawn data.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub struct SparkFlight {}

impl MaterialExtension for SparkFlight {
    fn vertex_shader() -> ShaderRef {
        "embedded://forge/particles/sparks.wgsl".into()
    }
}

/// One spark to [`emit`](Sparks::emit).
#[derive(Clone, Copy, Debug)]
pub struct Spark {
    /// Where it starts (world space).
    pub pos: Vec3,
    /// Starting velocity (m/s).
    pub vel: Vec3,
    /// Seconds until it vanishes.
    pub life: f32,
    /// Starting radius (m).
    pub size: f32,
    /// Radius at the end of its life, as a fraction of `size` (it shrinks linearly).
    pub end_size: f32,
    /// Velocity decays as `exp(-drag * t)`; 0 flies straight on.
    pub drag: f32,
    pub color: Color,
}

impl Spark {
    pub fn new(pos: Vec3, vel: Vec3, life: f32, size: f32, color: Color) -> Self {
        Self { pos, vel, life, size, end_size: 0.25, drag: 0.0, color }
    }
}

#[derive(Clone, Copy)]
struct Live {
    spark: Spark,
    /// Spawn time on the shader's clock (`Time::elapsed_secs_wrapped`, which is `globals.time`).
    born: f32,
    /// When it dies on the unwrapped clock (`Time::elapsed_secs`).
    dies: f32,
}

struct Chunk {
    entity: Entity,
    mesh: Handle<Mesh>,
    sparks: Vec<Live>,
    dirty: bool,
    shown: bool,
}

/// Every live spark. Emit with [`Sparks::emit`]; they are drawn and retired on their own.
#[derive(Resource, Default)]
pub struct Sparks {
    chunks: Vec<Chunk>,
    active: usize,
    /// Sparks alive this frame.
    count: usize,
    now: f32,
    clock: f32,
}

impl Sparks {
    /// Sparks alive now.
    pub fn live(&self) -> usize {
        self.count
    }

    /// Launch a spark. Returns false (and drops it) when [`MAX_SPARKS`] are already alive.
    pub fn emit(&mut self, spark: Spark) -> bool {
        if self.chunks.is_empty() || self.count >= MAX_SPARKS {
            return false;
        }
        let now = self.now;
        if self.chunks[self.active].sparks.len() >= CHUNK_CAP {
            // Move on to the pool mesh with the fewest live sparks and drop its dead ones.
            let alive = |c: &Chunk| c.sparks.iter().filter(|s| s.dies > now).count();
            let next = (0..self.chunks.len()).min_by_key(|&i| alive(&self.chunks[i])).unwrap_or(0);
            let c = &mut self.chunks[next];
            c.sparks.retain(|s| s.dies > now);
            c.dirty = true;
            self.active = next;
            if c.sparks.len() >= CHUNK_CAP {
                return false;
            }
        }
        let c = &mut self.chunks[self.active];
        c.sparks.push(Live { spark, born: self.clock, dies: now + spark.life });
        c.dirty = true;
        self.count += 1;
        true
    }
}

fn setup_sparks(
    mut commands: Commands,
    mut sparks: ResMut<Sparks>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<SparkMaterial>>,
) {
    let mat = materials.add(SparkMaterial { base: glow_base(), extension: SparkFlight {} });
    sparks.chunks = (0..SPARK_CHUNKS)
        .map(|_| {
            let mesh = meshes.add(spark_mesh(&[]));
            let entity = commands
                .spawn((
                    Name::new("Sparks"),
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(mat.clone()),
                    Transform::default(),
                    Visibility::Hidden,
                    // Sparks fly in the shader, so the mesh's own bounds don't cover them.
                    NoFrustumCulling,
                    NotShadowCaster,
                ))
                .id();
            Chunk { entity, mesh, sparks: Vec::new(), dirty: false, shown: false }
        })
        .collect();
}

fn tick_spark_clock(time: Res<Time>, mut sparks: ResMut<Sparks>) {
    let now = time.elapsed_secs();
    sparks.now = now;
    sparks.clock = time.elapsed_secs_wrapped();
    sparks.count = sparks.chunks.iter().map(|c| c.sparks.iter().filter(|s| s.dies > now).count()).sum();
}

// Per vertex (the same for every corner of one spark): POSITION = start, NORMAL = (corner cos, sin, 0),
// TANGENT = (velocity, drag), UV_0 = (spawn time on globals.time, life), UV_1 = (size, end size fraction),
// COLOR = linear colour.
fn spark_mesh(sparks: &[Live]) -> Mesh {
    // An empty pool mesh still holds one dead spark, so the GPU side never sees an empty mesh.
    let dead = [Live { spark: Spark::new(Vec3::ZERO, Vec3::ZERO, 0.0, 0.0, Color::NONE), born: 0.0, dies: 0.0 }];
    let list = if sparks.is_empty() { &dead[..] } else { sparks };
    let n = list.len() * SIDES as usize;
    let (mut pos, mut nor, mut vel, mut uv, mut uv_b, mut col) = (
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
    );
    let mut idx = Vec::with_capacity(list.len() * (SIDES as usize - 2) * 3);
    for (i, l) in list.iter().enumerate() {
        let s = &l.spark;
        let c = s.color.to_linear().to_f32_array();
        let base = (i * SIDES as usize) as u16;
        for k in 0..SIDES {
            let a = k as f32 / SIDES as f32 * std::f32::consts::TAU;
            pos.push(s.pos.to_array());
            nor.push([a.cos(), a.sin(), 0.0]);
            vel.push([s.vel.x, s.vel.y, s.vel.z, s.drag]);
            uv.push([l.born, s.life]);
            uv_b.push([s.size, s.end_size]);
            col.push(c);
        }
        for k in 1..SIDES - 1 {
            idx.extend_from_slice(&[base, base + k, base + k + 1]);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, vel)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, uv_b)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
        .with_inserted_indices(Indices::U16(idx))
}

/// Rewrite the pool meshes that gained sparks this frame and hide the ones whose sparks have all died.
fn upload_sparks(mut sparks: ResMut<Sparks>, mut meshes: ResMut<Assets<Mesh>>, mut vis: Query<&mut Visibility>) {
    let now = sparks.now;
    for c in &mut sparks.chunks {
        let alive = c.sparks.iter().any(|s| s.dies > now);
        if !alive {
            c.sparks.clear();
            c.dirty = false;
        } else if c.dirty {
            c.sparks.retain(|s| s.dies > now);
            let _ = meshes.insert(&c.mesh, spark_mesh(&c.sparks));
            c.dirty = false;
        }
        if alive != c.shown
            && let Ok(mut v) = vis.get_mut(c.entity)
        {
            *v = if alive { Visibility::Inherited } else { Visibility::Hidden };
            c.shown = alive;
        }
    }
}

// ----------------------------------------------------------------------------------------------- motes

pub type MoteMaterial = ExtendedMaterial<StandardMaterial, MoteDrift>;

/// Vertex stage that moves ambient motes.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub struct MoteDrift {}

impl MaterialExtension for MoteDrift {
    fn vertex_shader() -> ShaderRef {
        "embedded://forge/particles/motes.wgsl".into()
    }
}

/// How a mote moves, forever, on the GPU. `t` is seconds since startup and `p` the mote's phase.
#[derive(Clone, Copy, Debug)]
pub enum MoteMotion {
    /// Lazy orbit around its position: offset `(sin(0.4t + p) r, sin(0.9t + 2p) bob, cos(0.31t + 1.7p) r)`.
    /// It blinks by pulsing its radius from `size` up to `blink_size` and back: with
    /// `b = 0.5 + 0.5 sin(2.3t + 3p)`, radius = `size + (blink_size - size) b²`.
    Orbit { radius: f32, bob: f32, blink_size: f32 },
    /// Rises at `speed` (m/s), wrapping from height `ceiling` back to `floor` (in the field's space: world
    /// heights when its `Transform` is the identity), and sways along x at `sin(0.3t + p) * sway` m/s.
    Rise { speed: f32, floor: f32, ceiling: f32, sway: f32 },
}

/// One ambient mote in a [`MoteField`].
#[derive(Clone, Copy, Debug)]
pub struct Mote {
    /// Orbit centre, or starting point for a rising mote (in the field's space).
    pub pos: Vec3,
    /// Radius (m).
    pub size: f32,
    /// Phase offset (radians), so motes don't move in step.
    pub phase: f32,
    pub color: Color,
    pub motion: MoteMotion,
}

/// A swarm of ambient motes drawn as one GPU-animated mesh (one draw, no per-mote entities). Spawn it with
/// every mote in it; the mesh and material are attached on the next `PostUpdate`. Each mote is a small
/// icosahedron.
#[derive(Component, Clone, Debug, Default)]
#[require(Transform, Visibility)]
pub struct MoteField {
    pub motes: Vec<Mote>,
}

// Per vertex: POSITION = mote centre, NORMAL = unit corner offset, UV_0 = (phase, size), UV_1 = (kind, 0)
// with kind 0 orbit / 1 rise, TANGENT = orbit (radius, bob, blink size, 0) or rise (speed, floor, ceiling, sway),
// COLOR = linear colour.
fn mote_mesh(motes: &[Mote]) -> Mesh {
    let ico = Sphere::new(1.0).mesh().ico(0).expect("icosahedron");
    let Some(VertexAttributeValues::Float32x3(corners)) = ico.attribute(Mesh::ATTRIBUTE_POSITION) else {
        unreachable!("sphere positions")
    };
    let tris: Vec<u32> = match ico.indices() {
        Some(Indices::U32(i)) => i.clone(),
        Some(Indices::U16(i)) => i.iter().map(|&k| k as u32).collect(),
        None => (0..corners.len() as u32).collect(),
    };
    let n = motes.len() * corners.len();
    let (mut pos, mut nor, mut uv, mut uv_b, mut tan, mut col) = (
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
    );
    let mut idx = Vec::with_capacity(motes.len() * tris.len());
    for m in motes {
        let base = pos.len() as u32;
        let c = m.color.to_linear().to_f32_array();
        let (kind, t) = match m.motion {
            MoteMotion::Orbit { radius, bob, blink_size } => (0.0, [radius, bob, blink_size, 0.0]),
            MoteMotion::Rise { speed, floor, ceiling, sway } => (1.0, [speed, floor, ceiling.max(floor + 1e-3), sway]),
        };
        for corner in corners {
            pos.push(m.pos.to_array());
            nor.push(*corner);
            uv.push([m.phase, m.size]);
            uv_b.push([kind, 0.0]);
            tan.push(t);
            col.push(c);
        }
        idx.extend(tris.iter().map(|&k| base + k));
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, uv_b)
        .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, tan)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
        .with_inserted_indices(Indices::U32(idx))
}

fn build_mote_fields(
    mut commands: Commands,
    fields: Query<(Entity, &MoteField), Changed<MoteField>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<MoteMaterial>>,
    mut mat: Local<Option<Handle<MoteMaterial>>>,
) {
    for (e, field) in &fields {
        let mat = mat.get_or_insert_with(|| materials.add(MoteMaterial { base: glow_base(), extension: MoteDrift {} }));
        commands.entity(e).insert((
            Mesh3d(meshes.add(mote_mesh(&field.motes))),
            MeshMaterial3d(mat.clone()),
            // The motes move in the shader, so the mesh's own bounds are wrong.
            NoFrustumCulling,
            NotShadowCaster,
        ));
    }
}
