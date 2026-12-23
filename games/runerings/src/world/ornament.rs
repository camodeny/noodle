//! Ornaments: the prototype's small repeated scenery pieces (js/orchard.js `gardenForms` + `ornament()`): path
//! stones, flower stems and corollas, lantern parts, fence rails, window frames, gems. three.js drew each shape as
//! one `InstancedMesh` across the whole world. Here an area queues its ornaments into an [`Ornaments`] and bakes
//! them into a few merged meshes (one per look, optionally per ground chunk), so a thousand flowers are one draw.
//!
//! The shapes are generated exactly as three.js r128 built them (same segment counts, normals and winding), so
//! sizes and rotations port unchanged: `ornament("ball", tint, x, y, z, w, h, d, rx, ry, rz, lit)` becomes
//! `o.add(Shape::Ball, tint, vec3(x, y, z), vec3(w, h, d), vec3(rx, ry, rz), lit)` (rotation order YXZ, as there).

use super::{WorldCtx, hex};
use forge::bevy::asset::RenderAssetUsages;
use forge::bevy::light::{NotShadowCaster, NotShadowReceiver};
use forge::bevy::mesh::{Indices, PrimitiveTopology};
use forge::prelude::*;
use forge::scenery::{MergePart, PaintMaterial, merge_meshes};
use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Shape {
    /// Open three-sided cylinder (flower stems).
    Stem,
    /// Sphere 10x7 (blossom tufts; painted with a texture by the orchard).
    Tuft,
    /// Sphere 12x8.
    Ball,
    /// Sphere 8x5 (stepping stones).
    Pearl,
    /// Cone frustum, top radius 0.38, 12 sides.
    Cap,
    /// Scalloped flower corolla with a golden centre (vertex coloured).
    Bloom,
    /// Cylinder, 10 sides.
    Post,
    /// Unit box.
    Brick,
    /// Torus, tube 0.065, 6 x 32.
    Loop,
    /// Octahedron.
    Gem,
}

/// Which merged mesh an ornament goes into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Look {
    /// `toon(0xffffff, 0.025)`, receives shadows.
    Toon,
    /// `basic(0xffffff)`: glowing ("lit") ornaments.
    Unlit,
    /// Corollas: unlit, vertex coloured, double sided.
    Bloom,
    /// Blossom tufts: unlit, textured by the area, cast shadows.
    Tuft,
}

/// Ornaments queued for baking.
#[derive(Default)]
pub struct Ornaments {
    /// Side of the ground chunks the bake splits into (one mesh per look per chunk), or 0 for one mesh per look.
    pub chunk: f32,
    items: BTreeMap<(Look, i32, i32), Vec<(Shape, Transform, Color)>>,
}

impl Ornaments {
    /// `chunk`: metres per baked mesh side (0 = everything in one mesh per look). Small areas: 0. Ornaments
    /// spread over the whole world (orchard lanterns): 30-40 m so unseen chunks are culled.
    pub fn new(chunk: f32) -> Self {
        Self { chunk, items: BTreeMap::new() }
    }

    /// js/orchard.js `ornament(shape, tint, x, y, z, w, h, d, rx, ry, rz, lit)`.
    pub fn add(&mut self, shape: Shape, tint: u32, pos: Vec3, size: Vec3, rot: Vec3, lit: bool) {
        self.add_color(shape, hex(tint), pos, size, rot, lit);
    }

    pub fn add_color(&mut self, shape: Shape, color: Color, pos: Vec3, size: Vec3, rot: Vec3, lit: bool) {
        let look = match shape {
            Shape::Bloom => Look::Bloom,
            Shape::Tuft => Look::Tuft,
            _ if lit => Look::Unlit,
            _ => Look::Toon,
        };
        let t = Transform { translation: pos, rotation: Quat::from_euler(EulerRot::YXZ, rot.y, rot.x, rot.z), scale: size };
        let key = if self.chunk > 0.0 {
            ((pos.x / self.chunk).floor() as i32, (pos.z / self.chunk).floor() as i32)
        } else {
            (0, 0)
        };
        self.items.entry((look, key.0, key.1)).or_default().push((shape, t, color));
    }

    pub fn len(&self) -> usize {
        self.items.values().map(Vec::len).sum()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bake and spawn. `tuft_material` paints tufts (only the orchard has any). Returns the spawned entities.
    pub fn bake(self, ctx: &mut WorldCtx, name: &str, tuft_material: Option<Handle<PaintMaterial>>) -> Vec<Entity> {
        let shapes = shapes();
        let mut out = Vec::new();
        for ((look, ..), list) in self.items {
            let parts: Vec<MergePart> = list.iter().map(|(s, t, c)| MergePart::new(&shapes[*s as usize], *t, *c)).collect();
            let mesh = ctx.meshes.add(merge_meshes(&parts));
            let mat = match look {
                Look::Toon => ctx.mats.ornament.clone(),
                Look::Unlit => ctx.mats.unlit.clone(),
                Look::Bloom => ctx.mats.unlit_double.clone(),
                Look::Tuft => tuft_material.clone().expect("tuft ornaments need a tuft material"),
            };
            let mut e = ctx.commands.spawn((Name::new(format!("{name} {look:?}")), Mesh3d(mesh), MeshMaterial3d(mat)));
            if look != Look::Tuft {
                e.insert(NotShadowCaster);
            }
            if look != Look::Toon {
                e.insert(NotShadowReceiver);
            }
            out.push(e.id());
        }
        out
    }
}

/// The shapes, indexed by `Shape as usize`.
pub fn shapes() -> &'static [Mesh] {
    static SHAPES: OnceLock<Vec<Mesh>> = OnceLock::new();
    SHAPES.get_or_init(|| {
        vec![
            cylinder(1.0, 1.0, 1.0, 3, true),
            sphere(10, 7),
            sphere(12, 8),
            sphere(8, 5),
            cylinder(0.38, 1.0, 1.0, 12, false),
            bloom(),
            cylinder(1.0, 1.0, 1.0, 10, false),
            Cuboid::new(1.0, 1.0, 1.0).mesh().build(),
            torus(1.0, 0.065, 6, 32),
            octahedron(),
        ]
    })
}

fn mesh(pos: Vec<[f32; 3]>, nor: Vec<[f32; 3]>, uv: Option<Vec<[f32; 2]>>, idx: Vec<u32>) -> Mesh {
    let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_indices(Indices::U32(idx));
    if let Some(uv) = uv {
        m.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
    }
    m
}

/// three.js `SphereGeometry(1, w, h)`. UVs use Bevy's convention (v = 0 at the top row of the image).
pub fn sphere(w: u32, h: u32) -> Mesh {
    let (mut pos, mut uv, mut idx) = (vec![], vec![], vec![]);
    for iy in 0..=h {
        let v = iy as f32 / h as f32;
        for ix in 0..=w {
            let u = ix as f32 / w as f32;
            let p = [-(u * TAU).cos() * (v * PI).sin(), (v * PI).cos(), (u * TAU).sin() * (v * PI).sin()];
            pos.push(p);
            uv.push([u, v]);
        }
    }
    let at = |ix: u32, iy: u32| iy * (w + 1) + ix;
    for iy in 0..h {
        for ix in 0..w {
            let (a, b, c, d) = (at(ix + 1, iy), at(ix, iy), at(ix, iy + 1), at(ix + 1, iy + 1));
            if iy != 0 {
                idx.extend_from_slice(&[a, b, d]);
            }
            if iy != h - 1 {
                idx.extend_from_slice(&[b, c, d]);
            }
        }
    }
    let nor = pos.clone();
    mesh(pos, nor, Some(uv), idx)
}

/// three.js `CylinderGeometry(top, bottom, height, radial, 1, open)`.
pub fn cylinder(top: f32, bottom: f32, height: f32, radial: u32, open: bool) -> Mesh {
    let (mut pos, mut nor, mut idx) = (vec![], vec![], vec![]);
    let slope = (bottom - top) / height;
    let half = height / 2.0;
    for y in 0..=1u32 {
        let v = y as f32;
        let r = v * (bottom - top) + top;
        for x in 0..=radial {
            let th = x as f32 / radial as f32 * TAU;
            let (s, c) = th.sin_cos();
            pos.push([r * s, -v * height + half, r * c]);
            nor.push(Vec3::new(s, slope, c).normalize().to_array());
        }
    }
    for x in 0..radial {
        let (a, b, c, d) = (x, radial + 1 + x, radial + 2 + x, x + 1);
        idx.extend_from_slice(&[a, b, d, b, c, d]);
    }
    if !open {
        for top_cap in [true, false] {
            let r = if top_cap { top } else { bottom };
            if r <= 0.0 {
                continue;
            }
            let sign = if top_cap { 1.0 } else { -1.0 };
            let centre_start = pos.len() as u32;
            for _ in 0..radial {
                pos.push([0.0, half * sign, 0.0]);
                nor.push([0.0, sign, 0.0]);
            }
            let ring_start = pos.len() as u32;
            for x in 0..=radial {
                let th = x as f32 / radial as f32 * TAU;
                pos.push([r * th.sin(), half * sign, r * th.cos()]);
                nor.push([0.0, sign, 0.0]);
            }
            for x in 0..radial {
                let c = centre_start + x;
                let i = ring_start + x;
                if top_cap {
                    idx.extend_from_slice(&[i, i + 1, c]);
                } else {
                    idx.extend_from_slice(&[i + 1, i, c]);
                }
            }
        }
    }
    mesh(pos, nor, None, idx)
}

/// three.js `TorusGeometry(radius, tube, radial, tubular)` (in the XY plane).
pub fn torus(radius: f32, tube: f32, radial: u32, tubular: u32) -> Mesh {
    let (mut pos, mut nor, mut idx) = (vec![], vec![], vec![]);
    for j in 0..=radial {
        for i in 0..=tubular {
            let u = i as f32 / tubular as f32 * TAU;
            let v = j as f32 / radial as f32 * TAU;
            let p = Vec3::new((radius + tube * v.cos()) * u.cos(), (radius + tube * v.cos()) * u.sin(), tube * v.sin());
            pos.push(p.to_array());
            nor.push((p - Vec3::new(radius * u.cos(), radius * u.sin(), 0.0)).normalize().to_array());
        }
    }
    for j in 1..=radial {
        for i in 1..=tubular {
            let a = (tubular + 1) * j + i - 1;
            let b = (tubular + 1) * (j - 1) + i - 1;
            let c = (tubular + 1) * (j - 1) + i;
            let d = (tubular + 1) * j + i;
            idx.extend_from_slice(&[a, b, d, b, c, d]);
        }
    }
    mesh(pos, nor, None, idx)
}

/// three.js `OctahedronGeometry(1)`: flat-shaded faces.
pub fn octahedron() -> Mesh {
    let v = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0f32]];
    let faces = [[0, 2, 4], [0, 4, 3], [0, 3, 5], [0, 5, 2], [1, 2, 5], [1, 5, 3], [1, 3, 4], [1, 4, 2]];
    let (mut pos, mut nor) = (vec![], vec![]);
    for f in faces {
        let [a, b, c] = f.map(|i| Vec3::from_array(v[i]));
        let n = (b - a).cross(c - a).normalize();
        for p in [a, b, c] {
            pos.push(p.to_array());
            nor.push(n.to_array());
        }
    }
    let idx = (0..pos.len() as u32).collect();
    mesh(pos, nor, None, idx)
}

/// js/orchard.js `gardenForms.bloom`: a scalloped corolla cupped round a golden pollen centre. Vertex colours are
/// display values in the prototype (converted to linear here).
pub fn bloom() -> Mesh {
    let lin = |r: f32, g: f32, b: f32| Color::srgb(r, g, b).to_linear().to_f32_array();
    let mut pos = vec![[0.0, 0.38, 0.0]];
    let mut col = vec![lin(1.0, 0.64, 0.16)];
    let mut idx = vec![];
    for i in 0..20u32 {
        let a = i as f32 * PI / 10.0;
        let r = if i % 4 == 0 { 0.48 } else if i % 2 == 1 { 0.86 } else { 1.0 };
        let (x, z) = (a.sin(), a.cos());
        let j = 1 + i * 2;
        let k = 1 + ((i + 1) % 20) * 2;
        pos.push([0.32 * x, 0.19, 0.32 * z]);
        pos.push([r * x, r * 0.64 - 0.15, r * z]);
        col.push(lin(0.72, 0.43, 0.18));
        col.push(lin(1.0, 0.98, 0.93));
        idx.extend_from_slice(&[0, j, k, j, j + 1, k, k, j + 1, k + 1]);
    }
    let nor = vec![[0.0, 1.0, 0.0]; pos.len()];
    let mut m = mesh(pos, nor, None, idx);
    m.insert_attribute(Mesh::ATTRIBUTE_COLOR, col);
    m
}
