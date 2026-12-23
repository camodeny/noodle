//! Creations: what a finished weave becomes in the world, and how it lives.
//!
//! Every creation has a root entity holding its [`WeaveState`] and edit history. Most creations are
//! kinematic bodies that move along a goal pose (so hard ones push props and carry you); soft ones are
//! ghostly sensors. Loose stone spheres are real dynamic bodies with gravity, collisions and momentum.
//! A creation with an Influence field acts on nearby props: Attract makes a gravity well.

use crate::fx::{Burst, glow_material, rand_range};
use crate::player::PlayerMotion;
use crate::spell::{self, ApplyCtx, MAX_LIVE, Outcome, WeaveState};
use crate::text::PanelPose;
use crate::world::{height, paint};
use crate::{CastReleased, DirectCast, Notice, Prop, srgb};
use forge::bevy::light::NotShadowCaster;
use forge::prelude::*;
use std::f32::consts::{PI, TAU};

pub struct WeavePlugin;

impl Plugin for WeavePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup_assets)
            .add_systems(
                Update,
                (on_release.after(crate::cast::update_cast), animate_weaves, weave_fx, cleanup_weaves).chain(),
            )
            .add_systems(Update, (request_reset, reset_all).chain())
            .add_systems(FixedUpdate, (drive_kinematic, apply_fields));
    }
}

/// The root of a creation.
#[derive(Component, Debug)]
pub struct WeaveRoot {
    pub state: WeaveState,
    pub history: Vec<WeaveState>,
    pub yaw: f32,
    pub origin: Vec3,
    pub height: f32,
    pub age: f32,
    /// Your feet height when it was bound to you (platforms ride at this height plus Lift).
    pub floor: f32,
    pub origin_body: Option<Entity>,
    pub parts: Vec<Entity>,
    pub stones: Vec<Entity>,
    pub aura: Option<Entity>,
    pub goal: (Vec3, Quat),
    pub serial: u32,
}

/// A collider or stone belonging to a creation (points at its root).
#[derive(Component, Clone, Copy, Debug)]
pub struct WeavePart(pub Entity);

/// A loose stone of a creation: a dynamic body.
#[derive(Component)]
pub struct WeaveStone;

#[derive(Component)]
struct Aura;

#[derive(Component)]
struct Flicker(f32);

#[derive(Resource)]
pub struct WeaveAssets {
    ball: Handle<Mesh>,
    cube: Handle<Mesh>,
    ring: Handle<Mesh>,
    gem: Handle<Mesh>,
    inlay: Handle<Mesh>,
    field: Handle<Mesh>,
    trim: Handle<StandardMaterial>,
    leaf: Handle<StandardMaterial>,
}

fn setup_assets(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(WeaveAssets {
        ball: meshes.add(Sphere::new(0.5).mesh().ico(3).unwrap()),
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        ring: meshes.add(Torus::new(0.45, 0.51)),
        gem: meshes.add(Sphere::new(0.5).mesh().ico(0).unwrap()),
        inlay: meshes.add(Torus::new(0.26, 0.3)),
        field: meshes.add(Torus::new(0.985, 1.0)),
        trim: materials.add(StandardMaterial { emissive: LinearRgba::rgb(0.9, 0.7, 0.3), ..paint(Color::srgb(1.0, 0.9, 0.63)) }),
        leaf: materials.add(paint(Color::srgb(0.31, 0.62, 0.4))),
    });
}

/// Fields reach this far (metres).
pub const FIELD_RADIUS: f32 = 4.5;

pub fn field_color(field: &str) -> Color {
    match field {
        "Attract" => Color::srgb(0.6, 0.45, 1.0),
        "Repel" => Color::srgb(1.0, 0.62, 0.35),
        "Slow" => Color::srgb(0.55, 0.85, 1.0),
        _ => Color::srgb(1.0, 0.95, 0.45),
    }
}

#[derive(forge::bevy::ecs::system::SystemParam)]
pub struct WorldView<'w, 's> {
    pub input: XrInput<'w, 's>,
    pub rig: Query<'w, 's, &'static Transform, With<XrRig>>,
    pub props: Query<'w, 's, (Entity, &'static Position), (With<Prop>, Without<WeaveStone>)>,
    pub bodies: Query<'w, 's, (&'static Position, Option<&'static Mass>, &'static LinearVelocity, Option<&'static Name>)>,
}

impl WorldView<'_, '_> {
    pub fn feet(&self) -> f32 {
        self.rig.single().map(|t| t.translation.y).unwrap_or(0.0)
    }
    pub fn nearest_prop(&self, pos: Vec3, except: Option<Entity>) -> Option<(Entity, Vec3)> {
        self.props
            .iter()
            .filter(|(e, _)| Some(*e) != except)
            .min_by(|a, b| a.1.0.distance_squared(pos).total_cmp(&b.1.0.distance_squared(pos)))
            .map(|(e, p)| (e, p.0))
    }
}

#[allow(clippy::too_many_arguments)]
fn on_release(
    mut commands: Commands,
    mut released: MessageReader<CastReleased>,
    mut roots: Query<(Entity, &mut WeaveRoot)>,
    view: WorldView,
    stones: Query<(&Position, &Rotation, &LinearVelocity, &AngularVelocity), With<WeaveStone>>,
    mut notices: MessageWriter<Notice>,
    mut direct: MessageWriter<DirectCast>,
    mut bursts: MessageWriter<Burst>,
    mut haptics: MessageWriter<HapticPulse>,
    mut panel: ResMut<PanelPose>,
    mut serial: Local<u32>,
) {
    for ev in released.read() {
        let head = view.input.head();
        panel.pos = ev.hand_pos + Vec3::Y * 0.2;
        panel.look_from = head.translation();
        let existing = ev.aim.weave.and_then(|e| roots.get(e).ok().map(|(_, r)| (r.state.clone(), r.history.clone(), r.origin_body)));
        let ctx = ApplyCtx {
            aim_dir: ev.aim.dir,
            view_flat: head.forward().with_y(0.0).normalize_or(Vec3::NEG_Z),
            target_body: ev.aim.body,
            origin_body: existing.as_ref().and_then(|e| e.2),
            seek_available: !view.props.is_empty(),
        };
        let outcome = spell::resolve(&ev.steps, existing.as_ref().map(|(s, h, _)| (s, h.as_slice())), &ctx);
        let last_color = srgb(spell::verb_rgb(ev.steps.last().map(|s| s.verb).unwrap_or("Reveal")));
        match outcome {
            Outcome::Fail(msg) => {
                notices.write(Notice::new("Fizzle", msg.clone(), Color::srgb(0.72, 0.74, 0.84)));
                bursts.write(Burst::new(ev.hand_pos, Color::srgb(0.6, 0.63, 0.7), 26).speed(2.2).life(0.6));
                haptics.write(HapticPulse { side: ev.side, amplitude: 0.8, seconds: 0.12 });
                crate::event!("fizzle: {msg}");
            }
            Outcome::Reveal(form) => reveal(form, ev, existing.as_ref().map(|e| &e.0), existing.as_ref().map(|e| e.1.as_slice()), &view, &mut notices, &mut bursts),
            Outcome::Remove { shatter } => {
                let e = ev.aim.weave.unwrap();
                if let Ok((_, root)) = roots.get(e) {
                    if shatter {
                        let c = srgb(root.state.rgb());
                        for p in root.stones.iter() {
                            if let Ok((pos, ..)) = stones.get(*p) {
                                bursts.write(Burst::new(pos.0, c, 38).speed(3.0).life(0.8).size(0.03));
                            }
                        }
                        bursts.write(Burst::new(root.goal.0, c, 60).speed(3.5).life(0.9).size(0.035));
                    }
                    despawn_weave(&mut commands, e, root);
                }
                let name = if shatter { "Shatter" } else { "Dispel" };
                notices.write(Notice::new(name, "", srgb(spell::verb_rgb("Break"))));
                crate::event!("{} creation {e}", name.to_lowercase());
            }
            Outcome::Undone => {
                let e = ev.aim.weave.unwrap();
                if let Ok((_, root)) = roots.get(e) {
                    despawn_weave(&mut commands, e, root);
                }
                notices.write(Notice::new("Weave undone", "", srgb(spell::verb_rgb("Break"))));
                crate::event!("weave undone");
            }
            Outcome::Direct => {
                direct.write(DirectCast { steps: ev.steps.clone(), aim: ev.aim.clone(), side: ev.side });
            }
            Outcome::Commit { state, history, created } => {
                let entity = if created {
                    if roots.iter().count() >= MAX_LIVE {
                        notices.write(Notice::new("Six creations", "Dispel one first", last_color));
                        crate::event!("fizzle: too many creations");
                        continue;
                    }
                    let mut pos = ev.aim.point;
                    if let Some(b) = ev.aim.body.and_then(|b| view.bodies.get(b).ok()) {
                        pos = b.0.0 + Vec3::Y * 0.8;
                    } else if pos.distance(ev.aim.origin) > 8.0 {
                        pos = ev.aim.origin + ev.aim.dir * 3.0;
                    } else {
                        pos += ev.aim.normal * if state.loose_stone() { 0.72 + 0.27 * state.size } else { 0.38 };
                    }
                    let f = head.forward().with_y(0.0).normalize_or(Vec3::NEG_Z);
                    *serial += 1;
                    let root = WeaveRoot {
                        state: WeaveState::default(),
                        history: vec![],
                        yaw: (-f.x).atan2(-f.z),
                        origin: pos,
                        height: 0.0,
                        age: 0.0,
                        floor: view.feet(),
                        origin_body: ev.aim.body,
                        parts: vec![],
                        stones: vec![],
                        aura: None,
                        goal: (pos, Quat::IDENTITY),
                        serial: *serial,
                    };
                    let e = commands.spawn((Name::new(format!("Creation{}", *serial)), Transform::from_translation(pos), Visibility::default())).id();
                    commands.entity(e).insert(root);
                    // Built next frame once the root exists.
                    commands.queue(move |world: &mut World| {
                        rebuild_world(world, e, state, history, Vec::new());
                    });
                    e
                } else {
                    let e = ev.aim.weave.unwrap();
                    let Ok((_, root)) = roots.get_mut(e) else { continue };
                    let prior_stones: Vec<(Vec3, Quat, Vec3, Vec3)> = root
                        .stones
                        .iter()
                        .filter_map(|s| stones.get(*s).ok().map(|(p, r, l, a)| (p.0, r.0, l.0, a.0)))
                        .collect();
                    commands.queue(move |world: &mut World| {
                        rebuild_world(world, e, state, history, prior_stones);
                    });
                    e
                };
                haptics.write(HapticPulse { side: ev.side, amplitude: 0.65, seconds: 0.045 });
                crate::event!("{} creation {entity}", if created { "made" } else { "edited" });
            }
        }
    }
}

fn despawn_weave(commands: &mut Commands, e: Entity, root: &WeaveRoot) {
    for s in root.stones.iter().chain(root.aura.iter()) {
        commands.entity(*s).try_despawn();
    }
    commands.entity(e).try_despawn();
}

#[allow(clippy::too_many_arguments)]
fn reveal(
    form: &str,
    ev: &CastReleased,
    state: Option<&WeaveState>,
    history: Option<&[WeaveState]>,
    view: &WorldView,
    notices: &mut MessageWriter<Notice>,
    bursts: &mut MessageWriter<Burst>,
) {
    let color = srgb(spell::verb_rgb("Reveal"));
    bursts.write(Burst::new(ev.aim.point, color, 30).speed(1.0).life(1.0).rise(0.6));
    let (title, sub) = if let Some(s) = state {
        match form {
            "Memory" => {
                let mut trail: Vec<&str> = history.unwrap_or(&[]).iter().chain(std::iter::once(s)).filter_map(|x| x.last).collect();
                let skip = trail.len().saturating_sub(5);
                trail.drain(..skip);
                ("Memory".to_string(), trail.join(" > "))
            }
            "Connections" => (
                s.anchor.unwrap_or("Unbound").to_string(),
                [s.motion, s.field, s.compact.then_some("Together")].into_iter().flatten().collect::<Vec<_>>().join("  -  "),
            ),
            _ => (s.summary(), format!("{}  -  {:.2}x size", if s.hard() { "Hard" } else { "Soft" }, s.size)),
        }
    } else if let Some(i) = ev.aim.runestone {
        let a = spell::RECIPES[i * 2];
        let b = spell::RECIPES[i * 2 + 1];
        (format!("{}  -  {}", a.0, b.0), format!("{}   |   {}", a.1, b.1))
    } else if let Some(b) = ev.aim.body.and_then(|b| view.bodies.get(b).ok()) {
        let name = b.3.map(|n| n.as_str().trim_end_matches(char::is_numeric).to_string()).unwrap_or("Prop".into());
        (name, format!("{:.1} kg  -  {:.1} m/s", b.1.map(|m| m.0).unwrap_or(1.0), b.2.0.length()))
    } else if ev.aim.open_sky && form == "Hidden" {
        // The sky answers with a starfall.
        let head = view.input.head().translation();
        for k in 0..14 {
            let a = k as f32 / 14.0 * TAU;
            let p = head + Vec3::new(a.cos() * rand_range(3.0, 14.0), rand_range(6.0, 14.0), a.sin() * rand_range(3.0, 14.0));
            bursts.write(Burst::new(p, Color::srgb(0.75, 0.85, 1.0), 16).speed(0.6).life(3.0).rise(-1.6).size(0.05).radius(1.5));
        }
        ("Starfall".into(), "The sky remembers every spell cast beneath it".into())
    } else {
        ("Nothing hidden here".into(), "Reveal a creation, a prop, a runestone or the open sky".into())
    };
    crate::event!("reveal {form}: {title} | {sub}");
    notices.write(Notice::new(title, sub, color));
}

/// Tear down a creation's parts and build them again from `state`.
fn rebuild_world(world: &mut World, e: Entity, state: WeaveState, history: Vec<WeaveState>, prior_stones: Vec<(Vec3, Quat, Vec3, Vec3)>) {
    let feet = {
        let mut q = world.query_filtered::<&Transform, With<XrRig>>();
        q.iter(world).next().map(|t| t.translation.y).unwrap_or(0.0)
    };
    let Some(mut root) = world.get_mut::<WeaveRoot>(e) else { return };
    let prior = std::mem::replace(&mut root.state, state.clone());
    root.history = history;
    // Becoming bound to you sets the platform's floor to where you stand now.
    if state.anchor == Some("Self") && prior.anchor != Some("Self") {
        root.floor = feet;
    }
    // Unbinding leaves it where it was.
    if prior.anchor.is_some() && state.anchor.is_none() {
        let h = root.height;
        root.origin = root.goal.0 - Vec3::Y * h;
    }
    let had_stones = !root.stones.is_empty();
    if had_stones && !prior_stones.is_empty() {
        let c = prior_stones.iter().map(|s| s.0).sum::<Vec3>() / prior_stones.len() as f32;
        root.origin = c;
    }
    if state.loose_stone() {
        root.height = 0.0;
    }
    let old_parts = std::mem::take(&mut root.parts);
    let old_stones = std::mem::take(&mut root.stones);
    let old_aura = root.aura.take();
    for p in old_parts.into_iter().chain(old_stones).chain(old_aura) {
        if let Ok(ent) = world.get_entity_mut(p) {
            ent.despawn();
        }
    }
    // Platforms cast at the ground rest on it.
    {
        let mut root = world.get_mut::<WeaveRoot>(e).unwrap();
        if state.shape == "Plane" && state.anchor.is_none() && root.origin_body.is_none() && root.height == 0.0 {
            let g = height(root.origin.x, root.origin.z);
            if root.origin.y - g < 0.6 {
                root.origin.y = g + state.dims().y * 0.5 + 0.06;
            }
        }
    }
    world.resource_scope(|world, assets: Mut<WeaveAssets>| {
        world.resource_scope(|world, mut materials: Mut<Assets<StandardMaterial>>| {
            build_parts(world, e, &state, &prior, &assets, &mut materials, prior_stones);
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn build_parts(
    world: &mut World,
    e: Entity,
    s: &WeaveState,
    prior: &WeaveState,
    assets: &WeaveAssets,
    materials: &mut Assets<StandardMaterial>,
    prior_stones: Vec<(Vec3, Quat, Vec3, Vec3)>,
) {
    let col = srgb(s.rgb());
    let hard = s.hard();
    let dims = s.dims();
    let mat = if hard {
        let base = paint(col);
        if s.frozen {
            materials.add(StandardMaterial { perceptual_roughness: 0.15, reflectance: 0.6, emissive: LinearRgba::rgb(0.1, 0.35, 0.45), ..base })
        } else {
            materials.add(base)
        }
    } else {
        let lin = col.to_linear();
        let glow = match s.material {
            Some("Light") => 4.0,
            Some("Fire") => 2.5,
            Some("Water") => 0.35,
            _ => 0.25,
        };
        materials.add(StandardMaterial {
            base_color: col.with_alpha(if s.material == Some("Light") { 0.95 } else { 0.72 }),
            emissive: LinearRgba::rgb(lin.red * glow, lin.green * glow, lin.blue * glow),
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.3,
            ..default()
        })
    };
    let boxy = matches!(s.shape, "Plane" | "Wall" | "Line");
    let mesh = if boxy {
        assets.cube.clone()
    } else if s.shape == "Ring" {
        assets.ring.clone()
    } else {
        assets.ball.clone()
    };
    let collider = if boxy { Collider::cuboid(1.0, 1.0, 1.0) } else { Collider::sphere(0.5) };
    let loose = s.loose_stone();
    let (goal_pos, goal_rot) = {
        let root = world.get::<WeaveRoot>(e).unwrap();
        (root.origin + Vec3::Y * root.height, Quat::from_rotation_y(root.yaw))
    };
    let layout = layout_points(s, 0.0);

    let mut parts = Vec::new();
    let mut stones = Vec::new();
    if loose {
        // Real stones: gravity, collisions, momentum. Keep the old ones' motion when the count matches.
        let r = dims.x * 0.5;
        let keep = prior_stones.len() == s.copies as usize;
        for i in 0..s.copies as usize {
            let (mut pos, rot, mut lin, mut ang) = if keep {
                prior_stones[i]
            } else {
                (goal_pos + goal_rot * layout[i], Quat::IDENTITY, Vec3::ZERO, Vec3::ZERO)
            };
            if keep && dims.y * 0.5 > r {
                pos.y += dims.y * 0.5 - r;
            }
            // A force is an impulse, applied once per Force pair.
            if s.impulse != prior.impulse {
                if let Some(v) = s.velocity.filter(|v| Some(*v) != prior.velocity) {
                    lin = v;
                }
                if s.lift > prior.lift {
                    lin.y = (2.0 * 9.8 * (s.lift - prior.lift)).sqrt();
                }
                if s.spin != prior.spin {
                    ang.y = s.spin * 3.0;
                }
            }
            let stone = world
                .spawn((
                    Name::new("WovenStone"),
                    WeaveStone,
                    WeavePart(e),
                    Prop,
                    (Mesh3d(assets.ball.clone()), MeshMaterial3d(mat.clone())),
                    (Transform::from_translation(pos).with_rotation(rot).with_scale(dims), Position(pos), Rotation(rot)),
                    RigidBody::Dynamic,
                    Collider::sphere(0.5),
                    Mass(8.0 * s.size.powi(3)),
                    Restitution::new(0.18),
                    Friction::new(0.6),
                    LinearVelocity(lin),
                    AngularVelocity(ang),
                    Grabbable::default(),
                    SleepingDisabled,
                ))
                .id();
            stones.push(stone);
        }
    } else {
        // A kinematic root: parts follow its goal pose, hard parts are solid, soft ones are sensors.
        let mut root_ent = world.entity_mut(e);
        if root_ent.get::<RigidBody>() != Some(&RigidBody::Kinematic) {
            root_ent.insert(RigidBody::Kinematic);
        }
        let root_tf = Transform::from_translation(goal_pos).with_rotation(goal_rot);
        root_ent.insert((Position(goal_pos), Rotation(goal_rot), root_tf, GlobalTransform::from(root_tf)));
        for (i, at) in layout.iter().enumerate().take(s.copies as usize) {
            // Give the part its world pose up front so its collider never appears at the origin for a frame.
            let local = Transform::from_translation(*at).with_scale(dims);
            let root_tf = Transform::from_translation(goal_pos).with_rotation(goal_rot);
            let mut part = world.spawn((
                WeavePart(e),
                Mesh3d(mesh.clone()),
                MeshMaterial3d(mat.clone()),
                local,
                GlobalTransform::from(root_tf.mul_transform(local)),
                Position(root_tf.transform_point(*at)),
                Rotation(goal_rot),
                collider.clone(),
            ));
            if !hard {
                part.insert((Sensor, NotShadowCaster));
            }
            if s.shape == "Ring" {
                let local = Transform::from_translation(*at).with_rotation(Quat::from_rotation_x(PI / 2.0)).with_scale(Vec3::splat(dims.x));
                part.insert((local, GlobalTransform::from(root_tf.mul_transform(local))));
            }
            let id = part.id();
            // Details: a gold sun inlay on slabs, leaves on plants, a flame tip on fire, a halo ring on light/water.
            let mut kids: Vec<Entity> = Vec::new();
            match (s.shape, s.material) {
                ("Plane", _) => {
                    kids.push(world.spawn((Mesh3d(assets.inlay.clone()), MeshMaterial3d(assets.trim.clone()), Transform::from_xyz(0.0, 0.5, 0.0).with_scale(Vec3::new(1.0, 0.08, 1.0)))).id());
                    for (x, z) in [(-0.42, -0.42), (0.42, -0.42), (-0.42, 0.42), (0.42, 0.42)] {
                        kids.push(world.spawn((Mesh3d(assets.gem.clone()), MeshMaterial3d(assets.trim.clone()), Transform::from_xyz(x, 0.5, z).with_scale(Vec3::new(0.08, 0.3, 0.08)))).id());
                    }
                }
                ("Wall", _) => {
                    kids.push(world.spawn((Mesh3d(assets.inlay.clone()), MeshMaterial3d(assets.trim.clone()), Transform::from_xyz(0.0, 0.0, 0.5).with_rotation(Quat::from_rotation_x(PI / 2.0)).with_scale(Vec3::new(0.6, 0.1, 0.6)))).id());
                }
                ("Sphere", Some("Plant")) => {
                    for k in 0..5 {
                        let a = k as f32 / 5.0 * TAU;
                        kids.push(world.spawn((Mesh3d(assets.gem.clone()), MeshMaterial3d(assets.leaf.clone()), Transform::from_xyz(0.48 * a.sin(), 0.29, 0.48 * a.cos()).with_rotation(Quat::from_euler(EulerRot::XYZ, 0.9 * a.cos(), 0.0, -0.9 * a.sin())).with_scale(Vec3::new(0.42, 1.0, 0.42)))).id());
                    }
                }
                ("Sphere", Some("Fire")) => {
                    kids.push(world.spawn((Mesh3d(assets.gem.clone()), MeshMaterial3d(mat.clone()), Transform::from_xyz(0.0, 0.43, 0.0).with_scale(Vec3::new(0.73, 1.65, 0.73)), Flicker(i as f32), NotShadowCaster)).id());
                }
                ("Sphere", Some("Light" | "Water")) => {
                    kids.push(world.spawn((Mesh3d(assets.ring.clone()), MeshMaterial3d(assets.trim.clone()), Transform::from_rotation(Quat::from_rotation_x(1.0)).with_scale(Vec3::splat(1.25)), NotShadowCaster)).id());
                }
                _ => {}
            }
            if s.material == Some("Light") && i < 2 && !s.frozen {
                world.entity_mut(id).insert(PointLight { color: col, intensity: 25_000.0, range: 7.0, shadow_maps_enabled: false, ..default() });
            }
            world.entity_mut(id).add_children(&kids);
            world.entity_mut(e).add_child(id);
            parts.push(id);
        }
        if s.copies > 1 || s.motion == Some("Orbit") || s.shape == "Ring" {
            let hub = world
                .spawn((
                    WeavePart(e),
                    Mesh3d(assets.gem.clone()),
                    MeshMaterial3d(assets.trim.clone()),
                    Transform::from_scale(Vec3::new(0.16, 0.25, 0.16)),
                    GlobalTransform::from(Transform::from_translation(goal_pos).with_scale(Vec3::new(0.16, 0.25, 0.16))),
                    Position(goal_pos),
                    Collider::sphere(0.5),
                    Sensor,
                ))
                .id();
            world.entity_mut(e).add_child(hub);
            parts.push(hub);
        }
    }
    let mut aura = None;
    if let Some(f) = s.field {
        let fc = field_color(f);
        let m = materials.add(glow_material(fc, 2.0));
        let a = world.spawn((Aura, Mesh3d(assets.field.clone()), MeshMaterial3d(m), Transform::from_scale(Vec3::new(FIELD_RADIUS * 0.5, 0.6, FIELD_RADIUS * 0.5)), NotShadowCaster)).id();
        if !loose {
            world.entity_mut(e).add_child(a);
        }
        aura = Some(a);
    }
    if loose {
        world.entity_mut(e).remove::<RigidBody>();
    }
    let mut root = world.get_mut::<WeaveRoot>(e).unwrap();
    root.parts = parts;
    root.stones = stones;
    root.aura = aura;
    root.goal = (goal_pos, goal_rot);
    let msg = (s.summary(), col);
    world.write_message(Notice::new(msg.0, "Aim at the creation to edit it", msg.1));
    world.write_message(Burst::new(goal_pos, col, 25).speed(1.3).life(0.6).size(0.02).radius(0.3));
}

/// Root-local positions of each copy at time `t`.
fn layout_points(s: &WeaveState, t: f32) -> Vec<Vec3> {
    let d = s.dims();
    let n = s.copies.max(1) as usize;
    let spacing = (d.x.max(d.z) + 0.22) * if s.compact { 0.65 } else { 1.0 };
    let radius = (0.86 * s.radius).max(spacing / (2.0 * (PI / n.max(2) as f32).sin()));
    let path: Option<Vec<Vec3>> = s.path.as_ref().filter(|p| p.len() > 1 && n > 1).map(|p| {
        // Stretch the drawn stroke 4× and spread the copies evenly along it.
        let centre = *p.last().unwrap() * 0.5;
        let pts: Vec<Vec3> = p.iter().map(|q| (*q - centre) * 4.0).collect();
        let total: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        (0..n)
            .map(|i| {
                let target = total * i as f32 / (n - 1) as f32;
                let mut acc = 0.0;
                for w in pts.windows(2) {
                    let l = w[0].distance(w[1]);
                    if acc + l >= target {
                        return w[0].lerp(w[1], if l > 0.0 { (target - acc) / l } else { 0.0 });
                    }
                    acc += l;
                }
                *pts.last().unwrap()
            })
            .collect()
    });
    (0..n)
        .map(|i| {
            let a = TAU * i as f32 / n as f32 + if s.motion == Some("Orbit") { t * 0.85 } else { 0.0 };
            if s.motion == Some("Orbit") || (s.layout == "Ring" && n > 1) {
                let tilt: f32 = if s.shape == "Plane" { 0.0 } else { 0.96 };
                Vec3::new(radius * a.cos(), radius * a.sin() * tilt.sin(), radius * a.sin() * tilt.cos())
            } else if let Some(p) = &path {
                p[i]
            } else if s.layout == "Scatter" {
                let k = i as f32;
                Vec3::new((k * 2.4).cos() * spacing * k.sqrt(), 0.23 * (k * 4.0).sin(), (k * 2.4).sin() * spacing * k.sqrt())
            } else {
                Vec3::new((i as f32 - (n as f32 - 1.0) / 2.0) * spacing, 0.0, 0.0)
            }
        })
        .collect()
}

#[allow(clippy::type_complexity)]
fn animate_weaves(
    time: Res<Time>,
    view: WorldView,
    mut roots: Query<(Entity, &mut WeaveRoot)>,
    stones: Query<&Position, With<WeaveStone>>,
    mut parts: Query<&mut Transform, (With<WeavePart>, Without<WeaveRoot>, Without<XrRig>)>,
    mut roots_tf: Query<&mut Transform, (With<WeaveRoot>, Without<WeavePart>, Without<XrRig>)>,
) {
    let dt = time.delta_secs();
    let head = view.input.head().translation();
    let fwd = view.input.head().forward().with_y(0.0).normalize_or(Vec3::NEG_Z);
    for (e, mut w) in &mut roots {
        w.age += dt;
        let t = w.age;
        if !w.stones.is_empty() {
            let pts: Vec<Vec3> = w.stones.iter().filter_map(|s| stones.get(*s).ok().map(|p| p.0)).collect();
            if !pts.is_empty() {
                let c = pts.iter().sum::<Vec3>() / pts.len() as f32;
                w.origin = c;
                w.goal = (c, Quat::IDENTITY);
                if let Ok(mut tf) = roots_tf.get_mut(e) {
                    tf.translation = c;
                }
            }
            continue;
        }
        let s = w.state.clone();
        let d = s.dims();
        if let Some(v) = s.velocity {
            w.origin += v * dt;
        }
        match (s.anchor, s.body) {
            (Some("Self"), _) => {
                w.origin = head;
                if s.shape == "Plane" {
                    w.origin.y = w.floor - d.y * 0.5;
                } else {
                    w.origin += s.offset;
                }
            }
            (_, Some(b)) => {
                if let Ok(p) = view.bodies.get(b) {
                    w.origin = p.0.0 + Vec3::Y * (0.35 + d.y * 0.5 + 0.12);
                }
            }
            (Some("Ground"), _) => w.origin.y = height(w.origin.x, w.origin.z) + d.y * 0.5,
            _ => {}
        }
        if s.anchor.is_none() && matches!(s.motion, Some("Follow" | "Seek")) {
            let goal = if s.motion == Some("Seek") {
                view.nearest_prop(w.origin, s.body).map(|(_, p)| p + Vec3::Y * 0.6)
            } else {
                None
            }
            .unwrap_or(head + fwd * 2.0);
            let k = 1.0 - (-dt * 2.0).exp();
            w.origin = w.origin.lerp(goal, k);
        }
        w.height += (s.lift - w.height) * (1.0 - (-dt * 1.9).exp());
        let mut pos = w.origin + Vec3::Y * w.height;
        match s.motion {
            Some("Wander") => pos += Vec3::new(0.62 * (t * 0.5).sin() * 3.0, 0.32 * (t * 1.45).cos(), 0.49 * (t * 0.39).sin() * 3.0),
            Some("Repeat") => pos.y += 0.42 * (1.0 - (t * 2.0).cos()),
            _ => {}
        }
        let rot = Quat::from_rotation_y(w.yaw + s.spin * t);
        w.goal = (pos, rot);
        let layout = layout_points(&s, t);
        for (i, p) in w.parts.iter().enumerate() {
            if let Ok(mut tf) = parts.get_mut(*p)
                && let Some(at) = layout.get(i)
                && i < s.copies as usize
            {
                tf.translation = *at;
            }
        }
    }
}

/// Kinematic creations move by velocity so they push props and carry the player smoothly.
fn drive_kinematic(time: Res<Time<Fixed>>, mut q: Query<(&WeaveRoot, &Position, &Rotation, &mut LinearVelocity, &mut AngularVelocity), With<RigidBody>>) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    for (w, pos, rot, mut lin, mut ang) in &mut q {
        if !w.stones.is_empty() {
            continue;
        }
        let v = (w.goal.0 - pos.0) / dt;
        lin.0 = v.clamp_length_max(60.0);
        let mut dq = (w.goal.1 * rot.0.inverse()).normalize();
        if dq.w < 0.0 {
            dq = -dq;
        }
        let (axis, angle) = dq.to_axis_angle();
        ang.0 = if angle.is_finite() && axis.is_finite() { axis * angle / dt } else { Vec3::ZERO };
    }
}

/// Influence fields act on nearby movable things. Attract makes a gravity well.
#[allow(clippy::type_complexity)]
fn apply_fields(
    time: Res<Time<Fixed>>,
    roots: Query<(Entity, &WeaveRoot)>,
    prop_fields: Query<(Entity, &crate::direct::PropField, &Position)>,
    mut bodies: Query<(Entity, &Position, &mut LinearVelocity, Option<&WeavePart>, &RigidBody), (With<Prop>, Without<Held>)>,
    tether: Res<crate::direct::Tether>,
) {
    let dt = time.delta_secs();
    let mut sources: Vec<(Vec3, &str, Option<Entity>, Option<Entity>)> = roots
        .iter()
        .filter_map(|(e, w)| w.state.field.map(|f| (w.goal.0, f, Some(e), w.state.body)))
        .collect();
    for (e, f, p) in &prop_fields {
        sources.push((p.0, f.field, None, Some(e)));
    }
    for (centre, field, root, skip) in sources {
        for (e, pos, mut vel, part, body) in &mut bodies {
            if *body != RigidBody::Dynamic || Some(e) == skip || Some(e) == tether.entity || (root.is_some() && part.map(|p| p.0) == root) {
                continue;
            }
            let delta = centre - pos.0;
            let dist = delta.length();
            if dist > FIELD_RADIUS || dist < 1e-3 {
                continue;
            }
            let k = dt * (1.0 - dist / FIELD_RADIUS);
            let dir = delta / dist;
            match field {
                "Slow" => vel.0 *= (-5.0 * k).exp(),
                "Accelerate" => vel.0 = (vel.0 * (2.0 * k).exp()).clamp_length_max(12.0),
                "Attract" => {
                    // Pull in with a gentle swirl and damp near the core so props orbit instead of exploding.
                    vel.0 += (dir * 26.0 + dir.cross(Vec3::Y) * 6.0 + Vec3::Y * 9.0) * k;
                    if dist < 0.8 {
                        vel.0 *= (-4.0 * dt).exp();
                    }
                }
                _ => vel.0 -= (dir * 26.0 - Vec3::Y * 6.0) * k,
            }
        }
    }
}

#[allow(clippy::type_complexity)]
fn weave_fx(
    time: Res<Time>,
    roots: Query<&WeaveRoot>,
    mut auras: Query<&mut Transform, (With<Aura>, Without<Flicker>)>,
    mut flicker: Query<(&Flicker, &mut Transform), Without<Aura>>,
    mut bursts: MessageWriter<Burst>,
    mut tick: Local<f32>,
) {
    let t = time.elapsed_secs();
    *tick += time.delta_secs();
    let emit = *tick > 0.06;
    if emit {
        *tick = 0.0;
    }
    for w in &roots {
        if let Some(a) = w.aura
            && let Ok(mut tf) = auras.get_mut(a)
        {
            let s = FIELD_RADIUS * 0.5 * (1.0 + 0.03 * (t * 3.0).sin());
            tf.scale = Vec3::new(s, 0.6, s);
            tf.rotation = Quat::from_rotation_y(t * 0.8);
            if !w.stones.is_empty() {
                tf.translation = w.goal.0;
            }
        }
        if emit && let Some(f) = w.state.field {
            let mut b = Burst::new(w.goal.0, field_color(f), 3).life(0.9).size(0.016).speed(0.6).radius(FIELD_RADIUS * 0.6);
            if f == "Attract" {
                b = b.inward();
            }
            bursts.write(b);
        }
        if emit && w.state.material == Some("Fire") {
            bursts.write(Burst::new(w.goal.0 + Vec3::Y * 0.2, Color::srgb(1.0, 0.55, 0.2), 2).rise(0.8).life(0.6).size(0.02));
        }
    }
    for (f, mut tf) in &mut flicker {
        let k = 1.0 + 0.12 * (t * 11.0 + f.0).sin() + 0.06 * (t * 23.0).sin();
        tf.scale = Vec3::new(0.73 / k.sqrt(), 1.65 * k, 0.73 / k.sqrt());
    }
}

/// The menu button (Tab on the desktop) resets the meadow.
fn request_reset(input: XrInput, cast: Res<crate::cast::Cast>, mut reset: MessageWriter<crate::world::ResetMeadow>) {
    if !cast.active() && Side::BOTH.iter().any(|s| input.state(*s).menu.just_pressed) {
        reset.write(crate::world::ResetMeadow);
    }
}

/// Dispel every creation and clear props that spells made (copies, shards); `world` sends the rest home.
#[allow(clippy::too_many_arguments)]
fn reset_all(
    mut commands: Commands,
    mut reset: MessageReader<crate::world::ResetMeadow>,
    roots: Query<(Entity, &WeaveRoot)>,
    extras: Query<Entity, (With<Prop>, Without<crate::world::Home>, Without<WeaveStone>)>,
    spelled: Query<Entity, Or<(With<crate::direct::Pinned>, With<crate::direct::Animated>, With<crate::direct::PropField>)>>,
    joints: Query<Entity, With<crate::direct::Glue>>,
    mut tether: ResMut<crate::direct::Tether>,
    mut motion: ResMut<PlayerMotion>,
    mut notices: MessageWriter<Notice>,
) {
    if reset.read().count() == 0 {
        return;
    }
    for (e, w) in &roots {
        despawn_weave(&mut commands, e, w);
    }
    for e in extras.iter().chain(joints.iter()) {
        commands.entity(e).despawn();
    }
    for e in &spelled {
        commands
            .entity(e)
            .remove::<(crate::direct::Pinned, crate::direct::Animated, crate::direct::PropField, crate::direct::PendingPin)>();
        crate::direct::set_body(&mut commands, e, RigidBody::Dynamic);
    }
    tether.entity = None;
    *motion = PlayerMotion::default();
    notices.write(Notice::new("Meadow reset", "", Color::WHITE));
    crate::event!("meadow reset");
}

fn cleanup_weaves(
    mut commands: Commands,
    roots: Query<(Entity, &WeaveRoot)>,
    stones: Query<&Position, With<WeaveStone>>,
    exists: Query<()>,
    motion: Res<PlayerMotion>,
    rig: Query<&Transform, With<XrRig>>,
) {
    let player = rig.single().map(|t| t.translation).unwrap_or_default();
    let _ = &motion;
    for (e, w) in &roots {
        let far = |p: Vec3| p.distance_squared(player) > 90.0 * 90.0;
        let lost_body = w.state.body.is_some_and(|b| !exists.contains(b));
        let lost_stone = w.stones.iter().any(|s| stones.get(*s).map(|p| far(p.0)).unwrap_or(false));
        if lost_body || lost_stone || far(w.goal.0) {
            crate::event!("creation {e} drifted away");
            despawn_weave(&mut commands, e, w);
        }
    }
}
