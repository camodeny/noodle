//! Sparks, bursts and glows. Sparks are tiny additive glows that drift, slow and shrink. They are Forge's
//! batched sparks (`forge::particles`): a `Burst` just decides where each spark goes.

use forge::prelude::*;
use std::cell::Cell;
use std::collections::HashMap;

pub struct FxPlugin;

impl Plugin for FxPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Burst>()
            .add_systems(Startup, setup)
            .add_systems(Update, spawn_bursts);
    }
}

/// Spawn `count` sparks at `pos`.
#[derive(Message, Clone, Copy, Debug)]
pub struct Burst {
    pub pos: Vec3,
    pub color: Color,
    pub count: u32,
    pub speed: f32,
    pub life: f32,
    pub size: f32,
    /// Upward bias added to every spark (m/s).
    pub rise: f32,
    /// Spread the spawn points over a sphere of this radius.
    pub radius: f32,
    /// Spawn on the sphere of `radius` and fly toward the centre (a gravity well's pull).
    pub inward: bool,
}

impl Burst {
    pub fn new(pos: Vec3, color: Color, count: u32) -> Self {
        Self { pos, color, count, speed: 1.2, life: 0.7, size: 0.018, rise: 0.2, radius: 0.0, inward: false }
    }
    pub fn speed(mut self, s: f32) -> Self {
        self.speed = s;
        self
    }
    pub fn life(mut self, l: f32) -> Self {
        self.life = l;
        self
    }
    pub fn size(mut self, s: f32) -> Self {
        self.size = s;
        self
    }
    pub fn rise(mut self, r: f32) -> Self {
        self.rise = r;
        self
    }
    pub fn radius(mut self, r: f32) -> Self {
        self.radius = r;
        self
    }
    pub fn inward(mut self) -> Self {
        self.inward = true;
        self
    }
}

#[derive(Resource)]
pub struct FxAssets {
    pub mesh: Handle<Mesh>,
    mats: HashMap<u32, Handle<StandardMaterial>>,
}

impl FxAssets {
    /// A glowing additive material for `color`, cached.
    pub fn glow(&mut self, materials: &mut Assets<StandardMaterial>, color: Color, strength: f32) -> Handle<StandardMaterial> {
        let c = color.to_srgba();
        let key = ((c.red * 31.0) as u32) << 15
            | ((c.green * 31.0) as u32) << 10
            | ((c.blue * 31.0) as u32) << 5
            | (strength * 4.0).min(31.0) as u32;
        self.mats
            .entry(key)
            .or_insert_with(|| materials.add(glow_material(color, strength)))
            .clone()
    }
}

pub fn glow_material(color: Color, strength: f32) -> StandardMaterial {
    let lin = color.to_linear();
    StandardMaterial {
        base_color: color,
        emissive: LinearRgba::rgb(lin.red * strength, lin.green * strength, lin.blue * strength),
        unlit: true,
        alpha_mode: AlphaMode::Add,
        fog_enabled: false,
        ..default()
    }
}

fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    commands.insert_resource(FxAssets {
        mesh: meshes.add(Sphere::new(1.0).mesh().ico(1).unwrap()),
        mats: HashMap::new(),
    });
}

/// Sparks slow by this rate (1/s) unless they're being pulled inward.
const DRAG: f32 = 2.2;

fn spawn_bursts(mut bursts: MessageReader<Burst>, mut sparks: ResMut<Sparks>) {
    for b in bursts.read() {
        for _ in 0..b.count {
            if sparks.live() >= MAX_SPARKS {
                return;
            }
            let dir = rand_unit();
            let life = b.life * rand_range(0.6, 1.3);
            let size = b.size * rand_range(0.6, 1.4);
            let (start, vel) = if b.inward {
                (b.pos + dir * b.radius, -dir * b.radius / life * 1.1 + dir.cross(Vec3::Y) * b.speed)
            } else {
                (b.pos + rand_unit() * b.radius * rand01().sqrt(), dir * b.speed * rand_range(0.3, 1.0) + Vec3::Y * b.rise)
            };
            let drag = if b.inward { 0.0 } else { DRAG };
            sparks.emit(Spark { drag, ..Spark::new(start, vel, life, size, b.color) });
        }
    }
}

// Tiny deterministic RNG (xorshift) so the meadow looks the same every run.
thread_local! {
    static SEED: Cell<u64> = const { Cell::new(0x9E37_79B9_7F4A_7C15) };
}

pub fn rand01() -> f32 {
    SEED.with(|s| {
        let mut x = s.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.set(x);
        (x >> 40) as f32 / (1u64 << 24) as f32
    })
}

pub fn rand_range(a: f32, b: f32) -> f32 {
    a + (b - a) * rand01()
}

pub fn rand_unit() -> Vec3 {
    loop {
        let v = Vec3::new(rand_range(-1.0, 1.0), rand_range(-1.0, 1.0), rand_range(-1.0, 1.0));
        let l = v.length_squared();
        if l > 1e-4 && l <= 1.0 {
            return v / l.sqrt();
        }
    }
}

/// Stateless hash noise in 0..1 for (x, z) integer-ish coordinates.
pub fn hash2(x: f32, z: f32) -> f32 {
    let h = (x * 127.1 + z * 311.7).sin() * 43_758.547;
    h - h.floor()
}
