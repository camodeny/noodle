//! Triangle meshes and the built-in primitives.

use crate::math::*;
use std::f32::consts::{PI, TAU};

/// 20 bytes. Colour is stored as its square root for even precision.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Vertex {
    pub pos: Vec3,
    pub normal: [i8; 4],
    pub color: [u8; 4],
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

pub fn pack_normal(n: Vec3) -> [i8; 4] {
    [(n.x * 127.0).round() as i8, (n.y * 127.0).round() as i8, (n.z * 127.0).round() as i8, 0]
}
/// Linear colour to stored bytes.
pub fn pack_color(c: Vec3) -> [u8; 4] {
    let p = |v: f32| (v.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8;
    [p(c.x), p(c.y), p(c.z), 255]
}

impl Mesh {
    pub fn vertex(&mut self, pos: Vec3, normal: Vec3) -> u32 {
        self.vertices.push(Vertex { pos, normal: pack_normal(normal), color: [255; 4] });
        self.vertices.len() as u32 - 1
    }
    /// A grid of (rows+1) x (cols+1) points from `f(row, col)`.
    fn grid(&mut self, rows: u32, cols: u32, f: impl Fn(u32, u32) -> (Vec3, Vec3)) {
        let base = self.vertices.len() as u32;
        for r in 0..=rows {
            for c in 0..=cols {
                let (p, n) = f(r, c);
                self.vertex(p, n);
            }
        }
        for r in 0..rows {
            for c in 0..cols {
                let a = base + r * (cols + 1) + c;
                let b = a + cols + 1;
                self.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }
    pub fn unit_box() -> Mesh {
        let mut m = Mesh::default();
        for n in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z] {
            let u = if n.y.abs() > 0.5 { Vec3::X } else { Vec3::Y };
            let v = n.cross(u);
            let i = m.vertex((n - u - v) * 0.5, n);
            m.vertex((n + u - v) * 0.5, n);
            m.vertex((n + u + v) * 0.5, n);
            m.vertex((n - u + v) * 0.5, n);
            m.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
        }
        m
    }
    /// Two triangles from -1 to 1, for particles.
    pub fn quad() -> Mesh {
        let mut m = Mesh::default();
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            m.vertex(vec3(x, y, 0.0), Vec3::Z);
        }
        m.indices.extend([0, 1, 2, 0, 2, 3]);
        m
    }
    /// Radius 1; `length` stretches the middle to make a capsule.
    pub fn capsule(radius: f32, length: f32, detail: u32) -> Mesh {
        let mut m = Mesh::default();
        let rows = detail;
        let cols = detail * 2;
        m.grid(rows + 1, cols, |r, c| {
            // The equator row is doubled so the two halves can be pulled apart.
            let (r, shift) = if r <= rows / 2 { (r, 0.5) } else { (r - 1, -0.5) };
            let (st, ct) = (r as f32 / rows as f32 * PI).sin_cos();
            let (sp, cp) = (c as f32 / cols as f32 * TAU).sin_cos();
            let n = vec3(st * sp, ct, st * cp);
            (n * radius + Vec3::Y * (length * shift), n)
        });
        m
    }
    pub fn unit_sphere(detail: u32) -> Mesh {
        Mesh::capsule(1.0, 0.0, detail)
    }
    /// Radius 1, height 1.
    pub fn unit_cylinder(sides: u32) -> Mesh {
        let mut m = Mesh::default();
        let at = |c: u32| {
            let (s, k) = (c as f32 / sides as f32 * TAU).sin_cos();
            vec3(s, 0.0, k)
        };
        m.grid(1, sides, |r, c| (at(c) + Vec3::Y * (0.5 - r as f32), at(c)));
        for n in [Vec3::Y, -Vec3::Y] {
            let base = m.vertex(n * 0.5, n);
            for c in 0..=sides {
                m.vertex(at(if n.y > 0.0 { c } else { sides - c }) + n * 0.5, n);
            }
            for c in 0..sides {
                m.indices.extend([base, base + 1 + c, base + 2 + c]);
            }
        }
        m
    }
    pub fn radius(&self) -> f32 {
        self.vertices.iter().fold(0.0f32, |r, v| r.max(v.pos.len2())).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn triangles_face_outward() {
        for (name, m) in [
            ("box", Mesh::unit_box()),
            ("sphere", Mesh::unit_sphere(12)),
            ("capsule", Mesh::capsule(0.1, 0.4, 8)),
            ("cylinder", Mesh::unit_cylinder(16)),
        ] {
            for t in m.indices.chunks(3) {
                let [a, b, c] = [0, 1, 2].map(|i| m.vertices[t[i] as usize].pos);
                let n = (b - a).cross(c - a);
                if n.len() > 1e-7 {
                    assert!(n.dot(a + b + c) > 0.0, "{name} has an inside-out triangle");
                }
            }
        }
    }
}
