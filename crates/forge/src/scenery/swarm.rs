//! Swarms: many copies of a model that each move along their own path, with the path computed in the vertex shader.
//! A school of fish, a cloud of moths, windmill sails, embers, seed silks: one mesh, one draw per view, and no CPU
//! work per copy per frame.
//!
//! On WebGL2 Bevy splits instanced batches every 23 instances and every entity costs CPU each frame (transforms,
//! visibility, extraction), so a swarm is not instanced. Every copy is baked into one mesh (like
//! [`Foliage`](super::Foliage)), and each vertex carries its copy's *path parameters* (two `vec4`s you choose,
//! plus the copy's index and a random seed). The game writes the path as WGSL: a vertex shader that turns
//! `(parameters, time, eye)` into a pose and places the model's vertex there.
//!
//! ## Rust side
//!
//! ```ignore
//! // 1. A marker type names the shader that moves this kind of swarm.
//! #[derive(TypePath, Clone, Debug)]
//! struct Koi;
//! impl SwarmMotion for Koi {
//!     fn shader() -> ShaderRef { "shaders/koi.wgsl".into() }
//! }
//! app.add_plugins(SwarmPlugin::<Koi>::default());
//!
//! // 2. Bake the copies: model mesh (local space) + per-copy parameters.
//! let mut swarm = Swarm::new();
//! for fish in school {
//!     swarm.add(&koi_mesh, SwarmInstance::new(vec4(x, y, z, radius), vec4(lane, speed, size, 0.0))
//!         .reach(vec3(x, y, z), radius + 2.0));
//! }
//! // 3. Spawn with a material (fog, alpha mode, sides, tunable `params`, live `slots`).
//! let mat = materials.add(SwarmMaterial::<Koi>::default());
//! swarm.spawn(&mut commands, &mut meshes, mat, "Koi");
//! ```
//!
//! - [`SwarmInstance::reach`] bounds where the copy can ever go (path plus model size). The swarm entity gets the
//!   union as its `Aabb`, so it is frustum culled as a whole. Without a reach on every copy it is never culled.
//! - [`SwarmMaterial::params`]: four `vec4`s of tunables for the whole swarm (speeds, fade distances...).
//! - [`SwarmMaterial::slots`]: [`SWARM_SLOTS`] `vec4`s of *live* per-copy state that the CPU changes only when an
//!   event happens (a footprint is made, a seed is struck): index it with the copy index in the shader. Mutating
//!   the material uploads one small uniform, not the mesh.
//! - Hide the whole entity (`Visibility::Hidden`) when nothing in it can be seen: zero draws.
//! - Swarms cast and receive no shadows (their motion would have to run in the shadow pass too).
//!
//! ## WGSL side
//!
//! `#import forge::swarm::{...}` gives the vertex input `SwarmVertex` (`position`/`normal` in model
//! space, `color` linear, `uv`, the parameters `a`, `b`, and `id` = (copy index, seed 0..1)), the output struct,
//! the material uniform (`swarm.params`, `swarm.slots`), and helpers: `swarm_time()`, `swarm_eye()`,
//! `rot_x/rot_y/rot_z`, `euler_xyz`/`euler_yxz` (three.js rotation orders), `fade_out`, `swarm_place` (pose ->
//! clip position, world normal, colour in sRGB-encoded display values, the undeformed model position for
//! patterns), `swarm_billboard` (eye-facing sprites), `swarm_hidden` (collapse the copy) and `swarm_finish`
//! / `swarm_unlit` / `swarm_glow` for the fragment (the paint material's colour space and three.js fog). A
//! minimal motion:
//!
//! ```wgsl
//! #import forge::swarm::{SwarmVertex, SwarmOutput, swarm_time, rot_y, swarm_place, swarm_unlit}
//! @vertex fn vertex(v: SwarmVertex) -> SwarmOutput {
//!     let angle = swarm_time() * v.b.x + v.id.y * 6.28;           // orbit speed, random start
//!     let centre = v.a.xyz + vec3(sin(angle), 0.0, cos(angle)) * v.a.w;
//!     return swarm_place(v, v.position, v.normal, centre, rot_y(angle) * v.b.z);
//! }
//! @fragment fn fragment(in: SwarmOutput) -> @location(0) vec4<f32> { return swarm_unlit(in); }
//! ```
//!
//! Paths are in the swarm entity's space (normally spawn it at the origin); `swarm_eye()` is in world space.

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoAutoAabb, NoFrustumCulling};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues};
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, VertexFormat,
};
use bevy::shader::ShaderRef;
use std::marker::PhantomData;

use super::merge::colors_rgba;

/// Live per-copy `vec4` slots in every [`SwarmMaterial`] (keep in step with `swarm.wgsl`).
pub const SWARM_SLOTS: usize = 128;

/// First per-copy path parameter (`v.a` in WGSL), the same on every vertex of a copy.
pub const ATTRIBUTE_SWARM_A: MeshVertexAttribute = MeshVertexAttribute::new("Swarm_A", 0x5357_4152_4d00_0001, VertexFormat::Float32x4);
/// Second per-copy path parameter (`v.b`).
pub const ATTRIBUTE_SWARM_B: MeshVertexAttribute = MeshVertexAttribute::new("Swarm_B", 0x5357_4152_4d00_0002, VertexFormat::Float32x4);
/// (copy index, random seed 0..1) (`v.id`).
pub const ATTRIBUTE_SWARM_ID: MeshVertexAttribute = MeshVertexAttribute::new("Swarm_Id", 0x5357_4152_4d00_0003, VertexFormat::Float32x2);

/// Names the WGSL file that moves one kind of swarm. Implement it on a marker type and add
/// [`SwarmPlugin::<YourMotion>`](SwarmPlugin).
pub trait SwarmMotion: TypePath + Clone + std::fmt::Debug + Send + Sync + 'static {
    /// A WGSL file with `vertex` and `fragment` entry points (asset path or `embedded://`), importing
    /// `forge::swarm`.
    fn shader() -> ShaderRef;
}

/// One copy in a [`Swarm`].
#[derive(Clone, Copy, Debug)]
pub struct SwarmInstance {
    /// Path parameters, free for the motion shader (`v.a`, `v.b`).
    pub a: Vec4,
    pub b: Vec4,
    /// Multiplies the model's vertex colours (white if it has none).
    pub tint: Color,
    /// A sphere (centre, radius) the copy never leaves, model included, in the swarm's space. Used for culling.
    pub reach: Option<(Vec3, f32)>,
}

impl SwarmInstance {
    pub fn new(a: Vec4, b: Vec4) -> Self {
        Self { a, b, tint: Color::WHITE, reach: None }
    }
    pub fn tint(mut self, tint: Color) -> Self {
        self.tint = tint;
        self
    }
    pub fn reach(mut self, centre: Vec3, radius: f32) -> Self {
        self.reach = Some((centre, radius));
        self
    }
}

/// A swarm being baked: copies of models with their path parameters. See the module docs.
#[derive(Default)]
pub struct Swarm {
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
    uv: Vec<[f32; 2]>,
    a: Vec<[f32; 4]>,
    b: Vec<[f32; 4]>,
    id: Vec<[f32; 2]>,
    idx: Vec<u32>,
    bounds: Option<(Vec3, Vec3)>,
    unbounded: bool,
    copies: u32,
}

impl Swarm {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one copy of `model` (a triangle list in its own space: positions, and normals, UVs and vertex colours
    /// if it has them). Returns the copy's index (`v.id.x`, and its slot in [`SwarmMaterial::slots`]).
    pub fn add(&mut self, model: &Mesh, instance: SwarmInstance) -> u32 {
        assert_eq!(model.primitive_topology(), PrimitiveTopology::TriangleList, "swarm models must be triangle lists");
        let Some(VertexAttributeValues::Float32x3(p)) = model.attribute(Mesh::ATTRIBUTE_POSITION) else {
            panic!("swarm model has no Float32x3 positions");
        };
        let n = match model.attribute(Mesh::ATTRIBUTE_NORMAL) {
            Some(VertexAttributeValues::Float32x3(n)) => Some(n),
            _ => None,
        };
        let uv = match model.attribute(Mesh::ATTRIBUTE_UV_0) {
            Some(VertexAttributeValues::Float32x2(u)) => Some(u),
            _ => None,
        };
        let own = model.attribute(Mesh::ATTRIBUTE_COLOR).map(colors_rgba);
        let tint = Vec4::from(instance.tint.to_linear().to_f32_array());
        let index = self.copies;
        let seed = hash(index);
        let base = self.pos.len() as u32;
        for (i, v) in p.iter().enumerate() {
            self.pos.push(*v);
            self.nor.push(n.map(|n| n[i]).unwrap_or([0.0, 1.0, 0.0]));
            self.col.push((tint * own.as_ref().map(|o| Vec4::from(o[i])).unwrap_or(Vec4::ONE)).to_array());
            self.uv.push(uv.map(|u| u[i]).unwrap_or_default());
            self.a.push(instance.a.to_array());
            self.b.push(instance.b.to_array());
            self.id.push([index as f32, seed]);
        }
        match model.indices() {
            Some(ix) => self.idx.extend(ix.iter().map(|i| base + i as u32)),
            None => self.idx.extend(base..base + p.len() as u32),
        }
        match instance.reach {
            Some((c, r)) => {
                let (lo, hi) = (c - Vec3::splat(r), c + Vec3::splat(r));
                self.bounds = Some(self.bounds.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
            }
            None => self.unbounded = true,
        }
        self.copies += 1;
        index
    }

    /// Copies added so far.
    pub fn len(&self) -> usize {
        self.copies as usize
    }
    pub fn is_empty(&self) -> bool {
        self.copies == 0
    }

    /// The bounds of every copy's reach, if every copy has one.
    pub fn aabb(&self) -> Option<Aabb> {
        if self.unbounded {
            return None;
        }
        self.bounds.map(|(lo, hi)| Aabb::from_min_max(lo, hi))
    }

    /// The baked mesh (draw it with a [`SwarmMaterial`]).
    pub fn into_mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.nor)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.col)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
            .with_inserted_attribute(ATTRIBUTE_SWARM_A, self.a)
            .with_inserted_attribute(ATTRIBUTE_SWARM_B, self.b)
            .with_inserted_attribute(ATTRIBUTE_SWARM_ID, self.id)
            .with_inserted_indices(Indices::U32(self.idx))
    }

    /// Spawn the swarm as one entity (at the origin, no shadows, culled by the copies' reach). Returns it.
    pub fn spawn<M: SwarmMotion>(
        self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        material: Handle<SwarmMaterial<M>>,
        name: &str,
    ) -> Entity {
        let aabb = self.aabb();
        let copies = self.copies;
        let verts = self.pos.len();
        let mut e = commands.spawn((
            Name::new(name.to_string()),
            Mesh3d(meshes.add(self.into_mesh())),
            MeshMaterial3d(material),
            Transform::default(),
            NotShadowCaster,
            NotShadowReceiver,
        ));
        match aabb {
            Some(aabb) => e.insert((aabb, NoAutoAabb)),
            None => e.insert(NoFrustumCulling),
        };
        info!("forge swarm: {name}: {copies} copies, {verts} vertices");
        e.id()
    }
}

fn hash(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

// ---------------------------------------------------------------------------------------------- material

#[derive(Clone, Copy, Debug, ShaderType)]
pub struct SwarmUniform {
    params: [Vec4; 4],
    slots: [Vec4; SWARM_SLOTS],
    /// x = fog on, y = textured.
    flags: Vec4,
}

/// The material that draws a [`Swarm`] with the motion `M`. One per swarm kind (or per look of it).
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
#[bind_group_data(SwarmKey)]
#[uniform(0, SwarmUniform)]
pub struct SwarmMaterial<M: SwarmMotion> {
    /// Tunables for the whole swarm (`swarm.params[0..4]` in WGSL).
    pub params: [Vec4; 4],
    /// Live per-copy state (`swarm.slots[i]`), changed from the CPU only when something happens.
    pub slots: [Vec4; SWARM_SLOTS],
    /// Optional texture (`swarm_texture`, `swarm_sampler` in WGSL); a 1x1 white image when `None`.
    #[texture(1)]
    #[sampler(2)]
    pub texture: Option<Handle<Image>>,
    /// `Opaque`, `Mask(_)` (discard in your fragment), `Blend` or `Add` (glows: see `swarm_glow`).
    pub alpha_mode: AlphaMode,
    pub double_sided: bool,
    /// three.js `Fog` from the camera's `DistanceFog`, applied by `swarm_finish` / `swarm_glow`.
    pub fog: bool,
    pub motion: PhantomData<M>,
}

impl<M: SwarmMotion> Default for SwarmMaterial<M> {
    fn default() -> Self {
        Self {
            params: [Vec4::ZERO; 4],
            slots: [Vec4::ZERO; SWARM_SLOTS],
            texture: None,
            alpha_mode: AlphaMode::Opaque,
            double_sided: false,
            fog: true,
            motion: PhantomData,
        }
    }
}

impl<M: SwarmMotion> SwarmMaterial<M> {
    pub fn with_params(mut self, params: [Vec4; 4]) -> Self {
        self.params = params;
        self
    }
    pub fn double_sided(mut self) -> Self {
        self.double_sided = true;
        self
    }
    pub fn without_fog(mut self) -> Self {
        self.fog = false;
        self
    }
    /// Additive glow (sparks, embers): transparent pass, order independent.
    pub fn additive(mut self) -> Self {
        self.alpha_mode = AlphaMode::Add;
        self.double_sided = true;
        self
    }
}

impl<M: SwarmMotion> From<&SwarmMaterial<M>> for SwarmUniform {
    fn from(m: &SwarmMaterial<M>) -> Self {
        Self {
            params: m.params,
            slots: m.slots,
            flags: Vec4::new(if m.fog { 1.0 } else { 0.0 }, if m.texture.is_some() { 1.0 } else { 0.0 }, 0.0, 0.0),
        }
    }
}

/// Pipeline key: what changes the pipeline state.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SwarmKey {
    double_sided: bool,
}

impl<M: SwarmMotion> From<&SwarmMaterial<M>> for SwarmKey {
    fn from(m: &SwarmMaterial<M>) -> Self {
        Self { double_sided: m.double_sided }
    }
}

impl<M: SwarmMotion> Material for SwarmMaterial<M> {
    fn vertex_shader() -> ShaderRef {
        M::shader()
    }
    fn fragment_shader() -> ShaderRef {
        M::shader()
    }
    fn alpha_mode(&self) -> AlphaMode {
        self.alpha_mode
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
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let vertex = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
            Mesh::ATTRIBUTE_COLOR.at_shader_location(2),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(3),
            ATTRIBUTE_SWARM_A.at_shader_location(4),
            ATTRIBUTE_SWARM_B.at_shader_location(5),
            ATTRIBUTE_SWARM_ID.at_shader_location(6),
        ])?;
        descriptor.vertex.buffers = vec![vertex];
        descriptor.primitive.cull_mode = if key.bind_group_data.double_sided { None } else { Some(Face::Back) };
        Ok(())
    }
}

/// Registers [`SwarmMaterial<M>`] (and, once, the `forge::swarm` WGSL library).
pub struct SwarmPlugin<M: SwarmMotion>(PhantomData<M>);

impl<M: SwarmMotion> Default for SwarmPlugin<M> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<M: SwarmMotion> Plugin for SwarmPlugin<M> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<SwarmLibraryPlugin>() {
            app.add_plugins(SwarmLibraryPlugin);
        }
        app.add_plugins(MaterialPlugin::<SwarmMaterial<M>>::default());
    }
}

/// The `forge::swarm` WGSL import (added by the first [`SwarmPlugin`]).
pub struct SwarmLibraryPlugin;

impl Plugin for SwarmLibraryPlugin {
    fn build(&self, app: &mut App) {
        bevy::shader::load_shader_library!(app, "swarm.wgsl");
    }
}
