//! Physics interactions: grab, throw, distance grab, activate.
//!
//! Add [`Grabbable`] to any avian rigid body. Hands grab with the grip button:
//! nearby objects first, otherwise whatever the hand's pointer ray hits.
//! Held objects are driven by velocity so they still collide with the world,
//! and on release they inherit the hand's smoothed velocity, so throwing feels right.

use crate::xr::*;
use avian3d::prelude::*;
use bevy::prelude::*;

/// Marks a rigid body as something hands can pick up.
#[derive(Component, Clone, Debug, Reflect)]
pub struct Grabbable {
    /// Snap to the hand's grip instead of keeping the grab offset.
    pub snap: bool,
    /// Multiplier applied to hand velocity when thrown.
    pub throw_scale: f32,
}

impl Default for Grabbable {
    fn default() -> Self {
        Self {
            snap: false,
            throw_scale: 1.0,
        }
    }
}

/// Present while an object is held.
#[derive(Component, Clone, Debug)]
pub struct Held {
    pub side: Side,
    /// The entity the object follows (a hand or a pointer).
    pub grabber: Entity,
    /// Object pose relative to the grabber.
    pub offset: Transform,
}

/// What each hand is pointing at / holding. Lives on the [`XrHand`] entity.
#[derive(Component, Clone, Debug, Default)]
pub struct HandFocus {
    /// Grabbable currently in reach (near or via ray), if any.
    pub hover: Option<Entity>,
    pub holding: Option<Entity>,
    /// Where the pointer ray hit anything, in world space.
    pub ray_hit: Option<(Vec3, Entity)>,
}

#[derive(Message, Clone, Copy, Debug)]
pub struct Grabbed {
    pub entity: Entity,
    pub side: Side,
}

#[derive(Message, Clone, Copy, Debug)]
pub struct Released {
    pub entity: Entity,
    pub side: Side,
    pub velocity: Vec3,
}

/// Put this on an [`XrHand`] to stop that hand from starting grabs (it keeps holding whatever it holds).
/// Games use it when the grip button means something else for a while, e.g. adjusting a spell mid-cast,
/// so the same squeeze doesn't also pick things up.
#[derive(Component, Clone, Copy, Debug, Default, Reflect)]
pub struct GrabSuppressed;

/// Marks an entity with a collider as a pointer-clickable button (menus, switches, UI panels).
#[derive(Component, Clone, Debug, Default, Reflect)]
pub struct XrClickable;

/// A hand's pointer clicked an [`XrClickable`] with the trigger.
#[derive(Message, Clone, Copy, Debug)]
pub struct Clicked {
    pub entity: Entity,
    pub side: Side,
    pub point: Vec3,
}

/// Trigger pressed while holding something (fire the gun, light the torch...).
#[derive(Message, Clone, Copy, Debug)]
pub struct Activated {
    pub entity: Entity,
    pub side: Side,
}

#[derive(Resource, Clone, Debug)]
pub struct InteractSettings {
    pub near_radius: f32,
    pub ray_distance: f32,
    pub max_hold_speed: f32,
    pub draw_lasers: bool,
    pub haptics: bool,
}

impl Default for InteractSettings {
    fn default() -> Self {
        Self {
            near_radius: 0.08,
            ray_distance: 8.0,
            max_hold_speed: 40.0,
            draw_lasers: true,
            haptics: true,
        }
    }
}

pub struct InteractPlugin;

impl Plugin for InteractPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<InteractSettings>()
            .register_type::<Grabbable>()
            .add_message::<Grabbed>()
            .add_message::<Released>()
            .add_message::<Activated>()
            .add_message::<Clicked>()
            .register_type::<XrClickable>()
            .register_type::<GrabSuppressed>()
            .add_observer(add_focus)
            .add_systems(Update, (update_focus, grab_release, click).chain())
            .add_systems(FixedUpdate, drive_held)
            .add_systems(PostUpdate, draw_interaction_gizmos.after(TransformSystems::Propagate));
    }
}

fn add_focus(trigger: On<Add, XrHand>, mut commands: Commands) {
    commands.entity(trigger.entity).insert(HandFocus::default());
}

/// Fresh world pose of a direct child of the rig (avoids a frame of lag).
fn rig_child_world(rig: &GlobalTransform, local: &Transform) -> Transform {
    rig.mul_transform(*local).compute_transform()
}

fn body_of(entity: Entity, collider_of: &Query<&ColliderOf>) -> Entity {
    collider_of.get(entity).map(|c| c.body).unwrap_or(entity)
}

#[allow(clippy::too_many_arguments)]
fn update_focus(
    settings: Res<InteractSettings>,
    spatial: SpatialQuery,
    rig: Query<&GlobalTransform, With<XrRig>>,
    mut hands: Query<(&XrHand, &Transform, &mut HandFocus)>,
    pointers: Query<(&XrPointer, &Transform)>,
    grabbable: Query<(), With<Grabbable>>,
    collider_of: Query<&ColliderOf>,
) {
    let Ok(rig) = rig.single() else { return };
    for (hand, hand_tf, mut focus) in &mut hands {
        let hand_world = rig_child_world(rig, hand_tf);
        let filter = SpatialQueryFilter::default();

        // Near grab.
        let near = spatial
            .shape_intersections(
                &Collider::sphere(settings.near_radius),
                hand_world.translation,
                Quat::IDENTITY,
                &filter,
            )
            .into_iter()
            .map(|e| body_of(e, &collider_of))
            .find(|e| grabbable.contains(*e) && Some(*e) != focus.holding);

        // Ray.
        focus.ray_hit = None;
        let mut ray_target = None;
        if let Some((_, ptf)) = pointers.iter().find(|(p, _)| p.0 == hand.0) {
            let pw = rig_child_world(rig, ptf);
            let held = focus.holding;
            if let Some(hit) = spatial.cast_ray_predicate(
                pw.translation,
                pw.forward(),
                settings.ray_distance,
                true,
                &filter,
                &|e| Some(body_of(e, &collider_of)) != held,
            ) {
                let body = body_of(hit.entity, &collider_of);
                focus.ray_hit = Some((pw.translation + pw.forward() * hit.distance, body));
                if grabbable.contains(body) {
                    ray_target = Some(body);
                }
            }
        }
        focus.hover = near.or(ray_target);
    }
}

#[allow(clippy::too_many_arguments)]
fn grab_release(
    mut commands: Commands,
    settings: Res<InteractSettings>,
    rig: Query<&GlobalTransform, With<XrRig>>,
    mut hands: Query<(Entity, &XrHand, &HandState, &Transform, &mut HandFocus, Has<GrabSuppressed>)>,
    velocities: Query<&PoseVelocity>,
    pointers: Query<(Entity, &XrPointer, &Transform)>,
    mut bodies: Query<(&Position, &Rotation, &Grabbable, Option<&Held>, &mut LinearVelocity, &mut AngularVelocity)>,
    held_by: Query<&Held>,
    grabber_tf: Query<&GlobalTransform, Or<(With<XrHand>, With<XrPointer>)>>,
    mut grabbed: MessageWriter<Grabbed>,
    mut released: MessageWriter<Released>,
    mut activated: MessageWriter<Activated>,
    mut haptics: MessageWriter<HapticPulse>,
) {
    let Ok(rig) = rig.single() else { return };
    let mut steals = Vec::new();
    for (hand_entity, hand, state, hand_tf, mut focus, suppressed) in &mut hands {
        let side = hand.0;
        // Release.
        if let Some(held) = focus.holding
            && !state.squeeze.pressed()
        {
            focus.holding = None;
            // Only let go if this hand is still the holder (the other hand may have taken it).
            let ours = held_by.get(held).map(|h| h.side == side).unwrap_or(true);
            if ours {
                commands.entity(held).try_remove::<Held>();
                if let Ok((pos, _, grab, Some(h), mut lin, mut ang)) = bodies.get_mut(held) {
                    // Throw with the smoothed velocity of whatever was carrying it, including the
                    // swing: a held point at lever arm r moves at v + ω × r.
                    let carrier = if velocities.contains(h.grabber) { h.grabber } else { hand_entity };
                    if let (Ok(vel), Ok(gt)) = (velocities.get(carrier), grabber_tf.get(carrier)) {
                        let r = pos.0 - gt.translation();
                        lin.0 = (vel.linear + vel.angular.cross(r)) * grab.throw_scale;
                        ang.0 = vel.angular;
                    }
                    released.write(Released { entity: held, side, velocity: lin.0 });
                }
            }
        }
        // Activate.
        if let Some(held) = focus.holding
            && state.trigger.just_pressed()
        {
            activated.write(Activated { entity: held, side });
        }
        // Grab.
        if focus.holding.is_none()
            && !suppressed
            && state.squeeze.just_pressed()
            && let Some(target) = focus.hover
            && let Ok((obj_pos, obj_rot, grab, prev, _, _)) = bodies.get(target)
        {
            let hand_world = rig_child_world(rig, hand_tf);
            // World-space pose of the body (its Transform may be relative to a parent).
            let obj_world = Transform::from_translation(obj_pos.0).with_rotation(obj_rot.0);
            let near = hand_world.translation.distance(obj_world.translation) < 0.35;
            // Near grabs follow the hand; ray grabs follow the pointer so the
            // object stays where you aimed (also the natural flat-screen feel).
            let (grabber, grabber_world) = if near || grab.snap {
                (hand_entity, hand_world)
            } else {
                let (pe, _, ptf) = pointers
                    .iter()
                    .find(|(_, p, _)| p.0 == side)
                    .expect("pointer for every hand");
                (pe, rig_child_world(rig, ptf))
            };
            let offset = if grab.snap {
                Transform::IDENTITY
            } else {
                let inv = grabber_world.compute_affine().inverse();
                Transform::from_matrix(Mat4::from(inv) * obj_world.to_matrix())
            };
            if let Some(prev) = prev {
                steals.push((prev.side, target));
            }
            commands.entity(target).insert(Held { side, grabber, offset });
            focus.holding = Some(target);
            grabbed.write(Grabbed { entity: target, side });
            if settings.haptics {
                haptics.write(HapticPulse { side, amplitude: 0.4, seconds: 0.03 });
            }
        }
    }
    // Hand-to-hand transfer: the other hand lets go.
    for (side, entity) in steals {
        for (_, hand, _, _, mut focus, _) in &mut hands {
            if hand.0 == side && focus.holding == Some(entity) {
                focus.holding = None;
            }
        }
    }
}

fn click(
    hands: Query<(&XrHand, &HandState, &HandFocus)>,
    clickable: Query<(), With<XrClickable>>,
    collider_of: Query<&ColliderOf>,
    mut clicked: MessageWriter<Clicked>,
    mut haptics: MessageWriter<HapticPulse>,
) {
    for (hand, state, focus) in &hands {
        if focus.holding.is_some() || !state.trigger.just_pressed() {
            continue;
        }
        let Some((point, body)) = focus.ray_hit else { continue };
        // Clickable may sit on the collider entity or its body.
        let target = [body]
            .into_iter()
            .chain(collider_of.get(body).ok().map(|c| c.body))
            .find(|e| clickable.contains(*e));
        if let Some(entity) = target {
            clicked.write(Clicked { entity, side: hand.0, point });
            haptics.write(HapticPulse { side: hand.0, amplitude: 0.25, seconds: 0.02 });
        }
    }
}

fn drive_held(
    time: Res<Time<Fixed>>,
    settings: Res<InteractSettings>,
    rig: Query<&GlobalTransform, With<XrRig>>,
    grabbers: Query<&Transform, Or<(With<XrHand>, With<XrPointer>)>>,
    mut held: Query<(&Held, &Position, &Rotation, &mut LinearVelocity, &mut AngularVelocity)>,
) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    let Ok(rig) = rig.single() else { return };
    for (held, pos, rot, mut lin, mut ang) in &mut held {
        let Ok(gtf) = grabbers.get(held.grabber) else { continue };
        let target = rig_child_world(rig, gtf).mul_transform(held.offset);
        let v = (target.translation - pos.0) / dt;
        lin.0 = v.clamp_length_max(settings.max_hold_speed);
        let mut dq = (target.rotation * rot.0.inverse()).normalize();
        if dq.w < 0.0 {
            dq = -dq;
        }
        let (axis, angle) = dq.to_axis_angle();
        ang.0 = if angle.is_finite() && axis.is_finite() { axis * angle / dt } else { Vec3::ZERO };
    }
}

fn draw_interaction_gizmos(
    mode: Res<XrMode>,
    settings: Res<InteractSettings>,
    mut gizmos: Gizmos,
    hands: Query<(&XrHand, &HandFocus, &HandState)>,
    pointers: Query<(&XrPointer, &GlobalTransform)>,
    aabbs: Query<&ColliderAabb>,
    clickable: Query<(), With<XrClickable>>,
) {
    for (hand, focus, state) in &hands {
        if let Some((_, e)) = focus.ray_hit
            && clickable.contains(e)
            && let Ok(aabb) = aabbs.get(e)
        {
            let c = (aabb.min + aabb.max) * 0.5;
            gizmos.cube(
                Transform::from_translation(c).with_scale((aabb.max - aabb.min) * 1.08),
                Color::srgb(0.4, 0.9, 1.0),
            );
        }
        if let Some(target) = focus.hover.filter(|_| focus.holding.is_none())
            && let Ok(aabb) = aabbs.get(target)
        {
            let c = (aabb.min + aabb.max) * 0.5;
            let size = aabb.max - aabb.min;
            gizmos.cube(
                Transform::from_translation(c).with_scale(size * 1.05),
                Color::srgb(1.0, 0.85, 0.2),
            );
        }
        if *mode == XrMode::Immersive && settings.draw_lasers && state.tracked {
            if let Some((_, ptf)) = pointers.iter().find(|(p, _)| p.0 == hand.0) {
                let start = ptf.translation();
                let end = focus
                    .ray_hit
                    .map(|(p, _)| p)
                    .unwrap_or(start + ptf.forward() * 2.0);
                let color = if focus.hover.is_some() {
                    Color::srgb(1.0, 0.85, 0.2)
                } else {
                    Color::srgba(1.0, 1.0, 1.0, 0.35)
                };
                gizmos.line(start, end, color);
            }
        }
    }
}
