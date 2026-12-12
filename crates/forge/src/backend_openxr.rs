//! Native backend: OpenXR via bevy_mod_openxr (Quest standalone, SteamVR, Monado, WMR, Pico...).
//!
//! Maps OpenXR actions onto Forge's unified [`HandState`]/[`XrHand`]/[`XrPointer`] API.

use crate::xr::*;
use bevy::prelude::*;
use bevy::window::{PresentMode, PrimaryWindow};
use bevy_mod_openxr::{
    action_binding::{OxrSendActionBindings, OxrSuggestActionBinding},
    action_set_attaching::OxrAttachActionSet,
    action_set_syncing::{OxrActionSetSyncSet, OxrSyncActionSet},
    openxr_session_available, openxr_session_running,
    resources::OxrInstance,
    session::OxrSession,
};
use bevy_mod_xr::{
    camera::XrCamera,
    session::{XrPreDestroySession, XrSessionCreated, XrState},
    spaces::{XrSpace, XrSpaceLocationFlags, XrSpaceSyncSet},
};
use openxr as xr;

#[derive(Resource)]
struct Actions {
    set: xr::ActionSet,
    paths: [xr::Path; 2],
    grip: xr::Action<xr::Posef>,
    aim: xr::Action<xr::Posef>,
    trigger: xr::Action<f32>,
    squeeze: xr::Action<f32>,
    stick: xr::Action<xr::Vector2f>,
    stick_click: xr::Action<bool>,
    primary: xr::Action<bool>,
    secondary: xr::Action<bool>,
    menu: xr::Action<bool>,
    haptic: xr::Action<xr::Haptic>,
}

pub struct OpenXrBackendPlugin;

impl Plugin for OpenXrBackendPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(bevy_mod_xr::hand_debug_gizmos::HandGizmosPlugin);
        app.add_systems(Startup, create_actions.run_if(openxr_session_available))
            .add_systems(OxrSendActionBindings, suggest_bindings)
            .add_systems(XrSessionCreated, (attach_actions, create_spaces))
            .add_systems(XrPreDestroySession, destroy_spaces)
            .add_systems(
                PreUpdate,
                (
                    request_sync
                        .before(OxrActionSetSyncSet)
                        .run_if(openxr_session_running),
                    read_actions
                        .after(OxrActionSetSyncSet)
                        .after(XrSpaceSyncSet)
                        .in_set(XrSystems::Sync)
                        .run_if(openxr_session_running),
                    send_haptics.run_if(openxr_session_running),
                    hand_tracking_input
                        .after(XrSystems::Sync)
                        .before(XrSystems::PostSync)
                        .run_if(openxr_session_running),
                ),
            )
            .add_systems(First, sync_mode)
            .add_systems(
                PostUpdate,
                head_from_views
                    .after(bevy_mod_openxr::render::update_views)
                    .before(TransformSystems::Propagate)
                    .run_if(openxr_session_running),
            );
    }
}

fn create_actions(instance: Res<OxrInstance>, mut commands: Commands) {
    let build = || -> xr::Result<Actions> {
        let paths = [
            instance.string_to_path("/user/hand/left")?,
            instance.string_to_path("/user/hand/right")?,
        ];
        let set = instance.create_action_set("forge", "Forge", 0)?;
        Ok(Actions {
            grip: set.create_action("grip_pose", "Grip Pose", &paths)?,
            aim: set.create_action("aim_pose", "Aim Pose", &paths)?,
            trigger: set.create_action("trigger", "Trigger", &paths)?,
            squeeze: set.create_action("squeeze", "Squeeze", &paths)?,
            stick: set.create_action("thumbstick", "Thumbstick", &paths)?,
            stick_click: set.create_action("thumbstick_click", "Thumbstick Click", &paths)?,
            primary: set.create_action("primary", "Primary Button", &paths)?,
            secondary: set.create_action("secondary", "Secondary Button", &paths)?,
            menu: set.create_action("menu", "Menu", &paths)?,
            haptic: set.create_action("haptic", "Haptic", &paths)?,
            paths,
            set,
        })
    };
    match build() {
        Ok(actions) => commands.insert_resource(actions),
        Err(e) => error!("forge: failed to create OpenXR actions: {e}"),
    }
}

fn suggest_bindings(actions: Option<Res<Actions>>, mut out: MessageWriter<OxrSuggestActionBinding>) {
    let Some(a) = actions else { return };
    // (profile, action, full binding paths)
    let mut list: Vec<(&'static str, xr::sys::Action, Vec<String>)> = Vec::new();
    let both = |suffix: &str| -> Vec<String> {
        ["left", "right"].iter().map(|h| format!("/user/hand/{h}/{suffix}")).collect()
    };
    // Profiles with thumbsticks + A/B/X/Y style buttons.
    for profile in [
        "/interaction_profiles/oculus/touch_controller",
        "/interaction_profiles/meta/touch_controller_plus",
        "/interaction_profiles/facebook/touch_controller_pro",
        "/interaction_profiles/bytedance/pico4_controller",
    ] {
        list.push((profile, a.grip.as_raw(), both("input/grip/pose")));
        list.push((profile, a.aim.as_raw(), both("input/aim/pose")));
        list.push((profile, a.trigger.as_raw(), both("input/trigger/value")));
        list.push((profile, a.squeeze.as_raw(), both("input/squeeze/value")));
        list.push((profile, a.stick.as_raw(), both("input/thumbstick")));
        list.push((profile, a.stick_click.as_raw(), both("input/thumbstick/click")));
        list.push((
            profile,
            a.primary.as_raw(),
            vec!["/user/hand/left/input/x/click".into(), "/user/hand/right/input/a/click".into()],
        ));
        list.push((
            profile,
            a.secondary.as_raw(),
            vec!["/user/hand/left/input/y/click".into(), "/user/hand/right/input/b/click".into()],
        ));
        list.push((profile, a.menu.as_raw(), vec!["/user/hand/left/input/menu/click".into()]));
        list.push((profile, a.haptic.as_raw(), both("output/haptic")));
    }
    // Valve Index.
    let index = "/interaction_profiles/valve/index_controller";
    list.push((index, a.grip.as_raw(), both("input/grip/pose")));
    list.push((index, a.aim.as_raw(), both("input/aim/pose")));
    list.push((index, a.trigger.as_raw(), both("input/trigger/value")));
    list.push((index, a.squeeze.as_raw(), both("input/squeeze/value")));
    list.push((index, a.stick.as_raw(), both("input/thumbstick")));
    list.push((index, a.stick_click.as_raw(), both("input/thumbstick/click")));
    list.push((index, a.primary.as_raw(), both("input/a/click")));
    list.push((index, a.secondary.as_raw(), both("input/b/click")));
    list.push((index, a.haptic.as_raw(), both("output/haptic")));
    // Generic fallback every runtime supports.
    let simple = "/interaction_profiles/khr/simple_controller";
    list.push((simple, a.grip.as_raw(), both("input/grip/pose")));
    list.push((simple, a.aim.as_raw(), both("input/aim/pose")));
    list.push((simple, a.trigger.as_raw(), both("input/select/click")));
    list.push((simple, a.menu.as_raw(), both("input/menu/click")));
    list.push((simple, a.haptic.as_raw(), both("output/haptic")));

    for (profile, action, bindings) in list {
        out.write(OxrSuggestActionBinding {
            action,
            interaction_profile: profile.into(),
            bindings: bindings.into_iter().map(Into::into).collect(),
        });
    }
}

fn attach_actions(actions: Option<Res<Actions>>, mut attach: MessageWriter<OxrAttachActionSet>) {
    if let Some(a) = actions {
        attach.write(OxrAttachActionSet(a.set.clone()));
    }
}

fn request_sync(actions: Option<Res<Actions>>, mut sync: MessageWriter<OxrSyncActionSet>) {
    if let Some(a) = actions {
        sync.write(OxrSyncActionSet(a.set.clone()));
    }
}

/// Puts OpenXR action spaces on our hand/pointer entities so bevy_mod_openxr
/// keeps their transforms updated.
fn create_spaces(
    actions: Option<Res<Actions>>,
    session: Res<OxrSession>,
    hands: Query<(Entity, &XrHand)>,
    pointers: Query<(Entity, &XrPointer)>,
    mut commands: Commands,
) {
    let Some(a) = actions else { return };
    for (e, hand) in &hands {
        match session.create_action_space(&a.grip, a.paths[hand.0.index()], Isometry3d::IDENTITY) {
            Ok(space) => {
                commands.entity(e).insert(space);
            }
            Err(err) => error!("forge: grip space: {err}"),
        }
    }
    for (e, p) in &pointers {
        match session.create_action_space(&a.aim, a.paths[p.0.index()], Isometry3d::IDENTITY) {
            Ok(space) => {
                commands.entity(e).insert(space);
            }
            Err(err) => error!("forge: aim space: {err}"),
        }
    }
}

fn destroy_spaces(mut commands: Commands, q: Query<Entity, (With<XrSpace>, Or<(With<XrHand>, With<XrPointer>)>)>) {
    for e in &q {
        commands.entity(e).remove::<XrSpace>();
    }
}

fn read_actions(
    actions: Option<Res<Actions>>,
    session: Res<OxrSession>,
    mut hands: Query<(&XrHand, &mut HandState, Option<&XrSpaceLocationFlags>)>,
) {
    let Some(a) = actions else { return };
    for (hand, mut state, flags) in &mut hands {
        let path = a.paths[hand.0.index()];
        state.tracked = a.grip.is_active(&session, path).unwrap_or(false)
            && flags.is_some_and(|f| f.position_tracked || f.rotation_tracked);
        if !state.tracked {
            // No controller: leave buttons to hand tracking (see `hand_tracking_input`).
            continue;
        }
        let f32_of = |act: &xr::Action<f32>| act.state(&session, path).map(|s| s.current_state).unwrap_or(0.0);
        let bool_of = |act: &xr::Action<bool>| act.state(&session, path).map(|s| s.current_state).unwrap_or(false);
        state.trigger.set(f32_of(&a.trigger));
        state.squeeze.set(f32_of(&a.squeeze));
        state.stick = a
            .stick
            .state(&session, path)
            .map(|s| Vec2::new(s.current_state.x, s.current_state.y))
            .unwrap_or_default();
        state.stick_click.set(bool_of(&a.stick_click));
        state.primary.set(bool_of(&a.primary));
        state.secondary.set(bool_of(&a.secondary));
        state.menu.set(bool_of(&a.menu));
    }
}

fn send_haptics(actions: Option<Res<Actions>>, session: Res<OxrSession>, mut pulses: MessageReader<HapticPulse>) {
    let Some(a) = actions else {
        pulses.clear();
        return;
    };
    for p in pulses.read() {
        let vibration = xr::HapticVibration::new()
            .amplitude(p.amplitude.clamp(0.0, 1.0))
            .duration(xr::Duration::from_nanos((p.seconds * 1e9) as i64))
            .frequency(xr::FREQUENCY_UNSPECIFIED);
        if let Err(e) = a.haptic.apply_feedback(&session, a.paths[p.side.index()], &vibration) {
            warn!("forge: haptics: {e}");
        }
    }
}

fn head_from_views(cams: Query<(&Transform, &XrCamera), Without<XrHead>>, mut head: Query<&mut Transform, With<XrHead>>) {
    let Ok(mut head) = head.single_mut() else { return };
    let mut n = 0.0;
    let mut pos = Vec3::ZERO;
    let mut rot = None;
    for (tf, _) in &cams {
        pos += tf.translation;
        n += 1.0;
        rot.get_or_insert(tf.rotation);
    }
    if n > 0.0 {
        head.translation = pos / n;
        head.rotation = rot.unwrap();
    }
}

/// Immersive while an OpenXR session is running; also switch vsync so the
/// desktop mirror window never throttles the headset's frame pacing.
fn sync_mode(
    state: Option<Res<XrState>>,
    mut mode: ResMut<XrMode>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    let want = if state.is_some_and(|s| *s == XrState::Running) {
        XrMode::Immersive
    } else {
        XrMode::Flat
    };
    if *mode != want {
        *mode = want;
        info!("forge: mode -> {want:?}");
        if let Ok(mut w) = windows.single_mut() {
            w.present_mode = if want == XrMode::Immersive {
                PresentMode::AutoNoVsync
            } else {
                PresentMode::AutoVsync
            };
        }
    }
}

/// With controllers put down, tracked hands drive the same `HandState`:
/// pinch (thumb tip to index tip) acts as trigger and grab, and the palm is the grip pose.
#[allow(clippy::type_complexity)]
fn hand_tracking_input(
    bones: Query<(
        &bevy_mod_xr::hands::HandBone,
        &Transform,
        &XrSpaceLocationFlags,
        Has<bevy_mod_xr::hands::LeftHand>,
    ), (Without<XrHand>, Without<XrPointer>)>,
    mut hands: Query<(&XrHand, &mut Transform, &mut HandState), Without<XrPointer>>,
    mut pointers: Query<(&XrPointer, &mut Transform), Without<XrHand>>,
) {
    use bevy_mod_xr::hands::HandBone;
    for (hand, mut tf, mut state) in &mut hands {
        if state.tracked {
            continue; // a controller is in this hand
        }
        let left = hand.0 == Side::Left;
        let find = |b: HandBone| {
            bones
                .iter()
                .find(|(bone, _, flags, is_left)| **bone as u8 == b as u8 && *is_left == left && flags.position_tracked)
                .map(|(_, t, _, _)| *t)
        };
        let (Some(palm), Some(thumb), Some(index), Some(index_base)) = (
            find(HandBone::Palm),
            find(HandBone::ThumbTip),
            find(HandBone::IndexTip),
            find(HandBone::IndexProximal),
        ) else {
            // Neither controller nor hand: release everything so nothing stays stuck.
            state.trigger.set(0.0);
            state.squeeze.set(0.0);
            state.stick = Vec2::ZERO;
            continue;
        };
        let d = thumb.translation.distance(index.translation);
        let pinch = 1.0 - ((d - 0.015) / 0.03).clamp(0.0, 1.0);
        *tf = palm;
        state.tracked = true;
        state.trigger.set(pinch);
        state.squeeze.set(pinch);
        if let Some((_, mut ptf)) = pointers.iter_mut().find(|(p, _)| p.0 == hand.0) {
            let dir = (index_base.translation - palm.translation).normalize_or(*palm.forward());
            *ptf = Transform::from_translation(index_base.translation).looking_to(dir, *palm.up());
        }
    }
}
