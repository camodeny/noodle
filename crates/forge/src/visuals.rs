//! Default controller visuals. Disable with `ForgeSettings { default_hands: false, .. }`
//! and attach your own meshes/glTF to the `XrHand` entities instead.

use crate::xr::*;
use bevy::prelude::*;

#[derive(Component)]
pub struct DefaultHandVisual;

pub struct HandVisualsPlugin;

impl Plugin for HandVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(add_hand_visual)
            .add_systems(Update, (hide_untracked, tint_on_input));
    }
}

#[derive(Resource)]
struct HandAssets {
    body: Handle<Mesh>,
    ring: Handle<Mesh>,
    mats: [Handle<StandardMaterial>; 2],
}

fn add_hand_visual(
    trigger: On<Add, XrHand>,
    hands: Query<&XrHand>,
    assets: Option<Res<HandAssets>>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let assets = match assets {
        Some(a) => HandAssets {
            body: a.body.clone(),
            ring: a.ring.clone(),
            mats: a.mats.clone(),
        },
        None => {
            let a = HandAssets {
                body: meshes.add(Capsule3d::new(0.022, 0.09)),
                ring: meshes.add(Torus::new(0.035, 0.05)),
                mats: [
                    materials.add(StandardMaterial {
                        base_color: Color::srgb(0.25, 0.55, 1.0),
                        perceptual_roughness: 0.4,
                        ..default()
                    }),
                    materials.add(StandardMaterial {
                        base_color: Color::srgb(1.0, 0.45, 0.25),
                        perceptual_roughness: 0.4,
                        ..default()
                    }),
                ],
            };
            commands.insert_resource(HandAssets {
                body: a.body.clone(),
                ring: a.ring.clone(),
                mats: a.mats.clone(),
            });
            a
        }
    };
    let Ok(hand) = hands.get(trigger.entity) else { return };
    let mat = assets.mats[hand.0.index()].clone();
    commands.entity(trigger.entity).with_children(|p| {
        // Grip body points along -Z, angled like a held controller.
        p.spawn((
            DefaultHandVisual,
            Mesh3d(assets.body.clone()),
            MeshMaterial3d(mat.clone()),
            Transform::from_xyz(0.0, 0.0, 0.02).with_rotation(Quat::from_rotation_x(-1.2)),
        ));
        p.spawn((
            DefaultHandVisual,
            Mesh3d(assets.ring.clone()),
            MeshMaterial3d(mat),
            Transform::from_xyz(0.0, 0.03, -0.04).with_rotation(Quat::from_rotation_x(0.4)),
        ));
    });
}

fn hide_untracked(mode: Res<XrMode>, mut hands: Query<(&HandState, &mut Visibility), With<XrHand>>) {
    for (state, mut vis) in &mut hands {
        // In flat mode the simulated hands are always visible.
        let show = state.tracked || *mode == XrMode::Flat;
        let want = if show { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
    }
}

fn tint_on_input(
    hands: Query<(&HandState, &Children), (With<XrHand>, Changed<HandState>)>,
    mut visuals: Query<&mut Transform, With<DefaultHandVisual>>,
) {
    // Cheap feedback: squeeze shrinks the hand slightly.
    for (state, children) in &hands {
        for child in children.iter() {
            if let Ok(mut tf) = visuals.get_mut(child) {
                tf.scale = Vec3::splat(1.0 - 0.15 * state.squeeze.value);
            }
        }
    }
}
