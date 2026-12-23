//! Casts with no creation in them act directly on what you aim at.
//!
//! On a prop each verb has its own meaning (Force pushes it, Bind tethers or pins it, Transform reshapes
//! it, Divide clones or scatters, Animate possesses it, Influence gives it a field, so a thrown prop can
//! be a moving gravity well, and Break shatters or frees it). At the world, Force › Pull is a grapple,
//! Force › Lift a leap and Force › Push a shockwave.

use crate::fx::{Burst, rand_range, rand_unit};
use crate::player::PlayerMotion;
use crate::spell::{Step, verb_rgb};
use crate::weave::{FIELD_RADIUS, field_color};
use crate::{DirectCast, Notice, Prop, srgb};
use forge::prelude::*;

pub struct DirectPlugin;

impl Plugin for DirectPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Tether>()
            .add_systems(Update, (on_direct, tick_effects, field_sparks).chain().after(crate::cast::update_cast))
            .add_systems(FixedUpdate, (drive_tether, animate_props));
    }
}

/// A prop floating at the end of your aim (`Bind › Self` on a prop). Pull the trigger to throw it.
#[derive(Resource, Default)]
pub struct Tether {
    pub entity: Option<Entity>,
    pub side: Option<Side>,
}

/// A prop that carries an Influence field for a while.
#[derive(Component)]
pub struct PropField {
    pub field: &'static str,
    pub left: f32,
}

/// Pinned in place (kinematic) for a while.
#[derive(Component)]
pub struct Pinned {
    pub left: f32,
}

/// Possessed by an Animate form for a while.
#[derive(Component)]
pub struct Animated {
    pub motion: &'static str,
    pub left: f32,
    pub t: f32,
    pub home: Vec3,
}

#[derive(Component)]
pub struct Glue;

const EFFECT_SECONDS: f32 = 20.0;

/// Switch a body's type only when it differs: re-inserting the same `RigidBody` makes Avian re-register
/// the body and can corrupt its collider tree.
pub fn set_body(commands: &mut Commands, e: Entity, rb: RigidBody) {
    commands.entity(e).queue(move |mut w: EntityWorldMut| {
        if w.get::<RigidBody>() != Some(&rb) {
            w.insert(rb);
        }
    });
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn on_direct(
    mut commands: Commands,
    mut casts: MessageReader<DirectCast>,
    mut motion: ResMut<PlayerMotion>,
    mut tether: ResMut<Tether>,
    spatial: SpatialQuery,
    input: XrInput,
    rig: Query<&Transform, With<XrRig>>,
    mut props: Query<
        (Entity, &Position, &Rotation, &mut LinearVelocity, &mut AngularVelocity, &mut Transform, Option<&Mass>, Option<&Name>),
        (With<Prop>, Without<XrRig>),
    >,
    joints: Query<(Entity, &FixedJoint), With<Glue>>,
    looks: Query<(&Mesh3d, &MeshMaterial3d<StandardMaterial>, &Collider)>,
    mut notices: MessageWriter<Notice>,
    mut bursts: MessageWriter<Burst>,
    mut haptics: MessageWriter<HapticPulse>,
) {
    for ev in casts.read() {
        let color = srgb(verb_rgb(ev.steps.last().map(|s| s.verb).unwrap_or("Force")));
        let names: Vec<&str> = ev.steps.iter().map(|s| s.form).collect();
        let title = names.join(" > ");
        let rig_pos = rig.single().map(|t| t.translation).unwrap_or_default();
        let head = input.head().translation();
        let mut notes: Vec<String> = Vec::new();
        let mut fail: Option<&str> = None;

        if let Some(body) = ev.aim.body {
            // ---- on a prop
            let Ok((_, pos, rot, ..)) = props.get(body) else { continue };
            let (p0, r0) = (pos.0, rot.0);
            for step in &ev.steps {
                match on_prop(step, body, p0, r0, head, ev, &mut commands, &mut props, &joints, &looks, &mut tether, &mut bursts) {
                    Ok(n) => notes.push(n),
                    Err(e) => {
                        fail = Some(e);
                        break;
                    }
                }
            }
            if fail.is_none() {
                bursts.write(Burst::new(p0, color, 24).speed(1.6).life(0.6));
            }
        } else {
            // ---- at the world
            for step in &ev.steps {
                match (step.verb, step.form) {
                    ("Force", "Pull") if ev.aim.hit => {
                        // Grapple: zip to the point you aimed at, landing on top of it.
                        let to = grapple_target(&spatial, ev.aim.point, ev.aim.normal);
                        motion.grapple_to(rig_pos, to);
                        bursts.write(Burst::new(ev.aim.point, color, 30).speed(1.5).life(0.7));
                        notes.push("Grapple".into());
                        crate::event!("grapple to ({:.1}, {:.1}, {:.1})", to.x, to.y, to.z);
                    }
                    ("Force", "Lift") => {
                        let h = step.params.lift.unwrap_or(2.5).max(0.5);
                        motion.vy = (2.0 * 9.8 * h).sqrt();
                        notes.push(format!("Leap {h:.1} m"));
                        crate::event!("leap {h:.1}");
                    }
                    ("Force", "Push") | ("Divide", "Scatter") => {
                        let n = shockwave(ev.aim.point, step.params.speed.unwrap_or(5.0), None, &mut props);
                        bursts.write(Burst::new(ev.aim.point, color, 40).speed(4.0).life(0.5));
                        notes.push(format!("Shockwave  -  {n} props"));
                    }
                    ("Force", "Compress") | ("Influence", "Attract") => {
                        let n = implode(ev.aim.point, None, &mut props);
                        bursts.write(Burst::new(ev.aim.point, color, 40).speed(1.2).life(0.8).radius(2.5).inward());
                        notes.push(format!("Gathered {n} props"));
                    }
                    ("Force", "Pull") => fail = Some("Aim at the ground, a rock or a tree to grapple"),
                    ("Break", _) => fail = Some("Aim at a prop or a creation"),
                    _ => fail = Some("Aim at a prop, or begin with Create"),
                }
                if fail.is_some() {
                    break;
                }
            }
        }
        if let Some(msg) = fail {
            notices.write(Notice::new("Fizzle", msg, Color::srgb(0.72, 0.74, 0.84)));
            haptics.write(HapticPulse { side: ev.side, amplitude: 0.8, seconds: 0.12 });
            crate::event!("fizzle: {msg}");
        } else {
            notices.write(Notice::new(title, notes.join("  -  "), color));
            haptics.write(HapticPulse { side: ev.side, amplitude: 0.7, seconds: 0.05 });
            crate::event!("direct {}: {}", names.join("."), notes.join(", "));
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn on_prop(
    step: &Step,
    body: Entity,
    p0: Vec3,
    r0: Quat,
    head: Vec3,
    ev: &DirectCast,
    commands: &mut Commands,
    props: &mut Query<
        (Entity, &Position, &Rotation, &mut LinearVelocity, &mut AngularVelocity, &mut Transform, Option<&Mass>, Option<&Name>),
        (With<Prop>, Without<XrRig>),
    >,
    joints: &Query<(Entity, &FixedJoint), With<Glue>>,
    looks: &Query<(&Mesh3d, &MeshMaterial3d<StandardMaterial>, &Collider)>,
    tether: &mut Tether,
    bursts: &mut MessageWriter<Burst>,
) -> Result<String, &'static str> {
    let p = &step.params;
    let Ok((_, _, _, mut lin, mut ang, mut tf, mass, _)) = props.get_mut(body) else { return Err("It slipped away") };
    // Props sleep once they settle. Velocity writes wake them on their own, but some effects only touch the
    // scale, mass or material (Grow, Shrink, Harden, Soften), so wake the target for every cast.
    forge::physics::wake(commands, body);
    let note = match (step.verb, step.form) {
        ("Force", "Lift") => {
            let h = p.lift.unwrap_or(2.0).max(0.3);
            lin.0.y = (2.0 * 9.8 * h).sqrt();
            format!("Lift {h:.1} m")
        }
        ("Force", "Push") => {
            let s = p.speed.unwrap_or(5.0);
            lin.0 += ev.aim.dir * s + Vec3::Y * s * 0.25;
            format!("Push {s:.1} m/s")
        }
        ("Force", "Pull") => {
            let s = p.speed.unwrap_or(5.0);
            let to = (head - p0).normalize_or_zero();
            lin.0 = to * s + Vec3::Y * 2.5;
            format!("Pull {s:.1} m/s")
        }
        ("Force", "Spin") => {
            let s = p.spin.unwrap_or(4.0) * 2.0;
            ang.0 = Vec3::Y * s;
            format!("Spin {s:.1} rad/s")
        }
        ("Force", "Compress") => {
            drop((lin, ang, tf));
            let n = implode(p0, Some(body), props);
            format!("Gathered {n}")
        }
        ("Bind", "Self") => {
            tether.entity = Some(body);
            tether.side = Some(ev.side);
            commands.entity(body).remove::<Pinned>();
            "Tethered  -  pull the trigger to throw".into()
        }
        ("Bind", "Target") | ("Bind", "Ground") => {
            if step.form == "Ground" {
                lin.0 = Vec3::new(0.0, -14.0, 0.0);
                commands.entity(body).insert(Pinned { left: EFFECT_SECONDS * 0.5 }).insert(PendingPin(0.35));
                "Bound to the ground".into()
            } else {
                lin.0 = Vec3::ZERO;
                ang.0 = Vec3::ZERO;
                commands.entity(body).insert(Pinned { left: EFFECT_SECONDS });
                set_body(commands, body, RigidBody::Kinematic);
                "Pinned in the air".into()
            }
        }
        ("Bind", "Together") => {
            drop((lin, ang, tf));
            let other = props
                .iter()
                .filter(|(e, ..)| *e != body)
                .map(|(e, p, r, ..)| (e, p.0, r.0))
                .min_by(|a, b| a.1.distance_squared(p0).total_cmp(&b.1.distance_squared(p0)));
            match other {
                Some((o, op, or)) if op.distance(p0) < 2.5 => {
                    let rel = r0.inverse() * (op - p0);
                    commands.spawn((Glue, FixedJoint::new(body, o).with_local_frame1(Isometry3d::new(rel, r0.inverse() * or))));
                    format!("Glued ({:.1} m)", op.distance(p0))
                }
                _ => return Err("Nothing near enough to bind together"),
            }
        }
        ("Transform", "Grow") | ("Transform", "Shrink") => {
            let k = p.scale.unwrap_or(if step.form == "Grow" { 1.4 } else { 1.0 / 1.4 });
            let s = (tf.scale * k).clamp(Vec3::splat(0.08), Vec3::splat(3.0));
            let ratio = s.x / tf.scale.x;
            tf.scale = s;
            if let Some(m) = mass {
                commands.entity(body).insert(Mass(m.0 * ratio.powi(3)));
            }
            format!("{:.1}x size", ratio)
        }
        ("Transform", "Harden") => {
            commands.entity(body).insert((Mass(mass.map(|m| m.0).unwrap_or(2.0) * 4.0), Restitution::new(0.0)));
            "Heavy as iron".into()
        }
        ("Transform", "Soften") => {
            commands.entity(body).insert((Mass(mass.map(|m| m.0).unwrap_or(2.0) * 0.5), Restitution::new(0.95).with_combine_rule(CoefficientCombine::Max)));
            "Bouncy".into()
        }
        ("Transform", "Freeze") => {
            lin.0 = Vec3::ZERO;
            ang.0 = Vec3::ZERO;
            commands.entity(body).insert(Pinned { left: 6.0 });
            set_body(commands, body, RigidBody::Kinematic);
            bursts.write(Burst::new(p0, Color::srgb(0.65, 0.95, 1.0), 30).speed(0.8).life(1.0));
            "Frozen for 6 s".into()
        }
        ("Divide", "Duplicate") | ("Divide", "Split") => {
            let split = step.form == "Split";
            let copies = if split { 1 } else { step.count.clamp(2, 8) - 1 };
            let scale = if split { 0.5f32.cbrt() } else { 1.0 };
            if split {
                tf.scale *= scale;
            }
            let base_scale = tf.scale;
            drop((lin, ang, tf));
            for i in 0..copies {
                let off = Vec3::new((i as f32 + 1.0) * 0.5 * if i % 2 == 0 { 1.0 } else { -1.0 }, 0.4 + 0.2 * i as f32, 0.0);
                let at = p0 + Quat::from_rotation_y(rand_range(0.0, 6.28)) * off;
                spawn_copy(commands, looks, body, "Copy", Transform::from_translation(at).with_rotation(r0).with_scale(base_scale), mass.map(|m| m.0).unwrap_or(2.0), Vec3::Y * 1.5);
            }
            if split { "Split in two".into() } else { format!("{} copies", copies + 1) }
        }
        ("Divide", "Scatter") => {
            drop((lin, ang, tf));
            let n = shockwave(p0, p.speed.unwrap_or(5.0), Some(body), props);
            format!("Scattered {n}")
        }
        ("Animate", m) => {
            commands.entity(body).remove::<Pinned>().insert(Animated { motion: m, left: EFFECT_SECONDS, t: 0.0, home: p0 });
            set_body(commands, body, RigidBody::Dynamic);
            format!("{m} for {EFFECT_SECONDS:.0} s")
        }
        ("Influence", f) => {
            commands.entity(body).insert(PropField { field: f, left: EFFECT_SECONDS });
            if f == "Attract" { "A gravity well  -  throw it!".into() } else { format!("{f} field") }
        }
        ("Break", "Shatter") => {
            let c = Color::srgb(0.85, 0.7, 0.5);
            bursts.write(Burst::new(p0, c, 50).speed(3.5).life(0.8).size(0.03));
            let s = tf.scale;
            drop((lin, ang, tf));
            for _ in 0..4 {
                spawn_copy(commands, looks, body, "Shard", Transform::from_translation(p0 + rand_unit() * 0.15).with_scale(s * 0.4), 0.3, rand_unit() * 3.0 + Vec3::Y * 2.0);
            }
            if tether.entity == Some(body) {
                tether.entity = None;
            }
            commands.entity(body).despawn();
            "Shattered".into()
        }
        ("Break", "Dispel") | ("Break", "Sever") => {
            commands.entity(body).remove::<(Animated, PropField, Pinned)>();
            set_body(commands, body, RigidBody::Dynamic);
            if tether.entity == Some(body) {
                tether.entity = None;
            }
            let mut cut = 0;
            for (j, joint) in joints.iter() {
                if joint.body1 == body || joint.body2 == body {
                    commands.entity(j).despawn();
                    cut += 1;
                }
            }
            if step.form == "Sever" { format!("{cut} bonds cut") } else { "Freed of spells".into() }
        }
        ("Break", "Undo") => return Err("Undo works on creations"),
        _ => return Err("Cast Reveal on its own"),
    };
    Ok(note)
}

/// A fresh prop that looks and collides like `like` (copies, shards). Spawned explicitly rather than cloned:
/// cloning would also copy Avian's internal collider bookkeeping.
#[allow(clippy::too_many_arguments)]
fn spawn_copy(
    commands: &mut Commands,
    looks: &Query<(&Mesh3d, &MeshMaterial3d<StandardMaterial>, &Collider)>,
    like: Entity,
    name: &str,
    tf: Transform,
    mass: f32,
    vel: Vec3,
) {
    let Ok((mesh, mat, collider)) = looks.get(like) else { return };
    commands.spawn((
        Name::new(name.to_string()),
        Prop,
        (mesh.clone(), mat.clone(), tf),
        RigidBody::Dynamic,
        collider.clone(),
        Mass(mass),
        Friction::new(0.7),
        Restitution::new(0.15),
        LinearVelocity(vel),
        Grabbable::default(),
    ));
}

/// Where a grapple lands: on top of whatever you hit (mantling over ledges up to 6 m above the hit),
/// or hanging just off a wall if there is no top within reach.
fn grapple_target(spatial: &SpatialQuery, point: Vec3, normal: Vec3) -> Vec3 {
    if normal.y > 0.6 {
        return point + Vec3::Y * 0.02;
    }
    let flat = normal.with_y(0.0).normalize_or_zero();
    for inset in [0.35, 0.7, 1.2] {
        let probe = point - flat * inset + Vec3::Y * 6.0;
        if let Some(hit) = spatial.cast_ray(probe, Dir3::NEG_Y, 8.0, true, &SpatialQueryFilter::default())
            && hit.normal.y > 0.6
        {
            let top = probe - Vec3::Y * hit.distance;
            if top.y > point.y - 0.3 {
                return top + Vec3::Y * 0.02;
            }
        }
    }
    point + normal * 0.45 - Vec3::Y * 1.2
}

/// Pin a prop once it has landed.
#[derive(Component)]
pub struct PendingPin(f32);


fn shockwave(at: Vec3, strength: f32, except: Option<Entity>, props: &mut Query<
        (Entity, &Position, &Rotation, &mut LinearVelocity, &mut AngularVelocity, &mut Transform, Option<&Mass>, Option<&Name>),
        (With<Prop>, Without<XrRig>),
    >) -> usize {
    let mut n = 0;
    for (e, pos, _, mut lin, ..) in props.iter_mut() {
        let d = pos.0 - at;
        if Some(e) == except || d.length() > 5.0 {
            continue;
        }
        let k = 1.0 - d.length() / 5.0;
        lin.0 += (d.normalize_or(Vec3::Y) * strength + Vec3::Y * strength * 0.6) * k;
        n += 1;
    }
    n
}

fn implode(at: Vec3, except: Option<Entity>, props: &mut Query<
        (Entity, &Position, &Rotation, &mut LinearVelocity, &mut AngularVelocity, &mut Transform, Option<&Mass>, Option<&Name>),
        (With<Prop>, Without<XrRig>),
    >) -> usize {
    let mut n = 0;
    for (e, pos, _, mut lin, ..) in props.iter_mut() {
        let d = at - pos.0;
        if Some(e) == except || d.length() > 5.0 || d.length() < 0.3 {
            continue;
        }
        lin.0 = d * 1.6 + Vec3::Y * 2.5;
        n += 1;
    }
    n
}

#[allow(clippy::type_complexity)]
fn tick_effects(
    mut commands: Commands,
    time: Res<Time>,
    mut pinned: Query<(Entity, &mut Pinned, Option<&mut PendingPin>, &LinearVelocity)>,
    mut fields: Query<(Entity, &mut PropField)>,
    mut animated: Query<(Entity, &mut Animated)>,
) {
    let dt = time.delta_secs();
    for (e, mut p, pending, vel) in &mut pinned {
        if let Some(mut pp) = pending {
            pp.0 -= dt;
            if pp.0 <= 0.0 || vel.0.length() < 0.2 {
                commands.entity(e).remove::<PendingPin>().insert((LinearVelocity::ZERO, AngularVelocity::ZERO));
                set_body(&mut commands, e, RigidBody::Kinematic);
            }
            continue;
        }
        p.left -= dt;
        if p.left <= 0.0 {
            commands.entity(e).remove::<Pinned>();
            set_body(&mut commands, e, RigidBody::Dynamic);
        }
    }
    for (e, mut f) in &mut fields {
        f.left -= dt;
        if f.left <= 0.0 {
            commands.entity(e).remove::<PropField>();
        }
    }
    for (e, mut a) in &mut animated {
        a.left -= dt;
        a.t += dt;
        if a.left <= 0.0 {
            commands.entity(e).remove::<Animated>();
        }
    }
}

fn field_sparks(time: Res<Time>, fields: Query<(&PropField, &Position)>, mut bursts: MessageWriter<Burst>, mut tick: Local<f32>) {
    *tick += time.delta_secs();
    if *tick < 0.07 {
        return;
    }
    *tick = 0.0;
    for (f, p) in &fields {
        let mut b = Burst::new(p.0, field_color(f.field), 3).life(0.8).size(0.015).speed(0.5).radius(FIELD_RADIUS * 0.5);
        if f.field == "Attract" {
            b = b.inward();
        }
        bursts.write(b);
    }
}

/// A tethered prop flies to a point 2.4 m along your aim.
fn drive_tether(
    time: Res<Time<Fixed>>,
    mut tether: ResMut<Tether>,
    input: XrInput,
    mut q: Query<(&Position, &mut LinearVelocity, &mut AngularVelocity), Without<Held>>,
) {
    let Some(e) = tether.entity else { return };
    let Ok((pos, mut lin, mut ang)) = q.get_mut(e) else {
        tether.entity = None;
        return;
    };
    let side = tether.side.unwrap_or(Side::Right);
    let ray = if *input.mode == XrMode::Flat { None } else { input.pointer_ray(side) };
    let head = input.head();
    let ray = ray.unwrap_or(Ray3d { origin: head.translation(), direction: head.forward() });
    let goal = ray.origin + *ray.direction * 2.4;
    let dt = time.delta_secs().max(1e-3);
    let want = (goal - pos.0) / dt * 0.25;
    lin.0 = lin.0.lerp(want.clamp_length_max(25.0), 0.5);
    ang.0 *= 0.9;
}

/// Possessed props steer by velocity (gravity still applies, so they compensate for it).
fn animate_props(
    time: Res<Time<Fixed>>,
    input: XrInput,
    others: Query<(Entity, &Position), (With<Prop>, Without<Animated>)>,
    mut q: Query<(Entity, &mut Animated, &Position, &mut LinearVelocity), Without<Held>>,
) {
    let dt = time.delta_secs();
    let head = input.head();
    let hp = head.translation();
    let fwd = head.forward().with_y(0.0).normalize_or(Vec3::NEG_Z);
    for (e, a, pos, mut lin) in &mut q {
        let t = a.t;
        let goal = match a.motion {
            "Orbit" => hp + Vec3::new((t * 1.2).cos() * 2.0, -0.3 + 0.3 * (t * 2.0).sin(), (t * 1.2).sin() * 2.0),
            "Follow" => hp + fwd * 1.6 - Vec3::Y * 0.4,
            "Seek" => others
                .iter()
                .filter(|(o, _)| *o != e)
                .min_by(|x, y| x.1.0.distance_squared(pos.0).total_cmp(&y.1.0.distance_squared(pos.0)))
                .map(|(_, p)| p.0 + Vec3::Y * 0.3)
                .unwrap_or(a.home),
            "Wander" => a.home + Vec3::new((t * 0.5).sin() * 3.0, 1.2 + 0.4 * (t * 1.3).sin(), (t * 0.37).cos() * 3.0),
            _ => a.home + Vec3::Y * (0.6 + 0.6 * (t * 3.0).sin().abs()),
        };
        let want = (goal - pos.0) * 3.0;
        lin.0 = lin.0.lerp(want, (dt * 6.0).min(1.0)) + Vec3::Y * 9.8 * dt;
    }
}
