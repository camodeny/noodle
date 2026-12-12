//! Developer tooling: automated screenshots for smoke tests, FPS overlay.
//!
//! `FORGE_AUTOSHOT=out.png` renders ~2 seconds, saves a screenshot and exits.
//! Optional `FORGE_AUTOSHOT_INPUT="squeeze@60,look:-0.3,0.2"` scripts the simulator.

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;

pub struct DevToolsPlugin;

#[derive(Component)]
struct FpsText;

#[derive(Resource)]
pub struct ShowFps(pub bool);

impl Plugin for DevToolsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<FrameTimeDiagnosticsPlugin>() {
            app.add_plugins(FrameTimeDiagnosticsPlugin::default());
        }
        app.insert_resource(ShowFps(false))
            .add_systems(Startup, spawn_fps)
            .add_systems(Update, (toggle_fps, update_fps));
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
