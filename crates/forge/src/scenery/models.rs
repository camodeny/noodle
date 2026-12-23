//! Vertex-coloured glTF models for painted scenery: load a `.glb` of named meshes once, then either spawn a model
//! as its own entity (props that move, have colliders, react to spells) or bake many placements of it into merged
//! static meshes with [`bake_models`] (houses, gates, fences: one draw for all of them).
//!
//! ```ignore
//! // Startup:
//! libs.load(&assets, "garden", "models/garden.glb", ColorConvention::Display);
//! // A system with `.run_if(models_ready("garden"))`, run once:
//! let cottage = libs.mesh("garden", "Cottage").unwrap();
//! ```
//!
//! **Colour convention.** glTF says COLOR_0 is linear. Art made for an engine without colour management (the three.js
//! prototype: `garden.glb` from art/garden.py) stores *display* values there instead. [`ColorConvention::Display`]
//! converts such colours to linear once at load, so the paint material shows them as they were painted.

use super::merge::{MergePart, colors_rgba, merge_meshes};
use bevy::gltf::{Gltf, GltfMesh};
use bevy::mesh::VertexAttributeValues;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

/// How a model file's vertex colours are encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorConvention {
    /// Linear, as the glTF spec says.
    Linear,
    /// Display (sRGB) values written without conversion, as three.js r128-era tools did.
    Display,
}

struct Library {
    gltf: Handle<Gltf>,
    convention: ColorConvention,
    meshes: Option<HashMap<String, Handle<Mesh>>>,
}

/// Loaded model files by name. Insert by [`ModelsPlugin`](super::SceneryPlugin) (part of `SceneryPlugin`).
#[derive(Resource, Default)]
pub struct ModelLibraries {
    libs: HashMap<String, Library>,
}

impl ModelLibraries {
    /// Start loading a `.glb` (path relative to the asset folder) under `name`.
    pub fn load(&mut self, assets: &AssetServer, name: &str, path: &str, convention: ColorConvention) {
        self.libs.insert(name.into(), Library { gltf: assets.load(path.to_string()), convention, meshes: None });
    }

    /// Is the library loaded and converted?
    pub fn ready(&self, name: &str) -> bool {
        self.libs.get(name).is_some_and(|l| l.meshes.is_some())
    }

    /// A model's mesh (first primitive of the glTF mesh of that name) once [`ready`](Self::ready).
    pub fn mesh(&self, lib: &str, model: &str) -> Option<Handle<Mesh>> {
        self.libs.get(lib)?.meshes.as_ref()?.get(model).cloned()
    }

    /// Names of the models in a loaded library.
    pub fn names(&self, lib: &str) -> Vec<String> {
        self.libs.get(lib).and_then(|l| l.meshes.as_ref()).map(|m| m.keys().cloned().collect()).unwrap_or_default()
    }
}

/// Run condition: the named library is ready.
pub fn models_ready(name: &'static str) -> impl Fn(Option<Res<ModelLibraries>>) -> bool + Clone {
    move |libs: Option<Res<ModelLibraries>>| libs.is_some_and(|l| l.ready(name))
}

pub(super) fn finish_model_libraries(
    mut libs: ResMut<ModelLibraries>,
    gltfs: Res<Assets<Gltf>>,
    gltf_meshes: Res<Assets<GltfMesh>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    if libs.libs.values().all(|l| l.meshes.is_some()) {
        return;
    }
    for lib in libs.libs.values_mut().filter(|l| l.meshes.is_none()) {
        let Some(gltf) = gltfs.get(&lib.gltf) else { continue };
        let mut out = HashMap::default();
        for (name, handle) in &gltf.named_meshes {
            let Some(gm) = gltf_meshes.get(handle) else { continue };
            let Some(prim) = gm.primitives.first() else { continue };
            if lib.convention == ColorConvention::Display
                && let Some(mut mesh) = meshes.get_mut(&prim.mesh)
                && let Some(values) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
            {
                let lin: Vec<[f32; 4]> = colors_rgba(values)
                    .into_iter()
                    .map(|c| {
                        let l = Color::srgba(c[0], c[1], c[2], c[3]).to_linear();
                        [l.red, l.green, l.blue, l.alpha]
                    })
                    .collect();
                mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, VertexAttributeValues::Float32x4(lin));
            }
            out.insert(name.to_string(), prim.mesh.clone());
        }
        info!("forge models: {} meshes loaded", out.len());
        lib.meshes = Some(out);
    }
}

/// Bake placements of models into one merged static mesh: `(mesh, transform, tint)` per placement. The tint
/// multiplies the model's own vertex colours. Keep colliders separate (see `merge_meshes`).
pub fn bake_models(meshes: &Assets<Mesh>, placements: &[(Handle<Mesh>, Transform, Color)]) -> Mesh {
    let parts: Vec<MergePart> = placements
        .iter()
        .filter_map(|(h, t, c)| meshes.get(h).map(|m| MergePart::new(m, *t, *c)))
        .collect();
    merge_meshes(&parts)
}
