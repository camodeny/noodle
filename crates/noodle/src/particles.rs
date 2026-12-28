//! Particles: sparks, smoke, dust. Simulated here, drawn as camera-facing dots in a single draw call.

use crate::math::*;
use crate::mesh::pack_shade;

/// How to throw out a handful of particles.
#[derive(Clone, Copy, Debug)]
pub struct Burst {
    pub at: Vec3,
    /// Average velocity, and how far each one strays from it.
    pub velocity: Vec3,
    pub spread: f32,
    /// Start within this distance of `at`.
    pub radius: f32,
    pub size: f32,
    /// Size at the end of life, relative to the start.
    pub grow: f32,
    pub seconds: f32,
    /// Linear colour.
    pub color: Vec3,
    /// 0 adds light (sparks, magic); 1 covers what is behind (smoke, dust).
    pub opacity: f32,
    pub gravity: f32,
    pub drag: f32,
}

impl Default for Burst {
    fn default() -> Self {
        Burst {
            at: Vec3::ZERO,
            velocity: Vec3::ZERO,
            spread: 1.0,
            radius: 0.0,
            size: 0.01,
            grow: 0.0,
            seconds: 1.0,
            color: vec3(1.0, 0.5, 0.15),
            opacity: 0.0,
            gravity: 1.0,
            drag: 0.5,
        }
    }
}

/// One glowing dot, for when a [`Burst`]'s even spray won't do. It adds light, never falls, and shrinks as it ages.
#[derive(Clone, Copy, Debug)]
pub struct Spark {
    pub at: Vec3,
    pub velocity: Vec3,
    pub seconds: f32,
    /// Radius, and what is left of it at the end.
    pub size: f32,
    pub shrink_to: f32,
    pub drag: f32,
    /// A screen colour.
    pub color: Vec3,
}
impl Spark {
    pub fn new(at: Vec3, velocity: Vec3, seconds: f32, size: f32, color: Vec3) -> Spark {
        Spark { at, velocity, seconds, size, shrink_to: 0.25, drag: 0.0, color }
    }
}

#[derive(Clone, Copy)]
struct Particle {
    pos: Vec3,
    vel: Vec3,
    /// 1 at birth, 0 at death.
    life: f32,
    fade: f32,
    size: f32,
    grow: f32,
    gravity: f32,
    drag: f32,
    color: [u8; 4],
    /// A disc that keeps its brightness to the end, not a soft dot that fades.
    hard: bool,
}

/// What the GPU gets for each one: 20 bytes. A size below zero is a hard-edged disc.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Sprite {
    pub pos: Vec3,
    pub size: f32,
    pub color: [u8; 4],
}

pub struct Particles {
    live: Vec<Particle>,
    pub(crate) sprites: Vec<Sprite>,
    /// New bursts are cut short beyond this many.
    pub max: usize,
    seed: u32,
}
impl Default for Particles {
    fn default() -> Self {
        Particles { live: Vec::new(), sprites: Vec::new(), max: 20_000, seed: 0x9e37_79b9 }
    }
}

impl Particles {
    pub fn len(&self) -> usize {
        self.live.len()
    }
    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }
    pub fn clear(&mut self) {
        self.live.clear();
    }
    /// Uniform in -1..1.
    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as i32 as f32 / i32::MAX as f32
    }
    fn direction(&mut self) -> Vec3 {
        loop {
            let v = vec3(self.random(), self.random(), self.random());
            if v.len2() <= 1.0 {
                return v;
            }
        }
    }
    pub fn burst(&mut self, count: usize, b: &Burst) {
        for _ in 0..count.min(self.max.saturating_sub(self.live.len())) {
            let (off, stray) = (self.direction() * b.radius, self.direction() * b.spread);
            let seconds = b.seconds * (1.0 + self.random() * 0.3);
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
            self.live.push(Particle {
                pos: b.at + off,
                vel: b.velocity + stray,
                life: 1.0,
                fade: 1.0 / seconds.max(0.01),
                size: b.size,
                grow: b.grow,
                gravity: b.gravity,
                drag: b.drag,
                color: [byte(b.color.x), byte(b.color.y), byte(b.color.z), byte(b.opacity)],
                hard: false,
            });
        }
    }
    /// False if there are too many already.
    pub fn spark(&mut self, s: &Spark) -> bool {
        if self.live.len() >= self.max {
            return false;
        }
        self.live.push(Particle {
            pos: s.at,
            vel: s.velocity,
            life: 1.0,
            fade: 1.0 / s.seconds.max(0.01),
            size: s.size,
            grow: s.shrink_to,
            gravity: 0.0,
            drag: s.drag,
            color: pack_shade(s.color, 0.0),
            hard: true,
        });
        true
    }
    pub(crate) fn update(&mut self, dt: f32) {
        self.live.retain_mut(|p| {
            p.life -= p.fade * dt;
            p.life > 0.0
        });
        self.sprites.clear();
        self.sprites.extend(self.live.iter_mut().map(|p| {
            p.vel.y -= 9.81 * p.gravity * dt;
            p.vel *= 1.0 / (1.0 + p.drag * dt);
            p.pos += p.vel * dt;
            // Colours are premultiplied, so fading out is just scaling them.
            let f = if p.hard { 256 } else { (p.life * 512.0).min(256.0) as u32 };
            let size = p.size * (p.grow + (1.0 - p.grow) * p.life);
            Sprite {
                pos: p.pos,
                size: if p.hard { -size } else { size },
                color: p.color.map(|c| (c as u32 * f >> 8) as u8),
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bursts_live_and_die() {
        let mut p = Particles { max: 150, ..Default::default() };
        p.burst(100, &Burst::default());
        p.burst(100, &Burst::default());
        assert_eq!(p.len(), 150);
        p.update(0.1);
        assert!(p.sprites.len() == 150 && p.sprites.iter().all(|s| s.pos.len() < 1.0));
        (0..20).for_each(|_| p.update(0.1));
        assert!(p.is_empty() && p.sprites.is_empty());
        assert!(p.spark(&Spark::new(Vec3::ZERO, Vec3::X, 1.0, 0.02, Vec3::ONE)));
        p.update(0.5);
        assert!((p.sprites[0].size + 0.02 * 0.625).abs() < 1e-4 && p.sprites[0].color == [255, 255, 255, 0]);
    }
}
