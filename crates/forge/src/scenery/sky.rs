//! A painted sky: one landscape painting wrapped round the horizon, blended into a zenith colour above and a haze
//! colour below, with a glow round the sun. Drawn as a dome centred on each eye at infinite distance (it never
//! parallaxes, is never fogged, never culled and never shadowed), so it costs one draw per eye.
//!
//! The mapping is the three.js prototype's (js/sky.js): the painting covers a half-turn of azimuth and is mirrored
//! for the other half, so a panorama half as wide still closes seamlessly. A [`SkyMaterial`] can be swapped or
//! animated (the Moon Tide recolours it with `tint`).

use bevy::asset::embedded_asset;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct SkyUniform {
    /// x = azimuth scale (turns of the painting per half-turn), y = azimuth offset, z = v offset, w = v scale (per
    /// radian of elevation).
    map: Vec4,
    zenith: Vec4,
    below: Vec4,
    /// x..y = zenith blend band (in v), z..w = horizon blend band (in v).
    bands: Vec4,
    sun_glow: Vec4,
    /// x = broad glow strength, y = broad glow power, z = disc power, w = disc strength.
    sun_k: Vec4,
    tint_mul: Vec4,
    /// rgb added, w = amount (0..1).
    tint_add: Vec4,
}

/// The sky dome's look. Colours are sRGB as picked; the maths runs in sRGB like three.js did.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
#[uniform(0, SkyUniform)]
pub struct SkyMaterial {
    #[texture(1)]
    #[sampler(2)]
    pub painting: Option<Handle<Image>>,
    /// u = 1 - |((azimuth/pi * azimuth_scale + azimuth_offset) mod 2) - 1| where azimuth = atan2(x, -z).
    pub azimuth_scale: f32,
    pub azimuth_offset: f32,
    /// v = v_offset + v_scale * asin(dir.y) (v = 0 is the painting's bottom edge, 1 its top).
    pub v_offset: f32,
    pub v_scale: f32,
    /// Colour the painting fades to at the top (`zenith_band` in v) and below the horizon (`horizon_band`).
    pub zenith: Color,
    pub zenith_band: Vec2,
    pub below: Color,
    pub horizon_band: Vec2,
    /// Sun glow colour, broad glow `strength * pow(cos, power)` plus a disc `disc_strength * pow(cos, disc_power)`.
    pub sun_glow: Color,
    pub glow_strength: f32,
    pub glow_power: f32,
    pub disc_power: f32,
    pub disc_strength: f32,
    /// Recolour for events: `mix(sky, sky * tint_mul + tint_add, tint_amount)`.
    pub tint_mul: Vec3,
    pub tint_add: Vec3,
    pub tint_amount: f32,
}

impl SkyMaterial {
    /// js/sky.js `skyPaint` with the given painting (assets/valley.jpg there).
    pub fn painted_wilds(painting: Handle<Image>) -> Self {
        Self {
            painting: Some(painting),
            azimuth_scale: 1.0,
            azimuth_offset: 0.655,
            v_offset: 0.283,
            v_scale: 0.91,
            zenith: Color::srgb(0.14, 0.426, 0.76),
            zenith_band: Vec2::new(0.89, 1.0),
            below: Color::srgb(0.69, 0.79, 0.82),
            horizon_band: Vec2::new(-0.06, 0.14),
            sun_glow: Color::srgb(1.0, 0.83, 0.55),
            glow_strength: 0.44,
            glow_power: 10.0,
            disc_power: 380.0,
            disc_strength: 1.0,
            tint_mul: Vec3::new(1.08, 0.97, 0.84),
            tint_add: Vec3::new(0.08, 0.034, 0.01),
            tint_amount: 0.0,
        }
    }
}

fn enc(c: Color) -> Vec4 {
    let s = c.to_srgba();
    Vec4::new(s.red, s.green, s.blue, 1.0)
}

impl From<&SkyMaterial> for SkyUniform {
    fn from(m: &SkyMaterial) -> Self {
        Self {
            map: Vec4::new(m.azimuth_scale, m.azimuth_offset, m.v_offset, m.v_scale),
            zenith: enc(m.zenith),
            below: enc(m.below),
            bands: Vec4::new(m.zenith_band.x, m.zenith_band.y, m.horizon_band.x, m.horizon_band.y),
            sun_glow: enc(m.sun_glow),
            sun_k: Vec4::new(m.glow_strength, m.glow_power, m.disc_power, m.disc_strength),
            tint_mul: m.tint_mul.extend(1.0),
            tint_add: m.tint_add.extend(m.tint_amount),
        }
    }
}

impl Material for SkyMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://forge/scenery/sky.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://forge/scenery/sky.wgsl".into()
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
        if let Some(ds) = descriptor.depth_stencil.as_mut() {
            ds.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// Spawn the sky dome. One per world.
pub fn spawn_sky(commands: &mut Commands, meshes: &mut Assets<Mesh>, materials: &mut Assets<SkyMaterial>, sky: SkyMaterial) -> Entity {
    commands
        .spawn((
            Name::new("Sky"),
            Mesh3d(meshes.add(Sphere::new(1.0).mesh().uv(48, 32))),
            MeshMaterial3d(materials.add(sky)),
            Transform::default(),
            NoFrustumCulling,
            NotShadowCaster,
            NotShadowReceiver,
        ))
        .id()
}

pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "sky.wgsl");
        app.add_plugins(MaterialPlugin::<SkyMaterial>::default());
    }
}
