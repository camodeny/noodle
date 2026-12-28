//! Draws painted things: sorts what is in view into as few draws as it can, and asks GL for as little as it can.
//!
//! Each mesh has its own buffers. Each pair of mesh and look has a list of where its copies are, sent only when it
//! changes, so scenery that stands still costs two calls: "this mesh" and "draw".

use crate::detail::{Detail, Part, Patch};
use crate::ecs::{FxMap, World};
use crate::host;
use crate::look::*;
use crate::math::*;
use crate::mesh::{Mesh, Vertex, pack_shade};
use crate::render::*;

/// One member of a swarm: many copies of a mesh that a look's shader moves, each by its own numbers.
#[derive(Clone, Copy, Debug)]
pub struct SwarmCopy {
    /// Yours to give a meaning: `aData0` and `aData1` in the shader.
    pub a: [f32; 4],
    pub b: [f32; 4],
    /// `aCopyTint`, a screen colour and alpha.
    pub tint: [f32; 4],
}
impl SwarmCopy {
    pub fn new(a: [f32; 4], b: [f32; 4]) -> SwarmCopy {
        SwarmCopy { a, b, tint: [1.0; 4] }
    }
    pub fn tint(mut self, c: Vec3) -> SwarmCopy {
        (self.tint[0], self.tint[1], self.tint[2]) = (c.x, c.y, c.z);
        self
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
struct CopyData {
    a: [f32; 4],
    b: [f32; 4],
    /// Which copy, and a random number from 0 to 1.
    id: [f32; 4],
    tint: [u8; 4],
}

/// 96 bytes.
#[derive(Clone, Copy)]
#[repr(C)]
struct Placed {
    rows: [[f32; 4]; 3],
    tint: [f32; 4],
    glow: [f32; 4],
    uv: [f32; 4],
}

struct PaintMesh {
    vertices: u32,
    indices: u32,
    index_type: u32,
    count: u32,
    /// Has texture coordinates, and each of the data streams.
    streams: [bool; 4],
    /// Buffer and number of its copies, if it is a swarm.
    copies: Option<(u32, u32)>,
    center: Vec3,
    half: Vec3,
    /// Once they are made: its versions as a whole, the first being all of it, and its patches.
    levels: Vec<Part>,
    patches: Vec<Patch>,
}

/// Where the copies of one mesh with one look are, for one pass.
struct Slot {
    vao: u32,
    buffer: u32,
    sent: Vec<Placed>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    /// 0 solid, 1 cut out, 2 see-through: the order they are drawn in.
    phase: u8,
    order: i16,
    look: u32,
    mesh: u32,
    /// Which of the mesh's versions: 0 is all of it.
    level: u8,
    /// Millimetres from the player, or the reverse for see-through things.
    distance: u32,
    item: u32,
}

#[derive(Clone, Copy)]
struct Draw {
    phase: u8,
    order: i16,
    look: u32,
    mesh: u32,
    level: u8,
    distance: u32,
    copies: u32,
    vao: u32,
    /// Which of `Painter::parts` to draw.
    parts: (u32, u32),
}

/// A shader in use, and the one that will replace it once it has compiled.
#[derive(Clone, Copy, Default)]
struct Program {
    live: u32,
    next: u32,
    /// The last one didn't compile. Wait for new code before trying again.
    broken: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pass {
    OneEye = 0,
    BothEyes = 1,
    Shadow = 2,
}

struct LookSlot {
    look: Look,
    uniforms: u32,
    /// The uniforms have to be sent again.
    stale: bool,
    /// What the shader was built for.
    variant: String,
    programs: [Program; 3],
    /// In which passes it has been drawn with.
    warm: [bool; 3],
}

/// Where the sun's shadows are being drawn.
pub(crate) struct ShadowArea {
    pub center: Vec3,
    pub sun: Vec3,
    pub half: f32,
    pub depth: f32,
}
impl ShadowArea {
    /// Could something here throw a shadow into it?
    pub fn touches(&self, p: Vec3, r: f32) -> bool {
        let d = p - self.center;
        let along = d.dot(self.sun);
        let reach = self.depth * 0.5 + r;
        (d - self.sun * along).len2() < (self.half * 1.45 + r).powi(2) && along > -reach && along < reach
    }
}

#[derive(Default)]
pub(crate) struct Painter {
    looks: Vec<LookSlot>,
    meshes: Vec<Option<PaintMesh>>,
    groups: Vec<(Group, bool)>,
    slots: FxMap<(u32, u32, u8, bool), Slot>,
    transient: Vec<(Painted, Transform)>,
    /// Shader files games' looks are made of.
    sources: FxMap<String, Option<String>>,
    items: Vec<Placed>,
    keys: Vec<Key>,
    shadow_keys: Vec<Key>,
    draws: Vec<Draw>,
    shadow_draws: Vec<Draw>,
    /// Stretches of indices, (first, count), for the picture and for the shadows.
    parts: [Vec<(u32, u32)>; 2],
    /// Goes up when a mesh or a look changes, which can change shadows too.
    version: u32,
    /// Looks handed out for changing since the last frame.
    touched: Vec<u32>,
    scratch: Vec<Placed>,
}

const PAINT: &str = include_str!("shaders/looks/paint.glsl");
const LOOK: &str = include_str!("shaders/look.glsl");

fn look_program(look: &Look, code: &str, defines: &str, pass: Pass) -> u32 {
    let stereo = pass == Pass::BothEyes;
    let ext = if stereo { "#extension GL_OVR_multiview2 : require\n" } else { "" };
    let view = if stereo { "#define VIEW int(gl_ViewID_OVR)\n" } else { "uniform highp int uView;\n#define VIEW uView\n" };
    let shared = format!(
        "precision highp float;\nprecision highp int;\n{view}{}#define LOOK_SIZE {}\n{defines}{}",
        if pass == Pass::Shadow { "#define SHADOW_PASS\n" } else { "" },
        look.pack().len(),
        look.textures
            .iter()
            .enumerate()
            .map(|(i, t)| format!("uniform mediump sampler2D{} uTex{i};\n", if t.array { "Array" } else { "" }))
            .collect::<String>()
    );
    let views = if stereo { "layout(num_views=2) in;\n" } else { "" };
    // `#line` makes the browser's error messages count from the start of the look's own file.
    let vertex = format!("#version 300 es\n{ext}#define VERTEX\n{views}{shared}{COMMON}{LOOK}#line 1\n{code}");
    let fragment = if pass == Pass::Shadow && !matches!(look.blend, Blend::Cutout(_)) {
        "#version 300 es\nprecision mediump float;\nvoid main() {}\n".to_string()
    } else {
        format!("#version 300 es\n{ext}#define FRAGMENT\nprecision mediump sampler2DArray;\n{shared}{COMMON}{LOOK}#line 1\n{code}")
    };
    host::program(vertex.as_ptr(), vertex.len(), fragment.as_ptr(), fragment.len())
}

/// `#define`s for the painted looks. The shadow pass only cares about what changes the outline.
fn variant(look: &Look, pass: Pass) -> String {
    let mut out = String::new();
    let shadow = pass == Pass::Shadow;
    let cutout = matches!(look.blend, Blend::Cutout(_));
    let mut on = |name: &str, yes: bool| {
        if yes {
            out += &format!("#define {name}\n");
        }
    };
    on("SWAY", look.sway.is_some());
    on("CUTOUT", cutout);
    on("TEXTURE", !look.textures.is_empty() && (cutout || !shadow));
    if !shadow {
        on("SHADOWED", look.shaded && look.shading != Shading::Unlit);
        on("FOG", look.fog);
        on("LIT", look.shading != Shading::Unlit);
        on("PREMULTIPLIED", look.blend == Blend::Premultiplied);
        out += &format!("#define SHADING {}\n", look.shading as u32);
    }
    out
}

impl LookSlot {
    /// Get the shader compiling, for one pass. The old one stays in use until the new one is ready.
    fn compile(&mut self, sources: &FxMap<String, Option<String>>, pass: Pass) {
        let program = match &self.look.code {
            None => look_program(&self.look, PAINT, &variant(&self.look, pass), pass),
            Some(code) => {
                let mut text = String::new();
                for f in &code.files {
                    let Some(Some(s)) = sources.get(f) else { return };
                    text += s;
                    text += "\n";
                }
                text += &code.text;
                let defines: String = code.defines.iter().map(|d| format!("#define {d}\n")).collect();
                look_program(&self.look, &text, &defines, pass)
            }
        };
        let p = &mut self.programs[pass as usize];
        (p.next, p.broken) = (program, false);
    }
    fn compile_all(&mut self, sources: &FxMap<String, Option<String>>) {
        self.variant = variant(&self.look, Pass::OneEye);
        self.compile(sources, Pass::OneEye);
        // Ready for when the headset goes on.
        if host::can_multiview() != 0 {
            self.compile(sources, Pass::BothEyes);
        }
        let shadow = &mut self.programs[Pass::Shadow as usize];
        if shadow.live != 0 || shadow.next != 0 {
            self.compile(sources, Pass::Shadow);
        }
    }
    /// The shader to use now, if there is one yet.
    fn program(&mut self, sources: &FxMap<String, Option<String>>, pass: Pass) -> Option<u32> {
        let p = self.programs[pass as usize];
        if p.live == 0 && p.next == 0 && !p.broken {
            self.compile(sources, pass);
        }
        let p = &mut self.programs[pass as usize];
        if p.next != 0 {
            match host::program_state(p.next, 0) {
                host::PROGRAM_READY => {
                    *p = Program { live: p.next, ..Default::default() };
                    self.warm[pass as usize] = false;
                }
                host::PROGRAM_BROKEN => (p.next, p.broken) = (0, true),
                _ => {}
            }
        }
        (p.live != 0).then_some(p.live)
    }
    fn state(&self) -> u32 {
        let l = &self.look;
        let blend = match l.blend {
            Blend::Solid | Blend::Cutout(_) => host::SOLID,
            Blend::Alpha => host::ALPHA,
            Blend::Add => host::ADD,
            Blend::Premultiplied => host::PREMULTIPLIED,
        };
        let on = |yes: bool, bit: u32| if yes { bit } else { 0 };
        let hides = l.hides.unwrap_or(!l.see_through());
        blend | on(l.double_sided, host::BOTH_SIDES) | on(!hides, host::KEEP_DEPTH) | on(l.on_top, host::IGNORE_DEPTH)
    }
    fn send_uniforms(&mut self) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let u = self.look.pack();
        let b = host::bytes(&u);
        host::bind_buffer(host::UNIFORM_BUFFER, self.uniforms);
        host::buffer_data(host::UNIFORM_BUFFER, b.as_ptr(), b.len(), host::DYNAMIC_DRAW);
    }
}

fn buffer(target: u32, data: &[u8], usage: u32) -> u32 {
    let b = host::create_buffer();
    host::bind_buffer(target, b);
    host::buffer_data(target, data.as_ptr(), data.len(), usage);
    b
}

fn random(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    for k in [0x7feb_352du32, 0x846c_a68b] {
        x = (x ^ x >> 15).wrapping_mul(k);
    }
    (x >> 8) as f32 / (1u32 << 24) as f32
}

impl PaintMesh {
    fn new(m: &Mesh, copies: Option<&[SwarmCopy]>) -> PaintMesh {
        let n = m.vertices.len();
        for (what, len) in [("uv", m.uv.len()), ("data[0]", m.data[0].len()), ("data[1]", m.data[1].len()), ("data[2]", m.data[2].len())] {
            assert!(len == 0 || len == n, "a mesh with {n} vertices has {len} entries of {what}");
        }
        let streams = [!m.uv.is_empty(), !m.data[0].is_empty(), !m.data[1].is_empty(), !m.data[2].is_empty()];
        let mut v = Vec::with_capacity(n * Self::stride(&streams));
        for i in 0..n {
            v.extend_from_slice(host::bytes(&m.vertices[i..=i]));
            m.uv.get(i).inspect(|u| v.extend_from_slice(host::bytes(&u[..])));
            m.data.iter().filter_map(|d| d.get(i)).for_each(|d| v.extend_from_slice(host::bytes(&d[..])));
        }
        host::bind_vao(0);
        let short = n <= 0xffff;
        let indices = if short {
            let i: Vec<u16> = m.indices.iter().map(|i| *i as u16).collect();
            buffer(host::ELEMENT_ARRAY_BUFFER, host::bytes(&i), host::STATIC_DRAW)
        } else {
            buffer(host::ELEMENT_ARRAY_BUFFER, host::bytes(&m.indices), host::STATIC_DRAW)
        };
        let copies = copies.map(|c| {
            let data = c.iter().enumerate().map(|(i, c)| CopyData {
                a: c.a,
                b: c.b,
                id: [i as f32, random(i as u32), 0.0, 0.0],
                tint: pack_shade(vec3(c.tint[0], c.tint[1], c.tint[2]), c.tint[3]),
            });
            let data: Vec<_> = data.collect();
            (buffer(host::ARRAY_BUFFER, host::bytes(&data), host::STATIC_DRAW), c.len() as u32)
        });
        let (lo, hi) = m.extent();
        PaintMesh {
            vertices: buffer(host::ARRAY_BUFFER, &v, host::STATIC_DRAW),
            indices,
            index_type: if short { host::UNSIGNED_SHORT } else { host::UNSIGNED_INT },
            count: m.indices.len() as u32,
            streams,
            copies,
            center: (lo + hi) * 0.5,
            half: (hi - lo) * 0.5,
            levels: vec![Part { first: 0, count: m.indices.len() as u32, error: 0.0 }],
            patches: Vec::new(),
        }
    }
    fn stride(streams: &[bool; 4]) -> usize {
        std::mem::size_of::<Vertex>() + if streams[0] { 8 } else { 0 } + streams[1..].iter().filter(|s| **s).count() * 16
    }
    fn free(self) {
        [Some(self.vertices), Some(self.indices), self.copies.map(|c| c.0)].into_iter().flatten().for_each(|b| host::delete(b));
    }
    /// The simplest version that is no further off than this.
    fn coarsest(&self, slack: f32) -> u8 {
        self.levels[1..].iter().take_while(|l| l.error <= slack).count() as u8
    }
    /// Tell GL how to read this mesh, once. Attribute numbers are those in `look.glsl`.
    fn slot(&self) -> Slot {
        let (vao, places) = (host::create_vao(), host::create_buffer());
        host::bind_vao(vao);
        host::bind_buffer(host::ELEMENT_ARRAY_BUFFER, self.indices);
        host::bind_buffer(host::ARRAY_BUFFER, self.vertices);
        let stride = Self::stride(&self.streams) as u32;
        host::attrib(0, 3, host::FLOAT, 0, stride, 0, 0);
        host::attrib(1, 4, host::BYTE, 1, stride, 12, 0);
        host::attrib(2, 4, host::UNSIGNED_BYTE, 1, stride, 16, 0);
        let mut at = std::mem::size_of::<Vertex>();
        for (i, _) in self.streams.iter().enumerate().filter(|(_, on)| **on) {
            let size = if i == 0 { 2 } else { 4 };
            host::attrib(9 + i as u32, size, host::FLOAT, 0, stride, at, 0);
            at += size as usize * 4;
        }
        let mut divisor = 1;
        if let Some((copies, n)) = self.copies {
            let stride = std::mem::size_of::<CopyData>() as u32;
            host::bind_buffer(host::ARRAY_BUFFER, copies);
            (0..3).for_each(|i| host::attrib(10 + i, 4, host::FLOAT, 0, stride, i as usize * 16, 1));
            host::attrib(13, 4, host::UNSIGNED_BYTE, 1, stride, 48, 1);
            // Every copy reads the one place the whole swarm is at.
            divisor = n;
        }
        host::bind_buffer(host::ARRAY_BUFFER, places);
        (0..6).for_each(|i| host::attrib(3 + i, 4, host::FLOAT, 0, std::mem::size_of::<Placed>() as u32, i as usize * 16, divisor));
        Slot { vao, buffer: places, sent: Vec::new() }
    }
}

impl Painter {
    /// Find what each pass has to draw. Returns a number that changes when the shadows would.
    #[allow(clippy::too_many_arguments)]
    pub fn gather(&mut self, world: &mut World, shared: &dyn Fn(MeshId) -> Mesh, cull: &Culler, shadow: Option<&ShadowArea>, sight: Eyesight, wind: f32, step: u32) -> u64 {
        let focus = sight.focus;
        for i in std::mem::take(&mut self.touched) {
            let l = &mut self.looks[i as usize];
            let new = l.look.code.is_none() && l.variant != variant(&l.look, Pass::OneEye);
            if new {
                l.compile_all(&self.sources);
            }
            self.version += (new || matches!(l.look.blend, Blend::Cutout(_))) as u32;
        }
        for (g, on) in &mut self.groups {
            *on = g.shown && g.near.is_none_or(|(at, r)| (at - focus).flat().len() < r + if *on { 1.0 } else { 0.0 });
        }
        self.items.clear();
        self.keys.clear();
        self.shadow_keys.clear();
        let mut hash = self.version as u64;
        let mut lost = Vec::new();
        let transient = std::mem::take(&mut self.transient);
        let own = world.query::<(&Transform, &Painted)>().map(|(_, (t, p))| (p, t));
        for (p, t) in own.chain(transient.iter().map(|(p, t)| (p, t))) {
            if !p.shown || p.mesh == MeshId::NONE || p.group.is_some_and(|g| !self.groups[g.0 as usize].1) {
                continue;
            }
            let Some(Some(m)) = self.meshes.get(p.mesh.index()) else {
                lost.push(p.mesh);
                continue;
            };
            let r = Mat3::from_quat(t.rot);
            let axes = [r.x * t.scale.x, r.y * t.scale.y, r.z * t.scale.z];
            let center = t.pos + axes[0] * m.center.x + axes[1] * m.center.y + axes[2] * m.center.z;
            let half = [axes[0] * m.half.x, axes[1] * m.half.y, axes[2] * m.half.z];
            let look = &self.looks[p.look.0 as usize].look;
            let see = p.casts != Casts::Only && cull.sees_box(center, half);
            let casts = match p.casts {
                Casts::Usual => look.blend == Blend::Solid && look.code.is_none(),
                Casts::Yes | Casts::Only => true,
                Casts::No => false,
            };
            let radius = (half[0].abs() + half[1].abs() + half[2].abs()).len();
            let casts = casts && shadow.is_some_and(|s| s.touches(center, radius));
            if !see && !casts {
                continue;
            }
            let phase = match look.blend {
                Blend::Solid => 0,
                Blend::Cutout(_) => 1,
                _ => 2,
            };
            let mm = ((center - focus).len() * 1000.0).min(4e9) as u32;
            let distance = if phase == 2 { !mm } else { mm };
            let scale = t.scale.abs().max_element();
            // A long wall is as near as its nearest part.
            let away = nearest(focus - center, &half);
            let level = m.coarsest(sight.slack(focus + Vec3::X * away, 0.0, scale));
            let key = Key { phase, order: p.order, look: p.look.0, mesh: p.mesh.index() as u32, level, distance, item: self.items.len() as u32 };
            let [x, y, z] = axes;
            self.items.push(Placed {
                rows: [[x.x, y.x, z.x, t.pos.x], [x.y, y.y, z.y, t.pos.y], [x.z, y.z, z.z, t.pos.z]],
                tint: p.tint,
                glow: [p.glow.x, p.glow.y, p.glow.z, p.extra],
                uv: p.uv,
            });
            if see {
                self.keys.push(key);
            }
            if casts {
                // The order here is up to the entities, not to where the player stands.
                self.shadow_keys.push(Key { distance: 0, level: m.coarsest(sight.shadow_slack(scale)), ..key });
                hash = hash_bytes(hash ^ (key.look as u64) << 32 ^ key.mesh as u64, host::bytes(&self.items[key.item as usize..=key.item as usize]));
                if look.moves || look.sway.is_some() && wind != 0.0 {
                    hash = hash_bytes(hash, &step.to_le_bytes());
                }
                if phase == 1 {
                    // Its picture may have only just arrived.
                    hash = hash_bytes(hash, &host::loads().to_le_bytes());
                }
            }
        }
        self.transient = transient;
        self.transient.clear();
        // Meshes from the shared buffer get buffers of their own the first time they are painted; seen next frame.
        for id in lost {
            if self.meshes.get(id.index()).is_none_or(|m| m.is_none()) {
                self.set_mesh(id, Some(PaintMesh::new(&shared(id), None)));
            }
        }
        self.keys.sort_unstable();
        self.shadow_keys.sort_unstable();
        self.build(false, Some(cull), None, sight);
        // Far to near, in whole draws.
        let first = self.draws.partition_point(|d| d.phase < 2);
        self.draws[first..].sort_by_key(|d| (d.order, d.distance));
        hash
    }

    /// Runs of the same mesh and look become draws, and any that moved send their places again.
    pub fn build(&mut self, shadow: bool, cull: Option<&Culler>, area: Option<&ShadowArea>, sight: Eyesight) {
        let parts = &mut self.parts[shadow as usize];
        parts.clear();
        let (keys, draws) = if shadow { (&self.shadow_keys, &mut self.shadow_draws) } else { (&self.keys, &mut self.draws) };
        draws.clear();
        let places = &mut self.scratch;
        places.clear();
        for run in keys.chunk_by(|a, b| (a.phase, a.order, a.look, a.mesh, a.level) == (b.phase, b.order, b.look, b.mesh, b.level)) {
            let k = run[0];
            let Some(mesh) = &self.meshes[k.mesh as usize] else { continue };
            if mesh.count == 0 {
                continue;
            }
            let start = places.len();
            places.extend(run.iter().map(|k| self.items[k.item as usize]));
            // Same mesh and look, but another `order`: it needs a list of its own. (Rare: UI-like things.)
            let mut turn = (k.order != 0) as u32;
            while k.order != 0 && draws.iter().any(|d: &Draw| (d.look, d.mesh, d.level) == (k.look, k.mesh | turn << 24, k.level)) {
                turn += 1;
            }
            let slot = self.slots.entry((k.look, k.mesh | turn << 24, k.level, shadow)).or_insert_with(|| mesh.slot());
            let list = &places[start..];
            if host::bytes(&slot.sent) != host::bytes(list) {
                slot.sent = list.to_vec();
                let b = host::bytes(list);
                host::bind_buffer(host::ARRAY_BUFFER, slot.buffer);
                host::buffer_data(host::ARRAY_BUFFER, b.as_ptr(), b.len(), host::DYNAMIC_DRAW);
            }
            let copies = mesh.copies.map_or(run.len() as u32, |c| c.1);
            let from = parts.len();
            if run.len() == 1 && mesh.patches.len() > 1 {
                // On its own, each patch gets what it needs, and those out of sight get nothing.
                let t = &list[0].rows;
                let (x, y, z) = (vec3(t[0][0], t[1][0], t[2][0]), vec3(t[0][1], t[1][1], t[2][1]), vec3(t[0][2], t[1][2], t[2][2]));
                let scale = x.len2().max(y.len2()).max(z.len2()).sqrt();
                for p in &mesh.patches {
                    let c = vec3(t[0][3], t[1][3], t[2][3]) + x * p.center.x + y * p.center.y + z * p.center.z;
                    let r = p.radius * scale;
                    if cull.is_some_and(|k| !k.sees(c, r)) || area.is_some_and(|a| !a.touches(c, r)) {
                        continue;
                    }
                    let slack = if shadow { sight.shadow_slack(scale) } else { sight.slack(c, r, scale) };
                    let l = p.levels.iter().take_while(|l| l.error <= slack).last().unwrap_or(&p.levels[0]);
                    match parts[from..].last_mut() {
                        Some(last) if last.0 + last.1 == l.first => last.1 += l.count,
                        _ => parts.push((l.first, l.count)),
                    }
                }
                let whole = mesh.levels[k.level as usize];
                if whole.count < parts[from..].iter().map(|p| p.1).sum() {
                    parts.truncate(from);
                    parts.push((whole.first, whole.count));
                }
            } else {
                let l = mesh.levels[k.level as usize];
                parts.push((l.first, l.count));
            }
            let parts = (from as u32, parts.len() as u32);
            draws.push(Draw { phase: k.phase, order: k.order, look: k.look, mesh: k.mesh | turn << 24, level: k.level, distance: k.distance, copies, vao: slot.vao, parts });
        }
    }

    pub fn send_uniforms(&mut self) {
        self.looks.iter_mut().for_each(LookSlot::send_uniforms);
    }

    /// Get GL ready for a look. False if its shader isn't there yet.
    fn wear(&mut self, look: u32, pass: Pass, extra: u32) -> bool {
        let l = &mut self.looks[look as usize];
        let Some(program) = l.program(&self.sources, pass) else { return false };
        l.warm[pass as usize] = true;
        host::use_program(program);
        host::state(if pass == Pass::Shadow { l.state() & host::BOTH_SIDES } else { l.state() | extra });
        host::bind_uniform_buffer(1, l.uniforms);
        l.look.textures.iter().enumerate().for_each(|(i, t)| host::bind_texture(i as u32 + 1, t.id));
        true
    }

    /// `see_through`: only those, or only the others. False if some shaders are still compiling.
    pub fn draw(&mut self, pass: Pass, see_through: bool, stats: &mut RenderStats) -> bool {
        let draws = std::mem::take(if pass == Pass::Shadow { &mut self.shadow_draws } else { &mut self.draws });
        let split = if pass == Pass::Shadow { draws.len() } else { draws.partition_point(|d| d.phase < 2) };
        let (mut worn, mut complete) = (None, true);
        for d in if see_through { &draws[split..] } else { &draws[..split] } {
            if worn.is_none_or(|(look, _)| look != d.look) {
                let ready = self.wear(d.look, pass, 0);
                // Only a shader on its way is worth another try: a file that arrives asks for one itself.
                complete &= ready || self.looks[d.look as usize].programs[pass as usize].next == 0;
                worn = Some((d.look, ready));
            }
            let (Some((_, true)), Some(m)) = (worn, &self.meshes[(d.mesh & 0xff_ffff) as usize]) else { continue };
            host::bind_vao(d.vao);
            let size = if m.index_type == host::UNSIGNED_SHORT { 2 } else { 4 };
            for (first, count) in &self.parts[(pass == Pass::Shadow) as usize][d.parts.0 as usize..d.parts.1 as usize] {
                host::draw(*count, m.index_type, *first as usize * size, d.copies);
                stats.draws += 1;
                stats.triangles += count / 3 * d.copies;
            }
            stats.instances += d.copies;
        }
        *(if pass == Pass::Shadow { &mut self.shadow_draws } else { &mut self.draws }) = draws;
        complete
    }

    /// A look whose shader for this pass has never been drawn with.
    pub fn cold(&self, pass: Pass) -> Option<usize> {
        (self.looks.iter()).position(|l| {
            let p = l.programs[pass as usize];
            !l.warm[pass as usize] && !p.broken && p.live + p.next != 0
        })
    }
    /// Collect up to `few` shaders that were compiling for a pass. True if there are more.
    pub fn collect(&mut self, pass: Pass, mut few: u32) -> bool {
        for l in &mut self.looks {
            if l.programs[pass as usize].next == 0 {
                continue;
            }
            if few == 0 {
                return true;
            }
            l.program(&self.sources, pass);
            few -= 1;
        }
        false
    }
    /// The first draw with a shader takes a few milliseconds more than the next. Get those over with one a frame, before the
    /// game needs them.
    pub fn warm_up(&mut self, pass: Pass) {
        if let Some(i) = self.cold(pass)
            && self.wear(i as u32, pass, 0)
        {
            host::draw_nowhere();
        }
    }

    /// Fill everything still empty with a look that needs no mesh.
    pub fn draw_dome(&mut self, look: LookId, pass: Pass) -> bool {
        if !self.wear(look.0, pass, host::AT_FAR_PLANE | host::KEEP_DEPTH) {
            return false;
        }
        host::bind_vao(0);
        host::draw_fullscreen();
        true
    }

    /// A file came in. True if it is a shader some look uses.
    pub fn source_arrived(&mut self, path: &str, data: &[u8]) -> bool {
        let Some(s) = self.sources.get_mut(path) else { return false };
        *s = Some(String::from_utf8_lossy(data).into_owned());
        for l in &mut self.looks {
            if l.look.code.as_ref().is_some_and(|c| c.files.iter().any(|f| f == path)) {
                l.compile_all(&self.sources);
            }
        }
        self.version += 1;
        true
    }

    fn set_mesh(&mut self, id: MeshId, mesh: Option<PaintMesh>) {
        let i = id.index();
        if self.meshes.len() <= i {
            self.meshes.resize_with(i + 1, || None);
        }
        if let Some(old) = std::mem::replace(&mut self.meshes[i], mesh) {
            old.free();
            // GL remembers which buffers each pair reads, so they start over.
            self.slots.retain(|(_, m, _, _), s| {
                let keep = (m & 0xff_ffff) as usize != i;
                if !keep {
                    host::delete(s.vao);
                    host::delete(s.buffer);
                }
                keep
            });
        }
        self.version += 1;
    }
    /// Patches and simpler versions of a mesh are ready. Its indices are replaced by those of all of them.
    pub fn detail_arrived(&mut self, id: MeshId, made: &Detail) {
        let Some(Some(m)) = self.meshes.get_mut(id.index()) else { return };
        if made.levels.is_empty() {
            return;
        }
        // Not the vertex array that happens to be bound: those keep the buffer they had, which stays the same one.
        host::bind_vao(0);
        host::bind_buffer(host::ELEMENT_ARRAY_BUFFER, m.indices);
        if made.indices.is_empty() {
            // The page kept them, already the right size.
            host::buffer_answer(host::ELEMENT_ARRAY_BUFFER, host::STATIC_DRAW);
        } else if m.index_type == host::UNSIGNED_SHORT {
            let short: Vec<u16> = made.indices.iter().map(|i| *i as u16).collect();
            let b = host::bytes(&short);
            host::buffer_data(host::ELEMENT_ARRAY_BUFFER, b.as_ptr(), b.len(), host::STATIC_DRAW);
        } else {
            let b = host::bytes(&made.indices);
            host::buffer_data(host::ELEMENT_ARRAY_BUFFER, b.as_ptr(), b.len(), host::STATIC_DRAW);
        }
        (m.levels, m.patches) = (made.levels.clone(), made.patches.clone());
        self.version += 1;
    }
}

/// How far a spot is from a box, given as in `Culler::sees_box`. The spot is measured from the box's middle.
fn nearest(p: Vec3, half: &[Vec3; 3]) -> f32 {
    let out = |h: &Vec3| {
        let l = h.len();
        if l > 1e-9 { (p.dot(*h).abs() / l - l).max(0.0) } else { 0.0 }
    };
    // Flat boxes have no third direction to be out in: the straight way to the middle covers those.
    let boxed = half.iter().map(|h| out(h) * out(h)).sum::<f32>().sqrt();
    boxed.max(p.len() - half.iter().map(|h| h.len2()).sum::<f32>().sqrt())
}

/// Everything painted. See [`crate::look`].
impl Renderer {
    pub fn add_look(&mut self, look: Look) -> LookId {
        let p = &mut self.painter;
        for f in look.code.iter().flat_map(|c| &c.files) {
            p.sources.entry(f.clone()).or_insert_with(|| {
                host::request_asset(f.as_ptr(), f.len());
                None
            });
        }
        let mut slot = LookSlot { look, uniforms: host::create_buffer(), stale: true, variant: String::new(), programs: Default::default(), warm: [false; 3] };
        slot.compile_all(&p.sources);
        p.looks.push(slot);
        LookId(p.looks.len() as u32 - 1)
    }
    pub fn look(&self, id: LookId) -> &Look {
        &self.painter.looks[id.0 as usize].look
    }
    /// Change a look. Everything wearing it follows.
    pub fn look_mut(&mut self, id: LookId) -> &mut Look {
        if self.painter.touched.last() != Some(&id.0) {
            self.painter.touched.push(id.0);
        }
        let l = &mut self.painter.looks[id.0 as usize];
        l.stale = true;
        &mut l.look
    }
    /// Change one of the numbers its shader reads as `look[i]`. Sent once a frame, however many change.
    pub fn set_uniform(&mut self, id: LookId, i: usize, value: [f32; 4]) {
        let l = &mut self.painter.looks[id.0 as usize];
        if l.look.uniforms[i] != value {
            l.look.uniforms[i] = value;
            l.stale = true;
        }
    }
    /// Load a mesh for [`Painted`] things. It gets buffers of its own, so it can be big, and be replaced or removed.
    /// (Meshes from [`Renderer::add_mesh`] can be painted as well.)
    pub fn add_painted(&mut self, m: &Mesh) -> MeshId {
        let id = self.reserve_mesh();
        self.painter.set_mesh(id, Some(PaintMesh::new(m, None)));
        self.simplify(id, m, false);
        id
    }
    /// Many copies of a mesh in one draw, moved by the shader of a custom look: fish, moths, petals. Give the mesh
    /// `bounds` that hold every place a copy can get to. Use it on one entity at a time.
    pub fn add_swarm(&mut self, m: &Mesh, copies: &[SwarmCopy]) -> MeshId {
        let id = self.reserve_mesh();
        let nothing = Mesh::default();
        self.painter.set_mesh(id, Some(PaintMesh::new(if copies.is_empty() { &nothing } else { m }, Some(copies))));
        id
    }
    /// Fit for doing every frame, so no simpler versions are made of it: it is drawn whole at any distance.
    pub fn replace_painted(&mut self, id: MeshId, m: &Mesh) {
        self.forget_jobs(id);
        self.painter.set_mesh(id, Some(PaintMesh::new(m, None)));
    }
    pub fn replace_swarm(&mut self, id: MeshId, m: &Mesh, copies: &[SwarmCopy]) {
        let nothing = Mesh::default();
        self.painter.set_mesh(id, Some(PaintMesh::new(if copies.is_empty() { &nothing } else { m }, Some(copies))));
    }
    /// Free a mesh made with `add_painted` or `add_swarm`. Nothing may use it any more.
    pub fn remove_painted(&mut self, id: MeshId) {
        self.forget_jobs(id);
        self.painter.set_mesh(id, None);
        self.release_mesh(id);
    }
    pub fn add_group(&mut self, g: Group) -> GroupId {
        self.painter.groups.push((g, false));
        GroupId(self.painter.groups.len() as u32 - 1)
    }
    pub fn group_mut(&mut self, id: GroupId) -> &mut Group {
        &mut self.painter.groups[id.0 as usize].0
    }
    /// Is the group in sight at the moment? (Its switch, and how far away it is.)
    pub fn group_on(&self, id: GroupId) -> bool {
        self.painter.groups[id.0 as usize].1
    }
    /// Draw something painted for this frame only.
    pub fn paint(&mut self, p: Painted, t: &Transform) {
        self.painter.transient.push((p, *t));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Stage {
        world: World,
        render: Renderer,
        now: f64,
    }
    impl Stage {
        fn new() -> Stage {
            Stage { world: World::default(), render: Renderer::default(), now: 1.0 }
        }
        fn put(&mut self, at: Vec3, look: LookId, change: impl Fn(Painted) -> Painted) -> crate::ecs::Entity {
            let mesh = self.render.add_painted(&Mesh::unit_box());
            self.world.spawn((Transform::at(at), change(Painted::new(mesh, look))))
        }
        /// One 60th of a second later, from the origin looking along -Z.
        fn frame(&mut self) -> RenderStats {
            self.now += 1.0 / 60.0;
            self.render.time = self.now;
            let view = View { proj: Mat4::perspective(1.3, 1.6, 0.05, 1000.0), ..Default::default() };
            self.render.render(&mut self.world, &[view], Vec3::ZERO, false, &[]);
            self.render.stats
        }
        /// How many of the next 60 frames draw the shadows again.
        fn redraws(&mut self) -> u32 {
            (0..60).map(|_| self.frame().shadow_redrawn as u32).sum()
        }
    }
    const AHEAD: Vec3 = vec3(0.0, 0.0, -5.0);

    #[test]
    fn copies_share_a_draw_and_hidden_things_cost_nothing() {
        let mut s = Stage::new();
        let look = s.render.add_look(Look::toon(0.3));
        let cube = s.render.cube;
        for x in 0..5 {
            s.world.spawn((Transform::at(AHEAD + Vec3::X * x as f32), Painted::new(cube, look).casts(Casts::No)));
        }
        s.frame(); // the shared cube gets buffers of its own
        let sky = 1;
        assert_eq!((s.frame().draws, s.frame().instances), (1 + sky, 5));
        s.put(-AHEAD, look, |p| p.casts(Casts::No)); // behind
        s.put(AHEAD, look, |p| p.hidden());
        let group = s.render.add_group(Group { shown: true, near: Some((vec3(0.0, 9.0, -20.0), 15.0)) });
        s.put(vec3(0.0, 0.0, -20.0), look, |p| p.casts(Casts::No).group(group));
        assert_eq!(s.frame().draws, 1 + sky);
        s.render.group_mut(group).near = Some((vec3(0.0, 9.0, -20.0), 21.0));
        assert_eq!(s.frame().draws, 2 + sky);
        assert!(s.render.group_on(group));
        // Half a metre too far, but it was in sight already.
        s.render.group_mut(group).near = Some((Vec3::Z * -20.0, 19.5));
        assert_eq!(s.frame().draws, 2 + sky);
        s.render.group_mut(group).shown = false;
        assert_eq!(s.frame().draws, 1 + sky);
    }

    #[test]
    fn shadows_are_drawn_when_they_change() {
        let mut s = Stage::new();
        let toon = s.render.add_look(Look::toon(0.3));
        let box_ = s.put(AHEAD, toon, |p| p);
        assert_eq!((s.redraws(), s.redraws()), (1, 0));
        s.world.get_mut::<Transform>(box_).unwrap().pos.x += 0.1;
        assert_eq!(s.redraws(), 1);
        // Neither of these casts one unless told to.
        let leaves = s.render.add_look(Look::unlit().cutout(0.5).swaying(Sway::MEADOW));
        let glass = s.render.add_look(Look::unlit().blend(Blend::Alpha));
        let plant = s.put(AHEAD, leaves, |p| p);
        s.put(AHEAD, glass, |p| p);
        assert_eq!((s.redraws(), s.redraws()), (1, 0), "new meshes redraw them once, to be sure");
        s.world.get_mut::<Painted>(plant).unwrap().casts = Casts::Yes;
        let n = s.redraws();
        assert!((29..=31).contains(&n), "a swaying one redraws them 30 times a second, not {n}");
        s.render.paint_sky.wind = 0.0;
        s.redraws();
        assert_eq!(s.redraws(), 0, "no wind, no change");
        // Far away, nothing it does matters.
        s.render.paint_sky.wind = 1.0;
        s.world.get_mut::<Transform>(plant).unwrap().pos.x = 200.0;
        s.redraws();
        assert_eq!(s.redraws(), 0);
    }

    #[test]
    fn a_shader_file_that_never_comes_costs_nothing() {
        let mut s = Stage::new();
        let look = s.render.add_look(Look::custom(&["nowhere.glsl"]));
        s.put(AHEAD, look, |p| p.casts(Casts::Yes));
        assert_eq!((s.redraws(), s.redraws()), (1, 0));
        s.render.painter.source_arrived("nowhere.glsl", b"void main() {}");
        assert_eq!((s.redraws(), s.redraws()), (1, 0), "here after all");
    }

    #[test]
    fn a_stand_in_is_only_for_the_sun() {
        let mut s = Stage::new();
        let look = s.render.add_look(Look::toon(0.3));
        s.put(AHEAD, look, |p| p.casts(Casts::Only));
        let first = s.frame();
        assert_eq!((first.draws, first.shadow_redrawn), (2, true), "one into the shadow map, and the sky");
        assert_eq!(s.frame().draws, 1);
    }

    #[test]
    fn see_through_things_go_far_to_near_within_their_order() {
        let mut s = Stage::new();
        let (glass, solid) = (s.render.add_look(Look::unlit().blend(Blend::Alpha)), s.render.add_look(Look::unlit()));
        let near = s.put(vec3(0.0, 0.0, -3.0), glass, |p| p);
        let far = s.put(vec3(0.0, 0.0, -9.0), glass, |p| p);
        let label = s.put(vec3(0.0, 0.0, -30.0), glass, |p| p.order(5));
        let wall = s.put(vec3(0.0, 0.0, -20.0), solid, |p| p);
        s.frame();
        let mesh = |s: &Stage, e| s.world.get::<Painted>(e).unwrap().mesh.index() as u32;
        let order: Vec<_> = s.render.painter.draws.iter().map(|d| d.mesh & 0xff_ffff).collect();
        assert_eq!(order, [wall, far, near, label].map(|e| mesh(&s, e)));
    }

    #[test]
    fn a_swarm_is_one_draw_and_meshes_can_go() {
        let mut s = Stage::new();
        let look = s.render.add_look(Look::custom_text("void main() {}"));
        let fish = Mesh { bounds: Mesh::EVERYWHERE, ..Mesh::unit_box() };
        let school = s.render.add_swarm(&fish, &[SwarmCopy::new([0.0; 4], [0.0; 4]); 40]);
        let e = s.world.spawn((Transform::at(-AHEAD), Painted::new(school, look)));
        assert_eq!((s.frame().draws, s.frame().instances), (2, 40));
        s.world.despawn(e);
        s.render.remove_painted(school);
        assert_eq!(s.frame().draws, 1);
        assert_eq!(s.render.add_painted(&fish), school, "its number is used again");
    }
}
