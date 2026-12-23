//! The rune rings: opening them, picking verbs and forms with hand gestures, grip adjustments,
//! the Duplicate count, aiming with the other hand, and releasing the cast.
//!
//! In VR the casting hand moves through two crossed rings floating where the trigger was pulled.
//! On the desktop the mouse moves a cursor across the same rings drawn flat (mouse-look pauses while
//! casting; the arrow keys still turn).

use crate::fx::Burst;
use crate::spell::{self, FORM_SLOTS, RING_SCALE, SLOT_R, Step, VERBS, forms, verb_dir, verb_rgb};
use crate::text::{LabelAtlas, PanelPose};
use crate::weave::{WeavePart, WeaveRoot};
use crate::{AimHit, CastReleased, Notice, Prop, Runestone, srgb};
use forge::bevy::input::mouse::AccumulatedMouseMotion;
use forge::bevy::light::NotShadowCaster;
use forge::devtools::ScriptSystems;
use forge::flat::FlatSim;
use forge::prelude::*;

pub struct CastPlugin;

impl Plugin for CastPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Cast>()
            .add_systems(
                PreUpdate,
                desktop_cursor
                    .after(ScriptSystems)
                    .after(forge::bevy::input::InputSystems)
                    .before(XrSystems::Sync)
                    .run_if(is_flat),
            )
            .add_systems(Update, (start_cast, update_cast, release_grip_lock).chain())
            .add_systems(PostUpdate, (draw_rings, aim_gizmos).after(TransformSystems::Propagate));
    }
}

/// Seconds after a pick during which the rings follow the hand (so one motion picks one rune).
const LOCK: f32 = 0.17;
/// Pause before the rings fade in.
const RING_DELAY: f32 = 0.18;
/// Desktop cursor travel per pixel of mouse motion (metres).
const CURSOR_PER_PX: f32 = 0.00055;
/// Desktop rings float this far in front of your eyes.
const DESKTOP_DEPTH: f32 = 0.45;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Verb,
    Form,
}

#[derive(Clone, Debug)]
pub struct Grip {
    origin: Vec3,
    last: Vec3,
    span: f32,
    rot: Quat,
    points: Vec<Vec3>,
    speed: f32,
    text: String,
}

#[derive(Debug)]
pub struct Casting {
    pub side: Side,
    /// Mouse-driven (desktop simulator).
    pub desktop: bool,
    /// Ring centre. VR: world space. Desktop: head space.
    anchor: Vec3,
    pub level: Level,
    pub verbs: Vec<&'static str>,
    pub steps: Vec<Step>,
    lock: f32,
    born: f32,
    count_start: f32,
    grip: Option<Grip>,
    pub hover: Option<usize>,
    /// Hand position this frame, world space.
    pub hand: Vec3,
    /// Ring centre this frame, world space, and its orientation.
    pub ring_pos: Vec3,
    pub ring_rot: Quat,
    pub aim: AimHit,
    trail: Vec3,
}

#[derive(Resource, Default)]
pub struct Cast {
    pub casting: Option<Casting>,
    /// Desktop cursor in head space (x right, y up), metres.
    pub cursor: Vec2,
    /// Hands that must release grip before they may grab again (grip was used to adjust a spell).
    grip_locked: [bool; 2],
}

impl Cast {
    pub fn active(&self) -> bool {
        self.casting.is_some()
    }
}

impl Casting {
    pub fn color(&self) -> Color {
        self.verbs.last().map(|v| srgb(verb_rgb(v))).unwrap_or(Color::WHITE)
    }
    pub fn path_text(&self) -> String {
        let mut words: Vec<String> = self
            .steps
            .iter()
            .map(|s| if s.form == "Duplicate" { format!("Duplicate x{}", s.count) } else { s.form.to_string() })
            .collect();
        if self.level == Level::Form
            && let Some(v) = self.verbs.last()
        {
            words.push(format!("{v} ..."));
        }
        let skip = words.len().saturating_sub(4);
        words[skip..].join(" > ")
    }
    fn counting(&self) -> bool {
        self.level == Level::Verb && self.steps.last().is_some_and(|s| s.form == "Duplicate") && self.grip.is_none()
    }
}

/// Mouse motion moves the casting cursor instead of turning the view; arrow keys turn.
fn desktop_cursor(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut motion: ResMut<AccumulatedMouseMotion>,
    mut cast: ResMut<Cast>,
    mut sim: ResMut<FlatSim>,
) {
    let dt = time.delta_secs();
    let turn = |a: KeyCode, b: KeyCode| keys.pressed(a) as i32 as f32 - keys.pressed(b) as i32 as f32;
    sim.yaw += turn(KeyCode::ArrowLeft, KeyCode::ArrowRight) * 1.8 * dt;
    sim.pitch = (sim.pitch + turn(KeyCode::ArrowUp, KeyCode::ArrowDown) * 1.2 * dt).clamp(-1.5, 1.5);
    if cast.casting.as_ref().is_some_and(|c| c.desktop) {
        let d = motion.delta;
        motion.delta = Vec2::ZERO;
        cast.cursor = (cast.cursor + Vec2::new(d.x, -d.y) * CURSOR_PER_PX).clamp(Vec2::splat(-0.3), Vec2::splat(0.3));
    } else {
        cast.cursor = Vec2::ZERO;
    }
}

#[allow(clippy::too_many_arguments)]
fn start_cast(
    mut commands: Commands,
    time: Res<Time>,
    mode: Res<XrMode>,
    input: XrInput,
    mut cast: ResMut<Cast>,
    hands: Query<(Entity, &XrHand, &HandFocus)>,
    mut haptics: MessageWriter<HapticPulse>,
    mut tether: ResMut<crate::direct::Tether>,
    mut notices: MessageWriter<Notice>,
) {
    if cast.casting.is_some() {
        return;
    }
    for side in Side::BOTH {
        let state = input.state(side);
        if !state.trigger.just_pressed() {
            continue;
        }
        // A trigger pull while something is tethered throws it instead of casting.
        if tether.entity.take().is_some() {
            notices.write(Notice::new("Thrown", "", srgb(verb_rgb("Bind"))));
            haptics.write(HapticPulse { side, amplitude: 0.6, seconds: 0.04 });
            crate::event!("tether released");
            return;
        }
        let Some((entity, _, focus)) = hands.iter().find(|(_, h, _)| h.0 == side) else { continue };
        if focus.holding.is_some() {
            continue;
        }
        let desktop = *mode == XrMode::Flat;
        let hand = input.hand(side).map(|h| h.1.translation()).unwrap_or_default();
        let anchor = if desktop { Vec3::new(cast.cursor.x, cast.cursor.y, -DESKTOP_DEPTH) } else { hand };
        cast.casting = Some(Casting {
            side,
            desktop,
            anchor,
            level: Level::Verb,
            verbs: vec![],
            steps: vec![],
            lock: 0.0,
            born: time.elapsed_secs(),
            count_start: 0.0,
            grip: None,
            hover: None,
            hand,
            ring_pos: hand,
            ring_rot: Quat::IDENTITY,
            aim: AimHit::default(),
            trail: hand,
        });
        commands.entity(entity).insert(GrabSuppressed);
        cast.grip_locked[side.index()] = true;
        haptics.write(HapticPulse { side, amplitude: 0.2, seconds: 0.015 });
        crate::event!("cast opened ({side:?})");
        return;
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update_cast(
    time: Res<Time>,
    input: XrInput,
    spatial: SpatialQuery,
    mut cast: ResMut<Cast>,
    mut panel: ResMut<PanelPose>,
    mut notices: MessageWriter<Notice>,
    mut released: MessageWriter<CastReleased>,
    mut haptics: MessageWriter<HapticPulse>,
    mut bursts: MessageWriter<Burst>,
    classify: AimClassify,
) {
    let dt = time.delta_secs();
    let now = time.elapsed_secs();
    let cursor = cast.cursor;
    let Some(c) = cast.casting.as_mut() else { return };
    let head = input.head();
    let state = input.state(c.side);
    let Some((_, hand_tf, _)) = input.hand(c.side) else { return };

    // Hand position in the rings' frame (VR: world; desktop: head space) and the rings' orientation there.
    let (hand_frame, frame_rot) = if c.desktop {
        (Vec3::new(cursor.x, cursor.y, -DESKTOP_DEPTH), Quat::IDENTITY)
    } else {
        (hand_tf.translation(), head.rotation())
    };
    let to_world = |p: Vec3| if c.desktop { head.transform_point(p) } else { p };
    c.hand = to_world(hand_frame);
    c.ring_rot = head.rotation();

    // Aim with the other hand (or the casting hand if the other isn't tracked); on the desktop, the view.
    let ray = if c.desktop {
        Ray3d { origin: head.translation(), direction: head.forward() }
    } else {
        let other = match c.side {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        };
        let src = if input.state(other).tracked { other } else { c.side };
        input.pointer_ray(src).unwrap_or(Ray3d { origin: head.translation(), direction: head.forward() })
    };
    c.aim = aim(&spatial, &classify, ray);

    if c.lock > 0.0 {
        c.lock -= dt;
        c.anchor = hand_frame;
    }

    // Grip adjusts the chosen form while the trigger stays held.
    if c.level == Level::Verb
        && let Some(last) = c.steps.last().map(|s| s.form)
        && spell::adjustable(last)
    {
        let other_pos = match c.side {
            Side::Left => input.hand(Side::Right),
            Side::Right => input.hand(Side::Left),
        }
        .map(|h| h.1.translation());
        if state.squeeze.pressed() {
            let span = if c.desktop { 0.45 + hand_frame.x } else { other_pos.map(|o| o.distance(hand_frame)).unwrap_or(0.45) };
            let hand_rot = if c.desktop { Quat::IDENTITY } else { hand_tf.rotation() };
            if c.grip.is_none() {
                c.grip = Some(Grip {
                    origin: hand_frame,
                    last: hand_frame,
                    span,
                    rot: hand_rot,
                    points: vec![Vec3::ZERO],
                    speed: 0.0,
                    text: String::new(),
                });
                haptics.write(HapticPulse { side: c.side, amplitude: 0.32, seconds: 0.025 });
            }
            let color = c.color();
            let g = c.grip.as_mut().unwrap();
            c.anchor = hand_frame;
            let i = c.steps.len() - 1;
            let p = &mut c.steps[i].params;
            let text = match last {
                "Spin" => {
                    let twist = if c.desktop {
                        -(hand_frame.x - g.origin.x) * 14.0
                    } else {
                        let rel = hand_rot * g.rot.inverse();
                        let axis = head.forward().as_vec3();
                        2.0 * Vec3::new(rel.x, rel.y, rel.z).dot(axis).atan2(rel.w)
                    };
                    let spin = (twist * 2.5).clamp(-4.0, 4.0);
                    p.spin = Some(spin);
                    format!("{spin:.1} rad/s")
                }
                "Push" | "Pull" => {
                    g.speed = g.speed.max(hand_frame.distance(g.last) / dt.max(0.01));
                    let speed = (g.speed * 2.5).clamp(0.5, 8.0);
                    p.speed = Some(speed);
                    format!("{speed:.1} m/s")
                }
                "Line" => {
                    let rel = hand_frame - g.origin;
                    let rel = if c.desktop { head.rotation() * rel } else { rel };
                    if g.points.len() < 64 && g.points.last().unwrap().distance(rel) > 0.025 {
                        g.points.push(rel);
                    }
                    if g.points.len() > 1 {
                        p.path = Some(g.points.clone());
                    }
                    format!("Path  -  {} points", g.points.len())
                }
                "Lift" => {
                    let lift = ((hand_frame.y - g.origin.y) * 10.0).clamp(-12.0, 12.0);
                    p.lift = Some(lift);
                    format!("{lift:+.1} m")
                }
                _ => {
                    let k = if c.desktop { 4.0 } else { 2.4 };
                    let scale = (1.0 + (span - g.span) * k).clamp(0.3, 2.6);
                    p.scale = Some(scale);
                    format!("{scale:.1}x")
                }
            };
            g.last = hand_frame;
            if g.text != text {
                notices.write(Notice { sticky: true, ..Notice::new(format!("{last}  -  {text}"), "Release grip to keep weaving", color) });
                g.text = text;
            }
        } else if c.grip.take().is_some() {
            c.lock = LOCK;
            c.anchor = hand_frame;
            notices.write(Notice { sticky: true, ..Notice::new(c.path_text(), "Release or choose another verb", c.color()) });
        }
    }

    // Duplicate counts up while you hold still.
    if c.counting() {
        let n = (2 + ((now - c.count_start) / 0.62) as u32).min(spell::MAX_COPIES);
        let last = c.steps.last_mut().unwrap();
        if n > last.count {
            last.count = n;
            haptics.write(HapticPulse { side: c.side, amplitude: 0.38, seconds: 0.028 });
            let sub = if n == spell::MAX_COPIES { "Release or add a verb" } else { "Hold still to add copies" };
            notices.write(Notice { sticky: true, ..Notice::new(c.path_text(), sub, c.color()) });
        }
    }

    // Pick runes.
    let mut recenter = false;
    let local = frame_rot.inverse() * (hand_frame - c.anchor) / RING_SCALE;
    let flat = c.desktop;
    c.hover = match c.level {
        Level::Verb => spell::hover_verb(local, flat),
        Level::Form => spell::hover_slot(local),
    };
    if c.lock <= 0.0 && c.grip.is_none() {
        let picked = match c.level {
            Level::Verb => spell::pick_verb(local, flat).map(|i| {
                c.verbs.push(VERBS[i]);
                c.level = Level::Form;
                VERBS[i]
            }),
            Level::Form => {
                let verb = *c.verbs.last().unwrap();
                spell::pick_form(local, verb).map(|k| {
                    let form = forms(verb)[k];
                    c.steps.push(Step::new(verb, form));
                    c.level = Level::Verb;
                    if form == "Duplicate" {
                        c.count_start = now;
                    }
                    form
                })
            }
        };
        if let Some(word) = picked {
            c.anchor = hand_frame;
            if c.desktop {
                // Re-centre the desktop rings on the screen after every pick.
                c.anchor = Vec3::new(0.0, 0.0, -DESKTOP_DEPTH);
                recenter = true;
            }
            c.lock = LOCK;
            c.born = now;
            haptics.write(HapticPulse { side: c.side, amplitude: 0.45, seconds: 0.025 });
            bursts.write(Burst::new(c.hand, c.color(), 14).speed(0.9).life(0.45).size(0.008));
            let sub = match c.level {
                Level::Form => "",
                Level::Verb if word == "Duplicate" => "Hold still to add copies",
                Level::Verb if spell::adjustable(word) => "Squeeze grip to adjust  -  release to cast",
                Level::Verb => "Release or choose another verb",
            };
            notices.write(Notice { sticky: true, ..Notice::new(c.path_text(), sub, c.color()) });
            crate::event!("picked {word}");
        }
    }
    if c.desktop && c.lock > 0.0 && !recenter {
        c.anchor = hand_frame;
    }
    c.ring_pos = to_world(c.anchor);
    panel.pos = c.hand + Vec3::Y * 0.2;
    panel.look_from = head.translation();

    // Sparks trail the casting hand.
    if c.hand.distance(c.trail) > 0.015 {
        bursts.write(Burst::new(c.hand, c.color(), 2).speed(0.08).life(0.5).size(0.006).rise(0.05));
        c.trail = c.hand;
    }

    if recenter {
        cast.cursor = Vec2::ZERO;
    }

    // Release the trigger to cast.
    if !state.trigger.pressed() {
        let c = cast.casting.take().unwrap();
        if c.verbs.is_empty() {
            return;
        }
        if c.steps.len() != c.verbs.len() {
            notices.write(Notice::new("Choose a form for each verb", "Incomplete weave cancelled", c.color()));
            crate::event!("cast cancelled (incomplete)");
            return;
        }
        crate::event!(
            "cast released: {} -> {}",
            c.steps.iter().map(|s| format!("{}.{}", s.verb, s.form)).collect::<Vec<_>>().join(" "),
            describe_aim(&c.aim)
        );
        released.write(CastReleased { steps: c.steps, aim: c.aim, side: c.side, hand_pos: c.hand });
    }
}

fn describe_aim(a: &AimHit) -> String {
    if a.weave.is_some() {
        "creation".into()
    } else if a.body.is_some() {
        "prop".into()
    } else if let Some(i) = a.runestone {
        format!("runestone {i}")
    } else if a.open_sky {
        "sky".into()
    } else if a.hit {
        format!("ground ({:.1}, {:.1}, {:.1})", a.point.x, a.point.y, a.point.z)
    } else {
        "nothing".into()
    }
}

/// Lifts the grab suppression once the casting hand has let go of grip after the cast.
fn release_grip_lock(mut commands: Commands, input: XrInput, mut cast: ResMut<Cast>, hands: Query<(Entity, &XrHand)>) {
    for side in Side::BOTH {
        let i = side.index();
        let casting_here = cast.casting.as_ref().is_some_and(|c| c.side == side);
        if cast.grip_locked[i] && !casting_here && !input.state(side).squeeze.pressed() {
            cast.grip_locked[i] = false;
            if let Some((e, _)) = hands.iter().find(|(_, h)| h.0 == side) {
                commands.entity(e).remove::<GrabSuppressed>();
            }
        }
    }
}

/// Queries used to tell what the aim ray hit.
#[derive(forge::bevy::ecs::system::SystemParam)]
pub struct AimClassify<'w, 's> {
    collider_of: Query<'w, 's, &'static ColliderOf>,
    parts: Query<'w, 's, &'static WeavePart>,
    roots: Query<'w, 's, (), With<WeaveRoot>>,
    props: Query<'w, 's, (), With<Prop>>,
    runestones: Query<'w, 's, &'static Runestone>,
    held: Query<'w, 's, (), With<Held>>,
}

pub fn aim(spatial: &SpatialQuery, q: &AimClassify, ray: Ray3d) -> AimHit {
    let mut a = AimHit { origin: ray.origin, dir: *ray.direction, normal: Vec3::Y, ..default() };
    let body_of = |e: Entity| q.collider_of.get(e).map(|c| c.body).unwrap_or(e);
    let hit = spatial.cast_ray_predicate(ray.origin, ray.direction, 70.0, true, &SpatialQueryFilter::default(), &|e| {
        !q.held.contains(body_of(e))
    });
    if let Some(h) = hit {
        a.hit = true;
        a.point = ray.origin + *ray.direction * h.distance;
        a.normal = h.normal;
        let body = body_of(h.entity);
        for e in [h.entity, body] {
            if let Ok(p) = q.parts.get(e) {
                a.weave = Some(p.0);
            } else if q.roots.contains(e) {
                a.weave = Some(e);
            }
        }
        if a.weave.is_none() && q.props.contains(body) {
            a.body = Some(body);
        }
        if let Ok(r) = q.runestones.get(body) {
            a.runestone = Some(r.0);
        }
    } else {
        // Open sky: nothing hit, pointing up, and no scenery above (js/casting.js `skyBlockers`, see world/tide.rs).
        a.open_sky = ray.direction.y > 0.1 && !crate::world::tide::sky_blocked(ray.origin, *ray.direction);
        a.point = ray.origin + *ray.direction * 14.0;
        if ray.direction.y < -0.01 {
            let t = -(ray.origin.y - crate::world::height(ray.origin.x, ray.origin.z)) / ray.direction.y;
            if t > 0.0 && t < 70.0 {
                a.point = ray.origin + *ray.direction * t;
            }
        }
    }
    a
}

// ---------- drawing

#[derive(Component)]
struct RingVisual;

#[derive(Default)]
struct RingCache {
    key: Option<(usize, usize, bool)>,
    orbs: Vec<(Entity, Vec3)>,
    root: Option<Entity>,
}

#[allow(clippy::too_many_arguments)]
fn draw_rings(
    mut commands: Commands,
    time: Res<Time>,
    cast: Res<Cast>,
    mut cache: Local<RingCache>,
    mut atlas: ResMut<LabelAtlas>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut fx: ResMut<crate::fx::FxAssets>,
    mut transforms: Query<&mut Transform, With<RingVisual>>,
    mut gizmos: Gizmos,
) {
    let Some(c) = cast.casting.as_ref() else {
        if let Some(root) = cache.root.take() {
            commands.entity(root).despawn();
        }
        cache.key = None;
        cache.orbs.clear();
        return;
    };
    let now = time.elapsed_secs();
    let key = (c.verbs.len(), c.steps.len(), c.desktop);
    if cache.key != Some(key) {
        if let Some(root) = cache.root.take() {
            commands.entity(root).despawn();
        }
        cache.orbs.clear();
        let root = commands.spawn((RingVisual, Transform::default(), Visibility::default(), Name::new("Rings"))).id();
        let slots: Vec<(Vec3, &'static str, Color)> = match c.level {
            Level::Verb => (0..10).map(|i| (verb_dir(i, c.desktop), VERBS[i], srgb(verb_rgb(VERBS[i])))).collect(),
            Level::Form => {
                let verb = *c.verbs.last().unwrap();
                forms(verb).iter().enumerate().map(|(k, f)| (spell::slot_dir(FORM_SLOTS[k]), *f, srgb(verb_rgb(verb)))).collect()
            }
        };
        let orb_mesh = fx.mesh.clone();
        for (dir, word, color) in slots {
            let at = dir * SLOT_R;
            let orb_mat = fx.glow(&mut materials, color, 3.0);
            let orb = commands
                .spawn((RingVisual, Mesh3d(orb_mesh.clone()), MeshMaterial3d(orb_mat), Transform::from_translation(at).with_scale(Vec3::ZERO), NotShadowCaster))
                .id();
            commands.entity(root).add_child(orb);
            cache.orbs.push((orb, at));
            if let Some(mesh) = atlas.mesh(&mut meshes, word) {
                let mat = atlas.material(&mut materials, crate::pale(color, 0.35));
                let label = commands
                    .spawn((RingVisual, Mesh3d(mesh), MeshMaterial3d(mat), Transform::from_translation(Vec3::new(0.0, 1.9, 0.0)).with_scale(Vec3::splat(1.5)), NotShadowCaster))
                    .id();
                commands.entity(orb).add_child(label);
            }
        }
        cache.root = Some(root);
        cache.key = Some(key);
    }
    let vis = ((now - c.born - RING_DELAY) / 0.12).clamp(0.0, 1.0);
    if let Some(root) = cache.root
        && let Ok(mut t) = transforms.get_mut(root)
    {
        *t = Transform::from_translation(c.ring_pos).with_rotation(c.ring_rot).with_scale(Vec3::splat(RING_SCALE));
    }
    for (i, (orb, at)) in cache.orbs.iter().enumerate() {
        let hovered = match c.level {
            Level::Verb => c.hover == Some(i),
            Level::Form => c.hover == Some(FORM_SLOTS[i]),
        };
        let pulse = 1.0 + 0.08 * (now * 5.0 + i as f32).sin();
        let s = 0.012 * vis * pulse * if hovered { 1.7 } else { 1.0 };
        if let Ok(mut t) = transforms.get_mut(*orb) {
            t.translation = *at;
            t.scale = Vec3::splat(s.max(1e-4));
        }
    }
    // Ring outlines, the centre, the hand cursor and the Duplicate count.
    if vis > 0.0 {
        let tf = Transform::from_translation(c.ring_pos).with_rotation(c.ring_rot).with_scale(Vec3::splat(RING_SCALE));
        let a = 0.35 * vis;
        match c.level {
            Level::Verb => {
                for (sign, color) in [(-0.72, Color::srgba(0.95, 0.8, 0.5, a)), (0.57, Color::srgba(0.95, 0.78, 0.46, a))] {
                    let pts = (0..=64).map(|k| {
                        let ang = k as f32 / 64.0 * std::f32::consts::TAU;
                        let x = ang.sin();
                        let z = if c.desktop { 0.0 } else { x * sign };
                        tf.transform_point(Vec3::new(x * 1.27, ang.cos() * 0.97, z) * SLOT_R)
                    });
                    gizmos.linestrip(pts, color);
                    if c.desktop {
                        break;
                    }
                }
            }
            Level::Form => {
                let pts = (0..=48).map(|k| {
                    let ang = k as f32 / 48.0 * std::f32::consts::TAU;
                    tf.transform_point(Vec3::new(ang.sin(), ang.cos(), 0.0) * SLOT_R)
                });
                gizmos.linestrip(pts, c.color().with_alpha(a));
            }
        }
        if c.counting() {
            let n = c.steps.last().unwrap().count;
            for k in 0..n {
                let p = tf.transform_point(Vec3::new((k as f32 - 3.5) * 0.015, 0.03, 0.0));
                gizmos.sphere(Isometry3d::from_translation(p), 0.004, Color::srgb(1.0, 0.9, 0.6));
            }
        }
    }
    gizmos.sphere(Isometry3d::from_translation(c.ring_pos), 0.004, c.color());
    if c.desktop {
        gizmos.sphere(Isometry3d::from_translation(c.hand), 0.006, Color::WHITE);
    }
}

fn aim_gizmos(cast: Res<Cast>, mut gizmos: Gizmos) {
    let Some(c) = cast.casting.as_ref() else { return };
    if c.verbs.is_empty() {
        return;
    }
    let color = c.color();
    if !c.desktop {
        gizmos.line(c.aim.origin, c.aim.point, color.with_alpha(0.8));
    }
    let n = if c.aim.normal.length_squared() > 0.5 { c.aim.normal } else { Vec3::Y };
    let rot = Quat::from_rotation_arc(Vec3::Z, n);
    gizmos.circle(Isometry3d::new(c.aim.point + n * 0.02, rot), 0.12, color);
    gizmos.circle(Isometry3d::new(c.aim.point + n * 0.02, rot), 0.06, color.with_alpha(0.6));
}
