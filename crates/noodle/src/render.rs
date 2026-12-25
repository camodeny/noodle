//! The renderer: one forward pass, built for a tiled mobile GPU.
//!
//! - Everything lives in one vertex and one index buffer. All copies of a mesh are one instanced draw, whatever
//!   their materials, because the material travels with the instance.
//! - Scenery that never moves is merged into a few big meshes when a scene loads.
//! - Both eyes are drawn by the same draw calls (multiview) where the browser supports it.
//! - Lighting, tone mapping and gamma all happen in the one shader: there is no post-processing pass, which on a
//!   Quest would mean writing the whole image out to memory and reading it back.
//! - The shadow map is only redrawn when something that casts a shadow has moved.
//!
//! Two kinds of things are drawn: a [`Model`] is lit like the real thing, and a [`Painted`] thing (paint.rs) is
//! artwork with a look of its own. They share the picture, the depth and the shadows.

use crate::ecs::World;
use crate::host;
use crate::math::*;
pub use crate::look::*;
use crate::mesh::*;
pub use crate::paint::SwarmCopy;
use crate::paint::{Painter, Pass, ShadowArea};
use crate::particles::Sprite;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeshId(u32);
impl MeshId {
    /// Stands for a mesh that will be filled in later.
    pub const NONE: MeshId = MeshId(u32::MAX);
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// Surface look. Colours are linear; use [`Material::rgb`] for the usual sRGB values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub color: Vec3,
    pub emissive: Vec3,
    pub metallic: f32,
    pub roughness: f32,
}

impl Material {
    pub fn rgb(r: f32, g: f32, b: f32) -> Material {
        Material { color: srgb(r, g, b), emissive: Vec3::ZERO, metallic: 0.0, roughness: 0.6 }
    }
    pub fn glow(r: f32, g: f32, b: f32) -> Material {
        Material { emissive: vec3(r, g, b), ..Material::rgb(0.0, 0.0, 0.0) }
    }
    pub fn emissive(mut self, r: f32, g: f32, b: f32) -> Material {
        self.emissive = vec3(r, g, b);
        self
    }
    pub fn metal(mut self, metallic: f32, roughness: f32) -> Material {
        (self.metallic, self.roughness) = (metallic, roughness);
        self
    }
}

pub fn srgb(r: f32, g: f32, b: f32) -> Vec3 {
    vec3(r.powf(2.2), g.powf(2.2), b.powf(2.2))
}

/// Component: draw this mesh at the entity's `Transform`.
#[derive(Clone, Copy, Debug)]
pub struct Model {
    pub mesh: MeshId,
    pub material: Material,
    /// 0..=1, a warm outline glow for things you can interact with.
    pub highlight: f32,
    /// Never moves: merged into the static scenery.
    pub fixed: bool,
}
impl Model {
    pub fn new(mesh: MeshId, material: Material) -> Model {
        Model { mesh, material, highlight: 0.0, fixed: false }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PointLight {
    pub color: Vec3,
    pub range: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Environment {
    /// Towards the sun.
    pub sun_dir: Vec3,
    pub sun_color: Vec3,
    pub sky: Vec3,
    pub ground: Vec3,
    pub fog: f32,
    pub shadows: bool,
}
impl Default for Environment {
    fn default() -> Self {
        Environment {
            sun_dir: vec3(0.4, 0.8, 0.45).normalize(),
            sun_color: vec3(2.6, 2.5, 2.3),
            sky: vec3(0.35, 0.5, 0.7),
            ground: vec3(0.2, 0.19, 0.17),
            fog: 0.008,
            shadows: true,
        }
    }
}

/// How the sun's shadows are drawn. They cover a square around the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadows {
    /// Texels along a side of the shadow map.
    pub size: u32,
    /// Metres from the middle to the edge. The same texels spread over more ground are blurrier.
    pub half: f32,
    /// Metres along the sun's rays, half of them up-sun of the player.
    pub depth: f32,
    /// How far off a surface its shade is looked up, so it doesn't fall on itself.
    pub nudge: f32,
    /// How many times a second to redraw when something that casts a shadow sways.
    pub sway_rate: f32,
}
impl Default for Shadows {
    fn default() -> Self {
        Shadows { size: 1024, half: 9.0, depth: 50.0, nudge: 0.02, sway_rate: 30.0 }
    }
}

/// One eye.
#[derive(Clone, Copy, Debug, Default)]
pub struct View {
    pub pos: Vec3,
    pub rot: Quat,
    pub proj: Mat4,
}

#[derive(Clone, Copy)]
struct Slice {
    first: u32,
    count: u32,
    radius: f32,
}
impl Slice {
    fn copy_out(&self, data: &Mesh) -> Mesh {
        let indices = &data.indices[self.first as usize..(self.first + self.count) as usize];
        let (lo, hi) = indices.iter().fold((u32::MAX, 0), |(l, h), i| (l.min(*i), h.max(*i)));
        if indices.is_empty() {
            return Mesh::default();
        }
        Mesh { vertices: data.vertices[lo as usize..=hi as usize].to_vec(), indices: indices.iter().map(|i| i - lo).collect(), ..Default::default() }
    }
}

/// 60 bytes.
#[derive(Clone, Copy)]
#[repr(C)]
struct Instance {
    rows: [[f32; 4]; 3],
    color: [u8; 4],
    emissive: [u8; 4],
    params: [u8; 4],
}
const INSTANCE_SIZE: u32 = std::mem::size_of::<Instance>() as u32;

impl Instance {
    fn new(t: &Transform, m: &Material, highlight: f32) -> Instance {
        let r = Mat3::from_quat(t.rot);
        let (x, y, z) = (r.x * t.scale.x, r.y * t.scale.y, r.z * t.scale.z);
        let top = m.emissive.max_element();
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
        let mut emissive = pack_color(if top > 0.0 { m.emissive / top } else { Vec3::ZERO });
        emissive[3] = byte((top / 16.0).sqrt());
        Instance {
            rows: [[x.x, y.x, z.x, t.pos.x], [x.y, y.y, z.y, t.pos.y], [x.z, y.z, z.z, t.pos.z]],
            color: pack_color(m.color),
            emissive,
            params: [byte(m.metallic), byte(m.roughness), byte(highlight), 0],
        }
    }
}

struct Chunk {
    slice: Slice,
    center: Vec3,
    material: Material,
}

#[derive(Clone, Copy)]
struct Batch {
    slice: Slice,
    first: u32,
    instances: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct FrameUniforms {
    view_proj: [Mat4; 2],
    eye: [[f32; 4]; 2],
    sky_ray: [[f32; 4]; 6],
    sun_proj: Mat4,
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    light_pos: [[f32; 4]; 4],
    light_color: [[f32; 4]; 4],
    shadow_scale: [f32; 4],
    clock: [f32; 4],
    paint: [[f32; 4]; 11],
}

/// One piece of a drawn line: 36 bytes.
#[derive(Clone, Copy)]
#[repr(C)]
struct Stroke {
    from: Vec3,
    width: f32,
    to: Vec3,
    unused: f32,
    color: [u8; 4],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RenderStats {
    pub draws: u32,
    pub instances: u32,
    pub triangles: u32,
    pub shadow_redrawn: bool,
}

struct Programs {
    mesh: u32,
    sky: u32,
    particle: u32,
    line: u32,
}
impl Programs {
    fn new(multiview: bool) -> Programs {
        Programs {
            mesh: program(include_str!("shaders/mesh.vert"), include_str!("shaders/mesh.frag"), multiview),
            sky: program(include_str!("shaders/sky.vert"), include_str!("shaders/sky.frag"), multiview),
            particle: program(include_str!("shaders/particle.vert"), include_str!("shaders/particle.frag"), multiview),
            line: program(include_str!("shaders/line.vert"), include_str!("shaders/line.frag"), multiview),
        }
    }
}

#[derive(Default)]
pub(crate) struct Culler {
    planes: [[(Vec3, f32); 5]; 2],
    views: usize,
}
impl Culler {
    fn new(vp: &[Mat4]) -> Culler {
        let mut c = Culler { views: vp.len(), ..Default::default() };
        for (planes, m) in c.planes.iter_mut().zip(vp) {
            let (w, ww) = m.row(3);
            let mut set = |i: usize, axis: usize, s: f32| {
                let (r, rw) = m.row(axis);
                let n = w + r * s;
                let k = 1.0 / n.len();
                planes[i] = (n * k, (ww + rw * s) * k);
            };
            (0..5).for_each(|i| set(i, i / 2, if i % 2 == 0 { 1.0 } else { -1.0 }));
        }
        c
    }
    /// Could either eye see this sphere?
    #[inline]
    fn sees(&self, p: Vec3, r: f32) -> bool {
        self.planes[..self.views].iter().any(|v| v.iter().all(|(n, d)| n.dot(p) + d > -r))
    }
    /// Could either eye see this box? `half`: from its centre to three of its faces.
    pub fn sees_box(&self, p: Vec3, half: [Vec3; 3]) -> bool {
        let reach = |n: Vec3| half.iter().map(|h| n.dot(*h).abs()).sum::<f32>();
        self.planes[..self.views].iter().any(|v| v.iter().all(|(n, d)| n.dot(p) + d > -reach(*n)))
    }
}


pub struct Renderer {
    pub env: Environment,
    /// The daylight, fog and wind of painted things.
    pub paint_sky: PaintSky,
    /// A look that paints the sky instead of `env`'s gradient. See [`SkyDome`](crate::scenery::SkyDome).
    pub dome: Option<LookId>,
    pub shadows: Shadows,
    pub stats: RenderStats,
    pub cube: MeshId,
    pub sphere: MeshId,
    sphere_lod: MeshId,
    quad: MeshId,
    pub cylinder: MeshId,
    data: Mesh,
    meshes: Vec<Slice>,
    dirty: bool,
    baked: Vec<Chunk>,
    /// Set when fixed models were added or removed.
    pub rebake: bool,
    baked_from: (usize, usize),
    transient: Vec<(MeshId, Instance, Vec3, f32)>,
    staging: Vec<Instance>,
    visible: Vec<(u32, Instance)>,
    casters: Vec<(u32, Instance)>,
    batches: Vec<Batch>,
    shadow_batches: Vec<Batch>,
    shadow_key: u64,
    vbo: u32,
    ibo: u32,
    ubo: u32,
    // Three of each, used in turn, so uploading never waits for the GPU to finish an earlier frame.
    streams: [(u32, u32); 3],
    stream_size: [usize; 3],
    frame: usize,
    shadow_map: u32,
    shadow_map_size: u32,
    shadow_program: u32,
    stereo: Option<Programs>,
    mono: Option<Programs>,
    strokes: Vec<Stroke>,
    pub(crate) painter: Painter,
    pub(crate) letters: Option<crate::canvas::Letters>,
    spare_meshes: Vec<MeshId>,
    pub(crate) time: f64,
}

pub(crate) const COMMON: &str = include_str!("shaders/common.glsl");

fn program(vs: &str, fs: &str, multiview: bool) -> u32 {
    let ext = if multiview { "#extension GL_OVR_multiview2 : require\n" } else { "" };
    let view = if multiview {
        "layout(num_views=2) in;\n#define VIEW int(gl_ViewID_OVR)\n"
    } else {
        "uniform int uView;\n#define VIEW uView\n"
    };
    let v = format!("#version 300 es\n{ext}precision highp float;\n{view}{COMMON}{vs}");
    let f = format!("#version 300 es\n{ext}precision mediump float;\n{COMMON}{fs}");
    host::program(v.as_ptr(), v.len(), f.as_ptr(), f.len())
}

pub(crate) fn hash_bytes(mut h: u64, b: &[u8]) -> u64 {
    for c in b.chunks(8) {
        let mut w = [0; 8];
        w[..c.len()].copy_from_slice(c);
        h = (h.rotate_left(5) ^ u64::from_le_bytes(w)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    h
}

impl Default for Renderer {
    fn default() -> Self {
        let buffer = |target| {
            let b = host::create_buffer();
            host::bind_buffer(target, b);
            b
        };
        let (vbo, ibo, ubo) = (buffer(host::ARRAY_BUFFER), buffer(host::ELEMENT_ARRAY_BUFFER), buffer(host::UNIFORM_BUFFER));
        host::buffer_size(host::UNIFORM_BUFFER, std::mem::size_of::<FrameUniforms>(), host::DYNAMIC_DRAW);
        let streams = [0; 3].map(|_| {
            let vao = host::create_vao();
            host::bind_vao(vao);
            host::bind_buffer(host::ELEMENT_ARRAY_BUFFER, ibo);
            host::bind_buffer(host::ARRAY_BUFFER, vbo);
            let stride = std::mem::size_of::<Vertex>() as u32;
            host::attrib(0, 3, host::FLOAT, 0, stride, 0, 0);
            host::attrib(1, 4, host::BYTE, 1, stride, 12, 0);
            host::attrib(2, 4, host::UNSIGNED_BYTE, 1, stride, 16, 0);
            (vao, host::create_buffer())
        });
        host::bind_vao(0);
        let mut r = Renderer {
            env: Environment::default(),
            paint_sky: PaintSky::default(),
            dome: None,
            shadows: Shadows::default(),
            stats: RenderStats::default(),
            cube: MeshId(0),
            sphere: MeshId(0),
            sphere_lod: MeshId(0),
            quad: MeshId(0),
            cylinder: MeshId(0),
            data: Mesh::default(),
            meshes: Vec::new(),
            dirty: true,
            baked: Vec::new(),
            rebake: false,
            baked_from: (0, 0),
            transient: Vec::new(),
            staging: Vec::new(),
            visible: Vec::new(),
            casters: Vec::new(),
            batches: Vec::new(),
            shadow_batches: Vec::new(),
            shadow_key: 0,
            vbo,
            ibo,
            ubo,
            streams,
            stream_size: [0; 3],
            frame: 0,
            shadow_map: host::create_shadow_map(Shadows::default().size),
            shadow_map_size: Shadows::default().size,
            shadow_program: {
                let v = format!("#version 300 es\nprecision highp float;\n{COMMON}{}", include_str!("shaders/shadow.vert"));
                let f = "#version 300 es\nprecision mediump float;\nvoid main() {}\n";
                host::program(v.as_ptr(), v.len(), f.as_ptr(), f.len())
            },
            // Compiled in the background, so putting the headset on doesn't have to wait for it.
            stereo: (host::can_multiview() != 0).then(|| Programs::new(true)),
            mono: None,
            strokes: Vec::new(),
            painter: Painter::default(),
            letters: None,
            spare_meshes: Vec::new(),
            time: 0.0,
        };
        r.cube = r.add_mesh(&Mesh::unit_box());
        r.sphere = r.add_mesh(&Mesh::unit_sphere(16));
        r.sphere_lod = r.add_mesh(&Mesh::unit_sphere(6));
        r.cylinder = r.add_mesh(&Mesh::unit_cylinder(24));
        r.quad = r.add_mesh(&Mesh::quad());
        r
    }
}

impl Renderer {
    /// Upload a mesh. Meshes stay loaded for the life of the game, so create each one once.
    pub fn add_mesh(&mut self, m: &Mesh) -> MeshId {
        self.unbake();
        let slice = self.append(m);
        self.meshes.push(slice);
        self.dirty = true;
        MeshId(self.meshes.len() as u32 - 1)
    }
    /// A number for a mesh that isn't in the shared buffers.
    pub(crate) fn reserve_mesh(&mut self) -> MeshId {
        self.spare_meshes.pop().unwrap_or_else(|| {
            self.meshes.push(Slice { first: 0, count: 0, radius: 0.0 });
            MeshId(self.meshes.len() as u32 - 1)
        })
    }
    pub(crate) fn release_mesh(&mut self, id: MeshId) {
        self.spare_meshes.push(id);
    }
    /// The clock shaders see as `now()`, for telling them when something happened. It starts over every hour.
    pub fn clock(&self) -> f32 {
        (self.time % 3600.0) as f32
    }
    fn append(&mut self, m: &Mesh) -> Slice {
        let base = self.data.vertices.len() as u32;
        let first = self.data.indices.len() as u32;
        self.data.vertices.extend_from_slice(&m.vertices);
        self.data.indices.extend(m.indices.iter().map(|i| i + base));
        Slice { first, count: m.indices.len() as u32, radius: m.radius() }
    }
    /// Drop the merged scenery (it sits at the end of the buffers) so it can be rebuilt.
    fn unbake(&mut self) {
        if !self.baked.is_empty() {
            self.data.vertices.truncate(self.baked_from.0);
            self.data.indices.truncate(self.baked_from.1);
            self.baked.clear();
        }
        self.rebake = true;
    }
    fn bake(&mut self, world: &mut World) {
        self.unbake();
        self.rebake = false;
        self.dirty = true;
        self.baked_from = (self.data.vertices.len(), self.data.indices.len());
        type Key = ([u32; 5], [i32; 2]);
        let mut groups: Vec<(Key, Material, Mesh)> = Vec::new();
        for (_, (t, m)) in world.query::<(&Transform, &Model)>() {
            if !m.fixed {
                continue;
            }
            let mat = m.material;
            let e = mat.emissive;
            let key = (
                [e.x, e.y, e.z, mat.metallic, mat.roughness].map(f32::to_bits),
                [(t.pos.x / 12.0).floor() as i32, (t.pos.z / 12.0).floor() as i32],
            );
            let g = match groups.iter().position(|g| g.0 == key) {
                Some(i) => i,
                None => {
                    groups.push((key, Material { color: Vec3::ONE, ..mat }, Mesh::default()));
                    groups.len() - 1
                }
            };
            let out = &mut groups[g].2;
            let s = self.meshes[m.mesh.0 as usize];
            let range = s.first as usize..(s.first + s.count) as usize;
            let idx = &self.data.indices[range];
            let (lo, hi) = idx.iter().fold((u32::MAX, 0), |(l, h), i| (l.min(*i), h.max(*i)));
            let base = out.vertices.len() as u32;
            for v in &self.data.vertices[lo as usize..=hi as usize] {
                let n = vec3(v.normal[0] as f32 / t.scale.x, v.normal[1] as f32 / t.scale.y, v.normal[2] as f32 / t.scale.z);
                let c = |i: usize| (v.color[i] as f32 / 255.0).powi(2);
                out.vertices.push(Vertex {
                    pos: t.point(v.pos),
                    normal: pack_normal((t.rot * n).normalize()),
                    color: pack_color(vec3(c(0), c(1), c(2)) * mat.color),
                });
            }
            out.indices.extend(idx.iter().map(|i| i - lo + base));
        }
        for (_, material, mesh) in groups {
            let (lo, hi) =
                mesh.vertices.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(l, h), v| (l.min(v.pos), h.max(v.pos)));
            let mut slice = self.append(&mesh);
            slice.radius = (hi - lo).len() * 0.5;
            self.baked.push(Chunk { slice, center: (lo + hi) * 0.5, material });
        }
    }

    /// Draw something for this frame only (lasers, effects, hands).
    pub fn draw(&mut self, mesh: MeshId, t: &Transform, m: &Material) {
        let r = self.meshes[mesh.0 as usize].radius * t.scale.max_element();
        self.transient.push((mesh, Instance::new(t, m, 0.0), t.pos, r));
    }
    pub fn line(&mut self, a: Vec3, b: Vec3, width: f32, m: &Material) {
        self.draw(self.cube, &Transform::segment(a, b, width), m);
    }

    /// A line through these points for this frame only, facing the eye. Screen colour and alpha.
    pub fn stroke(&mut self, points: &[Vec3], width: f32, color: [f32; 4]) {
        let color = pack_shade(vec3(color[0], color[1], color[2]), color[3]);
        self.strokes.extend(points.windows(2).map(|p| Stroke { from: p[0], width, to: p[1], unused: 0.0, color }));
    }
    /// A circle around `at`, in its XY plane.
    pub fn stroke_circle(&mut self, at: &Transform, radius: f32, width: f32, color: [f32; 4]) {
        let points: Vec<Vec3> = (0..=48)
            .map(|i| {
                let (s, c) = (i as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
                at.point(vec3(c * radius, s * radius, 0.0))
            })
            .collect();
        self.stroke(&points, width, color);
    }

    /// Turn (mesh, instance) pairs into one batch per mesh, appended to `staging`.
    fn group(meshes: &[Slice], items: &[(u32, Instance)], staging: &mut Vec<Instance>, out: &mut Vec<Batch>) {
        let mut next = vec![0u32; meshes.len() + 1];
        for (m, _) in items {
            next[*m as usize + 1] += 1;
        }
        let base = staging.len() as u32;
        for m in 0..meshes.len() {
            if next[m + 1] > 0 {
                out.push(Batch { slice: meshes[m], first: base + next[m], instances: next[m + 1] });
            }
            next[m + 1] += next[m];
        }
        if let Some((_, any)) = items.first() {
            staging.resize(base as usize + items.len(), *any);
        }
        for (m, i) in items {
            staging[(base + next[*m as usize]) as usize] = *i;
            next[*m as usize] += 1;
        }
    }

    pub(crate) fn render(&mut self, world: &mut World, views: &[View], focus: Vec3, multiview: bool, sprites: &[Sprite]) {
        if self.rebake {
            self.bake(world);
        }
        self.stats = RenderStats::default();
        self.frame = (self.frame + 1) % 3;

        // ---- uniforms
        let mut u = FrameUniforms::default();
        let mut vp = [Mat4::default(); 2];
        for (i, v) in views.iter().enumerate() {
            vp[i] = v.proj * Mat4::view(v.pos, v.rot);
            u.view_proj[i] = vp[i];
            u.eye[i] = [v.pos.x, v.pos.y, v.pos.z, 0.0];
            // View-space ray through a screen corner, from the projection's scale and offset terms.
            let p = &v.proj.0;
            let ray = |x: f32, y: f32| v.rot * vec3((x + p[8]) / p[0], (y + p[9]) / p[5], -1.0);
            let c = ray(-1.0, -1.0);
            for (k, d) in [c, ray(1.0, -1.0) - c, ray(-1.0, 1.0) - c].into_iter().enumerate() {
                u.sky_ray[i * 3 + k] = [d.x, d.y, d.z, [0.0, p[0], p[5]][k]];
            }
        }
        let env = &self.env;
        let sun_rot = Quat::from_to(Vec3::Z, env.sun_dir);
        // Move the shadow area in whole texels, or its edges shimmer as you walk.
        let sh = self.shadows;
        let texel = sh.half * 2.0 / sh.size as f32 * 32.0;
        let l = sun_rot.conj() * focus;
        let center = sun_rot * vec3((l.x / texel).round() * texel, (l.y / texel).round() * texel, (l.z / texel).round() * texel);
        u.sun_proj = Mat4::ortho(sh.half, 0.1, sh.depth) * Mat4::view(center + env.sun_dir * (sh.depth * 0.5), sun_rot);
        let v4 = |v: Vec3, w: f32| [v.x, v.y, v.z, w];
        u.sun_dir = v4(env.sun_dir, if env.shadows { 1.0 } else { 0.0 });
        u.sun_color = v4(env.sun_color, 0.0);
        u.sky = v4(env.sky, env.fog);
        u.ground = v4(env.ground, 0.0);
        let mut lights: Vec<_> = world.query::<(&Transform, &PointLight)>().map(|(_, (t, l))| (t.pos, *l)).collect();
        lights.sort_by(|a, b| (a.0 - focus).len2().total_cmp(&(b.0 - focus).len2()));
        for i in 0..4 {
            let (p, l) = lights.get(i).copied().unwrap_or((Vec3::ZERO, PointLight { color: Vec3::ZERO, range: 1.0 }));
            u.light_pos[i] = v4(p, 1.0 / l.range);
            u.light_color[i] = v4(l.color, 0.0);
        }

        u.shadow_scale = [1.0 / sh.size as f32, sh.nudge, 0.0, 0.0];
        let ps = &self.paint_sky;
        u.clock = [self.clock(), ps.wind, host::view_width(), host::view_height()];
        u.paint = [
            v4(ps.sky, 0.0),
            v4(ps.ground, 0.0),
            v4(ps.sun, ps.shade),
            v4(ps.cool, ps.haze_density),
            v4(ps.warm, 0.0),
            v4(ps.rim, 0.0),
            v4(ps.haze, ps.haze_strength),
            [ps.haze_start, ps.fog_near, ps.fog_far, 0.0],
            v4(ps.fog, ps.fog_strength),
            v4(ps.lamp.at, 1.0 / ps.lamp.range),
            v4(ps.lamp.color, 0.0),
        ];

        // ---- gather
        let cull = Culler::new(&vp[..views.len()]);
        self.visible.clear();
        self.casters.clear();
        self.staging.clear();
        self.batches.clear();
        self.shadow_batches.clear();
        let area = ShadowArea { center, sun: env.sun_dir, half: sh.half, depth: sh.depth };
        let in_shadow = |p: Vec3, r: f32| area.touches(p, r);
        for (_, (t, m)) in world.query::<(&Transform, &Model)>() {
            if m.fixed {
                continue;
            }
            let r = self.meshes[m.mesh.0 as usize].radius * t.scale.max_element();
            let (see, cast) = (cull.sees(t.pos, r), env.shadows && in_shadow(t.pos, r));
            if !see && !cast {
                continue;
            }
            let inst = Instance::new(t, &m.material, m.highlight);
            if see {
                // Small spheres far away don't need the detail.
                let far = m.mesh == self.sphere && (t.pos - focus).len2() > (r * 40.0).powi(2);
                self.visible.push((if far { self.sphere_lod.0 } else { m.mesh.0 }, inst));
            }
            if cast {
                let mesh = if m.mesh == self.sphere { self.sphere_lod } else { m.mesh };
                self.casters.push((mesh.0, inst));
            }
        }
        for (mesh, inst, p, r) in self.transient.drain(..) {
            if cull.sees(p, r) {
                self.visible.push((mesh.0, inst));
            }
        }
        for c in &self.baked {
            let b = Batch { slice: c.slice, first: self.staging.len() as u32, instances: 1 };
            let (see, cast) = (cull.sees(c.center, c.slice.radius), env.shadows && in_shadow(c.center, c.slice.radius));
            if see || cast {
                self.staging.push(Instance::new(&Transform::default(), &c.material, 0.0));
            }
            if see {
                self.batches.push(b);
            }
            if cast {
                self.shadow_batches.push(b);
            }
        }
        Self::group(&self.meshes, &self.visible, &mut self.staging, &mut self.batches);
        let (data, slices) = (&self.data, &self.meshes);
        let shared = |id: MeshId| slices[id.index()].copy_out(data);
        let step = (self.time * sh.sway_rate as f64) as u32;
        let painted = self.painter.gather(world, &shared, &cull, env.shadows.then_some(&area), focus, ps.wind, step);
        let mut key = hash_bytes(painted ^ 1, host::bytes(&[u.sun_proj]));
        for (m, i) in &self.casters {
            key = hash_bytes(key ^ *m as u64, host::bytes(&i.rows));
        }
        let resized = self.shadow_map_size != sh.size;
        if resized {
            host::delete(self.shadow_map);
            (self.shadow_map, self.shadow_map_size) = (host::create_shadow_map(sh.size), sh.size);
        }
        let shadow_dirty = env.shadows && (key != self.shadow_key || self.dirty || resized);
        self.shadow_key = key;
        if shadow_dirty {
            self.painter.build(true);
            Self::group(&self.meshes, &self.casters, &mut self.staging, &mut self.shadow_batches);
        }

        // ---- upload
        host::bind_vao(0);
        if self.dirty {
            self.dirty = false;
            let (v, i) = (host::bytes(&self.data.vertices), host::bytes(&self.data.indices));
            host::bind_buffer(host::ARRAY_BUFFER, self.vbo);
            host::buffer_data(host::ARRAY_BUFFER, v.as_ptr(), v.len(), host::STATIC_DRAW);
            host::bind_buffer(host::ELEMENT_ARRAY_BUFFER, self.ibo);
            host::buffer_data(host::ELEMENT_ARRAY_BUFFER, i.as_ptr(), i.len(), host::STATIC_DRAW);
        }
        let (vao, stream) = self.streams[self.frame];
        let (inst, strokes, dots) = (host::bytes(&self.staging), host::bytes(&self.strokes), host::bytes(sprites));
        let dots_at = inst.len() + strokes.len();
        let total = dots_at + dots.len();
        host::bind_buffer(host::ARRAY_BUFFER, stream);
        if self.stream_size[self.frame] < total {
            self.stream_size[self.frame] = total.next_power_of_two().max(16384);
            host::buffer_size(host::ARRAY_BUFFER, self.stream_size[self.frame], host::DYNAMIC_DRAW);
        }
        host::buffer_sub_data(host::ARRAY_BUFFER, 0, inst.as_ptr(), inst.len());
        host::buffer_sub_data(host::ARRAY_BUFFER, inst.len(), strokes.as_ptr(), strokes.len());
        host::buffer_sub_data(host::ARRAY_BUFFER, dots_at, dots.as_ptr(), dots.len());
        self.painter.send_uniforms();
        let ub = [u];
        let ub = host::bytes(&ub);
        host::bind_buffer(host::UNIFORM_BUFFER, self.ubo);
        host::buffer_sub_data(host::UNIFORM_BUFFER, 0, ub.as_ptr(), ub.len());
        host::bind_uniform_buffer(0, self.ubo);
        host::bind_vao(vao);

        // ---- shadow map
        host::bind_texture(0, self.shadow_map);
        if shadow_dirty {
            host::begin_shadow(self.shadow_map, sh.size);
            host::use_program(self.shadow_program);
            Self::submit(&self.shadow_batches, true, &mut self.stats);
            if !self.painter.draw(Pass::Shadow, false, &mut self.stats) {
                self.shadow_key = 0; // not all there yet: draw it again next frame
            }
            host::end_shadow(self.shadow_map);
            self.stats.shadow_redrawn = true;
        }

        // ---- the picture
        let slot = if multiview { &mut self.stereo } else { &mut self.mono };
        let p = slot.get_or_insert_with(|| Programs::new(multiview));
        let pass = if multiview { Pass::BothEyes } else { Pass::OneEye };
        let quad = self.meshes[self.quad.index()];
        let strip = |stats: &mut RenderStats, n: usize| {
            host::draw(quad.count, host::UNSIGNED_INT, quad.first as usize * 4, n as u32);
            stats.draws += 1;
        };
        for view in 0..if multiview { 1 } else { views.len() as i32 } {
            host::begin_main(view);
            host::state(host::SOLID);
            if !self.batches.is_empty() {
                host::bind_vao(vao);
                host::use_program(p.mesh);
                Self::submit(&self.batches, false, &mut self.stats);
            }
            self.painter.draw(pass, false, &mut self.stats);
            // Sky last: it only fills pixels nothing else covered.
            if self.dome.is_none_or(|d| !self.painter.draw_dome(d, pass)) {
                host::state(host::AT_FAR_PLANE | host::KEEP_DEPTH);
                host::use_program(p.sky);
                host::bind_vao(vao);
                host::draw_fullscreen();
            }
            self.stats.draws += 1;
            // See-through things go last.
            self.painter.draw(pass, true, &mut self.stats);
            if self.strokes.is_empty() && sprites.is_empty() {
                continue;
            }
            host::state(host::PREMULTIPLIED | host::KEEP_DEPTH);
            host::bind_vao(vao);
            if !self.strokes.is_empty() {
                host::use_program(p.line);
                let (stride, at) = (std::mem::size_of::<Stroke>() as u32, inst.len());
                host::attrib(3, 4, host::FLOAT, 0, stride, at, 1);
                host::attrib(4, 4, host::FLOAT, 0, stride, at + 16, 1);
                host::attrib(6, 4, host::UNSIGNED_BYTE, 1, stride, at + 32, 1);
                strip(&mut self.stats, self.strokes.len());
            }
            if !sprites.is_empty() {
                // One draw for all of them, glowing and smoky alike.
                host::use_program(p.particle);
                let stride = std::mem::size_of::<Sprite>() as u32;
                host::attrib(3, 4, host::FLOAT, 0, stride, dots_at, 1);
                host::attrib(6, 4, host::UNSIGNED_BYTE, 1, stride, dots_at + 16, 1);
                strip(&mut self.stats, sprites.len());
            }
        }
        host::state(host::SOLID);
        self.strokes.clear();
        host::bind_vao(0);
    }

    fn submit(batches: &[Batch], depth_only: bool, stats: &mut RenderStats) {
        for b in batches {
            let at = (b.first * INSTANCE_SIZE) as usize;
            for row in 0..3 {
                host::attrib(3 + row, 4, host::FLOAT, 0, INSTANCE_SIZE, at + row as usize * 16, 1);
            }
            if !depth_only {
                for k in 0..3 {
                    host::attrib(6 + k, 4, host::UNSIGNED_BYTE, 1, INSTANCE_SIZE, at + 48 + k as usize * 4, 1);
                }
            }
            host::draw(b.slice.count, host::UNSIGNED_INT, b.slice.first as usize * 4, b.instances);
            stats.draws += 1;
            stats.instances += b.instances;
            stats.triangles += b.slice.count / 3 * b.instances;
        }
    }
}
