//! Pictures on things: from image files, from pixels, or drawn by a [`Canvas`].
//!
//! Colours are used as they are in the file, which is what the painted looks want.

use crate::canvas::Canvas;
use crate::host;
use crate::look::TextureId;
use crate::render::Renderer;

/// What happens past a picture's edge, and how it is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wrap {
    #[default]
    Clamp,
    Repeat,
}

/// The full set of choices, for the few that need them. `Wrap::Repeat.into()` gives the usual ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sampling {
    pub wrap: Wrap,
    /// Turn colours into linear light on the way out, for shaders that light like the real thing.
    pub linear_light: bool,
    /// No smaller versions for the distance. For pictures that change often and are only seen close up.
    pub no_mipmaps: bool,
    /// Square pixels, not smooth ones.
    pub blocky: bool,
}
impl From<Wrap> for Sampling {
    fn from(wrap: Wrap) -> Sampling {
        Sampling { wrap, ..Default::default() }
    }
}
impl Sampling {
    fn flags(self) -> u32 {
        (self.wrap == Wrap::Repeat) as u32 | (self.linear_light as u32) << 1 | (self.no_mipmaps as u32) << 2 | (self.blocky as u32) << 3
    }
}

impl Renderer {
    /// A PNG or JPG from the game's assets, or a KTX2 file of ASTC blocks (`tools/ktx2.mjs` makes them): those take a
    /// quarter to a ninth of the memory, but the page can't make smaller versions of them, so the file has to have them. Usable straight away: it is see-through until it arrives, and the page's
    /// loading screen waits for it. Saving the file updates it in place.
    pub fn load_texture(&mut self, path: &str, sampling: impl Into<Sampling>) -> TextureId {
        TextureId { id: host::load_texture(path.as_ptr(), path.len(), sampling.into().flags()), array: false }
    }
    /// Several pictures of the same size, or a single KTX2 file with layers, as layers of one texture: `texture(uTex0, vec3(uv, layer))` in a shader.
    pub fn load_texture_array(&mut self, paths: &[&str], sampling: impl Into<Sampling>) -> TextureId {
        let all = paths.join("\n");
        let packed = all.ends_with(".ktx2");
        TextureId { id: host::load_texture(all.as_ptr(), all.len(), sampling.into().flags() | (packed as u32) << 4), array: packed || paths.len() > 1 }
    }
    /// From red, green, blue and alpha bytes, top row first.
    pub fn add_texture(&mut self, width: u32, height: u32, rgba: &[u8], sampling: impl Into<Sampling>) -> TextureId {
        let t = TextureId { id: host::create_texture(sampling.into().flags()), array: false };
        self.set_texture(t, width, height, rgba);
        t
    }
    /// New pixels for a texture made with `add_texture`.
    pub fn set_texture(&mut self, t: TextureId, width: u32, height: u32, rgba: &[u8]) {
        assert_eq!(rgba.len(), width as usize * height as usize * 4, "a {width}x{height} picture needs 4 bytes a pixel");
        host::texture_pixels(t.id, width, height, rgba.as_ptr());
    }
    /// A texture holding what a canvas drew. Its colours are multiplied by alpha: see [`Look::sheet`](crate::look::Look::sheet).
    pub fn add_canvas(&mut self, c: &Canvas) -> TextureId {
        let t = TextureId { id: host::create_texture(0), array: false };
        self.set_canvas(t, c);
        t
    }
    /// Draw it again, with something new on it.
    pub fn set_canvas(&mut self, t: TextureId, c: &Canvas) {
        host::texture_canvas(t.id, c.width, c.height, c.ops.as_ptr(), c.ops.len());
    }
    /// Free a texture that nothing uses any more. A picture that was loaded several times goes with the last of them.
    pub fn remove_texture(&mut self, t: TextureId) {
        host::delete(t.id);
    }
}
