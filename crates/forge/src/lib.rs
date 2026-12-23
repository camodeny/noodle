//! # Forge
//!
//! A VR-first game engine built on Bevy. One codebase, three ways to run:
//!
//! | Target            | How                                 | XR backend                 |
//! |-------------------|-------------------------------------|----------------------------|
//! | Browser           | `./forge web <game>`                | WebXR (Forge's own)        |
//! | Desktop / PCVR    | `./forge run <game>`                | OpenXR (bevy_mod_openxr)   |
//! | Quest standalone  | `./forge quest <game>`              | OpenXR (bevy_mod_openxr)   |
//!
//! When no headset is present every target falls back to a keyboard + mouse
//! VR simulator, so you can prototype interactions anywhere.
//!
//! ```no_run
//! use forge::prelude::*;
//!
//! fn main() -> AppExit {
//!     let mut app = forge::app(ForgeSettings::new("My Game"));
//!     app.add_systems(Startup, setup);
//!     forge::run(app)
//! }
//! # fn setup() {}
//! ```

pub mod devtools;
pub mod flat;
pub mod interact;
pub mod locomotion;
pub mod particles;
pub mod physics;
pub mod scene;
pub mod scenery;
pub mod visuals;
pub mod xr;

#[cfg(not(target_family = "wasm"))]
mod backend_openxr;
#[cfg(target_family = "wasm")]
pub mod web;

pub use avian3d;
pub use bevy;

pub mod prelude {
    pub use crate::flat::{FlatCamera, FlatSim};
    pub use crate::interact::{
        Activated, Clicked, GrabSuppressed, Grabbable, Grabbed, HandFocus, Held, InteractSettings, Released, XrClickable,
    };
    pub use crate::locomotion::Locomotion;
    pub use crate::particles::{MAX_SPARKS, Mote, MoteField, MoteMotion, Spark, Sparks};
    pub use crate::scene::{SceneBody, SceneFile, SceneRoot as ForgeSceneRoot, SceneShape, SceneTag};
    pub use crate::xr::query::XrInput;
    pub use crate::xr::{
        is_flat, is_immersive, HandState, HapticPulse, PoseVelocity, Side, XrHand, XrHead, XrMode, XrPointer, XrRig,
        XrSystems,
    };
    pub use crate::{ForgeSettings, app, run};
    pub use avian3d::prelude::*;
    pub use bevy::prelude::*;
}

use bevy::prelude::*;

/// Top-level engine configuration.
#[derive(Clone, Debug)]
pub struct ForgeSettings {
    pub title: String,
    /// Physics tick rate. Match or exceed your headset's refresh rate.
    pub physics_hz: f64,
    /// Spawn the default controller meshes.
    pub default_hands: bool,
    /// MSAA sample count (1 = off). 4x is a good VR default on native.
    pub msaa: u32,
}

impl ForgeSettings {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            physics_hz: 90.0,
            default_hands: true,
            msaa: 4,
        }
    }
}

/// Engine settings available to systems at runtime.
#[derive(Resource, Clone, Debug)]
pub struct Forge(pub ForgeSettings);

/// Build a Forge app for the current platform. Add your game's systems, then call [`run`].
pub fn app(settings: ForgeSettings) -> App {
    let mut app = App::new();
    let window = Window {
        title: settings.title.clone(),
        ..default()
    };

    #[cfg(not(target_family = "wasm"))]
    {
        use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
        let plugins = DefaultPlugins
            .build()
            // Lower input latency: poses are sampled right before rendering.
            .disable::<PipelinedRenderingPlugin>();
        app.add_plugins(bevy_mod_openxr::add_xr_plugins(plugins).set(WindowPlugin {
            primary_window: Some(window),
            ..default()
        }));
        app.add_plugins(backend_openxr::OpenXrBackendPlugin);
    }

    #[cfg(target_family = "wasm")]
    {
        app.add_plugins(
            // Forge drives the frame loop itself so WebXR can own it: the web build has no winit (see Cargo.toml).
            DefaultPlugins
                .build()
                .set(WindowPlugin {
                    primary_window: Some(window),
                    ..default()
                })
                .set(AssetPlugin {
                    meta_check: bevy::asset::AssetMetaCheck::Never,
                    ..default()
                })
                // Picking is compiled in because avian asks for it, but Forge never uses it, and each plugin adds
                // systems that run every frame on the one thread.
                .disable::<bevy::picking::input::PointerInputPlugin>()
                .disable::<bevy::picking::PickingPlugin>()
                .disable::<bevy::picking::InteractionPlugin>()
                // Of the post-processing plugins, keep only MSAA writeback (a camera that doesn't clear its MSAA
                // target needs it); bloom, motion blur, depth of field and the effect stack run per view for nothing.
                .disable::<bevy::post_process::PostProcessPlugin>(),
        );
        app.add_plugins((bevy::post_process::msaa_writeback::MsaaWritebackPlugin, web::WebPlugin));
    }

    app.add_plugins((
        physics::ForgePhysicsPlugin,
        xr::XrCorePlugin,
        flat::FlatPlugin,
        interact::InteractPlugin,
        locomotion::LocomotionPlugin,
        particles::ParticlesPlugin,
        scene::ScenePlugin,
        scenery::SceneryPlugin,
        devtools::DevToolsPlugin,
    ));
    if settings.default_hands {
        app.add_plugins(visuals::HandVisualsPlugin);
    }
    app.insert_resource(Time::<Fixed>::from_hz(settings.physics_hz));
    app.insert_resource(Forge(settings));
    app.add_systems(Update, apply_msaa);
    app
}

fn apply_msaa(forge: Res<Forge>, mut commands: Commands, cams: Query<Entity, Added<Camera3d>>) {
    let msaa = match forge.0.msaa {
        0 | 1 => Msaa::Off,
        2 => Msaa::Sample2,
        8 => Msaa::Sample8,
        _ => Msaa::Sample4,
    };
    for e in &cams {
        commands.entity(e).insert(msaa);
    }
}

/// Run the app. On the web this hands the frame loop to the browser / WebXR.
pub fn run(app: App) -> AppExit {
    #[cfg(target_family = "wasm")]
    {
        web::run(app)
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let mut app = app;
        app.run()
    }
}
