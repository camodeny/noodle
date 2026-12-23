//! Physics setup: avian3d, configured for a VR game stepping at 90 Hz.
//!
//! What Forge sets up for you:
//! - Transform interpolation for dynamic and kinematic bodies, so motion looks smooth at any display rate.
//!   Static bodies are left out: they never move, and easing them rewrote every static Transform each
//!   frame and each step, which kept transform propagation and avian's collider bookkeeping busy for the
//!   whole level.
//! - Four solver substeps per step. Avian's default of six is tuned for 64 Hz; at 90 Hz four substeps give
//!   the same substep length avian was tuned for (about 2.8 ms), at two thirds of the cost.
//! - Sleeping, as avian does it: a body that rests for a moment stops being simulated until something
//!   touches it. Only add `SleepingDisabled` to a body if it must never sleep.
//!
//! ## Waking bodies you push
//! Writing a sleeping body's `LinearVelocity`, `AngularVelocity`, `Position` or `Rotation` (any write
//! through `&mut`), changing its `RigidBody` type, attaching a joint, or touching it with an awake body
//! wakes it on the next step. Changing anything else on a sleeping body (its scale, `Mass`, `Restitution`,
//! collider shape) does not: call [`wake`] after such a change.
//!
//! ## The animated-parent trap
//! A collider is placed relative to its rigid body through the transforms between them. If one of those
//! in-between transforms changes every frame (a swaying branch, a bobbing decoration), avian re-derives
//! that collider's pose, AABB and the body's mass properties on every physics step, and convex hulls
//! (non-uniformly scaled spheres become one) make that expensive. Keep colliders on transforms that only
//! move with their body: put the collider on the body (a compound collider if it needs several shapes)
//! or on a child that is not animated, and animate visual-only children. Dev builds warn when they see
//! this happen.

use avian3d::prelude::*;
use bevy::prelude::*;

/// Avian with Forge's defaults (see the module docs). Added by [`crate::app`].
pub struct ForgePhysicsPlugin;

impl Plugin for ForgePhysicsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PhysicsPlugins::default().set(PhysicsInterpolationPlugin::interpolate_all()))
            .insert_resource(SubstepCount(4))
            .add_observer(skip_static_interpolation);
        #[cfg(debug_assertions)]
        app.add_systems(FixedLast, warn_animated_collider_parents);
    }
}

/// Wakes a body (and everything resting against it) if it is sleeping. Use it after changing something on
/// a body that does not wake it by itself, such as its scale or mass. Does nothing for an entity that is
/// gone or is not a dynamic/kinematic body.
pub fn wake(commands: &mut Commands, body: Entity) {
    commands.queue(move |world: &mut World| {
        let _ = WakeBody(body).apply(world);
    });
}

/// Marks a static body whose easing Forge turned off, so it gets easing back if it stops being static.
#[derive(Component)]
struct StaticNoEasing;

fn skip_static_interpolation(insert: On<Insert, RigidBody>, bodies: Query<(&RigidBody, Has<StaticNoEasing>)>, mut commands: Commands) {
    let e = insert.event_target();
    let Ok((rb, skipped)) = bodies.get(e) else { return };
    if rb.is_static() && !skipped {
        commands.entity(e).try_insert((StaticNoEasing, NoTranslationEasing, NoRotationEasing));
    } else if !rb.is_static() && skipped {
        commands.entity(e).try_remove::<(StaticNoEasing, NoTranslationEasing, NoRotationEasing)>();
    }
}

/// Dev builds: warn once per body whose child collider poses keep changing step after step, which means a
/// transform between the body and its collider is being animated (see "The animated-parent trap").
#[cfg(debug_assertions)]
fn warn_animated_collider_parents(
    moved: Query<&ColliderOf, (Changed<ColliderTransform>, Without<RigidBody>)>,
    names: Query<Option<&Name>>,
    mut streak: Local<bevy::platform::collections::HashMap<Entity, u32>>,
    mut warned: Local<bevy::platform::collections::HashSet<Entity>>,
) {
    const STEPS: u32 = 90;
    let mut seen = bevy::platform::collections::HashSet::new();
    for c in &moved {
        seen.insert(c.body);
    }
    streak.retain(|e, _| seen.contains(e));
    for body in seen {
        let n = streak.entry(body).or_default();
        *n += 1;
        if *n == STEPS && warned.insert(body) {
            let name = names.get(body).ok().flatten().map(|n| n.as_str().to_string()).unwrap_or_else(|| format!("{body}"));
            warn!(
                "forge: body '{name}' has child colliders whose pose relative to the body changed on every physics \
                 step for {STEPS} steps. A transform between the body and its colliders is animated, which makes \
                 avian recompute those colliders and the body's mass each step. Move the colliders onto the body or \
                 onto children that are not animated (see forge::physics)."
            );
        }
    }
}
