//! Backend-agnostic XR API.
//!
//! Game code only ever talks to the types in this module. Each backend
//! (OpenXR native, WebXR browser, flat desktop simulator) writes into them.
//!
//! Entity layout (all poses are local to the rig, i.e. tracking space):
//!
//! ```text
//! XrRig                 <- move/rotate this for locomotion
//! ├── XrHead            <- headset pose (the flat camera lives here)
//! ├── XrHand(Left)      <- grip pose + HandState input
//! ├── XrHand(Right)
//! ├── XrPointer(Left)   <- aim/ray pose
//! └── XrPointer(Right)
//! ```

use bevy::prelude::*;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Reflect)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Left, Side::Right];
    pub fn index(self) -> usize {
        match self {
            Side::Left => 0,
            Side::Right => 1,
        }
    }
    pub fn sign(self) -> f32 {
        match self {
            Side::Left => -1.0,
            Side::Right => 1.0,
        }
    }
}

/// Whether we're rendering to a headset or a flat screen.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub enum XrMode {
    /// Desktop window / browser tab with the keyboard+mouse VR simulator.
    #[default]
    Flat,
    /// Rendering to a headset (OpenXR or WebXR).
    Immersive,
}

pub fn is_immersive(mode: Res<XrMode>) -> bool {
    *mode == XrMode::Immersive
}
pub fn is_flat(mode: Res<XrMode>) -> bool {
    *mode == XrMode::Flat
}

/// Present when the rig pose was restored (e.g. after a live code reload), so scenes
/// don't teleport the player back to their spawn point.
#[derive(Resource, Default)]
pub struct KeepRigPose;

/// The tracking-space origin. Move it for locomotion.
#[derive(Component, Default)]
#[require(Transform, Visibility)]
pub struct XrRig;

/// The headset. Local transform = head pose in tracking space.
#[derive(Component, Default)]
#[require(Transform, Visibility, PoseVelocity)]
pub struct XrHead;

/// A controller grip pose. Local transform = grip pose in tracking space.
#[derive(Component)]
#[require(Transform, Visibility, HandState, PoseVelocity)]
pub struct XrHand(pub Side);

/// A controller aim ray (forward is -Z). Local transform = aim pose in tracking space.
#[derive(Component)]
#[require(Transform, Visibility, PoseVelocity)]
pub struct XrPointer(pub Side);

/// Digital button with edge detection.
#[derive(Clone, Copy, Debug, Default, Reflect)]
pub struct Button {
    pub pressed: bool,
    pub just_pressed: bool,
    pub just_released: bool,
}

impl Button {
    pub fn set(&mut self, pressed: bool) {
        self.just_pressed = pressed && !self.pressed;
        self.just_released = !pressed && self.pressed;
        self.pressed = pressed;
    }
}

/// Analog trigger with hysteresis so it also behaves as a clean button.
#[derive(Clone, Copy, Debug, Default, Reflect)]
pub struct Trigger {
    pub value: f32,
    pub button: Button,
}

impl Trigger {
    pub fn set(&mut self, value: f32) {
        self.value = value;
        let pressed = if self.button.pressed {
            value > 0.35
        } else {
            value > 0.65
        };
        self.button.set(pressed);
    }
    pub fn pressed(&self) -> bool {
        self.button.pressed
    }
    pub fn just_pressed(&self) -> bool {
        self.button.just_pressed
    }
    pub fn just_released(&self) -> bool {
        self.button.just_released
    }
}

/// Unified controller input. Written by the active backend every frame.
#[derive(Component, Clone, Debug, Default, Reflect)]
pub struct HandState {
    /// Is the controller currently tracked by the device?
    pub tracked: bool,
    pub trigger: Trigger,
    /// Grip / squeeze.
    pub squeeze: Trigger,
    /// Thumbstick, +x right, +y forward/up.
    pub stick: Vec2,
    pub stick_click: Button,
    /// A on the right hand, X on the left hand.
    pub primary: Button,
    /// B on the right hand, Y on the left hand.
    pub secondary: Button,
    pub menu: Button,
}

/// Velocity of a tracked pose in world space, estimated from its recent motion.
/// Backend independent and smoothed, which is what you want for throwing.
#[derive(Component, Clone, Debug, Default)]
pub struct PoseVelocity {
    pub linear: Vec3,
    pub angular: Vec3,
    history: VecDeque<(f32, Vec3, Quat)>,
}

/// Ask a backend to vibrate a controller.
#[derive(Message, Clone, Copy, Debug)]
pub struct HapticPulse {
    pub side: Side,
    /// 0..=1
    pub amplitude: f32,
    pub seconds: f32,
}

/// System set that backends write tracking + input in. Game logic that reads
/// input should run in `Update` (this runs in `PreUpdate`).
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum XrSystems {
    /// Backends write poses and input here.
    Sync,
    /// Derived data (velocities) is computed here.
    PostSync,
}

pub struct XrCorePlugin;

impl Plugin for XrCorePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<XrMode>()
            .add_message::<HapticPulse>()
            .register_type::<HandState>()
            .configure_sets(PreUpdate, (XrSystems::Sync, XrSystems::PostSync).chain())
            .add_systems(Startup, spawn_rig)
            .add_systems(
                PostUpdate,
                estimate_velocities.after(TransformSystems::Propagate),
            );
    }
}

/// Spawns the rig. If an OpenXR tracking root already exists, the rig *is* the
/// tracking root so OpenXR-driven cameras/spaces line up with ours.
pub fn spawn_rig(
    mut commands: Commands,
    existing: Query<Entity, With<bevy_mod_xr::session::XrTrackingRoot>>,
) {
    let rig = match existing.single() {
        Ok(root) => {
            commands.entity(root).insert((XrRig, Name::new("XrRig")));
            root
        }
        Err(_) => commands.spawn((XrRig, Name::new("XrRig"))).id(),
    };
    commands.entity(rig).with_children(|rig| {
        // The head is also the spatial-audio listener (ears ~15 cm apart).
        // (Web builds have audio only with Forge's `audio` feature.)
        rig.spawn((
            XrHead,
            Name::new("XrHead"),
            Transform::from_xyz(0.0, 1.6, 0.0),
            #[cfg(any(not(target_family = "wasm"), feature = "audio"))]
            SpatialListener::new(0.15),
        ));
        for side in Side::BOTH {
            rig.spawn((
                XrHand(side),
                Name::new(format!("XrHand{side:?}")),
                Transform::from_xyz(0.2 * side.sign(), 1.0, -0.3),
            ));
            rig.spawn((
                XrPointer(side),
                Name::new(format!("XrPointer{side:?}")),
                Transform::from_xyz(0.2 * side.sign(), 1.0, -0.3),
            ));
        }
    });
}

const VELOCITY_WINDOW: f32 = 0.08; // seconds of history used for velocity

fn estimate_velocities(
    time: Res<Time>,
    rig: Query<&GlobalTransform, With<XrRig>>,
    mut last_rig: Local<Option<GlobalTransform>>,
    mut q: Query<(&GlobalTransform, &mut PoseVelocity)>,
) {
    let now = time.elapsed_secs();
    // Teleports and snap turns move the rig instantly; don't turn that into a throw.
    let rig_now = rig.single().ok().copied();
    let jumped = match (*last_rig, rig_now) {
        (Some(a), Some(b)) => {
            a.translation().distance(b.translation()) > 0.3
                || a.rotation().angle_between(b.rotation()) > 0.2
        }
        _ => false,
    };
    *last_rig = rig_now;
    for (gt, mut vel) in &mut q {
        if jumped {
            vel.history.clear();
            vel.linear = Vec3::ZERO;
            vel.angular = Vec3::ZERO;
        }
        let (_, rot, pos) = gt.to_scale_rotation_translation();
        vel.history.push_back((now, pos, rot));
        while vel.history.len() > 2 && now - vel.history[0].0 > VELOCITY_WINDOW {
            vel.history.pop_front();
        }
        let (t0, p0, r0) = vel.history[0];
        let dt = now - t0;
        if dt > 1e-4 {
            vel.linear = (pos - p0) / dt;
            let delta = (rot * r0.inverse()).normalize();
            let delta = if delta.w < 0.0 { -delta } else { delta };
            let (axis, angle) = delta.to_axis_angle();
            vel.angular = if angle.is_finite() { axis * angle / dt } else { Vec3::ZERO };
        }
    }
}

/// Convenience accessors for game code.
pub mod query {
    use super::*;
    use bevy::ecs::system::SystemParam;

    /// `XrInput` gives easy read access to hands, pointers and head.
    #[derive(SystemParam)]
    pub struct XrInput<'w, 's> {
        pub hands: Query<'w, 's, (&'static XrHand, &'static HandState, &'static GlobalTransform, &'static PoseVelocity)>,
        pub pointers: Query<'w, 's, (&'static XrPointer, &'static GlobalTransform)>,
        pub head: Query<'w, 's, &'static GlobalTransform, With<XrHead>>,
        pub mode: Res<'w, XrMode>,
    }

    impl XrInput<'_, '_> {
        pub fn hand(&self, side: Side) -> Option<(&HandState, &GlobalTransform, &PoseVelocity)> {
            self.hands
                .iter()
                .find(|(h, ..)| h.0 == side)
                .map(|(_, s, t, v)| (s, t, v))
        }
        pub fn state(&self, side: Side) -> HandState {
            self.hand(side).map(|h| h.0.clone()).unwrap_or_default()
        }
        pub fn pointer_ray(&self, side: Side) -> Option<Ray3d> {
            self.pointers.iter().find(|(p, _)| p.0 == side).map(|(_, t)| Ray3d {
                origin: t.translation(),
                direction: t.forward(),
            })
        }
        pub fn head(&self) -> GlobalTransform {
            self.head.single().copied().unwrap_or_default()
        }
    }
}
