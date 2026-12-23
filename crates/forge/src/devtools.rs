//! Developer tooling: automated screenshots for smoke tests, FPS overlay.
//!
//! `FORGE_AUTOSHOT=out.png` renders ~2 seconds, saves a screenshot and exits.
//!
//! `FORGE_SCRIPT` drives the desktop simulator for automated tests. It is a `;`-separated list of
//! `frame:command` steps, run at that frame number:
//!
//! ```text
//! FORGE_SCRIPT="30:pitch=-0.6;40:rmb=1;70:pitch=0.2;71:yaw=0.4;90:rmb=0;120:shot=out.png;140:exit"
//! ```
//! Commands: `yaw=`, `pitch=` (radians), `lmb=0|1`, `rmb=0|1`, `key=KeyW:1` (any letter/digit, Space, Tab,
//! arrows, ...), `mouse=dx,dy` (pixels of mouse motion this frame), `move=x,y,z` (rig),
//! `shot=path.png`, `exit`.

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;

pub struct DevToolsPlugin;

/// `FORGE_SCRIPT` injects input here (`PreUpdate`, after Bevy's input systems, before [`crate::xr::XrSystems::Sync`]).
/// Order game systems that read raw mouse/keyboard input in `PreUpdate` after this set.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScriptSystems;

#[derive(Component)]
struct FpsText;

#[derive(Resource)]
pub struct ShowFps(pub bool);

impl Plugin for DevToolsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<FrameTimeDiagnosticsPlugin>() {
            app.add_plugins(FrameTimeDiagnosticsPlugin::default());
        }
        app.configure_sets(
            PreUpdate,
            ScriptSystems.after(bevy::input::InputSystems).before(crate::xr::XrSystems::Sync),
        );
        app.insert_resource(ShowFps(false))
            .add_systems(Startup, spawn_fps)
            .add_systems(Update, (toggle_fps, update_fps));
        #[cfg(not(target_family = "wasm"))]
        if let Ok(script) = std::env::var("FORGE_SCRIPT") {
            let steps = parse_script(&script);
            app.add_systems(Last, log_interactions);
            app.add_systems(PreUpdate, run_script(steps).in_set(ScriptSystems));
        }
        #[cfg(not(target_family = "wasm"))]
        if let Ok(path) = std::env::var("FORGE_AUTOSHOT") {
            let frames: u32 = std::env::var("FORGE_AUTOSHOT_FRAMES").ok().and_then(|f| f.parse().ok()).unwrap_or(150);
            app.add_systems(Update, move |mut commands: Commands, mut n: Local<u32>, mut exit: MessageWriter<AppExit>| {
                *n += 1;
                if *n == frames {
                    info!("forge: autoshot -> {path}");
                    commands
                        .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                        .observe(bevy::render::view::screenshot::save_to_disk(path.clone()));
                }
                if *n == frames + 15 {
                    exit.write(AppExit::Success);
                }
            });
        }
    }
}

fn spawn_fps(mut commands: Commands) {
    commands.spawn((
        FpsText,
        Text::new(""),
        TextFont { font_size: bevy::text::FontSize::Px(14.0), ..default() },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            top: px(6),
            left: px(8),
            ..default()
        },
        Visibility::Hidden,
    ));
}

fn toggle_fps(keys: Res<ButtonInput<KeyCode>>, mut show: ResMut<ShowFps>, mut q: Query<&mut Visibility, With<FpsText>>) {
    if keys.just_pressed(KeyCode::F3) {
        show.0 = !show.0;
    }
    if show.is_changed() {
        for mut v in &mut q {
            *v = if show.0 { Visibility::Inherited } else { Visibility::Hidden };
        }
    }
}

fn update_fps(show: Res<ShowFps>, diags: Res<DiagnosticsStore>, mut q: Query<&mut Text, With<FpsText>>) {
    if !show.0 {
        return;
    }
    let fps = diags
        .get(&FrameTimeDiagnosticsPlugin::FPS)
        .and_then(|d| d.smoothed())
        .unwrap_or(0.0);
    let ms = diags
        .get(&FrameTimeDiagnosticsPlugin::FRAME_TIME)
        .and_then(|d| d.smoothed())
        .unwrap_or(0.0);
    for mut t in &mut q {
        t.0 = format!("{fps:.0} fps  {ms:.2} ms");
    }
}

#[cfg(not(target_family = "wasm"))]
fn parse_script(src: &str) -> Vec<(u32, String, String)> {
    src.split(';')
        .filter_map(|step| {
            let (frame, cmd) = step.trim().split_once(':')?;
            let (name, arg) = cmd.split_once('=').unwrap_or((cmd, ""));
            Some((frame.trim().parse().ok()?, name.trim().to_string(), arg.trim().to_string()))
        })
        .collect()
}

#[cfg(not(target_family = "wasm"))]
#[allow(clippy::type_complexity)]
fn run_script(
    steps: Vec<(u32, String, String)>,
) -> impl FnMut(
    Commands,
    Local<u32>,
    ResMut<crate::flat::FlatSim>,
    ResMut<ButtonInput<MouseButton>>,
    ResMut<ButtonInput<KeyCode>>,
    Query<&mut Transform, With<crate::xr::XrRig>>,
    MessageWriter<AppExit>,
    ResMut<crate::flat::PointerLocked>,
    ResMut<bevy::input::mouse::AccumulatedMouseMotion>,
) {
    use bevy::render::view::screenshot::{Screenshot, save_to_disk};
    move |mut commands, mut frame, mut sim, mut mouse, mut keys, mut rig, mut exit, mut locked, mut motion| {
        *frame += 1;
        // Scripts act as if the mouse were captured.
        if !locked.0 {
            locked.0 = true;
        }
        for (_, name, arg) in steps.iter().filter(|(f, ..)| *f == *frame) {
            info!("forge script @{}: {name}={arg}", *frame);
            let on = arg == "1";
            match name.as_str() {
                "yaw" => sim.yaw = arg.parse().unwrap_or(sim.yaw),
                "pitch" => sim.pitch = arg.parse().unwrap_or(sim.pitch),
                "lmb" | "rmb" => {
                    let b = if name == "lmb" { MouseButton::Left } else { MouseButton::Right };
                    if on { mouse.press(b) } else { mouse.release(b) }
                }
                "key" => {
                    if let Some((k, v)) = arg.split_once(':') {
                        let Some(code) = script_key(k) else {
                            warn!("forge script: unknown key {k}");
                            continue;
                        };
                        if v == "1" { keys.press(code) } else { keys.release(code) }
                    }
                }
                "mouse" => {
                    let v: Vec<f32> = arg.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if let [x, y] = v.as_slice() {
                        motion.delta += Vec2::new(*x, *y);
                    }
                }
                "move" => {
                    let v: Vec<f32> = arg.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if let (Ok(mut t), [x, y, z]) = (rig.single_mut(), v.as_slice()) {
                        t.translation = Vec3::new(*x, *y, *z);
                    }
                }
                "shot" => {
                    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(arg.clone()));
                }
                "exit" => {
                    exit.write(AppExit::Success);
                }
                _ => warn!("forge script: unknown command {name}"),
            }
        }
    }
}

/// Key names accepted by the `key=` script command (DOM `KeyboardEvent.code` spelling).
#[cfg(not(target_family = "wasm"))]
fn script_key(name: &str) -> Option<KeyCode> {
    use KeyCode::*;
    if let Some(c) = name.strip_prefix("Key").filter(|c| c.len() == 1) {
        const LETTERS: [KeyCode; 26] = [
            KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO, KeyP, KeyQ,
            KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
        ];
        let i = c.chars().next()?.to_ascii_uppercase() as usize;
        return LETTERS.get(i.checked_sub('A' as usize)?).copied();
    }
    if let Some(d) = name.strip_prefix("Digit").and_then(|d| d.parse::<usize>().ok()) {
        return [Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9].get(d).copied();
    }
    Some(match name {
        "Space" => Space,
        "Tab" => Tab,
        "Enter" => Enter,
        "Escape" => Escape,
        "Backspace" => Backspace,
        "ShiftLeft" => ShiftLeft,
        "ControlLeft" => ControlLeft,
        "ArrowUp" => ArrowUp,
        "ArrowDown" => ArrowDown,
        "ArrowLeft" => ArrowLeft,
        "ArrowRight" => ArrowRight,
        _ => return None,
    })
}

/// In scripted runs, log interaction events so tests can assert on them without screenshots.
#[cfg(not(target_family = "wasm"))]
fn log_interactions(
    mut grabbed: MessageReader<crate::interact::Grabbed>,
    mut released: MessageReader<crate::interact::Released>,
    mut activated: MessageReader<crate::interact::Activated>,
    mut clicked: MessageReader<crate::interact::Clicked>,
    names: Query<&Name>,
) {
    let name = |e: Entity| names.get(e).map(|n| n.as_str().to_string()).unwrap_or_else(|_| format!("{e}"));
    for e in grabbed.read() {
        info!("forge event: grabbed {} ({:?})", name(e.entity), e.side);
    }
    for e in released.read() {
        info!("forge event: released {} ({:?}) v={:.2}", name(e.entity), e.side, e.velocity.length());
    }
    for e in activated.read() {
        info!("forge event: activated {} ({:?})", name(e.entity), e.side);
    }
    for e in clicked.read() {
        info!("forge event: clicked {} ({:?})", name(e.entity), e.side);
    }
}
