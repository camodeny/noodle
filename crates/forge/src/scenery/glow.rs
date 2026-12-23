//! Soft glows: lantern halos, glowing windows, mushroom light, distant sparkles. Each glow is an eye-facing quad
//! with a soft round falloff (three.js `dotTex`: full at the centre, 60% at 30% of the radius, 0 at the edge),
//! additively blended, baked with the other glows of a field into one mesh ([`spawn_glows`]): one draw per eye for all of
//! them, no entities, no CPU work per frame.
//!
//! Sizes follow three.js `PointsMaterial { size, sizeAttenuation: true }`: a glow of `size` covers `size` *
//! tan(half vertical fov) metres, so a ported `size` looks the same in the headset.

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct GlowUniform {
    /// x = twinkle amount (0..1), y = twinkle speed (rad/s), z = fog on, w = size multiplier.
    params: Vec4,
    /// x = pulse amount, y = pulse speed (rad/s).
    pulse: Vec4,
}

/// Material for glow fields ([`spawn_glows`]). Share one per look.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
#[uniform(0, GlowUniform)]
pub struct GlowMaterial {
    /// Brightness wobble per glow (0 = steady).
    pub twinkle: f32,
    pub twinkle_speed: f32,
    /// three.js `PointsMaterial` was fogged by default: distant glows fade into the fog colour.
    pub fog: bool,
    /// Scales every glow.
    pub size: f32,
    /// Brightness of the whole field, in step: `1 + pulse * sin(pulse_speed * t)`.
    pub pulse: f32,
    pub pulse_speed: f32,
}

impl Default for GlowMaterial {
    fn default() -> Self {
        Self { twinkle: 0.0, twinkle_speed: 2.0, fog: true, size: 1.0, pulse: 0.0, pulse_speed: 2.0 }
    }
}

impl From<&GlowMaterial> for GlowUniform {
    fn from(m: &GlowMaterial) -> Self {
        Self {
            params: Vec4::new(m.twinkle, m.twinkle_speed, if m.fog { 1.0 } else { 0.0 }, m.size),
            pulse: Vec4::new(m.pulse, m.pulse_speed, 0.0, 0.0),
        }
    }
}

impl Material for GlowMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://forge/scenery/glow.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://forge/scenery/glow.wgsl".into()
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

/// One glow.
#[derive(Clone, Copy, Debug)]
pub struct Glow {
    pub pos: Vec3,
    /// three.js points `size`.
    pub size: f32,
    /// Colour (with opacity folded in by [`Glow::new`]; additive: black adds nothing).
    pub color: Color,
    pub phase: f32,
}

impl Glow {
    pub fn new(pos: Vec3, size: f32, color: Color, opacity: f32) -> Self {
        // Kept as display values x opacity (the shader reads it back to display values), as three.js mixed them.
        let s = color.to_srgba();
        let c = Color::srgb(s.red * opacity, s.green * opacity, s.blue * opacity);
        Self { pos, size, color: c, phase: (pos.x * 12.9898 + pos.z * 78.233).sin() * 43.758 }
    }
}

/// Bake glows into one mesh. Spawn it with a [`GlowMaterial`]; it never needs updating unless the glows move.
pub fn glow_mesh(glows: &[Glow]) -> Mesh {
    let mut pos = Vec::with_capacity(glows.len() * 4);
    let mut corner = Vec::with_capacity(glows.len() * 4);
    let mut data = Vec::with_capacity(glows.len() * 4);
    let mut col = Vec::with_capacity(glows.len() * 4);
    let mut idx = Vec::with_capacity(glows.len() * 6);
    for g in glows {
        let base = pos.len() as u32;
        let c = g.color.to_linear().to_f32_array();
        for k in [[-1.0f32, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
            pos.push(g.pos.to_array());
            corner.push(k);
            data.push([g.size, g.phase]);
            col.push(c);
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, corner)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, data)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
        .with_inserted_indices(Indices::U32(idx))
}

/// Spawn a field of glows as one entity. It is never frustum culled (the quads grow in the vertex shader, past
/// the mesh bounds); split far-apart fields into separate calls.
pub fn spawn_glows(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    material: Handle<GlowMaterial>,
    name: &str,
    glows: &[Glow],
) -> Entity {
    commands
        .spawn((Name::new(name.to_string()), Mesh3d(meshes.add(glow_mesh(glows))), MeshMaterial3d(material), NotShadowCaster, NotShadowReceiver, NoFrustumCulling))
        .id()
}

pub struct GlowPlugin;

impl Plugin for GlowPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "glow.wgsl");
        app.add_plugins(MaterialPlugin::<GlowMaterial>::default());
    }
}
