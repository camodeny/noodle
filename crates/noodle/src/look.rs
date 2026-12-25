//! Looks: how painted things are drawn. Where [`Material`](crate::render::Material) is lit like real light, a look is
//! artwork: its colours are screen colours, lit and blended as they are, which is how three.js r128 did it.
//!
//! ```ignore
//! let grass = engine.render.load_texture("textures/grass.png", Wrap::Clamp);
//! let look = engine.render.add_look(Look::unlit().texture(grass).cutout(0.38).swaying(Sway::MEADOW));
//! let mesh = engine.render.add_painted(&card);
//! engine.world.spawn((Transform::default(), Painted::new(mesh, look)));
//! ```
//!
//! A game's own shader is a look too: [`Look::custom`]. `shaders/look.glsl` lists what one can use.

use crate::math::*;
use crate::render::MeshId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LookId(pub(crate) u32);

/// Things to show, hide and measure the distance to as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupId(pub(crate) u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureId {
    pub(crate) id: u32,
    pub(crate) array: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shading {
    /// Just the colour: baked light, glowing things.
    Unlit,
    /// Skylight plus the sun, which shade takes away completely.
    Lambert,
    /// Two steps of light, cool shade, warm light, a rim and haze. Shade keeps some light.
    #[default]
    Toon,
}

/// How a look meets what is behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Blend {
    #[default]
    Solid,
    /// Solid, with holes where alpha is below this.
    Cutout(f32),
    Alpha,
    /// Adds light: glows, sparks.
    Add,
    /// Alpha, for colours already multiplied by it. Canvas textures are like this. A shader that writes 0 for alpha
    /// adds light instead, so one draw can hold both.
    Premultiplied,
}

/// Wind. A vertex moves by its own `flex` times a slow wave plus a quick ripple, see [`sway_data`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sway {
    pub wave_speed: f32,
    pub ripple_speed: f32,
    /// How the two change from place to place (x, z), in radians per metre.
    pub wave_dir: [f32; 2],
    pub ripple_dir: [f32; 2],
    /// How far it always leans, and the size of the wave and the ripple.
    pub bias: f32,
    pub wave_amp: f32,
    pub ripple_amp: f32,
    /// How much of it also goes sideways (Z), and the ripple's extra share of that.
    pub cross: f32,
    pub cross_ripple: f32,
    /// How much a tip drops as it bends.
    pub droop: f32,
}
impl Sway {
    pub const MEADOW: Sway = Sway {
        wave_speed: 1.7,
        ripple_speed: 3.4,
        wave_dir: [0.83, 0.51],
        ripple_dir: [-1.52, 0.83],
        bias: 0.25,
        wave_amp: 0.47,
        ripple_amp: 0.12,
        cross: 0.38,
        cross_ripple: 0.13,
        droop: 0.28,
    };
    /// As `swayed` in `look.glsl` wants it, for looks with their own shader.
    pub fn pack(&self) -> [[f32; 4]; 3] {
        [
            [self.wave_speed, self.ripple_speed, self.cross_ripple, self.droop],
            [self.wave_dir[0], self.wave_dir[1], self.ripple_dir[0], self.ripple_dir[1]],
            [self.bias, self.wave_amp, self.ripple_amp, self.cross],
        ]
    }
}

/// What a swaying look needs in `Mesh::data[0]` for each vertex: where its plant is rooted (so the whole plant bends as
/// one), how far this vertex moves (0 at the root), and seconds of head start so neighbours don't move in step.
pub fn sway_data(root_x: f32, root_z: f32, flex: f32, phase: f32) -> [f32; 4] {
    [root_x, root_z, flex, phase]
}

/// A look's own shader: GLSL with a vertex and a fragment stage in one text.
#[derive(Clone, Debug, Default)]
pub struct Code {
    /// Asset files, joined in order, so several looks can share one. Saving one updates the look in place.
    pub files: Vec<String>,
    /// Comes after the files.
    pub text: String,
    /// `#define`s, to get several looks out of one file.
    pub defines: Vec<String>,
}

/// Make one for each look, not for each object, and share it: things with the same mesh and look are one draw.
/// Fields can be changed later through [`Renderer::look_mut`](crate::render::Renderer::look_mut), apart from `code` and
/// the number of `uniforms`.
#[derive(Clone, Debug)]
pub struct Look {
    pub shading: Shading,
    /// Multiplies everything. May go above 1.
    pub color: [f32; 4],
    /// Added after lighting.
    pub glow: Vec3,
    /// Strength of the toon rim.
    pub rim: f32,
    /// `uTex0..3` in a shader. The painted looks use the first.
    pub textures: Vec<TextureId>,
    pub uv_scale: [f32; 2],
    pub uv_offset: [f32; 2],
    pub blend: Blend,
    /// Give the soft edges of a cut-out picture their colour back, if its see-through parts are black.
    pub restore_edges: bool,
    pub double_sided: bool,
    pub sway: Option<Sway>,
    pub fog: bool,
    /// Does shade fall on it?
    pub shaded: bool,
    /// Draw even where something is in front.
    pub on_top: bool,
    /// Hide things behind it. Usually what's solid does and what's see-through doesn't.
    pub hides: Option<bool>,
    /// The shader moves it as time passes, so its shadow has to be drawn again and again.
    pub moves: bool,
    pub code: Option<Code>,
    /// `look[0..]` in the shader, for looks with their own. Up to 1,024.
    pub uniforms: Vec<[f32; 4]>,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            shading: Shading::Toon,
            color: [1.0; 4],
            glow: Vec3::ZERO,
            rim: 0.32,
            textures: Vec::new(),
            uv_scale: [1.0; 2],
            uv_offset: [0.0; 2],
            blend: Blend::Solid,
            restore_edges: false,
            double_sided: false,
            sway: None,
            fog: true,
            shaded: true,
            on_top: false,
            hides: None,
            moves: false,
            code: None,
            uniforms: Vec::new(),
        }
    }
}

impl Look {
    pub fn toon(rim: f32) -> Look {
        Look { rim, ..Look::default() }
    }
    pub fn lambert() -> Look {
        Look { shading: Shading::Lambert, ..Look::default() }
    }
    pub fn unlit() -> Look {
        Look { shading: Shading::Unlit, ..Look::default() }
    }
    /// Your own shader, from asset files.
    pub fn custom(files: &[&str]) -> Look {
        let code = Code { files: files.iter().map(|f| f.to_string()).collect(), ..Default::default() };
        Look { code: Some(code), ..Look::default() }
    }
    /// Your own shader, from text (`include_str!`).
    pub fn custom_text(text: &str) -> Look {
        Look { code: Some(Code { text: text.to_string(), ..Default::default() }), ..Look::default() }
    }
    /// Words and pictures from a [`Canvas`](crate::canvas::Canvas): as drawn, seen from both sides, no fog.
    pub fn sheet(canvas: TextureId) -> Look {
        Look { double_sided: true, fog: false, ..Look::unlit().texture(canvas).blend(Blend::Premultiplied) }
    }
    pub fn define(mut self, name: &str) -> Look {
        self.code.get_or_insert_default().defines.push(name.to_string());
        self
    }
    pub fn uniforms(mut self, u: &[[f32; 4]]) -> Look {
        self.uniforms = u.to_vec();
        self
    }
    /// Call it again for `uTex1` and on.
    pub fn texture(mut self, t: TextureId) -> Look {
        self.textures.push(t);
        self
    }
    /// A screen colour.
    pub fn color(mut self, c: Vec3) -> Look {
        (self.color[0], self.color[1], self.color[2]) = (c.x, c.y, c.z);
        self
    }
    pub fn alpha(mut self, a: f32) -> Look {
        self.color[3] = a;
        self
    }
    pub fn glow(mut self, c: Vec3) -> Look {
        self.glow = c;
        self
    }
    pub fn blend(mut self, b: Blend) -> Look {
        self.blend = b;
        self
    }
    /// Cards of grass and leaves: holes below `alpha`, seen from both sides, edges restored.
    pub fn cutout(mut self, alpha: f32) -> Look {
        (self.blend, self.double_sided, self.restore_edges) = (Blend::Cutout(alpha), true, true);
        self
    }
    pub fn double_sided(mut self) -> Look {
        self.double_sided = true;
        self
    }
    pub fn swaying(mut self, s: Sway) -> Look {
        self.sway = Some(s);
        self
    }
    pub fn no_fog(mut self) -> Look {
        self.fog = false;
        self
    }
    pub fn unshaded(mut self) -> Look {
        self.shaded = false;
        self
    }
    pub fn on_top(mut self) -> Look {
        self.on_top = true;
        self
    }
    pub fn moving(mut self) -> Look {
        self.moves = true;
        self
    }

    pub(crate) fn see_through(&self) -> bool {
        !matches!(self.blend, Blend::Solid | Blend::Cutout(_))
    }
    /// The numbers its shader reads.
    pub(crate) fn pack(&self) -> Vec<[f32; 4]> {
        if self.code.is_some() {
            return if self.uniforms.is_empty() { vec![[0.0; 4]] } else { self.uniforms.clone() };
        }
        let cutoff = if let Blend::Cutout(c) = self.blend { c } else { 0.0 };
        let ([su, sv], [ou, ov], g) = (self.uv_scale, self.uv_offset, self.glow);
        let mut out = vec![self.color, [g.x, g.y, g.z, self.restore_edges as u32 as f32], [self.rim, cutoff, 0.0, 0.0], [su, sv, ou, ov]];
        out.extend(self.sway.unwrap_or(Sway::MEADOW).pack());
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Casts {
    /// Solid looks do. Cut-out and see-through ones don't: a meadow of cards would fill the shadow map.
    #[default]
    Usual,
    /// Also cut-outs, in the shape of the picture, swaying if it does.
    Yes,
    No,
    /// Seen only by the sun: a simple stand-in for something with a costly shadow.
    Only,
}

/// Component: draw this mesh with this look at the entity's `Transform`.
#[derive(Clone, Copy, Debug)]
pub struct Painted {
    pub mesh: MeshId,
    pub look: LookId,
    /// Multiplies the look's colour, and its alpha.
    pub tint: [f32; 4],
    /// Added after lighting, to flash or light up one thing.
    pub glow: Vec3,
    /// For your own shader: `iGlow.w`.
    pub extra: f32,
    /// Which part of the texture to show: left, top, width, height, as fractions. For sheets of labels.
    pub uv: [f32; 4],
    /// Things with a higher number are drawn later. See-through things with the same number go far to near.
    pub order: i16,
    pub casts: Casts,
    pub shown: bool,
    pub group: Option<GroupId>,
}

impl Painted {
    pub fn new(mesh: MeshId, look: LookId) -> Painted {
        Painted {
            mesh,
            look,
            tint: [1.0; 4],
            glow: Vec3::ZERO,
            extra: 0.0,
            uv: [0.0, 0.0, 1.0, 1.0],
            order: 0,
            casts: Casts::Usual,
            shown: true,
            group: None,
        }
    }
    /// A screen colour.
    pub fn tint(mut self, c: Vec3) -> Painted {
        (self.tint[0], self.tint[1], self.tint[2]) = (c.x, c.y, c.z);
        self
    }
    pub fn alpha(mut self, a: f32) -> Painted {
        self.tint[3] = a;
        self
    }
    pub fn glow(mut self, c: Vec3) -> Painted {
        self.glow = c;
        self
    }
    pub fn uv(mut self, rect: [f32; 4]) -> Painted {
        self.uv = rect;
        self
    }
    pub fn order(mut self, o: i16) -> Painted {
        self.order = o;
        self
    }
    pub fn casts(mut self, c: Casts) -> Painted {
        self.casts = c;
        self
    }
    pub fn hidden(mut self) -> Painted {
        self.shown = false;
        self
    }
    pub fn group(mut self, g: GroupId) -> Painted {
        self.group = Some(g);
        self
    }
}

/// A group's switch: [`Renderer::add_group`](crate::render::Renderer::add_group).
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub shown: bool,
    /// Show it only within this many metres (measured flat along the ground) of this spot. It goes again a metre
    /// further out than it came, so standing on the line doesn't make it flicker.
    pub near: Option<(Vec3, f32)>,
}
impl Default for Group {
    fn default() -> Self {
        Group { shown: true, near: None }
    }
}

/// A colour as in CSS: `hex(0xffcf70)`.
pub fn hex(c: u32) -> Vec3 {
    vec3((c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32) / 255.0
}

/// The daylight all painted looks share. Its sun shines from `Environment::sun_dir`. Change it whenever you like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintSky {
    /// Light from above and from below, already times its intensity, and the sun's.
    pub sky: Vec3,
    pub ground: Vec3,
    pub sun: Vec3,
    /// How much sun the toon look keeps in the shade.
    pub shade: f32,
    /// Toon colours: shade is multiplied by `cool`, light by `warm`.
    pub cool: Vec3,
    pub warm: Vec3,
    pub rim: Vec3,
    /// Toon haze: colour, strength, metres until it starts, and density per metre.
    pub haze: Vec3,
    pub haze_strength: f32,
    pub haze_start: f32,
    pub haze_density: f32,
    /// Fog for every look: colour, and the depths where it starts and is complete.
    pub fog: Vec3,
    pub fog_near: f32,
    pub fog_far: f32,
    /// How strong it gets. 0 is no fog at all.
    pub fog_strength: f32,
    /// Multiplies all swaying. 0 is a still day.
    pub wind: f32,
    /// One light among the lit looks, for flashes.
    pub lamp: Lamp,
}

/// A light for a moment: a spell, a spark, a muzzle flash. It shines on the lit looks, worked out at the corners of a mesh, and
/// casts no shadows. Black, as it starts out, is off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub at: Vec3,
    /// A screen colour, times how strong it is.
    pub color: Vec3,
    pub range: f32,
}
impl Default for Lamp {
    fn default() -> Self {
        Lamp { at: Vec3::ZERO, color: Vec3::ZERO, range: 10.0 }
    }
}
impl Default for PaintSky {
    /// A warm, slightly hazy afternoon.
    fn default() -> Self {
        PaintSky {
            sky: hex(0xdbeaff) * 0.68,
            ground: hex(0xc0a181) * 0.68,
            sun: hex(0xffe6bb) * 0.64,
            shade: 0.34,
            cool: vec3(0.66, 0.88, 1.24),
            warm: vec3(1.04, 1.0, 0.9),
            rim: vec3(1.0, 0.95, 0.82),
            haze: vec3(0.48, 0.77, 0.87),
            haze_strength: 0.71,
            haze_start: 12.0,
            haze_density: 0.0036,
            fog: hex(0xb6d0e4),
            fog_near: 9.0,
            fog_far: 71.0,
            fog_strength: 1.0,
            wind: 1.0,
            lamp: Lamp::default(),
        }
    }
}
