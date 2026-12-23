//! Daylight (js/render.js, atmosphere.js, sky.js): warm sun from the west, blue skylight in the shadows, the
//! painted valley wrapped round the horizon, and fog that melts the far garden into the sky.
//!
//! The paint material reads its light from [`PaintSky`] (Forge's default *is* this daylight) and the sun's
//! direction and shadows from the one `DirectionalLight` spawned here. The Moon Tide (tide.rs) changes both.

use super::{WorldCtx, hex};
use forge::bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap};
use forge::bevy::pbr::{DistanceFog, FogFalloff};
use forge::prelude::*;
use forge::scenery::{PaintSky, SkyMaterial, spawn_sky};

/// js/render.js `daylight.sunOffset`: the sun shines from here towards the origin.
pub const SUN_FROM: Vec3 = Vec3::new(-27.0, 24.0, 17.0);
/// js/render.js `scene.fog = new THREE.Fog(0xb6d0e4, 9, 71)`.
pub const FOG_COLOR: u32 = 0xb6d0e4;
pub const FOG_NEAR: f32 = 9.0;
pub const FOG_FAR: f32 = 71.0;

/// The sun.
#[derive(Component)]
pub struct Sun;

pub fn plugin(app: &mut App) {
    app.insert_resource(ClearColor(hex(FOG_COLOR)))
        .insert_resource(PaintSky::default())
        // Light for the remaining StandardMaterial objects (spell creations, effects), roughly matching the paint.
        .insert_resource(GlobalAmbientLight { color: Color::srgb(0.86, 0.9, 1.0), brightness: 900.0, ..default() })
        // three.js used a 1024 map over a 48 m box on the headset; one 2048 cascade over the view does as well.
        .insert_resource(DirectionalLightShadowMap { size: 2048 })
        .add_systems(Update, add_fog);
}

fn add_fog(mut commands: Commands, cams: Query<Entity, (Added<Camera3d>, Without<DistanceFog>)>) {
    for e in &cams {
        commands.entity(e).insert(DistanceFog {
            color: hex(FOG_COLOR),
            directional_light_color: Color::NONE,
            directional_light_exponent: 8.0,
            falloff: FogFalloff::Linear { start: FOG_NEAR, end: FOG_FAR },
        });
    }
}

pub fn spawn(ctx: &mut WorldCtx) {
    ctx.commands.spawn((
        Name::new("Sun"),
        Sun,
        DirectionalLight { illuminance: 9_500.0, shadow_maps_enabled: true, color: hex(0xffe6bb), ..default() },
        Transform::from_translation(SUN_FROM).looking_at(Vec3::ZERO, Vec3::Y),
        // One cascade: three.js shadowed a 48 m box round the player, and every cascade is another pass of every
        // caster. 30 m of view depth covers the garden from the spawn point.
        CascadeShadowConfigBuilder { num_cascades: 1, maximum_distance: 30.0, first_cascade_far_bound: 30.0, ..default() }.build(),
    ));
    let valley = ctx.textures.load(&ctx.assets, "textures/valley.jpg", false);
    spawn_sky(&mut ctx.commands, &mut ctx.meshes, &mut ctx.skies, SkyMaterial::painted_wilds(valley));
}
