//! VR locomotion: smooth move (left stick), snap turn (right stick x),
//! teleport (right stick forward, release to go).

use crate::xr::*;
use avian3d::prelude::*;
use bevy::prelude::*;

#[derive(Resource, Clone, Debug)]
pub struct Locomotion {
    pub smooth_speed: f32,
    pub snap_angle_deg: f32,
    pub teleport: bool,
    pub smooth_move: bool,
    /// Max slope (normal.y) you may teleport onto.
    pub teleport_min_normal_y: f32,
}

impl Default for Locomotion {
    fn default() -> Self {
        Self {
            smooth_speed: 2.0,
            snap_angle_deg: 30.0,
            teleport: true,
            smooth_move: true,
            teleport_min_normal_y: 0.7,
        }
    }
}

#[derive(Default)]
struct TeleportState {
    aiming: bool,
    target: Option<Vec3>,
    snap_armed: bool,
}

pub struct LocomotionPlugin;

impl Plugin for LocomotionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Locomotion>()
            .add_systems(Update, locomotion.run_if(is_immersive));
    }
}

#[allow(clippy::too_many_arguments)]
fn locomotion(
    time: Res<Time>,
    settings: Res<Locomotion>,
    spatial: SpatialQuery,
    mut state: Local<TeleportState>,
    mut gizmos: Gizmos,
    mut rig: Query<&mut Transform, With<XrRig>>,
    head: Query<&Transform, (With<XrHead>, Without<XrRig>)>,
    hands: Query<(&XrHand, &HandState)>,
    pointers: Query<(&XrPointer, &GlobalTransform)>,
    bodies: Query<(), With<RigidBody>>,
) {
    let Ok(mut rig) = rig.single_mut() else { return };
    let Ok(head_local) = head.single() else { return };
    // Compose the head's world pose from fresh local transforms (GlobalTransform lags a frame).
    let head_world = |rig: &Transform| rig.mul_transform(*head_local);
    let stick = |side: Side| {
        hands
            .iter()
            .find(|(h, _)| h.0 == side)
            .map(|(_, s)| s.stick)
            .unwrap_or_default()
    };
    let (left, right) = (stick(Side::Left), stick(Side::Right));

    // Smooth locomotion relative to where you're looking.
    if settings.smooth_move && left.length() > 0.15 {
        let head = head_world(&rig);
        let fwd = head.forward().with_y(0.0).normalize_or_zero();
        let rightv = head.right().with_y(0.0).normalize_or_zero();
        rig.translation += (fwd * left.y + rightv * left.x) * settings.smooth_speed * time.delta_secs();
    }

    // Snap turn around the head, not the rig origin.
    if right.x.abs() < 0.3 {
        state.snap_armed = true;
    }
    if state.snap_armed && right.x.abs() > 0.75 && !state.aiming {
        state.snap_armed = false;
        let angle = -right.x.signum() * settings.snap_angle_deg.to_radians();
        let pivot = head_world(&rig).translation;
        rig.rotate_around(pivot, Quat::from_rotation_y(angle));
    }

    // Teleport.
    if !settings.teleport {
        return;
    }
    if right.y > 0.7 {
        state.aiming = true;
    }
    if state.aiming {
        state.target = None;
        if let Some((_, ptf)) = pointers.iter().find(|(p, _)| p.0 == Side::Right) {
            // Ballistic arc.
            let mut p = ptf.translation();
            let mut v = ptf.forward() * 8.0;
            let g = Vec3::new(0.0, -9.8, 0.0);
            let dt = 0.03;
            let mut points = vec![p];
            for _ in 0..80 {
                let next = p + v * dt;
                let seg = next - p;
                if let Ok(dir) = Dir3::new(seg) {
                    if let Some(hit) = spatial.cast_ray(p, dir, seg.length(), true, &SpatialQueryFilter::default()) {
                        let hp = p + dir * hit.distance;
                        points.push(hp);
                        if hit.normal.y >= settings.teleport_min_normal_y && !bodies.contains(hit.entity) {
                            state.target = Some(hp);
                        }
                        break;
                    }
                }
                points.push(next);
                p = next;
                v += g * dt;
            }
            let color = if state.target.is_some() {
                Color::srgb(0.3, 0.8, 1.0)
            } else {
                Color::srgb(1.0, 0.3, 0.3)
            };
            gizmos.linestrip(points, color);
            if let Some(t) = state.target {
                gizmos.circle(
                    Isometry3d::new(t + Vec3::Y * 0.01, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
                    0.3,
                    color,
                );
            }
        }
        if right.length() < 0.3 {
            state.aiming = false;
            if let Some(t) = state.target.take() {
                // Put the *head* (not the rig origin) over the target.
                let head_offset = (head_world(&rig).translation - rig.translation).with_y(0.0);
                rig.translation = Vec3::new(t.x, t.y, t.z) - head_offset;
            }
        }
    }
}
