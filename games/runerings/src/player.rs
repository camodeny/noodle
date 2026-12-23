//! The player's body: standing on the meadow and on solid creations, gravity, riding moving platforms,
//! leaps and grapples. Forge's rig has no collider, so this keeps its feet on whatever is below the knees.

use crate::weave::WeaveRoot;
use crate::{Ground, world};
use forge::prelude::*;

pub struct PlayerPlugin;

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PlayerMotion>()
            .add_systems(PostUpdate, ground_follow.before(TransformSystems::Propagate));
    }
}

#[derive(Clone, Debug)]
pub struct Grapple {
    pub from: Vec3,
    pub to: Vec3,
    pub t: f32,
    pub dur: f32,
}

#[derive(Resource, Default, Debug)]
pub struct PlayerMotion {
    pub vy: f32,
    pub grapple: Option<Grapple>,
    /// The creation you're standing on, if any, and its pose last frame.
    pub riding: Option<(Entity, Vec3, Quat)>,
    pub grounded: bool,
}

impl PlayerMotion {
    pub fn grapple_to(&mut self, rig: Vec3, to: Vec3) {
        let dur = 0.35 + to.distance(rig) * 0.025;
        self.grapple = Some(Grapple { from: rig, to, t: 0.0, dur });
        self.vy = 0.0;
    }
}

const KNEE: f32 = 0.7;

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn ground_follow(
    time: Res<Time>,
    mode: Res<XrMode>,
    keys: Res<ButtonInput<KeyCode>>,
    spatial: SpatialQuery,
    mut motion: ResMut<PlayerMotion>,
    mut rig: Query<&mut Transform, With<XrRig>>,
    head: Query<&Transform, (With<XrHead>, Without<XrRig>)>,
    collider_of: Query<&ColliderOf>,
    bodies: Query<&RigidBody>,
    sensors: Query<(), With<Sensor>>,
    ground: Query<(), With<Ground>>,
    roots: Query<(&WeaveRoot, &Position, &Rotation)>,
) {
    let dt = time.delta_secs().min(0.05);
    let Ok(mut rig) = rig.single_mut() else { return };
    let Ok(head) = head.single() else { return };

    if let Some(g) = motion.grapple.as_mut() {
        g.t += dt / g.dur;
        let k = g.t.min(1.0);
        let e = 1.0 - (1.0 - k).powi(3);
        rig.translation = g.from.lerp(g.to, e);
        if g.t >= 1.0 {
            motion.grapple = None;
            motion.vy = 0.0;
            crate::event!("grapple landed at ({:.1}, {:.1}, {:.1})", rig.translation.x, rig.translation.y, rig.translation.z);
        }
        motion.riding = None;
        return;
    }

    // Ride the creation you stood on last frame (unless it is bound to you and already follows you).
    if let Some((e, last_pos, last_rot)) = motion.riding
        && let Ok((root, pos, rot)) = roots.get(e)
        && root.state.anchor != Some("Self")
    {
        let d_rot = rot.0 * last_rot.inverse();
        let yaw = Quat::from_rotation_y(d_rot.to_euler(EulerRot::YXZ).0);
        let rel = rig.translation - last_pos;
        rig.translation = pos.0 + yaw * rel;
    }

    let head_world = rig.transform_point(head.translation);
    let origin = Vec3::new(head_world.x, rig.translation.y + KNEE, head_world.z);
    let body_of = |e: Entity| collider_of.get(e).map(|c| c.body).unwrap_or(e);
    let hit = spatial.cast_ray_predicate(origin, Dir3::NEG_Y, 80.0, true, &SpatialQueryFilter::default(), &|e| {
        let b = body_of(e);
        !sensors.contains(e) && !matches!(bodies.get(b), Ok(RigidBody::Dynamic)) && (ground.contains(b) || roots.contains(b))
    });
    let (floor, support) = match hit {
        Some(h) => (origin.y - h.distance, Some(body_of(h.entity))),
        None => (world::height(origin.x, origin.z), None),
    };

    let mut feet = rig.translation.y;
    let hovering = *mode == XrMode::Flat && keys.pressed(KeyCode::Space);
    if hovering {
        motion.vy = 0.0;
    } else if feet > floor + 0.01 || motion.vy > 0.0 {
        motion.vy = (motion.vy - 9.8 * dt).max(-30.0);
        feet += motion.vy * dt;
    }
    motion.grounded = feet <= floor + 0.01;
    if feet <= floor {
        feet = floor;
        motion.vy = 0.0;
    }
    rig.translation.y = feet;
    if feet < -40.0 {
        rig.translation = world::SPAWN.with_y(world::height(world::SPAWN.x, world::SPAWN.z));
        motion.vy = 0.0;
    }

    let was = motion.riding.map(|r| r.0);
    motion.riding = match support {
        Some(e) if motion.grounded => roots.get(e).ok().map(|(_, p, r)| (e, p.0, r.0)),
        _ => None,
    };
    let now = motion.riding.map(|r| r.0);
    if now != was {
        if let Some(e) = now {
            crate::event!("standing on creation {e} at ({:.1}, {:.1}, {:.1})", origin.x, feet, origin.z);
        } else if was.is_some() {
            crate::event!("stepped off creation");
        }
    }
}
