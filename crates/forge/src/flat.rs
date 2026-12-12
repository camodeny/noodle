//! Flat-screen mode: a keyboard + mouse VR simulator so you can build and test
//! VR interactions without putting a headset on.
//!
//! Controls:
//! - Click: capture mouse. Esc: release.
//! - Mouse: look. WASD: move. Shift: run. Space / Ctrl: up / down.
//! - LMB: right trigger. RMB: right grip (grab).
//! - E / R: right A / B. Z / X: left trigger / grip. Tab: menu.
//! - Mouse wheel: push/pull the right hand.

use crate::xr::*;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
#[cfg(not(target_family = "wasm"))]
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

/// The desktop camera, a child of [`XrHead`]. Active only in [`XrMode::Flat`].
#[derive(Component)]
pub struct FlatCamera;

/// Whether the mouse is captured for mouse-look. Platform layers keep this current.
#[derive(Resource, Default)]
pub struct PointerLocked(pub bool);

#[derive(Resource)]
pub struct FlatSim {
    pub yaw: f32,
    pub pitch: f32,
    pub sensitivity: f32,
    pub speed: f32,
    pub reach: f32,
    pub eye_height: f32,
}

impl Default for FlatSim {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.0,
            sensitivity: 0.0025,
            speed: 2.5,
            reach: 0.45,
            eye_height: 1.6,
        }
    }
}

#[derive(Component)]
struct Crosshair;

pub struct FlatPlugin;

impl Plugin for FlatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FlatSim>()
            .init_resource::<PointerLocked>()
            .add_systems(Startup, spawn_flat_camera.after(crate::xr::spawn_rig))
            .add_systems(
                PreUpdate,
                (
                    #[cfg(not(target_family = "wasm"))]
                    native_cursor_grab,
                    flat_look_and_move,
                    flat_hands,
                )
                    .chain()
                    .in_set(XrSystems::Sync)
                    .run_if(is_flat),
            )
            .add_systems(Update, toggle_flat_camera);
    }
}

fn spawn_flat_camera(mut commands: Commands) {
    // The head is spawned by deferred commands in `spawn_rig`, which run first.
    commands.queue(|world: &mut World| {
        let mut q = world.query_filtered::<Entity, With<XrHead>>();
        let Some(head) = q.iter(world).next() else {
            warn!("forge: no XrHead found for flat camera");
            return;
        };
        let cam = world
            .spawn((
                FlatCamera,
                Name::new("FlatCamera"),
                Camera3d::default(),
                Projection::Perspective(PerspectiveProjection {
                    fov: 75f32.to_radians(),
                    near: 0.05,
                    ..default()
                }),
                Transform::IDENTITY,
            ))
            .id();
        world.entity_mut(head).add_child(cam);
        world.spawn((
            Crosshair,
            Node {
                position_type: PositionType::Absolute,
                left: percent(50),
                top: percent(50),
                width: px(6),
                height: px(6),
                margin: UiRect::all(px(-3)),
                border_radius: BorderRadius::MAX,
                ..default()
            },
            BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.8)),
            UiTargetCamera(cam),
        ));
    });
}

fn toggle_flat_camera(
    mode: Res<XrMode>,
    mut cams: Query<&mut Camera, With<FlatCamera>>,
    mut crosshair: Query<&mut Visibility, With<Crosshair>>,
) {
    if !mode.is_changed() {
        return;
    }
    let flat = *mode == XrMode::Flat;
    for mut cam in &mut cams {
        cam.is_active = flat;
    }
    for mut vis in &mut crosshair {
        *vis = if flat { Visibility::Inherited } else { Visibility::Hidden };
    }
}

#[cfg(not(target_family = "wasm"))]
fn native_cursor_grab(
    mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut locked: ResMut<PointerLocked>,
) {
    let Ok(mut cursor) = cursor.single_mut() else { return };
    if mouse.just_pressed(MouseButton::Left) && !locked.0 {
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
        locked.0 = true;
    }
    if keys.just_pressed(KeyCode::Escape) && locked.0 {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
        locked.0 = false;
    }
}

#[allow(clippy::too_many_arguments)]
fn flat_look_and_move(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    locked: Res<PointerLocked>,
    mut sim: ResMut<FlatSim>,
    mut rig: Query<&mut Transform, (With<XrRig>, Without<XrHead>)>,
    mut head: Query<&mut Transform, With<XrHead>>,
) {
    if locked.0 {
        sim.yaw -= motion.delta.x * sim.sensitivity;
        sim.pitch = (sim.pitch - motion.delta.y * sim.sensitivity).clamp(-1.54, 1.54);
    }
    let Ok(mut head) = head.single_mut() else { return };
    let Ok(mut rig) = rig.single_mut() else { return };
    head.translation = Vec3::new(0.0, sim.eye_height, 0.0);
    head.rotation = Quat::from_euler(EulerRot::YXZ, sim.yaw, sim.pitch, 0.0);

    let mut input = Vec3::ZERO;
    if keys.pressed(KeyCode::KeyW) {
        input.z -= 1.0;
    }
    if keys.pressed(KeyCode::KeyS) {
        input.z += 1.0;
    }
    if keys.pressed(KeyCode::KeyA) {
        input.x -= 1.0;
    }
    if keys.pressed(KeyCode::KeyD) {
        input.x += 1.0;
    }
    if keys.pressed(KeyCode::Space) {
        input.y += 1.0;
    }
    if keys.pressed(KeyCode::ControlLeft) {
        input.y -= 1.0;
    }
    if input == Vec3::ZERO {
        return;
    }
    let run = if keys.pressed(KeyCode::ShiftLeft) { 2.5 } else { 1.0 };
    let yaw = rig.rotation * Quat::from_rotation_y(sim.yaw);
    let planar = yaw * Vec3::new(input.x, 0.0, input.z);
    let delta = (planar.normalize_or_zero() + Vec3::Y * input.y) * sim.speed * run * time.delta_secs();
    rig.translation += delta;
}

fn flat_hands(
    sim: Res<FlatSim>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    scroll: Res<AccumulatedMouseScroll>,
    locked: Res<PointerLocked>,
    mut reach: Local<Option<f32>>,
    mut lmb_suppressed: Local<bool>,
    head: Query<&Transform, (With<XrHead>, Without<XrHand>, Without<XrPointer>)>,
    mut hands: Query<(&XrHand, &mut Transform, &mut HandState), Without<XrPointer>>,
    mut pointers: Query<(&XrPointer, &mut Transform), Without<XrHand>>,
) {
    let Ok(head) = head.single() else { return };
    let reach = reach.get_or_insert(sim.reach);
    // Suppress the left button from the capturing click until it is released.
    if locked.is_changed() && locked.0 && mouse.just_pressed(MouseButton::Left) {
        *lmb_suppressed = true;
    }
    if !mouse.pressed(MouseButton::Left) {
        *lmb_suppressed = false;
    }
    *reach = (*reach + scroll.delta.y * 0.05).clamp(0.2, 1.5);
    // Only treat the left mouse button as a trigger once the cursor is captured,
    // so the click that captures the mouse doesn't also fire.
    // Ignore a press that began before capture (the capturing click itself).
    let lmb = locked.0 && mouse.pressed(MouseButton::Left) && !*lmb_suppressed;
    let rmb = mouse.pressed(MouseButton::Right);
    for (hand, mut tf, mut state) in &mut hands {
        let offset = match hand.0 {
            Side::Right => Vec3::new(0.18, -0.22, -*reach),
            Side::Left => Vec3::new(-0.22, -0.28, -0.35),
        };
        tf.translation = head.translation + head.rotation * offset;
        tf.rotation = head.rotation;
        state.tracked = true;
        state.stick = Vec2::ZERO;
        match hand.0 {
            Side::Right => {
                state.trigger.set(if lmb { 1.0 } else { 0.0 });
                state.squeeze.set(if rmb { 1.0 } else { 0.0 });
                state.primary.set(keys.pressed(KeyCode::KeyE));
                state.secondary.set(keys.pressed(KeyCode::KeyR));
                state.stick_click.set(false);
                state.menu.set(false);
            }
            Side::Left => {
                state.trigger.set(if keys.pressed(KeyCode::KeyZ) { 1.0 } else { 0.0 });
                state.squeeze.set(if keys.pressed(KeyCode::KeyX) { 1.0 } else { 0.0 });
                state.primary.set(keys.pressed(KeyCode::KeyF));
                state.secondary.set(keys.pressed(KeyCode::KeyG));
                state.stick_click.set(false);
                state.menu.set(keys.pressed(KeyCode::Tab));
            }
        }
    }
    for (pointer, mut tf) in &mut pointers {
        match pointer.0 {
            // The right pointer is the screen-center ray so the crosshair aims it.
            Side::Right => *tf = *head,
            Side::Left => {
                tf.translation = head.translation + head.rotation * Vec3::new(-0.22, -0.28, -0.35);
                tf.rotation = head.rotation;
            }
        }
    }
}
