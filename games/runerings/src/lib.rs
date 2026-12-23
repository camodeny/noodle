//! Rune Rings: a radial "verb" magic system for VR, in a painted meadow.
//!
//! Hold the trigger and move your hand into a rune on two crossed rings to choose a verb, then into one of
//! its forms. Keep going to weave more verb › form pairs into one spell, release to cast. Your other hand
//! aims. See `games/runerings/README.md` for controls and recipes.

use forge::prelude::*;

pub mod cast;
pub mod direct;
pub mod fx;
pub mod player;
pub mod spell;
pub mod text;
pub mod weave;
pub mod world;

pub fn main() -> AppExit {
    let mut settings = ForgeSettings::new("Rune Rings");
    // Ground follow + platforms run on the rig every frame; 90 Hz physics matches the headset.
    settings.msaa = 4;
    let mut app = forge::app(settings);
    app.add_plugins(RuneRingsPlugin);
    forge::run(app)
}

pub struct RuneRingsPlugin;

impl Plugin for RuneRingsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Notice>()
            .add_message::<CastReleased>()
            .add_message::<DirectCast>()
            .add_plugins((
                world::WorldPlugin,
                fx::FxPlugin,
                text::TextPlugin,
                cast::CastPlugin,
                weave::WeavePlugin,
                direct::DirectPlugin,
                player::PlayerPlugin,
            ));
    }
}

/// A short message: shown above the casting hand in VR and as a toast on the desktop.
#[derive(Message, Clone, Debug)]
pub struct Notice {
    pub title: String,
    pub sub: String,
    pub color: Color,
    /// Keep it up until replaced (while weaving) instead of fading after a few seconds.
    pub sticky: bool,
}

impl Notice {
    pub fn new(title: impl Into<String>, sub: impl Into<String>, color: Color) -> Self {
        Self { title: title.into(), sub: sub.into(), color, sticky: false }
    }
}

/// What the aim ray found when a spell was released.
#[derive(Clone, Debug, Default)]
pub struct AimHit {
    pub origin: Vec3,
    pub dir: Vec3,
    pub point: Vec3,
    pub normal: Vec3,
    /// Did the ray hit anything at all?
    pub hit: bool,
    /// Movable prop (dynamic body) under the aim.
    pub body: Option<Entity>,
    /// Creation (weave root) under the aim.
    pub weave: Option<Entity>,
    /// A runestone under the aim.
    pub runestone: Option<usize>,
    /// Aimed into open sky.
    pub open_sky: bool,
}

/// A finished cast: every verb › form pair, where it was aimed, and which hand cast it.
#[derive(Message, Clone, Debug)]
pub struct CastReleased {
    pub steps: Vec<spell::Step>,
    pub aim: AimHit,
    pub side: Side,
    pub hand_pos: Vec3,
}

/// A cast with no creation involved: it acts directly on the aimed prop or place.
#[derive(Message, Clone, Debug)]
pub struct DirectCast {
    pub steps: Vec<spell::Step>,
    pub aim: AimHit,
    pub side: Side,
}

/// A movable garden prop: crates, barrels, stones. Fields and spells push these around.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Prop;

/// A standing stone that shows a recipe when you Reveal it.
#[derive(Component, Clone, Copy, Debug)]
pub struct Runestone(pub usize);

/// Something the player can stand on and grapple to (terrain, rocks, trees). Props and spell
/// bodies are excluded from ground checks.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Ground;

pub fn srgb(c: [f32; 3]) -> Color {
    Color::srgb(c[0], c[1], c[2])
}

/// Brighten a colour toward warm white, as the messages do.
pub fn pale(c: Color, k: f32) -> Color {
    let a = c.to_srgba();
    let w = Srgba::rgb(1.0, 0.95, 0.76);
    Color::srgb(a.red + (w.red - a.red) * k, a.green + (w.green - a.green) * k, a.blue + (w.blue - a.blue) * k)
}

/// Log a gameplay event. Scripted test runs grep for `rune event:`.
#[macro_export]
macro_rules! event {
    ($($t:tt)*) => { forge::bevy::log::info!("rune event: {}", format!($($t)*)) };
}
