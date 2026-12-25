//! Ready-made kinds of scenery: merged pieces, swaying plants, glows, motes and a painted sky.

use crate::app::Engine;
use crate::ecs::Entity;
use crate::math::*;
use crate::mesh::Mesh;
use crate::paint::SwarmCopy;
use crate::render::*;
use std::collections::BTreeMap;

/// How far each point of a plant moves in the wind.
#[derive(Clone, Copy, Debug)]
pub enum Flex {
    Rigid,
    /// With the square of its height above the root, times this. Roots stay put and tips swing.
    Height(f32),
    /// All of it alike: petals, leaves.
    Whole(f32),
}

/// Pieces that never move, merged into a few big meshes: one draw for a thousand flowers.
///
/// ```ignore
/// let mut meadow = Scenery::new(24.0);
/// for c in clumps { meadow.plant(&card, &c.at, c.color, Flex::Height(1.0), 0.0); }
/// meadow.spawn(engine, Painted::new(MeshId::NONE, grass));
/// ```
pub struct Scenery {
    chunk: f32,
    chunks: BTreeMap<(i32, i32), Mesh>,
}

impl Scenery {
    /// `chunk`: metres along the sides of the squares of ground that are merged into one mesh each, so that those out
    /// of sight can be skipped. Smaller ones waste fewer triangles but take more draws; 20 to 25 suits a walkable one.
    /// 0 puts everything in one.
    pub fn new(chunk: f32) -> Scenery {
        Scenery { chunk, chunks: BTreeMap::new() }
    }
    /// The mesh for this spot on the ground, to build something straight into it.
    pub fn at(&mut self, x: f32, z: f32) -> &mut Mesh {
        let cell = |v: f32| if self.chunk > 0.0 { (v / self.chunk).floor() as i32 } else { 0 };
        self.chunks.entry((cell(x), cell(z))).or_default()
    }
    /// Add a copy of a mesh, its colours multiplied by `tint`.
    pub fn add(&mut self, m: &Mesh, t: &Transform, tint: Vec3) {
        self.at(t.pos.x, t.pos.z).merge(m, t, tint);
    }
    /// Add something rooted at `t` that sways. `phase`: seconds of head start.
    pub fn plant(&mut self, m: &Mesh, t: &Transform, tint: Vec3, flex: Flex, phase: f32) {
        let out = self.at(t.pos.x, t.pos.z);
        let first = out.vertices.len();
        out.merge(m, t, tint);
        out.data[0].resize(first, [0.0; 4]);
        out.data[0].extend(m.vertices.iter().map(|v| {
            let f = match flex {
                Flex::Rigid => 0.0,
                Flex::Height(k) => v.pos.y * v.pos.y * t.scale.y * k,
                Flex::Whole(k) => k,
            };
            sway_data(t.pos.x, t.pos.z, f, phase)
        }));
    }
    pub fn meshes(self) -> impl Iterator<Item = Mesh> {
        self.chunks.into_values().filter(|m| !m.indices.is_empty())
    }
    /// One entity for each chunk, all like `painted` but for the mesh.
    pub fn spawn(self, engine: &mut Engine, painted: Painted) -> Vec<Entity> {
        self.meshes()
            .map(|m| {
                let mesh = engine.render.add_painted(&m);
                engine.world.spawn((Transform::default(), Painted { mesh, ..painted }))
            })
            .collect()
    }
}

/// A soft round light: a lantern's halo, a glowing window.
#[derive(Clone, Copy, Debug)]
pub struct Glow {
    pub at: Vec3,
    /// As three.js sizes points: it covers `size` times the tangent of half the view's height, in metres.
    pub size: f32,
    pub color: Vec3,
    pub opacity: f32,
}

/// How a field of glows behaves.
#[derive(Clone, Copy, Debug)]
pub struct GlowLook {
    /// Each one flickers by this much (0 to 1), in its own time.
    pub twinkle: f32,
    pub twinkle_speed: f32,
    /// All of them brighten and dim together by this much.
    pub pulse: f32,
    pub pulse_speed: f32,
    pub fog: bool,
}
impl Default for GlowLook {
    fn default() -> Self {
        GlowLook { twinkle: 0.0, twinkle_speed: 2.0, pulse: 0.0, pulse_speed: 2.0, fog: true }
    }
}

/// A speck that drifts for ever: fireflies, pollen, embers.
#[derive(Clone, Copy, Debug)]
pub struct Mote {
    pub at: Vec3,
    pub radius: f32,
    pub color: Vec3,
    pub drift: Drift,
}
#[derive(Clone, Copy, Debug)]
pub enum Drift {
    /// Around its place, `radius` out and `bob` up and down, swelling to `blink` and back.
    Orbit { radius: f32, bob: f32, blink: f32 },
    /// Up at `speed`, from the height `floor` to `ceiling` and over again, swaying sideways at up to `sway` m/s.
    Rise { speed: f32, floor: f32, ceiling: f32, sway: f32 },
}

fn around(points: impl Iterator<Item = (Vec3, f32)>) -> Option<(Vec3, Vec3)> {
    points.map(|(p, r)| (p - Vec3::splat(r), p + Vec3::splat(r))).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

impl Renderer {
    /// A field of glows in one draw. Spawn the result with a `Transform`.
    pub fn add_glows(&mut self, glows: &[Glow], look: &GlowLook) -> Painted {
        let copies: Vec<_> = glows
            .iter()
            .map(|g| {
                let phase = (g.at.x * 12.9898 + g.at.z * 78.233).sin() * 43.758;
                let c = SwarmCopy::new([g.at.x, g.at.y, g.at.z, g.size], [phase, 0.0, 0.0, 0.0]).tint(g.color);
                SwarmCopy { tint: [c.tint[0], c.tint[1], c.tint[2], g.opacity], ..c }
            })
            .collect();
        let quad = Mesh { bounds: around(glows.iter().map(|g| (g.at, g.size))), ..Mesh::quad() };
        let shape = Look { blend: Blend::Add, double_sided: true, ..Look::custom_text(include_str!("shaders/looks/glow.glsl")) };
        let look = shape.uniforms(&[[look.twinkle, look.twinkle_speed, 1.0, look.fog as u32 as f32], [look.pulse, look.pulse_speed, 0.0, 0.0]]);
        Painted::new(self.add_swarm(&quad, &copies), self.add_look(look))
    }
    /// A field of motes in one draw. Spawn the result with a `Transform`.
    pub fn add_motes(&mut self, motes: &[Mote]) -> Painted {
        let copies: Vec<_> = motes
            .iter()
            .map(|m| {
                let (size, how) = match m.drift {
                    Drift::Orbit { radius, bob, blink } => (m.radius, [radius, bob, blink, 0.0]),
                    Drift::Rise { speed, floor, ceiling, sway } => (-m.radius, [speed, floor, ceiling.max(floor + 0.001), sway]),
                };
                SwarmCopy::new([m.at.x, m.at.y, m.at.z, size], how).tint(m.color)
            })
            .collect();
        let bounds = around(motes.iter().flat_map(|m| match m.drift {
            Drift::Orbit { radius, bob, blink } => [(m.at, radius.max(bob) + m.radius.max(blink)); 2],
            Drift::Rise { floor, ceiling, sway, .. } => [floor, ceiling].map(|y| (vec3(m.at.x, y, m.at.z), sway * 7.0 + m.radius)),
        }));
        let speck = Mesh { bounds, ..Mesh::icosphere(0) };
        let look = Look { blend: Blend::Add, ..Look::custom_text(include_str!("shaders/looks/mote.glsl")) };
        Painted::new(self.add_swarm(&speck, &copies), self.add_look(look))
    }
}

/// A painted landscape for a sky: `engine.render.dome = Some(engine.render.add_look(dome.look()))`. To change it later,
/// set the look's uniforms from [`SkyDome::uniforms`].
#[derive(Clone, Copy, Debug)]
pub struct SkyDome {
    pub painting: TextureId,
    /// The painting covers half the horizon and is mirrored for the rest. How many times it fits there, and where it
    /// starts.
    pub turn_scale: f32,
    pub turn_offset: f32,
    /// Where in the painting (0 bottom, 1 top) the horizon is, and how much of it goes by in a radian of height.
    pub v_offset: f32,
    pub v_scale: f32,
    /// What it fades into above and below, and between which heights in the painting.
    pub zenith: Vec3,
    pub zenith_band: [f32; 2],
    pub below: Vec3,
    pub below_band: [f32; 2],
    pub sun_glow: Vec3,
    pub glow_strength: f32,
    pub glow_power: f32,
    pub disc_strength: f32,
    pub disc_power: f32,
    /// For events: the sky times `event_tint` plus `event_light`, mixed in by `event`.
    pub event_tint: Vec3,
    pub event_light: Vec3,
    pub event: f32,
}

impl SkyDome {
    pub fn new(painting: TextureId) -> SkyDome {
        SkyDome {
            painting,
            turn_scale: 1.0,
            turn_offset: 0.0,
            v_offset: 0.283,
            v_scale: 0.91,
            zenith: vec3(0.14, 0.426, 0.76),
            zenith_band: [0.89, 1.0],
            below: vec3(0.69, 0.79, 0.82),
            below_band: [-0.06, 0.14],
            sun_glow: vec3(1.0, 0.83, 0.55),
            glow_strength: 0.44,
            glow_power: 10.0,
            disc_strength: 1.0,
            disc_power: 380.0,
            event_tint: Vec3::ONE,
            event_light: Vec3::ZERO,
            event: 0.0,
        }
    }
    pub fn uniforms(&self) -> [[f32; 4]; 8] {
        let v = |c: Vec3, w: f32| [c.x, c.y, c.z, w];
        let (z, b) = (self.zenith_band, self.below_band);
        [
            [self.turn_scale, self.turn_offset, self.v_offset, self.v_scale],
            v(self.zenith, 0.0),
            v(self.below, 0.0),
            [z[0], z[1], b[0], b[1]],
            v(self.sun_glow, 0.0),
            [self.glow_strength, self.glow_power, self.disc_power, self.disc_strength],
            v(self.event_tint, self.event),
            v(self.event_light, 0.0),
        ]
    }
    pub fn look(&self) -> Look {
        Look::custom_text(include_str!("shaders/looks/dome.glsl")).texture(self.painting).uniforms(&self.uniforms())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plants_bend_from_their_roots() {
        let mut s = Scenery::new(10.0);
        let card = Mesh::plane(1.0, 1.0);
        s.add(&card, &Transform::at(vec3(1.0, 0.0, 1.0)), Vec3::ONE);
        s.plant(&card, &Transform::at(vec3(2.0, 0.0, 1.0)).scaled(Vec3::splat(2.0)), Vec3::ONE, Flex::Height(1.0), 0.5);
        s.plant(&card, &Transform::at(vec3(-2.0, 0.0, 1.0)), Vec3::ONE, Flex::Rigid, 0.0);
        let m: Vec<_> = s.meshes().collect();
        assert_eq!((m.len(), m[1].vertices.len(), m[1].data[0].len()), (2, 8, 8));
        assert_eq!((m[1].data[0][0], m[1].data[0][6]), ([0.0; 4], [2.0, 1.0, 0.5, 0.5]));
    }
}
