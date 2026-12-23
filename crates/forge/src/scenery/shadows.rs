//! One set of directional-light shadow cascades for both eyes.
//!
//! Bevy builds cascades per camera, so a stereo rig renders every cascade twice per frame (once per eye) over
//! nearly the same area. Cameras marked [`SharedShadowCascades`] instead get one set of cascades fitted to all of
//! their frusta together. The first of them (lowest `Camera::order`, which renders first) draws the shadow maps;
//! the others skip their shadow passes and sample what it left in the shared shadow texture.
//!
//! Main world: after `build_directional_light_cascades`, the cascades of every marked camera are replaced by one
//! joint fit (same maths as Bevy's `calculate_cascade`, over the corners of all the frusta), and after the light
//! visibility checks the followers' cascade visible lists are emptied so nothing is queued for them.
//! Render world: after `prepare_lights`, the followers' directional shadow views are dropped from their
//! `ViewLightEntities`, so `per_view_shadow_pass` neither clears nor redraws the shared maps.

use bevy::camera::visibility::{CascadesVisibleEntities, RenderLayers};
use bevy::light::{CascadeShadowConfig, Cascades, DirectionalLight, DirectionalLightShadowMap, SimulationLightSystems};
use bevy::light::cascade::Cascade;
use bevy::math::Vec3A;
use bevy::pbr::{LightEntity, ViewLightEntities};
use bevy::prelude::*;
use bevy::render::sync_world::MainEntity;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};

/// Put this on every camera that should share one set of shadow cascades (the eyes of a stereo rig).
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct SharedShadowCascades;

/// Cameras that sample the leader's shadow maps instead of rendering their own, this frame.
#[derive(Resource, Clone, Debug, Default)]
struct ShadowFollowers(Vec<Entity>);

pub struct SharedShadowsPlugin;

impl Plugin for SharedShadowsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ShadowFollowers>().add_systems(
            PostUpdate,
            (
                (fit_shared_cascades, drop_unlit_view_cascades)
                    .chain()
                    .after(SimulationLightSystems::UpdateDirectionalLightCascades)
                    .before(SimulationLightSystems::UpdateLightFrusta),
                drop_follower_casters.after(SimulationLightSystems::CheckLightVisibility),
            ),
        );
        #[cfg(target_family = "wasm")]
        app.add_systems(Update, mark_web_eyes);
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .init_resource::<ShadowFollowers>()
                .add_systems(ExtractSchedule, extract_followers)
                .add_systems(Render, skip_follower_shadow_passes.in_set(RenderSystems::PrepareResources));
        }
    }
}

#[cfg(target_family = "wasm")]
fn mark_web_eyes(mut commands: Commands, eyes: Query<Entity, (With<crate::web::WebXrEye>, Without<SharedShadowCascades>)>) {
    for e in &eyes {
        commands.entity(e).insert(SharedShadowCascades);
    }
}

fn fit_shared_cascades(
    shadow_map: Res<DirectionalLightShadowMap>,
    cams: Query<(Entity, &GlobalTransform, &Projection, &Camera), With<SharedShadowCascades>>,
    mut lights: Query<(&GlobalTransform, &DirectionalLight, &CascadeShadowConfig, &mut Cascades)>,
    mut followers: ResMut<ShadowFollowers>,
) {
    let mut views: Vec<_> = cams.iter().filter(|(.., c)| c.is_active).collect();
    views.sort_by_key(|(e, .., c)| (c.order, *e));
    followers.0.clear();
    if views.len() < 2 {
        return;
    }
    followers.0.extend(views[1..].iter().map(|(e, ..)| *e));
    let leader_world = views[0].1.to_matrix();
    let leader_from_world = leader_world.inverse();

    for (light_tf, light, config, mut cascades) in &mut lights {
        if !light.shadow_maps_enabled {
            continue;
        }
        let world_from_light = Mat4::from_quat(light_tf.rotation());
        let light_from_world = world_from_light.transpose();
        let overlap = 1.0 - config.overlap_proportion;
        let nears = std::iter::once(config.minimum_distance).chain(config.bounds.iter().map(|b| overlap * b));
        let shared: Vec<Cascade> = nears
            .zip(config.bounds.iter())
            .map(|(near, far)| {
                // Every eye's frustum slice, in the leader camera's space (keeps the numbers small and steady).
                let mut corners = Vec::with_capacity(8 * views.len());
                for (_, tf, proj, _) in &views {
                    let leader_from_view = leader_from_world * tf.to_matrix();
                    corners.extend(proj.get_frustum_corners(-near, -*far).iter().map(|c| leader_from_view.transform_point3a(*c)));
                }
                fit_cascade(&corners, shadow_map.size as f32, world_from_light, light_from_world * leader_world)
            })
            .collect();
        for (e, ..) in &views {
            cascades.cascades.insert(*e, shared.clone());
        }
    }
}

/// Bevy builds cascades, and culls every shadow caster against them, for every active camera, including cameras
/// that cannot see the light at all (render layers that do not intersect the light's, such as the stereo composite
/// camera, which sees nothing). The render world never makes shadow views for those, so their cascades are dropped
/// before the light frusta and visibility checks.
fn drop_unlit_view_cascades(
    cams: Query<(Entity, Option<&RenderLayers>), With<Camera>>,
    mut lights: Query<(&DirectionalLight, Option<&RenderLayers>, &mut Cascades)>,
) {
    for (light, light_layers, mut cascades) in &mut lights {
        if !light.shadow_maps_enabled {
            continue;
        }
        let light_layers = light_layers.unwrap_or_default();
        let blind = |view: &Entity| {
            cams.get(*view).is_ok_and(|(_, layers)| !layers.unwrap_or_default().intersects(light_layers))
        };
        if cascades.cascades.keys().any(blind) {
            cascades.cascades.retain(|view, _| !blind(view));
        }
    }
}

/// Bevy's `calculate_cascade` (bevy_light 0.19 cascade.rs), generalised to any number of corners: the cascade's
/// square side is the largest distance between two corners, rounded up to whole metres for stability.
fn fit_cascade(corners: &[Vec3A], texture_size: f32, world_from_light: Mat4, light_from_camera: Mat4) -> Cascade {
    let mut min = Vec3A::splat(f32::MAX);
    let mut max = Vec3A::splat(f32::MIN);
    for c in corners {
        let p = light_from_camera.transform_point3a(*c);
        min = min.min(p);
        max = max.max(p);
    }
    let mut diameter_sq = 0.0f32;
    for (i, a) in corners.iter().enumerate() {
        for b in &corners[i + 1..] {
            diameter_sq = diameter_sq.max((*a - *b).length_squared());
        }
    }
    let diameter = diameter_sq.sqrt().ceil();
    let texel = diameter / texture_size;
    let centre = Vec3A::new(
        (0.5 * (min.x + max.x) / texel).floor() * texel,
        (0.5 * (min.y + max.y) / texel).floor() * texel,
        max.z,
    );
    let t = world_from_light.transpose();
    let cascade_from_world = Mat4::from_cols(t.x_axis, t.y_axis, t.z_axis, (-centre).extend(1.0));
    let world_from_cascade = Mat4::from_cols(
        world_from_light.x_axis,
        world_from_light.y_axis,
        world_from_light.z_axis,
        world_from_light * centre.extend(1.0),
    );
    let r = (max.z - min.z).recip();
    let clip_from_cascade = Mat4::from_cols(
        Vec4::new(2.0 / diameter, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 2.0 / diameter, 0.0, 0.0),
        Vec4::new(0.0, 0.0, r, 0.0),
        Vec4::new(0.0, 0.0, 1.0, 1.0),
    );
    Cascade {
        world_from_cascade,
        clip_from_cascade,
        clip_from_world: clip_from_cascade * cascade_from_world,
        texel_size: texel,
    }
}

/// The followers' cascades see exactly what the leader's do; empty their lists so the render world queues nothing.
fn drop_follower_casters(followers: Res<ShadowFollowers>, mut lights: Query<&mut CascadesVisibleEntities>) {
    if followers.0.is_empty() {
        return;
    }
    for mut visible in &mut lights {
        for f in &followers.0 {
            if let Some(list) = visible.entities.get_mut(f) {
                for cascade in list.iter_mut() {
                    cascade.entities.clear();
                }
            }
        }
    }
}

fn extract_followers(main: Extract<Res<ShadowFollowers>>, mut render: ResMut<ShadowFollowers>) {
    render.0.clone_from(&main.0);
}

fn skip_follower_shadow_passes(
    followers: Res<ShadowFollowers>,
    mut views: Query<(&MainEntity, &mut ViewLightEntities)>,
    light_views: Query<&LightEntity>,
) {
    if followers.0.is_empty() {
        return;
    }
    for (main, mut lights) in &mut views {
        if followers.0.contains(&main.id()) {
            lights
                .lights
                .retain(|e| !matches!(light_views.get(*e), Ok(LightEntity::Directional { .. })));
        }
    }
}
