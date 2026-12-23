//! Browser platform layer + Forge's WebXR backend.
//!
//! Bevy has no WebXR support, so Forge brings its own:
//!
//! * The browser (not winit) owns the frame loop. `forge.js` calls
//!   [`forge_frame`] from `requestAnimationFrame`, or from
//!   `XRSession.requestAnimationFrame` while in VR, so frames line up with
//!   the headset's compositor.
//! * Each XR frame, JS packs the viewer pose, per-eye projection and viewport,
//!   and controller state into one `Float32Array` (layout below). Rust turns it
//!   into eye cameras plus the unified [`XrHead`]/[`XrHand`]/[`XrPointer`] API.
//! * Each eye renders into its own eye-sized target, then one pass draws both
//!   side by side into the WebGL2 canvas (which wgpu created); see [`stereo`].
//!   wgpu's present of the canvas goes to the `XRWebGLLayer` framebuffer
//!   (redirected by `forge.js`) or is blitted there by JS.
//!
//! ## XR frame layout (f32)
//! ```text
//! [0] fb_width  [1] fb_height  [2] view_count
//! per view (27): pos xyz, quat xyzw, projection[16] (column major), viewport x y w h
//! head (7):      pos xyz, quat xyzw
//! per hand (24): tracked, grip pos+quat (7), aim pos+quat (7),
//!                trigger, squeeze, stick x, stick y, stick_click, primary, secondary, menu, (pad)
//! ```

use crate::flat::PointerLocked;
use crate::xr::*;
use bevy::app::PluginsState;
use bevy::camera::RenderTarget;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput, NativeKey, NativeKeyCode};
use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, RawHandleWrapper, RawHandleWrapperHolder, WindowWrapper};
use bevy_mod_xr::camera::{Fov, XrProjection, calculate_projection};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    WebCanvasWindowHandle, WebDisplayHandle, WindowHandle,
};
use std::cell::RefCell;
use std::ptr::NonNull;
use wasm_bindgen::prelude::*;

mod stereo;

const VIEW_STRIDE: usize = 27;
const HAND_STRIDE: usize = 24;
const CANVAS_ID: &str = "forge-canvas";

enum WebInput {
    Key(String, bool),
    MouseButton(u8, bool),
    MouseMove(f32, f32),
    Wheel(f32),
}

#[derive(Default)]
struct Shared {
    app: Option<App>,
    input: Vec<WebInput>,
    xr_active: bool,
    size: Option<(u32, u32, f32)>,
    pointer_locked: bool,
    haptics: Vec<f32>,
    reloads: Vec<String>,
    restore: Option<Vec<f32>>,
}

thread_local! {
    static SHARED: RefCell<Shared> = RefCell::new(Shared::default());
}

/// Player state from the previous build, waiting for the rig to exist.
#[derive(Resource)]
struct PendingRestore(Vec<f32>);

fn apply_restore(
    mut commands: Commands,
    pending: Option<Res<PendingRestore>>,
    mut rig: Query<&mut Transform, With<XrRig>>,
    mut sim: ResMut<crate::flat::FlatSim>,
) {
    let Some(pending) = pending else { return };
    let Ok(mut tf) = rig.single_mut() else { return };
    let r = &pending.0;
    if r.len() >= 7 {
        tf.translation = Vec3::new(r[0], r[1], r[2]);
        tf.rotation = Quat::from_xyzw(r[3], r[4], r[5], r[6]).normalize();
    }
    if r.len() >= 9 {
        sim.yaw = r[7];
        sim.pitch = r[8];
    }
    commands.remove_resource::<PendingRestore>();
}

/// Rendered frame data from JS for this tick.
#[derive(Resource, Default)]
struct XrFrameData(Vec<f32>);

#[derive(Component)]
pub struct WebXrEye(pub usize);

// Sample the main schedule separately from extraction and rendering. WebGL
// submission can block on the driver, so these are wall times, not GPU timings.
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn now_ms() -> f64;
}

#[derive(Resource, Default)]
struct FrameProfile {
    start: f64,
    fixed_start: f64,
    fixed_ms: f64,
    ticks: u32,
    main_ms: f64,
    frames: u32,
}

fn fixed_start(mut profile: ResMut<FrameProfile>) {
    profile.fixed_start = now_ms();
}

fn fixed_end(mut profile: ResMut<FrameProfile>) {
    profile.fixed_ms += now_ms() - profile.fixed_start;
    profile.ticks += 1;
}

fn main_end(mut profile: ResMut<FrameProfile>) {
    profile.main_ms += now_ms() - profile.start;
    profile.frames += 1;
}

/// Average main schedule time, fixed-step time (included in main), and ticks per frame.
#[wasm_bindgen]
pub fn forge_take_profile() -> Vec<f64> {
    SHARED.with(|s| {
        let mut state = s.borrow_mut();
        let Some(app) = state.app.as_mut() else { return Vec::new() };
        let mut profile = app.world_mut().resource_mut::<FrameProfile>();
        let p = std::mem::take(&mut *profile);
        let n = p.frames.max(1) as f64;
        vec![p.main_ms / n, p.fixed_ms / n, p.ticks as f64 / n]
    })
}

pub struct WebPlugin;

impl Plugin for WebPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(stereo::StereoPlugin)
            .init_resource::<XrFrameData>()
            .init_resource::<FrameProfile>()
            .add_systems(FixedFirst, fixed_start)
            .add_systems(FixedLast, fixed_end)
            .add_systems(Last, main_end)
            .add_systems(Startup, spawn_eyes.after(crate::xr::spawn_rig))
            .add_systems(
                PreUpdate,
                apply_xr_frame.in_set(XrSystems::Sync).run_if(is_immersive),
            )
            .add_systems(PreUpdate, apply_restore.before(XrSystems::Sync))
            .add_systems(Update, toggle_eyes)
            .add_systems(Last, collect_haptics);
    }
}

// --- Canvas window handle --------------------------------------------------

struct CanvasWindow {
    // Leaked `JsValue` of the canvas element: lives for the page's lifetime.
    canvas: NonNull<std::ffi::c_void>,
}

// SAFETY: wasm32 without atomics is single-threaded.
unsafe impl Send for CanvasWindow {}
unsafe impl Sync for CanvasWindow {}

impl HasWindowHandle for CanvasWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = RawWindowHandle::WebCanvas(WebCanvasWindowHandle::new(self.canvas));
        // SAFETY: the canvas value is leaked and never freed.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for CanvasWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Web(WebDisplayHandle::new())) })
    }
}

fn attach_canvas(app: &mut App) {
    let document = web_sys::window().and_then(|w| w.document()).expect("no document");
    let canvas: web_sys::HtmlCanvasElement = document
        .get_element_by_id(CANVAS_ID)
        .unwrap_or_else(|| panic!("forge: no <canvas id=\"{CANVAS_ID}\">"))
        .dyn_into()
        .expect("#forge-canvas is not a canvas");
    let dpr = web_sys::window().unwrap().device_pixel_ratio() as f32;
    let w = ((canvas.client_width().max(1) as f32) * dpr) as u32;
    let h = ((canvas.client_height().max(1) as f32) * dpr) as u32;
    canvas.set_width(w);
    canvas.set_height(h);

    let js: JsValue = canvas.into();
    let leaked: &'static mut JsValue = Box::leak(Box::new(js));
    let window = WindowWrapper::new(CanvasWindow {
        canvas: NonNull::from(leaked).cast(),
    });
    let wrapper = RawHandleWrapper::new(&window).expect("canvas handle");

    let world = app.world_mut();
    let mut q = world.query_filtered::<(Entity, &RawHandleWrapperHolder), With<PrimaryWindow>>();
    let (entity, holder) = q.single(world).expect("forge: no primary window");
    *holder.0.lock().unwrap() = Some(wrapper.clone());
    let mut e = world.entity_mut(entity);
    e.insert(wrapper);
    if let Some(mut win) = e.get_mut::<Window>() {
        win.resolution.set_scale_factor_override(Some(dpr));
        win.resolution.set_physical_resolution(w, h);
    }
}

/// Take over the app; the browser drives frames via [`forge_frame`].
pub fn run(mut app: App) -> AppExit {
    attach_canvas(&mut app);
    SHARED.with(|s| s.borrow_mut().app = Some(app));
    AppExit::Success
}

// --- JS API ----------------------------------------------------------------

/// Advance one frame. `xr` is empty in flat mode, otherwise an XR frame (see module docs).
/// Returns false while the renderer is still initializing.
#[wasm_bindgen]
pub fn forge_frame(xr: &[f32]) -> bool {
    // Take the app out so systems may call back into SHARED without a double borrow.
    let Some(mut app) = SHARED.with(|s| s.borrow_mut().app.take()) else {
        return false;
    };
    let ready = step(&mut app, xr);
    SHARED.with(|s| s.borrow_mut().app = Some(app));
    ready
}

fn step(app: &mut App, xr: &[f32]) -> bool {
    if app.plugins_state() != PluginsState::Cleaned {
        if app.plugins_state() != PluginsState::Ready {
            // On the web, async tasks (renderer init) progress on the browser's microtask queue.
            return false;
        }
        app.finish();
        app.cleanup();
    }
    let (inputs, xr_active, size, locked, reloads, restore) = SHARED.with(|s| {
        let mut s = s.borrow_mut();
        (
            std::mem::take(&mut s.input),
            s.xr_active,
            s.size.take(),
            s.pointer_locked,
            std::mem::take(&mut s.reloads),
            s.restore.take(),
        )
    });
    // Live reload: re-fetch changed assets; scenes rebuild themselves on `AssetEvent::Modified`.
    for path in reloads {
        info!("forge: live reload {path}");
        app.world().resource::<AssetServer>().reload(path);
    }
    if let Some(r) = restore {
        // Applied by `apply_restore` once Startup has spawned the rig.
        let world = app.world_mut();
        world.insert_resource(KeepRigPose);
        world.insert_resource(PendingRestore(r));
    }
    let world = app.world_mut();
    let Some(window) = primary_window(world) else {
        return true;
    };

    // Mode + window size.
    let mode = if xr_active && !xr.is_empty() { XrMode::Immersive } else { XrMode::Flat };
    if *world.resource::<XrMode>() != mode {
        *world.resource_mut::<XrMode>() = mode;
        info!("forge: mode -> {mode:?}");
    }
    let want_locked = locked && mode == XrMode::Flat;
    if world.resource::<PointerLocked>().0 != want_locked {
        world.resource_mut::<PointerLocked>().0 = want_locked;
    }
    if mode == XrMode::Immersive && xr.len() >= 2 {
        let (w, h) = (xr[0] as u32, xr[1] as u32);
        set_size(world, window, w, h, 1.0);
    } else if let Some((w, h, dpr)) = size {
        set_size(world, window, w, h, dpr);
    }
    world.resource_mut::<XrFrameData>().0.clear();
    world.resource_mut::<XrFrameData>().0.extend_from_slice(xr);

    // Input.
    for ev in inputs {
        match ev {
            WebInput::Key(code, down) => {
                let key_code = dom_code_to_keycode(&code);
                world.write_message(KeyboardInput {
                    key_code,
                    logical_key: Key::Unidentified(NativeKey::Web(code.as_str().into())),
                    state: if down { ButtonState::Pressed } else { ButtonState::Released },
                    text: None,
                    repeat: false,
                    window,
                });
            }
            WebInput::MouseButton(b, down) => {
                let button = match b {
                    0 => MouseButton::Left,
                    1 => MouseButton::Middle,
                    2 => MouseButton::Right,
                    3 => MouseButton::Back,
                    4 => MouseButton::Forward,
                    n => MouseButton::Other(n as u16),
                };
                world.write_message(MouseButtonInput {
                    button,
                    state: if down { ButtonState::Pressed } else { ButtonState::Released },
                    window,
                });
            }
            WebInput::MouseMove(dx, dy) => {
                world.write_message(MouseMotion { delta: Vec2::new(dx, dy) });
            }
            WebInput::Wheel(dy) => {
                world.write_message(MouseWheel {
                    unit: MouseScrollUnit::Line,
                    x: 0.0,
                    y: -dy.signum(),
                    window,
                    phase: bevy::input::touch::TouchPhase::Moved,
                });
            }
        }
    }
    let _ = NativeKeyCode::Unidentified;

    world.resource_mut::<FrameProfile>().start = now_ms();
    app.update();
    true
}

/// The primary window, found once: a fresh `world.query` every frame would rebuild its state over every archetype.
fn primary_window(world: &mut World) -> Option<Entity> {
    #[derive(Resource)]
    struct PrimaryWindowEntity(Entity);
    if let Some(cached) = world.get_resource::<PrimaryWindowEntity>()
        && world.get::<PrimaryWindow>(cached.0).is_some()
    {
        return Some(cached.0);
    }
    let window = world.query_filtered::<Entity, With<PrimaryWindow>>().iter(world).next()?;
    world.insert_resource(PrimaryWindowEntity(window));
    Some(window)
}

fn set_size(world: &mut World, window: Entity, w: u32, h: u32, dpr: f32) {
    if let Some(mut win) = world.get_mut::<Window>(window) {
        if win.resolution.physical_width() != w || win.resolution.physical_height() != h {
            win.resolution.set_scale_factor_override(Some(dpr));
            win.resolution.set_physical_resolution(w.max(1), h.max(1));
        }
    }
}

/// Every system of every schedule, main world and render world, one per line (`world\tschedule\tsystem`).
/// A profiling aid: `await forge.wasm.forge_systems()` in the console lists what runs each frame.
#[wasm_bindgen]
pub fn forge_systems() -> String {
    SHARED.with(|s| {
        let s = s.borrow();
        let Some(app) = s.app.as_ref() else { return String::new() };
        let mut out = String::new();
        let mut dump = |world_name: &str, world: &World| {
            let Some(schedules) = world.get_resource::<Schedules>() else { return };
            for (label, schedule) in schedules.iter() {
                let Ok(systems) = schedule.systems() else {
                    out.push_str(&format!("{world_name}\t{label:?}\t(not initialized: {} systems)\n", schedule.systems_len()));
                    continue;
                };
                for (_, system) in systems {
                    out.push_str(&format!("{world_name}\t{label:?}\t{}\n", system.name()));
                }
            }
        };
        dump("main", app.world());
        if let Some(render) = app.get_sub_app(bevy::render::RenderApp) {
            dump("render", render.world());
        }
        out
    })
}

/// Live reload: re-fetch an asset (path relative to `assets/`).
#[wasm_bindgen]
pub fn forge_reload_asset(path: String) {
    SHARED.with(|s| s.borrow_mut().reloads.push(path));
}

/// Player state to carry across a code hot-swap: rig pos (3) + rot (4) + flat yaw/pitch (2).
#[wasm_bindgen]
pub fn forge_snapshot() -> Vec<f32> {
    SHARED.with(|s| {
        let mut s = s.borrow_mut();
        let Some(app) = s.app.as_mut() else { return Vec::new() };
        let world = app.world_mut();
        let Some(tf) = world.query_filtered::<&Transform, With<XrRig>>().iter(world).next().copied() else {
            return Vec::new();
        };
        let sim = world.get_resource::<crate::flat::FlatSim>();
        let (yaw, pitch) = sim.map(|s| (s.yaw, s.pitch)).unwrap_or_default();
        let (t, r) = (tf.translation, tf.rotation);
        vec![t.x, t.y, t.z, r.x, r.y, r.z, r.w, yaw, pitch]
    })
}

/// Apply a [`forge_snapshot`] from the previous build once this one is running.
#[wasm_bindgen]
pub fn forge_restore(snapshot: Vec<f32>) {
    SHARED.with(|s| s.borrow_mut().restore = Some(snapshot));
}

/// Drop the app and its GPU resources (before a code hot-swap). The WebGL context survives,
/// so the next build can render into the same canvas and the XR session stays alive.
#[wasm_bindgen]
pub fn forge_shutdown() {
    let app = SHARED.with(|s| s.borrow_mut().app.take());
    drop(app);
}

#[wasm_bindgen]
pub fn forge_set_xr(active: bool) {
    SHARED.with(|s| s.borrow_mut().xr_active = active);
}

#[wasm_bindgen]
pub fn forge_resize(width: u32, height: u32, dpr: f32) {
    SHARED.with(|s| s.borrow_mut().size = Some((width, height, dpr)));
}

#[wasm_bindgen]
pub fn forge_key(code: String, down: bool) {
    SHARED.with(|s| s.borrow_mut().input.push(WebInput::Key(code, down)));
}

#[wasm_bindgen]
pub fn forge_mouse_button(button: u8, down: bool) {
    SHARED.with(|s| s.borrow_mut().input.push(WebInput::MouseButton(button, down)));
}

#[wasm_bindgen]
pub fn forge_mouse_move(dx: f32, dy: f32) {
    SHARED.with(|s| s.borrow_mut().input.push(WebInput::MouseMove(dx, dy)));
}

#[wasm_bindgen]
pub fn forge_wheel(dy: f32) {
    SHARED.with(|s| s.borrow_mut().input.push(WebInput::Wheel(dy)));
}

#[wasm_bindgen]
pub fn forge_pointer_lock(locked: bool) {
    SHARED.with(|s| s.borrow_mut().pointer_locked = locked);
}

/// Pending haptic pulses as flat `[side, amplitude, milliseconds, ...]`.
#[wasm_bindgen]
pub fn forge_take_haptics() -> Vec<f32> {
    SHARED.with(|s| std::mem::take(&mut s.borrow_mut().haptics))
}

fn collect_haptics(mut pulses: MessageReader<HapticPulse>) {
    let mut out = Vec::new();
    for p in pulses.read() {
        out.extend_from_slice(&[p.side.index() as f32, p.amplitude, p.seconds * 1000.0]);
    }
    if !out.is_empty() {
        SHARED.with(|s| s.borrow_mut().haptics.extend(out));
    }
}

// --- WebXR -----------------------------------------------------------------

fn spawn_eyes(mut commands: Commands, rig: Query<Entity, With<XrRig>>) {
    let Ok(rig) = rig.single() else { return };
    commands.entity(rig).with_children(stereo::spawn_eye_cameras);
    commands.spawn(stereo::composite_camera());
}

#[allow(clippy::type_complexity)]
fn toggle_eyes(mode: Res<XrMode>, mut cams: Query<&mut Camera, Or<(With<WebXrEye>, With<stereo::EyeComposite>)>>) {
    if !mode.is_changed() {
        return;
    }
    for mut cam in &mut cams {
        cam.is_active = *mode == XrMode::Immersive;
    }
}

fn pose(d: &[f32]) -> Transform {
    Transform::from_translation(Vec3::new(d[0], d[1], d[2]))
        .with_rotation(Quat::from_xyzw(d[3], d[4], d[5], d[6]).normalize())
}

/// Turns a WebXR (OpenGL-style) projection matrix into Bevy's reverse-Z infinite projection.
fn bevy_projection(m: &[f32], near: f32) -> Mat4 {
    // Column-major: m[0]=2/(r-l), m[8]=(r+l)/(r-l), m[5]=2/(t-b), m[9]=(t+b)/(t-b), in tangent space.
    let (m0, m5, m8, m9) = (m[0], m[5], m[8], m[9]);
    let right = (1.0 + m8) / m0;
    let left = (m8 - 1.0) / m0;
    let up = (1.0 + m9) / m5;
    let down = (m9 - 1.0) / m5;
    calculate_projection(
        near,
        Fov {
            angle_left: left.atan(),
            angle_right: right.atan(),
            angle_down: down.atan(),
            angle_up: up.atan(),
        },
    )
}

#[allow(clippy::type_complexity)]
fn apply_xr_frame(
    data: Res<XrFrameData>,
    mut eyes: Query<
        (&WebXrEye, &mut Transform, &mut Camera, &mut Projection, &mut RenderTarget, &mut stereo::EyeRect),
        (Without<XrHead>, Without<XrHand>, Without<XrPointer>),
    >,
    mut head: Query<&mut Transform, (With<XrHead>, Without<XrHand>, Without<XrPointer>)>,
    mut hands: Query<(&XrHand, &mut Transform, &mut HandState), Without<XrPointer>>,
    mut pointers: Query<(&XrPointer, &mut Transform), Without<XrHand>>,
) {
    let d = &data.0;
    if d.len() < 3 {
        return;
    }
    let fb_h = d[1];
    let views = d[2] as usize;
    let head_base = 3 + views * VIEW_STRIDE;
    let hand_base = head_base + 7;
    if d.len() < hand_base + 2 * HAND_STRIDE {
        return;
    }
    for (eye, mut tf, mut cam, mut proj, mut target, mut rect) in &mut eyes {
        if eye.0 >= views {
            cam.is_active = false;
            continue;
        }
        let v = &d[3 + eye.0 * VIEW_STRIDE..3 + (eye.0 + 1) * VIEW_STRIDE];
        *tf = pose(&v[0..7]);
        let near = 0.05;
        if let Projection::Custom(custom) = proj.as_mut()
            && let Some(p) = custom.get_mut::<XrProjection>()
        {
            p.near = near;
            p.projection_matrix = bevy_projection(&v[7..23], near);
        }
        let (x, y, w, h) = (v[23], v[24], v[25], v[26]);
        // WebXR viewports are bottom-left origin; the canvas composite uses top-left.
        let top = (fb_h - (y + h)).max(0.0);
        let size = UVec2::new(w.max(1.0) as u32, h.max(1.0) as u32);
        // Each eye renders into its own eye-sized target (see `stereo`), resized with the viewport.
        if !matches!(*target, RenderTarget::None { size: s } if s == size) {
            *target = RenderTarget::None { size };
        }
        let r = UVec4::new(x as u32, top as u32, size.x, size.y);
        if rect.0 != r {
            rect.0 = r;
        }
    }
    if let Ok(mut head) = head.single_mut() {
        *head = pose(&d[head_base..head_base + 7]);
    }
    for (hand, mut tf, mut state) in &mut hands {
        let h = &d[hand_base + hand.0.index() * HAND_STRIDE..];
        state.tracked = h[0] > 0.5;
        if state.tracked {
            *tf = pose(&h[1..8]);
        }
        state.trigger.set(h[15]);
        state.squeeze.set(h[16]);
        state.stick = Vec2::new(h[17], h[18]);
        state.stick_click.set(h[19] > 0.5);
        state.primary.set(h[20] > 0.5);
        state.secondary.set(h[21] > 0.5);
        state.menu.set(h[22] > 0.5);
    }
    for (pointer, mut tf) in &mut pointers {
        let h = &d[hand_base + pointer.0.index() * HAND_STRIDE..];
        if h[0] > 0.5 {
            *tf = pose(&h[8..15]);
        }
    }
}

fn dom_code_to_keycode(code: &str) -> KeyCode {
    use KeyCode::*;
    match code {
        "KeyA" => KeyA, "KeyB" => KeyB, "KeyC" => KeyC, "KeyD" => KeyD, "KeyE" => KeyE,
        "KeyF" => KeyF, "KeyG" => KeyG, "KeyH" => KeyH, "KeyI" => KeyI, "KeyJ" => KeyJ,
        "KeyK" => KeyK, "KeyL" => KeyL, "KeyM" => KeyM, "KeyN" => KeyN, "KeyO" => KeyO,
        "KeyP" => KeyP, "KeyQ" => KeyQ, "KeyR" => KeyR, "KeyS" => KeyS, "KeyT" => KeyT,
        "KeyU" => KeyU, "KeyV" => KeyV, "KeyW" => KeyW, "KeyX" => KeyX, "KeyY" => KeyY,
        "KeyZ" => KeyZ,
        "Digit0" => Digit0, "Digit1" => Digit1, "Digit2" => Digit2, "Digit3" => Digit3,
        "Digit4" => Digit4, "Digit5" => Digit5, "Digit6" => Digit6, "Digit7" => Digit7,
        "Digit8" => Digit8, "Digit9" => Digit9,
        "Space" => Space, "Enter" => Enter, "Escape" => Escape, "Tab" => Tab,
        "Backspace" => Backspace, "Delete" => Delete,
        "ShiftLeft" => ShiftLeft, "ShiftRight" => ShiftRight,
        "ControlLeft" => ControlLeft, "ControlRight" => ControlRight,
        "AltLeft" => AltLeft, "AltRight" => AltRight,
        "MetaLeft" => SuperLeft, "MetaRight" => SuperRight,
        "ArrowUp" => ArrowUp, "ArrowDown" => ArrowDown, "ArrowLeft" => ArrowLeft, "ArrowRight" => ArrowRight,
        "F1" => F1, "F2" => F2, "F3" => F3, "F4" => F4, "F5" => F5, "F6" => F6,
        "F7" => F7, "F8" => F8, "F9" => F9, "F10" => F10, "F11" => F11, "F12" => F12,
        "Minus" => Minus, "Equal" => Equal, "BracketLeft" => BracketLeft, "BracketRight" => BracketRight,
        "Semicolon" => Semicolon, "Quote" => Quote, "Comma" => Comma, "Period" => Period,
        "Slash" => Slash, "Backslash" => Backslash, "Backquote" => Backquote,
        _ => KeyCode::Unidentified(NativeKeyCode::Unidentified),
    }
}
