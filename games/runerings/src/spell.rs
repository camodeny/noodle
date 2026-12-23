//! The spell vocabulary and weaving rules: pure data and logic, no ECS.
//!
//! Two crossed rings hold ten verbs. Reveal (crown) and Break (base) belong to both rings.
//! A cast is a chain of verb › form pairs. Each pair edits a draft [`WeaveState`]; a failed
//! pair discards the whole draft. Aiming at an existing creation edits it instead of making a new one.

use forge::bevy::prelude::{Entity, Vec3};

pub const VERBS: [&str; 10] = [
    "Reveal", "Create", "Shape", "Break", "Transform", "Divide", "Force", "Bind", "Animate", "Influence",
];

/// Where each verb sits, in degrees round the crossed rings from the crown. The first six are the
/// first ring (its right side swings away from you), the last four the second ring (swings toward you).
const VERB_ANGLES: [f32; 10] = [0.0, 36.0, 144.0, 180.0, 216.0, 324.0, 72.0, 108.0, 252.0, 288.0];

/// Slots of the planar form ring used by a verb's forms (0 = top, clockwise in 60 degree steps).
/// Slot 3 (straight down) is left free so pulling back toward your body never picks a form.
pub const FORM_SLOTS: [usize; 5] = [0, 1, 5, 2, 4];

/// Ring-local distance (in ring units) the hand must travel from the anchor to pick a slot.
pub const SELECT_R: f32 = 0.07;
/// World scale of the rings (a ring unit is this many metres).
pub const RING_SCALE: f32 = 1.4;
/// How far each rune sits from the ring centre, in ring units.
pub const SLOT_R: f32 = 0.115;
/// Most copies a weave can hold.
pub const MAX_COPIES: u32 = 8;
/// Most creations alive at once.
pub const MAX_LIVE: usize = 6;

pub fn forms(verb: &str) -> &'static [&'static str] {
    match verb {
        "Create" => &["Stone", "Light", "Water", "Fire", "Plant"],
        "Shape" => &["Plane", "Sphere", "Wall", "Ring", "Line"],
        "Transform" => &["Grow", "Shrink", "Harden", "Soften", "Freeze"],
        "Divide" => &["Duplicate", "Split", "Scatter"],
        "Force" => &["Lift", "Push", "Pull", "Spin", "Compress"],
        "Bind" => &["Self", "Target", "Ground", "Together"],
        "Animate" => &["Orbit", "Follow", "Seek", "Wander", "Repeat"],
        "Influence" => &["Attract", "Repel", "Slow", "Accelerate"],
        "Reveal" => &["Properties", "Connections", "Hidden", "Memory"],
        "Break" => &["Undo", "Dispel", "Sever", "Shatter"],
        _ => &[],
    }
}

/// Verb colour (sRGB, 0..1).
pub fn verb_rgb(verb: &str) -> [f32; 3] {
    let hex = match verb {
        "Force" => 0xed8843,
        "Bind" => 0xe8ae48,
        "Shape" => 0x5fa698,
        "Reveal" => 0x96bde0,
        "Create" => 0xa7c84f,
        "Break" => 0xce6240,
        "Transform" => 0x8fe1ce,
        "Divide" => 0xffa296,
        "Animate" => 0xeef584,
        "Influence" => 0xc6a5ff,
        _ => 0xffffff,
    };
    rgb(hex)
}

pub fn material_rgb(material: Option<&str>, frozen: bool) -> [f32; 3] {
    if frozen {
        return rgb(0xa0f5ff);
    }
    rgb(match material {
        Some("Light") => 0xffcf58,
        Some("Stone") => 0x8a9f9c,
        Some("Water") => 0x4ecaff,
        Some("Fire") => 0xff773a,
        Some("Plant") => 0x8ace67,
        _ => 0xffffff,
    })
}

pub fn rgb(hex: u32) -> [f32; 3] {
    [((hex >> 16) & 255) as f32 / 255.0, ((hex >> 8) & 255) as f32 / 255.0, (hex & 255) as f32 / 255.0]
}

/// Direction of verb `i` from the rings' centre in the face's frame (x right, y up, +z toward the face).
/// `flat` drops the depth so a 2D mouse drag can resolve all ten.
pub fn verb_dir(i: usize, flat: bool) -> Vec3 {
    let a = VERB_ANGLES[i].to_radians();
    let x = a.sin();
    let z = if flat { 0.0 } else { x * if i < 6 { -0.72 } else { 0.57 } };
    Vec3::new(x * 1.27, a.cos() * 0.97, z)
}

/// Direction of the form ring's slot `slot` (0..6).
pub fn slot_dir(slot: usize) -> Vec3 {
    let a = (slot as f32 * 60.0).to_radians();
    Vec3::new(a.sin(), a.cos(), 0.0)
}

/// Pick a verb from a hand offset in ring units. Returns `None` until the hand has moved far enough.
pub fn pick_verb(local: Vec3, flat: bool) -> Option<usize> {
    if local.length() <= SELECT_R {
        return None;
    }
    hover_verb(local, flat)
}

/// The verb the hand is heading for (no distance threshold).
pub fn hover_verb(local: Vec3, flat: bool) -> Option<usize> {
    if local.length() < 0.015 {
        return None;
    }
    let local = if flat { local.with_z(0.0) } else { local };
    let score = |i: usize| local.dot(verb_dir(i, flat).normalize());
    (0..VERBS.len()).max_by(|&a, &b| score(a).total_cmp(&score(b)))
}

/// The form slot (0..6) the hand is heading for on the planar form ring.
pub fn hover_slot(local: Vec3) -> Option<usize> {
    if local.truncate().length() < 0.015 {
        return None;
    }
    let mut a = local.x.atan2(local.y);
    if a < 0.0 {
        a += std::f32::consts::TAU;
    }
    Some(((a / (std::f32::consts::PI / 3.0)).round() as usize) % 6)
}

/// Pick a form of `verb` from a hand offset. `None` until far enough, or if the slot holds no form.
pub fn pick_form(local: Vec3, verb: &str) -> Option<usize> {
    if local.truncate().length() <= SELECT_R {
        return None;
    }
    let slot = hover_slot(local)?;
    let k = FORM_SLOTS.iter().position(|&s| s == slot)?;
    (k < forms(verb).len()).then_some(k)
}

/// Forms whose strength you can set by squeezing grip mid-cast and moving the casting hand.
pub fn adjustable(form: &str) -> bool {
    matches!(form, "Grow" | "Shrink" | "Compress" | "Spin" | "Push" | "Pull" | "Orbit" | "Line" | "Plane" | "Lift")
}

/// Values set by a grip adjustment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Params {
    pub scale: Option<f32>,
    pub spin: Option<f32>,
    pub speed: Option<f32>,
    pub lift: Option<f32>,
    /// Hand-drawn path (metres, relative to where the grip started).
    pub path: Option<Vec<Vec3>>,
}

/// One weave: everything a creation is.
#[derive(Clone, Debug, PartialEq)]
pub struct WeaveState {
    pub material: Option<&'static str>,
    pub shape: &'static str,
    pub size: f32,
    pub copies: u32,
    pub anchor: Option<&'static str>,
    /// The prop a `Bind › Target` weave rides on.
    pub body: Option<Entity>,
    pub layout: &'static str,
    pub path: Option<Vec<Vec3>>,
    pub lift: f32,
    pub frozen: bool,
    pub solid: Option<bool>,
    pub velocity: Option<Vec3>,
    pub spin: f32,
    pub compressed: Option<f32>,
    pub compact: bool,
    pub motion: Option<&'static str>,
    pub radius: f32,
    pub field: Option<&'static str>,
    /// `Bind › Self`: where the creation floats relative to your head.
    pub offset: Vec3,
    pub last: Option<&'static str>,
    /// Bumped by every Force pair, so loose stones take each push exactly once.
    pub impulse: u32,
}

impl Default for WeaveState {
    fn default() -> Self {
        Self {
            material: None,
            shape: "Sphere",
            size: 1.0,
            copies: 1,
            anchor: None,
            body: None,
            layout: "Line",
            path: None,
            lift: 0.0,
            frozen: false,
            solid: None,
            velocity: None,
            spin: 0.0,
            compressed: None,
            compact: false,
            motion: None,
            radius: 1.0,
            field: None,
            offset: Vec3::ZERO,
            last: None,
            impulse: 0,
        }
    }
}

impl WeaveState {
    /// Hard weaves are walkable solids; soft ones are ghostly and can be walked through.
    pub fn hard(&self) -> bool {
        self.frozen || self.solid == Some(true) || (self.solid.is_none() && self.material == Some("Stone"))
    }
    /// Free stone spheres are real physics bodies: they fall, roll, collide and keep momentum.
    pub fn loose_stone(&self) -> bool {
        self.material == Some("Stone")
            && self.hard()
            && self.shape == "Sphere"
            && self.anchor.is_none()
            && self.motion.is_none()
            && !self.frozen
            && !self.compact
    }
    pub fn rgb(&self) -> [f32; 3] {
        material_rgb(self.material, self.frozen)
    }
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        parts.push(if self.frozen { "Ice".into() } else { self.material.unwrap_or("?").into() });
        parts.push(self.shape.into());
        if self.copies > 1 {
            parts.push(format!("x{}", self.copies));
        }
        parts.extend(self.anchor.map(String::from));
        parts.extend(self.motion.map(String::from));
        parts.extend(self.field.map(String::from));
        if self.lift.abs() > 0.01 {
            parts.push(format!("+{:.1}m", self.lift));
        }
        parts.join("  -  ")
    }
    /// Base dimensions of one copy (metres), before size/compression.
    pub fn base_dims(&self) -> Vec3 {
        match self.shape {
            "Plane" => Vec3::new(1.85, 0.21, 1.85),
            "Wall" => Vec3::new(2.0, 1.65, 0.24),
            "Line" => Vec3::new(2.0, 0.16, 0.16),
            "Ring" => Vec3::splat(1.2),
            _ if self.material == Some("Light") => Vec3::splat(0.3),
            _ => Vec3::splat(0.54),
        }
    }
    pub fn dims(&self) -> Vec3 {
        let mut d = self.base_dims() * self.size;
        if let Some(c) = self.compressed {
            d.y *= c;
        }
        d
    }
}

/// What the world looks like to the spell at release time.
#[derive(Clone, Debug, Default)]
pub struct ApplyCtx {
    /// Aim ray direction.
    pub aim_dir: Vec3,
    /// Your view direction, flattened (for `Bind › Self`).
    pub view_flat: Vec3,
    /// Prop under the aim point, if any.
    pub target_body: Option<Entity>,
    /// Prop the edited creation was first cast on.
    pub origin_body: Option<Entity>,
    /// Is there a movable prop to seek?
    pub seek_available: bool,
}

/// Apply one verb › form pair to a draft. `count` is the Duplicate count.
pub fn apply(
    s: &mut WeaveState,
    verb: &str,
    form: &'static str,
    ctx: &ApplyCtx,
    count: u32,
    p: &Params,
) -> Result<(), &'static str> {
    match verb {
        "Create" => {
            s.material = Some(form);
            s.frozen = false;
            s.solid = None;
        }
        "Shape" => {
            if form == "Plane"
                && let Some(scale) = p.scale
            {
                s.size = scale;
            }
            if form == "Line" || form == "Ring" {
                s.layout = form;
                s.path = p.path.clone().filter(|_| form == "Line");
                if s.copies == 1 && s.path.is_none() {
                    s.shape = form;
                }
            } else {
                s.shape = form;
            }
        }
        "Transform" => match form {
            "Grow" | "Shrink" => {
                let k = p.scale.unwrap_or(if form == "Grow" { 1.4 } else { 1.0 / 1.4 });
                s.size = (s.size * k).clamp(0.25, 3.0);
            }
            "Freeze" => {
                s.frozen = true;
                s.velocity = None;
                s.spin = 0.0;
                s.motion = None;
            }
            _ => {
                s.solid = Some(form == "Harden");
                s.frozen = false;
            }
        },
        "Divide" => match form {
            "Duplicate" => s.copies = count.clamp(2, MAX_COPIES),
            "Split" => {
                if s.copies * 2 > MAX_COPIES {
                    return Err("Eight pieces maximum");
                }
                s.copies *= 2;
                s.size *= 0.5f32.cbrt();
            }
            _ => {
                s.layout = "Scatter";
                s.path = None;
                s.copies = s.copies.max(2);
            }
        },
        "Force" => {
            s.impulse += 1;
            match form {
                "Spin" => s.spin = p.spin.unwrap_or(if s.spin != 0.0 { 0.0 } else { 1.0 }),
                "Compress" => s.compressed = Some(p.scale.unwrap_or(0.45).clamp(0.2, 1.0)),
                "Lift" => s.lift = (s.lift + p.lift.unwrap_or(1.2)).clamp(-30.0, 40.0),
                _ => {
                    let sign = if form == "Push" { 1.0 } else { -1.0 };
                    s.velocity = Some(ctx.aim_dir * sign * p.speed.unwrap_or(3.0));
                    s.anchor = None;
                    s.body = None;
                    s.motion = None;
                }
            }
        }
        "Bind" => {
            if form == "Together" {
                s.compact = true;
            } else {
                s.anchor = Some(form);
                s.body = None;
                s.velocity = None;
                if matches!(s.motion, Some("Seek" | "Follow")) {
                    s.motion = None;
                }
                if form == "Target" {
                    let body = ctx.origin_body.or(ctx.target_body);
                    if body.is_none() {
                        return Err("Create on a movable prop to bind it");
                    }
                    s.body = body;
                }
                if form == "Self" {
                    s.offset = ctx.view_flat * 2.25;
                }
            }
        }
        "Animate" => {
            s.motion = Some(form);
            if form == "Seek" || form == "Follow" {
                s.anchor = None;
                s.body = None;
                s.velocity = None;
            }
            if form == "Orbit" {
                s.radius = p.scale.unwrap_or(1.0);
            }
            if form == "Seek" && !ctx.seek_available {
                return Err("No movable prop to seek");
            }
        }
        "Influence" => s.field = Some(form),
        "Break" => {
            if form != "Sever" {
                return Err("Cast Shatter or Dispel on its own");
            }
            s.anchor = None;
            s.body = None;
            s.motion = None;
            s.field = None;
            s.compact = false;
            s.velocity = None;
            s.spin = 0.0;
        }
        _ => return Err("Cast Reveal on its own"),
    }
    s.last = Some(form);
    Ok(())
}

/// One finished pair in a cast.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub verb: &'static str,
    pub form: &'static str,
    pub count: u32,
    pub params: Params,
}

impl Step {
    pub fn new(verb: &'static str, form: &'static str) -> Self {
        Self { verb, form, count: 2, params: Params::default() }
    }
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Fail(String),
    /// Reveal on its own: the game reports on whatever was aimed at.
    Reveal(&'static str),
    /// Dispel or Shatter on a creation.
    Remove { shatter: bool },
    /// No creation aimed at and no Create: the pairs act directly on the aimed prop or place.
    Direct,
    /// Undo stepped back past the creation's first pair.
    Undone,
    Commit { state: WeaveState, history: Vec<WeaveState>, created: bool },
}

/// Resolve a whole cast. `existing` is the aimed creation's state and edit history.
pub fn resolve(steps: &[Step], existing: Option<(&WeaveState, &[WeaveState])>, ctx: &ApplyCtx) -> Outcome {
    let Some(first) = steps.first() else { return Outcome::Fail("Choose a verb and a form".into()) };
    if first.verb == "Reveal" {
        if steps.len() != 1 {
            return Outcome::Fail("Cast Reveal on its own".into());
        }
        return Outcome::Reveal(first.form);
    }
    if steps.len() == 1 && matches!(first.form, "Dispel" | "Shatter") {
        return match existing {
            Some(_) => Outcome::Remove { shatter: first.form == "Shatter" },
            None => Outcome::Direct,
        };
    }
    if existing.is_none() && first.verb != "Create" {
        return Outcome::Direct;
    }
    let mut state = existing.map(|e| e.0.clone()).unwrap_or_default();
    let mut history: Vec<WeaveState> = existing.map(|e| e.1.to_vec()).unwrap_or_default();
    let mut undone = false;
    for step in steps {
        if step.form == "Undo" {
            let Some(prev) = history.pop() else { return Outcome::Fail("No earlier edit".into()) };
            state = prev;
            undone = true;
            continue;
        }
        let mut next = state.clone();
        if let Err(e) = apply(&mut next, step.verb, step.form, ctx, step.count, &step.params) {
            return Outcome::Fail(e.into());
        }
        history.push(std::mem::replace(&mut state, next));
    }
    if state.material.is_none() {
        if existing.is_some() && undone {
            return Outcome::Undone;
        }
        return Outcome::Fail("Start with Create or aim at a creation".into());
    }
    let keep = history.len().saturating_sub(32);
    history.drain(..keep);
    Outcome::Commit { state, history, created: existing.is_none() }
}

/// Short recipes shown in the spellbook and on the runestones.
pub const RECIPES: [(&str, &str); 6] = [
    ("Flying platform", "Create>Stone, Shape>Plane, Bind>Self; then aim down: Force>Lift"),
    ("Wandering gravity well", "Create>Light, Influence>Attract, Animate>Wander"),
    ("Rolling boulders", "Create>Stone, Transform>Grow, Divide>Duplicate (hold to count)"),
    ("Orbiting lanterns", "Create>Light, Divide>Duplicate, Animate>Orbit, Bind>Self"),
    ("Grapple", "Aim at a tree, rock or the ground: Force>Pull"),
    ("Ice bridge", "Create>Water, Shape>Line, Transform>Freeze, Transform>Grow"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> ApplyCtx {
        ApplyCtx { aim_dir: Vec3::NEG_Z, view_flat: Vec3::NEG_Z, seek_available: true, ..default_ctx() }
    }
    fn default_ctx() -> ApplyCtx {
        ApplyCtx::default()
    }
    fn commit(o: Outcome) -> (WeaveState, Vec<WeaveState>) {
        match o {
            Outcome::Commit { state, history, .. } => (state, history),
            other => panic!("expected commit, got {other:?}"),
        }
    }

    #[test]
    fn every_verb_has_forms_that_fit_the_form_ring() {
        for v in VERBS {
            let n = forms(v).len();
            assert!((3..=FORM_SLOTS.len()).contains(&n), "{v} has {n} forms");
        }
    }

    #[test]
    fn verb_directions_are_distinct_and_reveal_break_shared() {
        for flat in [false, true] {
            for i in 0..10 {
                for j in 0..10 {
                    if i != j {
                        let (a, b) = (verb_dir(i, flat).normalize(), verb_dir(j, flat).normalize());
                        assert!(a.dot(b) < 0.95, "{} vs {} too close (flat={flat})", VERBS[i], VERBS[j]);
                    }
                }
            }
        }
        // Crown and base have no depth: they belong to both rings.
        assert!(verb_dir(0, false).z.abs() < 1e-5 && verb_dir(3, false).z.abs() < 1e-5);
        // The first ring's right side swings away, the second ring's toward you.
        assert!(verb_dir(1, false).z < 0.0 && verb_dir(6, false).z > 0.0);
    }

    #[test]
    fn moving_toward_each_rune_picks_it() {
        for flat in [false, true] {
            for i in 0..10 {
                let dir = verb_dir(i, flat).normalize();
                assert_eq!(pick_verb(dir * 0.05, flat), None, "too short must not pick");
                assert_eq!(pick_verb(dir * 0.1, flat), Some(i), "{} flat={flat}", VERBS[i]);
            }
        }
        for v in VERBS {
            for (k, &slot) in FORM_SLOTS.iter().enumerate().take(forms(v).len()) {
                assert_eq!(pick_form(slot_dir(slot) * 0.1, v), Some(k), "{v} form {k}");
            }
            // Straight down is never a form.
            assert_eq!(pick_form(Vec3::NEG_Y * 0.1, v), None);
        }
    }

    #[test]
    fn platform_recipe_builds_a_self_bound_stone_slab() {
        let steps = [Step::new("Create", "Stone"), Step::new("Shape", "Plane"), Step::new("Bind", "Self")];
        let (s, h) = commit(resolve(&steps, None, &ctx()));
        assert_eq!((s.material, s.shape, s.anchor), (Some("Stone"), "Plane", Some("Self")));
        assert!(s.hard() && !s.loose_stone());
        assert_eq!(h.len(), 3);
        // Then aim at it and lift it.
        let (s2, h2) = commit(resolve(&[Step::new("Force", "Lift")], Some((&s, &h)), &ctx()));
        assert!((s2.lift - 1.2).abs() < 1e-5);
        assert_eq!(h2.len(), 4);
        // Undo the lift.
        let (s3, _) = commit(resolve(&[Step::new("Break", "Undo")], Some((&s2, &h2)), &ctx()));
        assert_eq!(s3.lift, 0.0);
    }

    #[test]
    fn adjusted_lift_can_descend() {
        let base = WeaveState { material: Some("Stone"), shape: "Plane", lift: 3.0, ..Default::default() };
        let mut step = Step::new("Force", "Lift");
        step.params.lift = Some(-2.0);
        let (s, _) = commit(resolve(&[step], Some((&base, &[])), &ctx()));
        assert!((s.lift - 1.0).abs() < 1e-5);
    }

    #[test]
    fn moving_gravity_well_recipe() {
        let steps =
            [Step::new("Create", "Light"), Step::new("Influence", "Attract"), Step::new("Animate", "Wander")];
        let (s, _) = commit(resolve(&steps, None, &ctx()));
        assert_eq!((s.field, s.motion), (Some("Attract"), Some("Wander")));
        assert!(!s.hard());
    }

    #[test]
    fn stones_are_loose_until_bound_or_animated() {
        let (s, h) = commit(resolve(&[Step::new("Create", "Stone")], None, &ctx()));
        assert!(s.loose_stone());
        let (s2, _) = commit(resolve(&[Step::new("Bind", "Ground")], Some((&s, &h)), &ctx()));
        assert!(!s2.loose_stone());
        // Force pairs bump the impulse counter so physics applies them once.
        let mut push = Step::new("Force", "Push");
        push.params.speed = Some(6.0);
        let (s3, _) = commit(resolve(&[push], Some((&s, &h)), &ctx()));
        assert_eq!(s3.impulse, s.impulse + 1);
        assert_eq!(s3.velocity, Some(Vec3::NEG_Z * 6.0));
    }

    #[test]
    fn duplicate_count_and_split_cap() {
        let mut dup = Step::new("Divide", "Duplicate");
        dup.count = 5;
        let (s, h) = commit(resolve(&[Step::new("Create", "Light"), dup], None, &ctx()));
        assert_eq!(s.copies, 5);
        assert_eq!(
            resolve(&[Step::new("Divide", "Split")], Some((&s, &h)), &ctx()),
            Outcome::Fail("Eight pieces maximum".into())
        );
    }

    #[test]
    fn reveal_and_break_rules() {
        assert_eq!(resolve(&[Step::new("Reveal", "Properties")], None, &ctx()), Outcome::Reveal("Properties"));
        assert!(matches!(
            resolve(&[Step::new("Reveal", "Memory"), Step::new("Create", "Stone")], None, &ctx()),
            Outcome::Fail(_)
        ));
        let s = WeaveState { material: Some("Fire"), ..Default::default() };
        assert_eq!(
            resolve(&[Step::new("Break", "Shatter")], Some((&s, &[])), &ctx()),
            Outcome::Remove { shatter: true }
        );
        assert_eq!(resolve(&[Step::new("Break", "Shatter")], None, &ctx()), Outcome::Direct);
        assert!(matches!(
            resolve(&[Step::new("Create", "Fire"), Step::new("Break", "Dispel")], None, &ctx()),
            Outcome::Fail(_)
        ));
        // Undo past the first pair removes the creation.
        let (s, h) = commit(resolve(&[Step::new("Create", "Fire")], None, &ctx()));
        assert_eq!(resolve(&[Step::new("Break", "Undo")], Some((&s, &h)), &ctx()), Outcome::Undone);
    }

    #[test]
    fn verbs_without_create_act_directly() {
        assert_eq!(resolve(&[Step::new("Force", "Pull")], None, &ctx()), Outcome::Direct);
        assert_eq!(
            resolve(&[Step::new("Transform", "Grow"), Step::new("Animate", "Orbit")], None, &ctx()),
            Outcome::Direct
        );
    }

    #[test]
    fn freeze_turns_water_into_walkable_ice() {
        let steps = [Step::new("Create", "Water"), Step::new("Shape", "Line"), Step::new("Transform", "Freeze")];
        let (s, _) = commit(resolve(&steps, None, &ctx()));
        assert!(s.frozen && s.hard());
        assert_eq!(s.shape, "Line");
    }

    #[test]
    fn bind_target_needs_a_prop() {
        let s = WeaveState { material: Some("Light"), ..Default::default() };
        assert!(matches!(resolve(&[Step::new("Bind", "Target")], Some((&s, &[])), &ctx()), Outcome::Fail(_)));
    }
}
