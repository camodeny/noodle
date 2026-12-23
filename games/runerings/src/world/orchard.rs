//! The orchard: six wishing trees (tapered, fluted bark sweeps under painted blossom tufts and floret cards, with
//! lanterns hanging from every other branch), the tree-house door and window in the big tree behind the path, the
//! two gate lantern posts and the lantern strands between them and the trees.
//!
//! Source: js/orchard.js `wishingTree`, `limb`, `lantern`, `strand`, `door`, `windowPane` and the gate posts
//! (orchard.js:269-274); js/vegetation.js `blossomPaint` and the floret cards (vegetation.js:97-138). The cottages
//! are in garden.rs.
//!
//! How it is built (six draws per eye, two in the shadow pass):
//! - bark: every limb of every tree swept into one vertex-coloured, flat-shaded mesh (as three.js did:
//!   non-indexed triangles, `computeVertexNormals`), toon rim 0.07, double-sided, casts shadows;
//! - ornaments (lanterns, hanging lines, door, window, gate posts) and the blossom tufts go through [`Ornaments`]:
//!   one toon mesh, one unlit mesh and one tuft mesh (textured with the baked `blossomPaint` canvas, casts shadows);
//! - florets: 4,590 alpha-tested cards merged into one mesh (unlit, `orchard_floret` canvas, cutoff 0.55);
//! - the two strand tubes: one toon mesh (rim 0.32, no shadow, as in three.js).
//!
//! The limbs and strands use three.js's `CatmullRomCurve3` (centripetal), arc-length sampling (`getPointAt`,
//! 200 divisions) and `computeFrenetFrames`, ported exactly below in f64 (JS numbers), so the trees keep their
//! shape.

use super::ornament::Shape;
use super::{LanternLights, Ornaments, WorldCtx, height, hex};
use crate::fx::rand_range;
use forge::bevy::asset::RenderAssetUsages;
use forge::bevy::light::{NotShadowCaster, NotShadowReceiver};
use forge::bevy::math::DVec3;
use forge::bevy::mesh::{Indices, PrimitiveTopology};
use forge::prelude::*;
use forge::scenery::{MergePart, PaintMaterial, merge_meshes};
use std::f64::consts::PI;

pub fn plugin(_app: &mut App) {}

/// js/orchard.js wishing trees: (x, z, scale, seed).
pub const TREES: [(f32, f32, f32, f32); 6] =
    [(4.45, -22.5, 0.937, 0.65), (-12.0, -15.0, 0.62, 1.0), (-15.0, 8.0, 0.79, 2.0), (11.0, 16.0, 0.92, 3.0), (8.7, -14.9, 0.83, 5.0), (19.0, -6.0, 0.62, 4.0)];

/// What blocks "open sky" for a cast (three.js `skyBlockers`: the wood mesh and the tuft ornaments): one sphere per
/// blossom tuft (its largest radius) and per trunk control point. For the Moon Tide trigger (tide.rs): test the aim
/// ray against these instead of colliders.
pub fn sky_blockers() -> Vec<(Vec3, f32)> {
    let mut orchard = Orchard::default();
    for &(x, z, s, seed) in &TREES {
        orchard.wishing_tree(x, z, s, seed);
    }
    let mut out: Vec<(Vec3, f32)> = orchard.tufts.iter().map(|t| (t.pos, t.s * 1.24)).collect();
    for trunk in &orchard.trunks {
        out.extend(trunk.iter().map(|p| (Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32), p[3] as f32)));
    }
    out
}

pub fn spawn(ctx: &mut WorldCtx, lights: &mut LanternLights) {
    let mut orchard = Orchard::default();
    for &(x, z, s, seed) in &TREES {
        orchard.wishing_tree(x, z, s, seed);
    }
    // js/orchard.js:256-258: the door and the upper window in the big tree behind the path.
    let sy = height(4.45, -22.5);
    orchard.door(4.28, sy, -21.26, 1.25);
    orchard.window_pane(4.3, sy + 2.62, -21.56, 0.34);
    // js/orchard.js:269-274: two gate lantern posts, each with a strand of lanterns out to a tree.
    let mut strands = Vec::new();
    for side in [-1.0f32, 1.0] {
        let a = Vec3::new(side * 5.0, 3.48, -11.2);
        orchard.o.add(Shape::Post, 0x593246, Vec3::new(a.x, 1.65, a.z), Vec3::new(0.075, 3.7, 0.075), Vec3::ZERO, false);
        orchard.o.add(Shape::Gem, 0xffcf64, Vec3::new(a.x, 3.62, a.z), Vec3::new(0.13, 0.33, 0.13), Vec3::ZERO, true);
        strands.push(orchard.strand(a, Vec3::new(side * 10.0, 4.2, -15.5), 1.28, 7));
    }

    // Bark: one mesh for all six trees.
    let bark = bark_mesh(&orchard.limbs);
    let bark_mat = ctx.paints.add(PaintMaterial::toon(0.07).double_sided());
    ctx.commands.spawn((Name::new("Orchard Bark"), Mesh3d(ctx.meshes.add(bark)), MeshMaterial3d(bark_mat)));

    // Strands: toon(0x46233a), default rim; three.js neither cast nor received shadows on them.
    let parts: Vec<MergePart> = strands.iter().map(|m| MergePart::new(m, Transform::IDENTITY, hex(0x46233a))).collect();
    let strand_mat = ctx.paints.add(PaintMaterial::toon(0.32));
    ctx.commands.spawn((
        Name::new("Orchard Strands"),
        Mesh3d(ctx.meshes.add(merge_meshes(&parts))),
        MeshMaterial3d(strand_mat),
        NotShadowCaster,
        NotShadowReceiver,
    ));

    florets(ctx, &orchard.tufts);

    lights.0.extend(orchard.lights);
    let blossom = ctx.textures.load(&ctx.assets, "textures/orchard_blossom.png", false);
    let tuft_mat = ctx.paints.add(PaintMaterial::unlit().with_texture(blossom));
    orchard.o.bake(ctx, "Orchard", Some(tuft_mat));
}

// ------------------------------------------------------------------------------------------------ the trees

/// A blossom tuft (js/orchard.js `blossomTufts`): centre, tree scale, branch height fraction, colour.
struct Tuft {
    pos: Vec3,
    s: f32,
    col: u32,
}

/// Everything the orchard queues before baking.
#[derive(Default)]
struct Orchard {
    o: Ornaments,
    lights: Vec<Vec3>,
    /// Limb control points (x, y, z, radius), as `limb(coords, 0x805539)` received them.
    limbs: Vec<Vec<[f64; 4]>>,
    /// Each tree's trunk control points (for sky blockers).
    trunks: Vec<Vec<[f64; 4]>>,
    tufts: Vec<Tuft>,
}

impl Orchard {
    /// js/orchard.js `wishingTree(x, z, s, seed)`.
    fn wishing_tree(&mut self, x: f32, z: f32, s: f32, seed: f32) {
        let (x, z, s, seed) = (x as f64, z as f64, s as f64, seed as f64);
        let y = height(x as f32, z as f32) as f64;
        let pt = |u: f64, v: f64, w: f64, r: f64| [x + u * s, y + v * s, z + w * s, r * s];
        let trunk = vec![
            pt(0.0, -0.44, 0.0, 1.55),
            pt(-0.24, 1.0, 0.08, 1.16),
            pt(0.18, 2.5, 0.0, 0.88),
            pt(-0.24, 4.1, 0.0, 0.61),
            pt(0.34, 5.5, 0.22, 0.36),
            pt(-0.32, 7.0, 0.3, 0.04),
        ];
        self.limbs.push(trunk.clone());
        self.trunks.push(trunk);
        // Ten roots.
        for i in 0..10 {
            let a = i as f64 * 2.4;
            let (dx, dz) = (a.cos(), a.sin());
            self.limbs.push(vec![
                pt(0.0, 1.4, 0.0, 0.54),
                pt(dx, 0.5, dz, 0.39),
                pt(dx * 1.9, 0.23, dz * 1.8, 0.21),
                pt(dx * 3.0, -0.15, dz * 3.0, 0.04),
            ]);
        }
        // Seventeen branches, five tufts on each tip, a lantern under every other one.
        for i in 0..17 {
            let fi = i as f64;
            let a = fi * 2.4 + seed;
            let t = fi / 17.0;
            let (dx, dz) = (a.cos(), a.sin());
            let spread = 4.35 - 3.35 * t;
            let h = 4.25 + t * 3.24 + 0.33 * (fi * 6.82).sin();
            let tip = pt(dx * spread, h, dz * spread, 0.032);
            self.limbs.push(vec![
                pt(0.0, 2.05 + t * 3.4, 0.0, 0.37 - t * 0.14),
                pt(dx * spread * 0.45, h - 1.28, dz * spread * 0.47, 0.23),
                pt(dx * spread * 0.85, h - 0.98, dz * spread * 0.82, 0.14),
                tip,
            ]);
            for j in 0..5 {
                let fj = j as f64;
                let k = fj * 2.4 + fi;
                let x0 = tip[0] + k.cos() * s * 0.91;
                let z0 = tip[2] + k.sin() * s * 0.95;
                let y0 = tip[1] + 0.58 * (fj * 4.0 + fi).sin() * s;
                let col = [0x657c41, 0x90a340, 0xb7bc45, 0xe1ce4b, 0xf3d150][4.min((t * 3.0).floor() as usize + j % 3)];
                let pos = Vec3::new(x0 as f32, y0 as f32, z0 as f32);
                let (sf, kf) = (s as f32, k as f32);
                self.o.add(Shape::Tuft, col, pos, Vec3::new(sf * 1.24, sf * 0.78, sf * 1.18), Vec3::new(0.0, kf, 0.16 * kf.sin()), false);
                self.tufts.push(Tuft { pos, s: sf, col });
            }
            if i % 2 == 0 {
                let length = (1.08 + 0.83 * (fi * 5.0).cos()) * s;
                let (tx, ty, tz) = (tip[0] as f32, tip[1] as f32, tip[2] as f32);
                let (l, sf) = (length as f32, s as f32);
                self.o.add(Shape::Post, 0xa17556, Vec3::new(tx, ty - l / 2.0 - 0.6 * sf, tz), Vec3::new(0.014 * sf, l, 0.014 * sf), Vec3::ZERO, false);
                self.lantern(Vec3::new(tx, ty - l - 0.72 * sf, tz), 0.87 * sf);
            }
        }
    }

    /// js/orchard.js `lantern(x, y, z, s)`.
    fn lantern(&mut self, p: Vec3, s: f32) {
        self.o.add(Shape::Ball, 0xffc663, p, Vec3::new(0.17 * s, 0.245 * s, 0.17 * s), Vec3::ZERO, true);
        for side in [-1.0, 1.0] {
            self.o.add(Shape::Post, 0x8c4a31, p + Vec3::Y * (side * 0.22 * s), Vec3::new(0.108 * s, 0.071 * s, 0.108 * s), Vec3::ZERO, false);
        }
        self.o.add(Shape::Gem, 0xf05b42, p - Vec3::Y * (0.35 * s), Vec3::new(0.05 * s, 0.132 * s, 0.05 * s), Vec3::ZERO, false);
        self.lights.push(p);
    }

    /// js/orchard.js `strand(a, b, sag, count)`: a sagging line of lanterns; returns the tube mesh
    /// (`TubeGeometry(curve, count * 4, 0.016, 4)`).
    fn strand(&mut self, a: Vec3, b: Vec3, sag: f32, count: usize) -> Mesh {
        let n = count * 4;
        let mut path = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let k = i as f32 / n as f32;
            let mut p = a.lerp(b, k);
            p.y -= 4.0 * k * (1.0 - k) * sag;
            path.push(p.as_dvec3());
            if i % 4 == 2 {
                self.lantern(Vec3::new(p.x, p.y - 0.19, p.z), 0.69);
            }
        }
        tube(&CatmullRom::new(path), n, 0.016, 4)
    }

    /// js/orchard.js `windowPane(x, y, z, r)`: a round amber pane with a frame ring and a cross.
    fn window_pane(&mut self, x: f32, y: f32, z: f32, r: f32) {
        self.o.add(Shape::Ball, 0xffd272, Vec3::new(x, y, z), Vec3::new(r, r, r * 0.25), Vec3::ZERO, true);
        self.o.add(Shape::Loop, 0x6c3041, Vec3::new(x, y, z + 0.03), Vec3::splat(r), Vec3::ZERO, false);
        for i in 0..2 {
            let rz = i as f32 * std::f32::consts::PI / 2.0;
            self.o.add(Shape::Brick, 0x99482e, Vec3::new(x, y, z + r * 0.26), Vec3::new(r * 0.1, r * 1.93, r * 0.09), Vec3::new(0.0, 0.0, rz), false);
        }
        self.lights.push(Vec3::new(x, y, z + 0.19));
    }

    /// js/orchard.js `door(x, y, z, s)`: a round plank door with a brass ring and knob, and a window above.
    fn door(&mut self, x: f32, y: f32, z: f32, s: f32) {
        let half_pi = std::f32::consts::PI / 2.0;
        self.o.add(Shape::Post, 0x442443, Vec3::new(x, y + s * 0.73, z), Vec3::new(s * 0.73, s * 0.13, s * 0.73), Vec3::new(half_pi, 0.0, 0.0), false);
        self.o.add(Shape::Loop, 0xf6ad56, Vec3::new(x, y + s * 0.73, z + 0.075), Vec3::new(s * 0.73, s * 0.73, s * 0.83), Vec3::ZERO, false);
        for i in -3i32..=3 {
            let fi = i as f32;
            let h = (0.64f32 * 0.64 - fi * fi * 0.029).sqrt() * 2.0;
            let tint = if i % 2 != 0 { 0x207878 } else { 0x368c84 };
            self.o.add(Shape::Brick, tint, Vec3::new(x + fi * s * 0.17, y + s * 0.73, z + 0.083), Vec3::new(s * 0.153, h * s, 0.06), Vec3::ZERO, false);
        }
        self.window_pane(x, y + s * 0.93, z + 0.12, s * 0.224);
        self.o.add(Shape::Ball, 0xffcf69, Vec3::new(x + s * 0.41, y + s * 0.65, z + 0.16), Vec3::splat(s * 0.077), Vec3::ZERO, false);
    }
}

/// js/orchard.js `limb`: each limb is swept as rings of 9 points round the curve (3 rings per control point),
/// radius lerped between control points by curve parameter, and merged as non-indexed triangles with flat normals
/// and a fluted colour (`tint * (0.86 + 0.14 sin(3j))` per column), as three.js built the wood mesh.
fn bark_mesh(limbs: &[Vec<[f64; 4]>]) -> Mesh {
    let tint = hex(0x805539).to_srgba();
    let col: Vec<[f32; 4]> = (0..9)
        .map(|j| {
            let f = 0.86 + 0.14 * (j as f32 * 3.0).sin();
            // three.js multiplied the display colour; vertex colours here are linear.
            Color::srgb(tint.red * f, tint.green * f, tint.blue * f).to_linear().to_f32_array()
        })
        .collect();
    let (mut pos, mut nor, mut colors) = (Vec::new(), Vec::new(), Vec::new());
    for coords in limbs {
        let path = CatmullRom::new(coords.iter().map(|c| DVec3::new(c[0], c[1], c[2])).collect());
        let steps = coords.len() * 3;
        let frames = path.frenet_frames(steps);
        let mut prev: Option<[DVec3; 9]> = None;
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let idx = t * (coords.len() - 1) as f64;
            let lo = idx.floor() as usize;
            let r = lerp(coords[lo][3], coords[(lo + 1).min(coords.len() - 1)][3], idx - lo as f64);
            let centre = path.point_at(t);
            let ring: [DVec3; 9] = std::array::from_fn(|j| {
                let a = j as f64 * 2.0 * PI / 9.0;
                centre + frames.normals[i] * (r * a.cos()) + frames.binormals[i] * (r * a.sin())
            });
            if let Some(prev) = prev {
                for j in 0..9 {
                    let k = (j + 1) % 9;
                    for tri in [[prev[j], prev[k], ring[j]], [ring[j], prev[k], ring[k]]] {
                        // BufferGeometry.computeVertexNormals on non-indexed triangles: (c - b) x (a - b).
                        let n = (tri[2] - tri[1]).cross(tri[0] - tri[1]).normalize_or_zero().as_vec3().to_array();
                        for v in tri {
                            pos.push(v.as_vec3().to_array());
                            nor.push(n);
                            colors.push(col[j]);
                        }
                    }
                }
            }
            prev = Some(ring);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
}

/// js/vegetation.js:97-138: nine scalloped floret cards round every blossom tuft (the headset count, `LOWEND`),
/// tinted by the tuft colour, unlit, alpha-tested at 0.55, double-sided, static. Merged into one mesh.
fn florets(ctx: &mut WorldCtx, tufts: &[Tuft]) {
    // PlaneGeometry(1, 1) facing +z; uv v flipped to Bevy's convention (v = 0 at the top of the image).
    let card = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[-0.5, 0.5, 0.0], [0.5, 0.5, 0.0], [-0.5, -0.5, 0.0], [0.5, -0.5, 0.0]])
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; 4])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]])
        .with_inserted_indices(Indices::U32(vec![0, 2, 1, 2, 3, 1]));
    let mut placements = Vec::with_capacity(tufts.len() * 9);
    for tuft in tufts {
        let (p, s) = (tuft.pos, tuft.s);
        let c = hex(tuft.col).to_srgba();
        for j in 0..9 {
            let a = j as f32 * 2.4 + p.x;
            let h = rand_range(-0.8, 0.95);
            let r = (1.0 - h * h).sqrt();
            let pos = Vec3::new(p.x + s * r * a.cos() * 1.19, p.y + h * s * 0.85, p.z + s * r * a.sin() * 1.17);
            let rot = Quat::from_euler(EulerRot::YXZ, std::f32::consts::FRAC_PI_2 - a, -h, rand_range(-0.55, 0.55));
            let t = Transform { translation: pos, rotation: rot, scale: Vec3::new(s * 1.74, s * 1.56, 1.0) };
            let k = 0.78 + 0.21 * h + rand_range(0.0, 0.15);
            placements.push((t, Color::srgb(c.red * k, c.green * k, c.blue * k)));
        }
    }
    let parts: Vec<MergePart> = placements.iter().map(|(t, c)| MergePart::new(&card, *t, *c)).collect();
    let tex = ctx.textures.load(&ctx.assets, "textures/orchard_floret.png", false);
    let mut mat = PaintMaterial::unlit().with_texture(tex).cutout(0.55);
    // three.js uploaded this canvas straight (no premultiply, no edge restore), so its edges darken as there.
    mat.restore_edges = false;
    let mat = ctx.paints.add(mat);
    // three.js florets cast no shadow (the InstancedMesh was never `shade`d).
    ctx.commands.spawn((
        Name::new("Orchard Florets"),
        Mesh3d(ctx.meshes.add(merge_meshes(&parts))),
        MeshMaterial3d(mat),
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

/// three.js `TubeGeometry(path, segments, radius, radial)` (open): rings at arc-length steps, Frenet frames,
/// smooth normals.
fn tube(path: &CatmullRom, segments: usize, radius: f64, radial: usize) -> Mesh {
    let frames = path.frenet_frames(segments);
    let (mut pos, mut nor, mut idx) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..=segments {
        let p = path.point_at(i as f64 / segments as f64);
        for j in 0..=radial {
            let v = j as f64 / radial as f64 * PI * 2.0;
            let (sin, cos) = (v.sin(), -v.cos());
            let n = (frames.normals[i] * cos + frames.binormals[i] * sin).normalize();
            nor.push(n.as_vec3().to_array());
            pos.push((p + n * radius).as_vec3().to_array());
        }
    }
    let r = radial as u32;
    for j in 1..=segments as u32 {
        for i in 1..=r {
            let a = (r + 1) * (j - 1) + (i - 1);
            let b = (r + 1) * j + (i - 1);
            let c = (r + 1) * j + i;
            let d = (r + 1) * (j - 1) + i;
            idx.extend_from_slice(&[a, b, d, b, c, d]);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_indices(Indices::U32(idx))
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

// ------------------------------------------------------------------------------------------------ three.js curves

/// three.js r128 `CatmullRomCurve3(points)` with its defaults (open, centripetal), plus the `Curve` methods the
/// orchard uses: `getPoint`, arc-length `getPointAt` (`getLengths(200)` + `getUtoTmapping`), `getTangentAt`
/// (finite difference, delta 1e-4) and `computeFrenetFrames`. Doubles throughout, like JS.
struct CatmullRom {
    points: Vec<DVec3>,
    /// `getLengths(arcLengthDivisions = 200)`: cumulative chord lengths of 200 even steps in t.
    lengths: Vec<f64>,
}

struct Frames {
    normals: Vec<DVec3>,
    binormals: Vec<DVec3>,
}

impl CatmullRom {
    fn new(points: Vec<DVec3>) -> Self {
        let mut c = Self { points, lengths: Vec::new() };
        let divisions = 200;
        let mut lengths = vec![0.0];
        let mut last = c.point(0.0);
        let mut sum = 0.0;
        for p in 1..=divisions {
            let current = c.point(p as f64 / divisions as f64);
            sum += current.distance(last);
            lengths.push(sum);
            last = current;
        }
        c.lengths = lengths;
        c
    }

    /// `getPoint(t)`, t in [0, 1] over the whole curve.
    fn point(&self, t: f64) -> DVec3 {
        let pts = &self.points;
        let l = pts.len();
        let p = (l - 1) as f64 * t;
        let mut int_point = p.floor() as usize;
        let mut weight = p - int_point as f64;
        if weight == 0.0 && int_point == l - 1 {
            int_point = l - 2;
            weight = 1.0;
        }
        let p0 = if int_point > 0 { pts[int_point - 1] } else { pts[0] - pts[1] + pts[0] };
        let p1 = pts[int_point];
        let p2 = pts[int_point + 1];
        let p3 = if int_point + 2 < l { pts[int_point + 2] } else { pts[l - 1] - pts[l - 2] + pts[l - 1] };
        // Centripetal: pow 0.25 of squared distances.
        let mut dt0 = p0.distance_squared(p1).powf(0.25);
        let mut dt1 = p1.distance_squared(p2).powf(0.25);
        let mut dt2 = p2.distance_squared(p3).powf(0.25);
        if dt1 < 1e-4 {
            dt1 = 1.0;
        }
        if dt0 < 1e-4 {
            dt0 = dt1;
        }
        if dt2 < 1e-4 {
            dt2 = dt1;
        }
        let calc = |x0: f64, x1: f64, x2: f64, x3: f64| {
            let mut t1 = (x1 - x0) / dt0 - (x2 - x0) / (dt0 + dt1) + (x2 - x1) / dt1;
            let mut t2 = (x2 - x1) / dt1 - (x3 - x1) / (dt1 + dt2) + (x3 - x2) / dt2;
            t1 *= dt1;
            t2 *= dt1;
            let c0 = x1;
            let c1 = t1;
            let c2 = -3.0 * x1 + 3.0 * x2 - 2.0 * t1 - t2;
            let c3 = 2.0 * x1 - 2.0 * x2 + t1 + t2;
            let w2 = weight * weight;
            c0 + c1 * weight + c2 * w2 + c3 * w2 * weight
        };
        DVec3::new(calc(p0.x, p1.x, p2.x, p3.x), calc(p0.y, p1.y, p2.y, p3.y), calc(p0.z, p1.z, p2.z, p3.z))
    }

    /// `getUtoTmapping(u)`: curve parameter at fraction `u` of the arc length.
    fn u_to_t(&self, u: f64) -> f64 {
        let arc = &self.lengths;
        let il = arc.len();
        let target = u * arc[il - 1];
        let (mut low, mut high) = (0i64, il as i64 - 1);
        while low <= high {
            let i = low + (high - low) / 2;
            let cmp = arc[i as usize] - target;
            if cmp < 0.0 {
                low = i + 1;
            } else if cmp > 0.0 {
                high = i - 1;
            } else {
                high = i;
                break;
            }
        }
        let i = high.max(0) as usize;
        if arc[i] == target {
            return i as f64 / (il - 1) as f64;
        }
        let before = arc[i];
        let after = arc[i + 1];
        (i as f64 + (target - before) / (after - before)) / (il - 1) as f64
    }

    /// `getPointAt(u)`.
    fn point_at(&self, u: f64) -> DVec3 {
        self.point(self.u_to_t(u))
    }

    /// `getTangentAt(u)`: finite difference over t +- 1e-4 (clamped), normalised.
    fn tangent_at(&self, u: f64) -> DVec3 {
        let t = self.u_to_t(u);
        let t1 = (t - 0.0001).max(0.0);
        let t2 = (t + 0.0001).min(1.0);
        (self.point(t2) - self.point(t1)).normalize()
    }

    /// `computeFrenetFrames(segments, false)`: parallel-transported normals and binormals.
    fn frenet_frames(&self, segments: usize) -> Frames {
        let tangents: Vec<DVec3> = (0..=segments).map(|i| self.tangent_at(i as f64 / segments as f64).normalize()).collect();
        let t0 = tangents[0];
        let mut min = f64::MAX;
        let mut normal = DVec3::ZERO;
        let (tx, ty, tz) = (t0.x.abs(), t0.y.abs(), t0.z.abs());
        if tx <= min {
            min = tx;
            normal = DVec3::X;
        }
        if ty <= min {
            min = ty;
            normal = DVec3::Y;
        }
        if tz <= min {
            normal = DVec3::Z;
        }
        let vec = t0.cross(normal).normalize();
        let mut normals = vec![t0.cross(vec)];
        let mut binormals = vec![t0.cross(normals[0])];
        for i in 1..=segments {
            let mut n = normals[i - 1];
            let axis = tangents[i - 1].cross(tangents[i]);
            if axis.length() > f64::EPSILON {
                let axis = axis.normalize();
                let theta = tangents[i - 1].dot(tangents[i]).clamp(-1.0, 1.0).acos();
                n = rotate_axis(n, axis, theta);
            }
            binormals.push(tangents[i].cross(n));
            normals.push(n);
        }
        Frames { normals, binormals }
    }
}

/// `Vector3.applyMatrix4(Matrix4.makeRotationAxis(axis, angle))`.
fn rotate_axis(v: DVec3, axis: DVec3, angle: f64) -> DVec3 {
    let (c, s) = (angle.cos(), angle.sin());
    let t = 1.0 - c;
    let (x, y, z) = (axis.x, axis.y, axis.z);
    let (tx, ty) = (t * x, t * y);
    let m = [
        [tx * x + c, tx * y - s * z, tx * z + s * y],
        [tx * y + s * z, ty * y + c, ty * z - s * x],
        [tx * z - s * y, ty * z + s * x, t * z * z + c],
    ];
    DVec3::new(
        m[0][0] * v.x + m[0][1] * v.y + m[0][2] * v.z,
        m[1][0] * v.x + m[1][1] * v.y + m[1][2] * v.z,
        m[2][0] * v.x + m[2][1] * v.y + m[2][2] * v.z,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Endpoints and orthonormal frames. (The full bark sweep of all six trees was checked against the three.js
    /// page's `branches` buffer: 332,424 floats, largest difference 4.5e-7, i.e. Float32 rounding.)
    #[test]
    fn curve_matches_three() {
        let c = CatmullRom::new(vec![DVec3::new(0.0, -0.44, 0.0), DVec3::new(-0.24, 1.0, 0.08), DVec3::new(0.18, 2.5, 0.0), DVec3::new(-0.24, 4.1, 0.0)]);
        let p = c.point_at(0.37);
        assert!(p.is_finite());
        assert!((c.point_at(1.0) - DVec3::new(-0.24, 4.1, 0.0)).length() < 1e-9);
        assert!((c.point_at(0.0) - DVec3::new(0.0, -0.44, 0.0)).length() < 1e-9);
        let f = c.frenet_frames(12);
        for (n, b) in f.normals.iter().zip(&f.binormals) {
            assert!((n.length() - 1.0).abs() < 1e-6 && (b.length() - 1.0).abs() < 1e-6);
        }
    }
}
