//! Painted scenery that stays cheap on the WebGL2 (and any non-storage-buffer) path.
//!
//! On WebGL2 Bevy draws one instanced call per (mesh, material) bin, split again every 23 instances (Bevy caps the
//! per-object uniform batch at 4 KB on WebGL2 and a `MeshUniform` is 176 bytes). Each draw costs ~20-40 GL calls in
//! wgpu's GLES backend, about four times a three.js draw. So scenery is built from few, big meshes and few
//! materials, and anything that moves together moves in a vertex shader:
//!
//! - [`PaintMaterial`] (`paint.rs`): the painted toon / lambert / unlit look, with vertex colours, an optional
//!   texture, per-instance colours from a [`Palette`] (`MeshTag(slot)`: same-mesh objects in different colours
//!   draw as one batch), shadows, fog, distance haze and wind sway. The lighting environment is the [`PaintSky`]
//!   resource. Use it for every static or swaying scenery surface. Cut-outs cast no shadow unless the entity has
//!   [`CutoutShadowCaster`]: then its shadow is cut out by the same alpha test and sways with it.
//! - [`merge_meshes`]: bake many static parts (mesh + transform + colour) into one vertex-coloured mesh.
//!   Only the drawing is merged; keep colliders on their own entities.
//! - [`Foliage`] (`foliage.rs`): thousands of small swaying things (grass, flowers, leaves, petals) baked into
//!   chunked meshes that sway in the paint material's vertex shader.
//! - [`ModelLibraries`] (`models.rs`): vertex-coloured glTF models by name; spawn them, or [`bake_models`] many
//!   placements into one mesh.
//! - [`SkyMaterial`] (`sky.rs`): a painted panorama sky dome at infinity.
//! - [`GlowMaterial`] + [`spawn_glows`] (`glow.rs`): soft additive halos, any number in one draw.
//! - [`Swarm`] + [`SwarmMaterial`] (`swarm.rs`): many copies moving on parametric paths in the vertex shader.
//! - [`PaintTextures`]: painted textures with mipmaps.
//! - [`SharedShadowCascades`]: one directional shadow render for both eyes instead of one per eye camera.
//! - A default: additive, unlit `StandardMaterial`s (glows, sparks) never cast shadows.
//!
//! [`SceneryPlugin`] (added by `forge::app`) sets all of it up.

mod foliage;
mod glow;
mod merge;
mod models;
mod paint;
mod shadows;
mod sky;
mod swarm;

pub use foliage::{Flex, Foliage, FoliageChunk};
pub use glow::{Glow, GlowMaterial, glow_mesh, spawn_glows};
pub use merge::{MergePart, colors_rgba, merge_meshes};
pub use models::{ColorConvention, ModelLibraries, bake_models, models_ready};
pub use paint::{CutoutShadowCaster, PALETTE_SIZE, PaintMaterial, PaintSky, PaintTextures, Palette, Shading, Sway, sway_data, with_mipmaps};
pub use shadows::{SharedShadowCascades, SharedShadowsPlugin};
pub use sky::{SkyMaterial, spawn_sky};
pub use swarm::{ATTRIBUTE_SWARM_A, ATTRIBUTE_SWARM_B, ATTRIBUTE_SWARM_ID, SWARM_SLOTS, Swarm, SwarmInstance, SwarmMaterial, SwarmMotion, SwarmPlugin};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

pub struct SceneryPlugin;

impl Plugin for SceneryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((paint::PaintPlugin, sky::SkyPlugin, glow::GlowPlugin, SharedShadowsPlugin))
            .init_resource::<ModelLibraries>()
            .add_systems(PreUpdate, models::finish_model_libraries)
            .add_systems(PostUpdate, glows_cast_no_shadows);
    }
}

/// Opt out of the default below: keep an additive, unlit mesh in the shadow maps.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct GlowCastsShadow;

/// An unlit `AlphaMode::Add` material is light, not matter: by default it casts no shadow.
#[allow(clippy::type_complexity)]
fn glows_cast_no_shadows(
    mut commands: Commands,
    materials: Res<Assets<StandardMaterial>>,
    added: Query<
        (Entity, &MeshMaterial3d<StandardMaterial>),
        (Or<(Added<MeshMaterial3d<StandardMaterial>>, Changed<MeshMaterial3d<StandardMaterial>>)>, Without<NotShadowCaster>, Without<GlowCastsShadow>),
    >,
) {
    for (e, mat) in &added {
        if let Some(m) = materials.get(&mat.0)
            && m.unlit
            && m.alpha_mode == AlphaMode::Add
        {
            commands.entity(e).try_insert(NotShadowCaster);
        }
    }
}
