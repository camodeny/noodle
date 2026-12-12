//! Data-driven scenes: `*.scene.ron` files describing primitives, glTF models,
//! lights and physics. They hot-reload when the `dev` feature is on (native),
//! so you can tweak a level while standing in it.
//!
//! ```ron
//! (
//!   entities: [
//!     (name: "floor", shape: Box((20, 0.2, 20)), pos: (0, -0.1, 0), color: (0.3, 0.35, 0.4), body: Static),
//!     (name: "crate", shape: Box((0.3, 0.3, 0.3)), pos: (0, 1, -1), body: Dynamic, grabbable: true),
//!     (name: "statue", model: "models/statue.glb", pos: (2, 0, -3), body: Static),
//!     (name: "sun", light: Sun(illuminance: 8000, shadows: true), rot: (-50, 30, 0)),
//!   ],
//! )
//! ```

use crate::interact::Grabbable;
pub use SceneRoot as ForgeSceneRoot;
use avian3d::prelude::*;
use bevy::asset::{AssetLoader, LoadContext, io::Reader};
use bevy::prelude::*;
use serde::Deserialize;

#[derive(Asset, TypePath, Deserialize, Debug, Clone, Default)]
pub struct SceneFile {
    #[serde(default)]
    pub entities: Vec<SceneEntity>,
    /// Background / sky color.
    #[serde(default)]
    pub clear_color: Option<(f32, f32, f32)>,
    /// Ambient light brightness.
    #[serde(default)]
    pub ambient: Option<f32>,
    /// Where the player starts (rig position).
    #[serde(default)]
    pub spawn: Option<(f32, f32, f32)>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SceneEntity {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub shape: Option<SceneShape>,
    /// Path to a .glb/.gltf (first scene is spawned).
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub light: Option<SceneLight>,
    #[serde(default)]
    pub pos: (f32, f32, f32),
    /// Euler XYZ, degrees.
    #[serde(default)]
    pub rot: (f32, f32, f32),
    #[serde(default = "one3")]
    pub scale: (f32, f32, f32),
    #[serde(default)]
    pub color: Option<(f32, f32, f32)>,
    #[serde(default)]
    pub emissive: Option<(f32, f32, f32)>,
    #[serde(default = "default_rough")]
    pub roughness: f32,
    #[serde(default)]
    pub metallic: f32,
    #[serde(default)]
    pub body: SceneBody,
    #[serde(default)]
    pub mass: Option<f32>,
    #[serde(default)]
    pub grabbable: bool,
    /// Pointer + trigger sends a `Clicked` message.
    #[serde(default)]
    pub clickable: bool,
    #[serde(default)]
    pub restitution: Option<f32>,
    #[serde(default)]
    pub friction: Option<f32>,
    /// Free-form tag your game code can query (`SceneTag`).
    #[serde(default)]
    pub tag: Option<String>,
}

fn one3() -> (f32, f32, f32) {
    (1.0, 1.0, 1.0)
}
fn default_rough() -> f32 {
    0.6
}

#[derive(Deserialize, Debug, Clone)]
pub enum SceneShape {
    Box((f32, f32, f32)),
    Sphere(f32),
    Capsule { radius: f32, length: f32 },
    Cylinder { radius: f32, height: f32 },
    /// Flat ground plane (x, z size).
    Plane((f32, f32)),
}

#[derive(Deserialize, Debug, Clone)]
pub enum SceneLight {
    Sun {
        illuminance: f32,
        #[serde(default)]
        shadows: bool,
    },
    Point {
        intensity: f32,
        #[serde(default = "default_range")]
        range: f32,
        #[serde(default)]
        shadows: bool,
        #[serde(default)]
        color: Option<(f32, f32, f32)>,
    },
}

fn default_range() -> f32 {
    20.0
}

#[derive(Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SceneBody {
    /// Visual only.
    #[default]
    None,
    Static,
    Dynamic,
    Kinematic,
}

/// Free-form tag from the scene file.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SceneTag(pub String);

/// Spawn this to instantiate a scene file. Its children are rebuilt when the file changes.
#[derive(Component, Clone)]
#[require(Transform, Visibility)]
pub struct SceneRoot(pub Handle<SceneFile>);

#[derive(Default, TypePath)]
struct SceneLoader;

impl AssetLoader for SceneLoader {
    type Asset = SceneFile;
    type Settings = ();
    type Error = BevyError;

    async fn load(&self, reader: &mut dyn Reader, _: &(), _: &mut LoadContext<'_>) -> Result<SceneFile, BevyError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let text = std::str::from_utf8(&bytes)?;
        let scene: SceneFile = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(text)?;
        Ok(scene)
    }

    fn extensions(&self) -> &[&str] {
        &["scene.ron"]
    }
}

pub struct ScenePlugin;

impl Plugin for ScenePlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<SceneFile>()
            .init_asset_loader::<SceneLoader>()
            .add_systems(Update, rebuild_scenes);
    }
}

fn rebuild_scenes(
    mut commands: Commands,
    mut events: MessageReader<AssetEvent<SceneFile>>,
    scenes: Res<Assets<SceneFile>>,
    roots: Query<(Entity, &SceneRoot, Option<&Children>)>,
    added: Query<Entity, Added<SceneRoot>>,
    mut built: Local<bevy::platform::collections::HashSet<Entity>>,
    keep_rig: Option<Res<crate::xr::KeepRigPose>>,
    mut rig: Query<&mut Transform, With<crate::xr::XrRig>>,
    mut clear: ResMut<ClearColor>,
    mut ambient: ResMut<GlobalAmbientLight>,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let mut dirty: Vec<AssetId<SceneFile>> = Vec::new();
    for ev in events.read() {
        match ev {
            AssetEvent::LoadedWithDependencies { id } | AssetEvent::Modified { id } => dirty.push(*id),
            _ => {}
        }
    }
    for (entity, root, children) in &roots {
        let id = root.0.id();
        // First build of this root (the asset may finish loading frames after the root is added),
        // or the root component was re-inserted (e.g. a "reset level" button).
        let fresh = scenes.contains(id) && (added.contains(entity) || !built.contains(&entity));
        if !dirty.contains(&id) && !fresh {
            continue;
        }
        let Some(scene) = scenes.get(id) else { continue };
        built.insert(entity);
        if let Some(children) = children {
            for c in children.iter() {
                commands.entity(c).despawn();
            }
        }
        if let Some((r, g, b)) = scene.clear_color {
            clear.0 = Color::srgb(r, g, b);
        }
        if let Some(a) = scene.ambient {
            ambient.brightness = a;
        }
        if fresh
            && keep_rig.is_none()
            && let Some((x, y, z)) = scene.spawn
            && let Ok(mut rig) = rig.single_mut()
        {
            rig.translation = Vec3::new(x, y, z);
        }
        info!("forge: building scene ({} entities)", scene.entities.len());
        commands.entity(entity).with_children(|p| {
            for e in &scene.entities {
                spawn_entity(p, e, &asset_server, &mut meshes, &mut materials);
            }
        });
    }
}

fn spawn_entity(
    p: &mut ChildSpawnerCommands,
    e: &SceneEntity,
    asset_server: &AssetServer,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    let (rx, ry, rz) = e.rot;
    let transform = Transform {
        translation: Vec3::new(e.pos.0, e.pos.1, e.pos.2),
        rotation: Quat::from_euler(EulerRot::XYZ, rx.to_radians(), ry.to_radians(), rz.to_radians()),
        scale: Vec3::new(e.scale.0, e.scale.1, e.scale.2),
    };
    let mut ec = p.spawn((transform, Visibility::default()));
    if let Some(name) = &e.name {
        ec.insert(Name::new(name.clone()));
    }
    if let Some(tag) = &e.tag {
        ec.insert(SceneTag(tag.clone()));
    }

    if let Some(shape) = &e.shape {
        let (mesh, collider): (Mesh, Collider) = match *shape {
            SceneShape::Box((x, y, z)) => (Cuboid::new(x, y, z).into(), Collider::cuboid(x, y, z)),
            SceneShape::Sphere(r) => (Sphere::new(r).mesh().ico(4).unwrap(), Collider::sphere(r)),
            SceneShape::Capsule { radius, length } => (Capsule3d::new(radius, length).into(), Collider::capsule(radius, length)),
            SceneShape::Cylinder { radius, height } => (Cylinder::new(radius, height).into(), Collider::cylinder(radius, height)),
            SceneShape::Plane((x, z)) => (
                Plane3d::default().mesh().size(x, z).into(),
                Collider::cuboid(x, 0.01, z),
            ),
        };
        let (r, g, b) = e.color.unwrap_or((0.8, 0.8, 0.8));
        let emissive = e.emissive.map(|(r, g, b)| LinearRgba::rgb(r, g, b)).unwrap_or(LinearRgba::BLACK);
        ec.insert((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb(r, g, b),
                emissive,
                perceptual_roughness: e.roughness,
                metallic: e.metallic,
                ..default()
            })),
        ));
        if e.body != SceneBody::None {
            ec.insert(collider);
        }
    }

    if let Some(model) = &e.model {
        ec.insert(WorldAssetRoot(
            asset_server.load(GltfAssetLabel::Scene(0).from_asset(model.clone())),
        ));
        match e.body {
            SceneBody::None => {}
            SceneBody::Static | SceneBody::Kinematic => {
                ec.insert(ColliderConstructorHierarchy::new(ColliderConstructor::TrimeshFromMesh));
            }
            SceneBody::Dynamic => {
                ec.insert(ColliderConstructorHierarchy::new(ColliderConstructor::ConvexHullFromMesh));
            }
        }
    }

    if let Some(light) = &e.light {
        match *light {
            SceneLight::Sun { illuminance, shadows } => {
                ec.insert(DirectionalLight {
                    illuminance,
                    shadow_maps_enabled: shadows,
                    ..default()
                });
            }
            SceneLight::Point { intensity, range, shadows, color } => {
                let (r, g, b) = color.unwrap_or((1.0, 1.0, 1.0));
                ec.insert(PointLight {
                    intensity,
                    range,
                    shadow_maps_enabled: shadows,
                    color: Color::srgb(r, g, b),
                    ..default()
                });
            }
        }
    }

    match e.body {
        SceneBody::None => {}
        SceneBody::Static => {
            ec.insert(RigidBody::Static);
        }
        SceneBody::Kinematic => {
            ec.insert(RigidBody::Kinematic);
        }
        SceneBody::Dynamic => {
            ec.insert(RigidBody::Dynamic);
            if let Some(m) = e.mass {
                ec.insert(Mass(m));
            }
        }
    }
    if let Some(r) = e.restitution {
        ec.insert(Restitution::new(r));
    }
    if let Some(f) = e.friction {
        ec.insert(Friction::new(f));
    }
    if e.grabbable {
        ec.insert(Grabbable::default());
    }
    if e.clickable {
        ec.insert(crate::interact::XrClickable);
    }
}
