//! The Painted Wilds: the garden world, ported from the three.js prototype (js/config.js, terrain.js, sky.js and the
//! area files). One file per area; each owns a `spawn` function (and its systems and shaders, if any).
//!
//! | File | Area | three.js source |
//! |---|---|---|
//! | `terrain.rs` | walking surface: height function, ground mesh, collider | js/terrain.js |
//! | `sky.rs` | sun, sky light, shadows, fog, painted sky dome | js/render.js, sky.js, atmosphere.js |
//! | `ornament.rs` | the shared ornament shapes (ball, post, bloom...) baked into merged meshes | js/orchard.js `ornament` |
//! | `garden.rs` | **reference area**: the training garden round the spawn point | js/vegetation.js, orchard.js cottages, glades.js gates, solids.js ledge |
//! | `props.rs` | movable props (owls, caskets, lotus crocks, chest), runestones, reset | js/bodies.js, config.js PROP_SPOTS, spellbook.js murals |
//! | `orchard.rs` | wishing trees, blossom, lantern strands, tree-house door | js/orchard.js |
//! | `glades.rs` | the four outer gardens and their causeways | js/glades.js |
//! | `wonder.rs` | floating gardens, koi, moths, walking blossoms | js/wonder.js |
//! | `spirits.rs` | lantern hares, falling petals, chimney smoke | js/spirits.js |
//! | `tide.rs` | the Moon Tide sky event | js/tide.js |
//! | `ridge.rs` | Windseed Ridge | js/ridge.js |
//!
//! Everything is built once, by [`build_world`], as soon as `models/garden.glb` has loaded. Each area's `spawn`
//! gets a [`WorldCtx`]: the shared materials, model library, textures, the ornament baker and the lantern-glow
//! collector. Areas add their own per-frame systems in their `plugin` function.

use forge::bevy::ecs::system::SystemParam;
use forge::prelude::*;
use forge::scenery::{ColorConvention, Glow, GlowMaterial, ModelLibraries, PaintMaterial, PaintTextures, SkyMaterial, models_ready, spawn_glows};

pub mod garden;
pub mod glades;
pub mod orchard;
pub mod ornament;
pub mod props;
pub mod ridge;
pub mod sky;
pub mod spirits;
pub mod terrain;
pub mod tide;
pub mod wonder;
pub mod yard;

pub use ornament::{Ornaments, Shape};
pub use props::{Home, ResetMeadow};
pub use terrain::{garden_height, height, smooth};

pub struct WorldPlugin;

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ResetMeadow>()
            .init_resource::<GardenWake>()
            .add_systems(Startup, load_world_assets)
            .add_systems(Update, wake_garden)
            .add_systems(PostStartup, place_player)
            .add_systems(Update, build_world.run_if(models_ready(GARDEN_MODELS)).run_if(not(resource_exists::<WorldBuilt>)));
        sky::plugin(app);
        props::plugin(app);
        garden::plugin(app);
        orchard::plugin(app);
        glades::plugin(app);
        wonder::plugin(app);
        spirits::plugin(app);
        tide::plugin(app);
        ridge::plugin(app);
        yard::plugin(app);
    }
}

/// Model library name of `assets/models/garden.glb` (Casket, Cottage, Guardian, Hare, Lotus, Threshold).
pub const GARDEN_MODELS: &str = "garden";

// ------------------------------------------------------------------------------------------- layout (js/config.js)

/// Where the player starts: the middle of the compass floor, facing -Z (the wishing tree).
pub const SPAWN: Vec3 = Vec3::ZERO;
/// The lantern house the chest sits on (a 3 m box you can climb onto).
pub const LEDGE: Vec2 = Vec2::new(-6.5, -9.5);
/// Practice-yard prop spots (x, z), shared with the meadow so grass keeps clear of them.
pub const DUMMY_SPOTS: [Vec2; 4] = [Vec2::new(-2.0, -5.0), Vec2::new(0.0, -6.5), Vec2::new(2.2, -5.0), Vec2::new(-4.5, -7.0)];
pub const CRATE_SPOTS: [Vec2; 5] =
    [Vec2::new(-3.5, -3.0), Vec2::new(-4.4, -3.6), Vec2::new(-3.2, -4.1), Vec2::new(4.0, -2.5), Vec2::new(4.8, -3.3)];
pub const BARREL_SPOTS: [Vec2; 2] = [Vec2::new(3.3, -4.6), Vec2::new(-1.0, -8.5)];

/// One of the four outer gardens (js/terrain.js `glades`). Its causeway runs from the common along (dx, dz).
#[derive(Clone, Copy, Debug)]
pub struct Glade {
    pub name: &'static str,
    pub angle: f32,
    pub dir: Vec2,
    pub centre: Vec2,
    pub tint: u32,
}

pub const GLADE_ANGLES: [f32; 4] = [-0.16, 1.99, std::f32::consts::PI, 4.79];
pub const GLADE_NAMES: [&str; 4] = ["Starfall Court", "Bellwood", "Buttoncap Village", "Lotus Spring"];
pub const GLADE_TINTS: [u32; 4] = [0xb4acff, 0xffd579, 0xff91b4, 0x70ffdd];

pub fn glades() -> [Glade; 4] {
    std::array::from_fn(|i| {
        let a = GLADE_ANGLES[i];
        let dir = Vec2::new(a.sin(), -a.cos());
        Glade { name: GLADE_NAMES[i], angle: a, dir, centre: dir * 46.0, tint: GLADE_TINTS[i] }
    })
}

/// Windseed Ridge trailhead (js/terrain.js `ridgeX`, `ridgeZ`).
pub const RIDGE: Vec2 = Vec2::new(39.0, -29.0);

/// js/vegetation.js `pathX`: the warm stone trail from the common to the wishing tree's door.
pub fn path_x(z: f32) -> f32 {
    4.28 * smooth(7.0, 21.0, -z) + (z * 0.69).sin() * 0.53
}

/// js/vegetation.js `onGardenPath`: on one of the four causeways.
pub fn on_garden_path(x: f32, z: f32) -> bool {
    glades().iter().any(|g| x * g.dir.x + z * g.dir.y > 9.0 && (x * g.dir.y - z * g.dir.x).abs() < 0.86)
}

/// three.js hex colour (a display value) as a Bevy colour.
pub fn hex(h: u32) -> Color {
    Color::srgb_u8((h >> 16) as u8, (h >> 8) as u8, h as u8)
}

/// A plain PBR material for gameplay objects that are not scenery (spell creations): see `weave.rs`.
pub fn paint(color: Color) -> StandardMaterial {
    StandardMaterial { base_color: color, perceptual_roughness: 0.93, reflectance: 0.12, ..default() }
}

// ------------------------------------------------------------------------------------------------ building

/// The world is built (set once by [`build_world`]).
#[derive(Resource)]
pub struct WorldBuilt;

/// Shared materials every area uses, so equal looks share one material (and batch).
#[derive(Resource, Clone)]
pub struct WorldMaterials {
    /// js/orchard.js `toon(0xffffff, 0.025)`: the ornament toon, white x vertex colour.
    pub ornament: Handle<PaintMaterial>,
    /// js/render.js `basic(0xffffff, { vertexColors })`: unlit painted models and "lit" ornaments.
    pub unlit: Handle<PaintMaterial>,
    /// The same, double-sided (bloom corollas, thin cards).
    pub unlit_double: Handle<PaintMaterial>,
    /// js/render.js lantern glow points (`dotTex`, additive, fogged).
    pub glow: Handle<GlowMaterial>,
}

fn load_world_assets(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut libs: ResMut<ModelLibraries>,
    mut paints: ResMut<Assets<PaintMaterial>>,
    mut glows: ResMut<Assets<GlowMaterial>>,
) {
    libs.load(&assets, GARDEN_MODELS, "models/garden.glb", ColorConvention::Display);
    commands.insert_resource(WorldMaterials {
        ornament: paints.add(PaintMaterial::toon(0.025)),
        unlit: paints.add(PaintMaterial::unlit()),
        unlit_double: paints.add(PaintMaterial::unlit().double_sided()),
        // js/spirits.js: lightCloud opacity 0.21 + 0.03 sin(2t).
        glow: glows.add(GlowMaterial { pulse: 0.03 / 0.21, pulse_speed: 2.0, ..default() }),
    });
}

/// Everything an area's `spawn` needs.
#[derive(SystemParam)]
pub struct WorldCtx<'w, 's> {
    pub commands: Commands<'w, 's>,
    pub assets: Res<'w, AssetServer>,
    pub meshes: ResMut<'w, Assets<Mesh>>,
    pub paints: ResMut<'w, Assets<PaintMaterial>>,
    pub skies: ResMut<'w, Assets<SkyMaterial>>,
    pub glow_materials: ResMut<'w, Assets<GlowMaterial>>,
    pub std_materials: ResMut<'w, Assets<StandardMaterial>>,
    pub textures: ResMut<'w, PaintTextures>,
    pub models: Res<'w, ModelLibraries>,
    pub mats: Res<'w, WorldMaterials>,
}

impl WorldCtx<'_, '_> {
    /// A model from `garden.glb` by name.
    pub fn model(&self, name: &str) -> Handle<Mesh> {
        self.models.mesh(GARDEN_MODELS, name).unwrap_or_else(|| panic!("garden.glb has no model {name}"))
    }
}

/// Lantern light positions every area adds to (js/orchard.js `lanternLights`), drawn as one glow field
/// (js/vegetation.js `lightCloud`: size 1.82, colour #ff873a; js/spirits.js animates its opacity at 0.21 +- 0.03).
#[derive(Default)]
pub struct LanternLights(pub Vec<Vec3>);

fn build_world(mut ctx: WorldCtx) {
    ctx.commands.insert_resource(WorldBuilt);
    let mut lights = LanternLights::default();
    terrain::spawn(&mut ctx);
    sky::spawn(&mut ctx);
    garden::spawn(&mut ctx, &mut lights);
    props::spawn(&mut ctx);
    orchard::spawn(&mut ctx, &mut lights);
    glades::spawn(&mut ctx, &mut lights);
    wonder::spawn(&mut ctx, &mut lights);
    spirits::spawn(&mut ctx);
    tide::spawn(&mut ctx);
    ridge::spawn(&mut ctx);
    yard::spawn(&mut ctx);
    let glows: Vec<Glow> = lights.0.iter().map(|p| Glow::new(*p, 1.82, hex(0xff873a), 0.21)).collect();
    let glow = ctx.mats.glow.clone();
    spawn_glows(&mut ctx.commands, &mut ctx.meshes, glow, "LanternLights", &glows);
    crate::event!("world built: {} lantern lights", glows.len());
}

/// Where the last spell landed, so scenery can answer it (js/spirits.js `wakeGarden`, `wishPoint`, `energy`):
/// hares lope toward it, Bellwood's bells swing, embers swirl, the ridge's seed heads shed. Read it in your
/// area's systems; it is set by every cast (`CastReleased`, `DirectCast`).
#[derive(Resource, Clone, Copy, Debug)]
pub struct GardenWake {
    pub point: Vec3,
    /// `Time::elapsed_secs` of the cast (negative infinity before the first).
    pub at: f32,
}

impl Default for GardenWake {
    fn default() -> Self {
        Self { point: Vec3::ZERO, at: f32::NEG_INFINITY }
    }
}

impl GardenWake {
    /// js/spirits.js `energy = max(0, 1 - wishAge / 3)`: 1 when the spell lands, 0 three seconds later.
    pub fn energy(&self, now: f32) -> f32 {
        (1.0 - (now - self.at) / 3.0).max(0.0)
    }
}

fn wake_garden(
    time: Res<Time>,
    mut wake: ResMut<GardenWake>,
    mut released: MessageReader<crate::CastReleased>,
    mut direct: MessageReader<crate::DirectCast>,
) {
    let hits = released.read().map(|c| &c.aim).chain(direct.read().map(|c| &c.aim)).filter(|a| a.hit).map(|a| a.point).last();
    if let Some(p) = hits {
        *wake = GardenWake { point: p, at: time.elapsed_secs() };
    }
}

fn place_player(mut rig: Query<&mut Transform, With<XrRig>>) {
    for mut t in &mut rig {
        t.translation = SPAWN.with_y(height(SPAWN.x, SPAWN.z));
    }
}
