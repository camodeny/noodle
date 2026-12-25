//! Triangle meshes and the built-in primitives.

use crate::math::*;
use std::f32::consts::{PI, TAU};

/// 20 bytes. Colour is the shade as you'd pick it on a screen, which painted looks use directly. The lit [`Material`]
/// squares it, which is close enough to linear light.
///
/// [`Material`]: crate::render::Material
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
    /// Texture coordinates, one for each vertex or none at all. (0, 0) is the picture's top left corner.
    pub uv: Vec<[f32; 2]>,
    /// Up to three more numbers-by-four for each vertex: `aData0..2` in a look's shader. Sway uses the first.
    pub data: [Vec<[f32; 4]>; 3],
    /// Say so (lowest and highest corner) if a shader moves this mesh beyond where its vertices are, or it gets culled
    /// too early. [`Mesh::EVERYWHERE`] is never culled.
    pub bounds: Option<(Vec3, Vec3)>,
}

pub fn pack_normal(n: Vec3) -> [i8; 4] {
    [(n.x * 127.0).round() as i8, (n.y * 127.0).round() as i8, (n.z * 127.0).round() as i8, 0]
}
/// Linear colour to stored bytes.
pub fn pack_color(c: Vec3) -> [u8; 4] {
    let p = |v: f32| (v.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8;
    [p(c.x), p(c.y), p(c.z), 255]
}

/// A shade as picked on a screen, 0 to 1, to bytes.
pub fn pack_shade(c: Vec3, alpha: f32) -> [u8; 4] {
    [c.x, c.y, c.z, alpha].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

impl Mesh {
    pub const EVERYWHERE: Option<(Vec3, Vec3)> = Some((Vec3::splat(-1e6), Vec3::splat(1e6)));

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
    /// A `width` by `height` rectangle facing +Z, with the whole picture on it.
    pub fn plane(width: f32, height: f32) -> Mesh {
        let mut m = Mesh::default();
        for (x, y) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            m.vertex(vec3(x * width, y * height, 0.0), Vec3::Z);
            m.uv.push([x + 0.5, 0.5 - y]);
        }
        m.indices.extend([0, 1, 2, 0, 2, 3]);
        m
    }
    /// A ring in the XY plane, `tube` thick.
    pub fn torus(radius: f32, tube: f32, sides: u32, segments: u32) -> Mesh {
        let mut m = Mesh::default();
        m.grid(segments, sides, |r, c| {
            let (sr, cr) = (r as f32 / segments as f32 * TAU).sin_cos();
            let (sc, cc) = (c as f32 / sides as f32 * TAU).sin_cos();
            let out = vec3(cr, sr, 0.0);
            let n = out * cc + Vec3::Z * sc;
            (out * radius + n * tube, n)
        });
        m
    }
    /// A ball of near-equal triangles, radius 1: 20, 80, 320.. of them.
    pub fn icosphere(detail: u32) -> Mesh {
        let g = (1.0 + 5.0f32.sqrt()) / 2.0;
        let mut p: Vec<Vec3> = Vec::new();
        for (a, b) in [(-1.0, g), (1.0, g), (-1.0, -g), (1.0, -g)] {
            p.extend([vec3(a, b, 0.0), vec3(0.0, a, b), vec3(b, 0.0, a)]);
        }
        // Corners are neighbours when they are 2 apart; each trio of neighbours is a face.
        let near = |a: usize, b: usize| (p[a] - p[b]).len2() < 4.5;
        let mut faces = Vec::new();
        for a in 0..12 {
            for b in a + 1..12 {
                for c in b + 1..12 {
                    if near(a, b) && near(b, c) && near(a, c) {
                        let out = (p[b] - p[a]).cross(p[c] - p[a]).dot(p[a]) > 0.0;
                        faces.push(if out { [p[a], p[b], p[c]] } else { [p[a], p[c], p[b]] }.map(Vec3::normalize));
                    }
                }
            }
        }
        for _ in 0..detail {
            faces = faces.iter().flat_map(|&[a, b, c]| {
                let [ab, bc, ca] = [a + b, b + c, c + a].map(Vec3::normalize);
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            }).collect();
        }
        let mut m = Mesh::default();
        for v in faces.into_iter().flatten() {
            let old = m.vertices.iter().position(|o| (o.pos - v).len2() < 1e-8);
            let i = old.map_or_else(|| m.vertex(v, v), |i| i as u32);
            m.indices.push(i);
        }
        m
    }
    /// Every triangle with corners and a normal of its own.
    pub fn flat_shaded(&self) -> Mesh {
        let pick = |i: &u32| self.vertices[*i as usize];
        let mut out = Mesh { indices: (0..self.indices.len() as u32).collect(), bounds: self.bounds, ..Default::default() };
        out.vertices = self.indices.iter().map(pick).collect();
        for t in out.vertices.chunks_exact_mut(3) {
            let n = pack_normal((t[1].pos - t[0].pos).cross(t[2].pos - t[0].pos).normalize());
            t.iter_mut().for_each(|v| v.normal = n);
        }
        if !self.uv.is_empty() {
            out.uv = self.indices.iter().map(|i| self.uv[*i as usize]).collect();
        }
        for (o, d) in out.data.iter_mut().zip(&self.data).filter(|(_, d)| !d.is_empty()) {
            *o = self.indices.iter().map(|i| d[*i as usize]).collect();
        }
        out
    }
    /// Normals worked out from the triangles, smooth across every vertex they share.
    pub fn smooth_shaded(mut self) -> Mesh {
        let mut sum = vec![Vec3::ZERO; self.vertices.len()];
        for t in self.indices.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| self.vertices[t[i] as usize].pos);
            t.iter().for_each(|i| sum[*i as usize] += (b - a).cross(c - a));
        }
        self.vertices.iter_mut().zip(sum).for_each(|(v, n)| v.normal = pack_normal(n.normalize()));
        self
    }
    /// Multiply every vertex colour.
    pub fn tinted(mut self, tint: Vec3) -> Mesh {
        self.vertices.iter_mut().for_each(|v| v.color = tint_shade(v.color, tint));
        self
    }
    /// Add a copy of `m`, placed by `t`, its colours multiplied by `tint`.
    pub fn merge(&mut self, m: &Mesh, t: &Transform, tint: Vec3) {
        let r = Mat3::from_quat(t.rot);
        self.merge_axes(m, t.pos, [r.x * t.scale.x, r.y * t.scale.y, r.z * t.scale.z], tint);
    }
    /// The same, for any matrix: where the X, Y and Z axes end up.
    pub(crate) fn merge_axes(&mut self, m: &Mesh, pos: Vec3, [x, y, z]: [Vec3; 3], tint: Vec3) {
        let (base, n) = (self.vertices.len(), m.vertices.len());
        // Normals follow the inverse transpose, which these are up to a factor.
        let (nx, ny, nz) = (y.cross(z), z.cross(x), x.cross(y));
        let mirrored = x.dot(nx) < 0.0;
        let side = if mirrored { -1.0 } else { 1.0 };
        self.vertices.extend(m.vertices.iter().map(|v| {
            let d = v.normal.map(|n| n as f32 * side);
            Vertex {
                pos: pos + x * v.pos.x + y * v.pos.y + z * v.pos.z,
                normal: pack_normal((nx * d[0] + ny * d[1] + nz * d[2]).normalize()),
                color: tint_shade(v.color, tint),
            }
        }));
        let at = |i: u32| i + base as u32;
        self.indices.extend(m.indices.chunks_exact(3).flat_map(|t| if mirrored { [at(t[0]), at(t[2]), at(t[1])] } else { [at(t[0]), at(t[1]), at(t[2])] }));
        fn join<const N: usize>(mine: &mut Vec<[f32; N]>, theirs: &[[f32; N]], base: usize, n: usize) {
            if !mine.is_empty() || !theirs.is_empty() {
                mine.resize(base, [0.0; N]);
                mine.extend_from_slice(theirs);
                mine.resize(base + n, [0.0; N]);
            }
        }
        join(&mut self.uv, &m.uv, base, n);
        for (mine, theirs) in self.data.iter_mut().zip(&m.data) {
            join(mine, theirs, base, n);
        }
    }
    /// The lowest and highest corner of the box around it.
    pub fn extent(&self) -> (Vec3, Vec3) {
        self.bounds.unwrap_or_else(|| {
            let far = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            let (lo, hi) = self.vertices.iter().fold(far, |(l, h), v| (l.min(v.pos), h.max(v.pos)));
            if self.vertices.is_empty() { (Vec3::ZERO, Vec3::ZERO) } else { (lo, hi) }
        })
    }
    pub fn radius(&self) -> f32 {
        self.vertices.iter().fold(0.0f32, |r, v| r.max(v.pos.len2())).sqrt()
    }
}

fn tint_shade(c: [u8; 4], tint: Vec3) -> [u8; 4] {
    let k = |c: u8, t: f32| (c as f32 * t).round().clamp(0.0, 255.0) as u8;
    [k(c[0], tint.x), k(c[1], tint.y), k(c[2], tint.z), c[3]]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merging_places_turns_and_pads() {
        let mut m = Mesh::default();
        m.merge(&Mesh::unit_box(), &Transform::at(vec3(5.0, 0.0, 0.0)), vec3(1.0, 0.5, 0.0));
        m.merge(&Mesh::plane(1.0, 1.0), &Transform::default().scaled(vec3(-1.0, 2.0, 1.0)), Vec3::ONE);
        assert_eq!((m.vertices.len(), m.uv.len(), m.data[0].len()), (28, 28, 0));
        assert_eq!(m.extent(), (vec3(-0.5, -1.0, -0.5), vec3(5.5, 1.0, 0.5)));
        assert_eq!(m.vertices[0].color, [255, 128, 0, 255]);
        // Mirrored, but still facing +Z.
        let [a, b, c] = [36, 37, 38].map(|i| m.vertices[m.indices[i] as usize].pos);
        assert!((b - a).cross(c - a).z > 0.0 && m.vertices[27].normal[2] == 127);
    }
    #[test]
    fn icosphere_faces() {
        let m = Mesh::icosphere(1);
        assert_eq!((m.vertices.len(), m.indices.len()), (42, 240));
    }
    #[test]
    fn triangles_face_outward() {
        for (name, m) in [
            ("box", Mesh::unit_box()),
            ("sphere", Mesh::unit_sphere(12)),
            ("capsule", Mesh::capsule(0.1, 0.4, 8)),
            ("cylinder", Mesh::unit_cylinder(16)),
            ("icosphere", Mesh::icosphere(1)),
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
