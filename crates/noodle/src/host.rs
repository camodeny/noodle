//! The line between the engine and the platform.
//!
//! On the web these are functions `web/noodle.js` provides. GL objects are small integers, so a call is just numbers
//! crossing into JS. The set mirrors OpenGL ES 3, which is also what a native Quest build talks to.

#[cfg(target_arch = "wasm32")]
mod sys {
    #[link(wasm_import_module = "host")]
    unsafe extern "C" {
        pub safe fn log(level: u32, ptr: *const u8, len: usize);
        pub safe fn request_asset(ptr: *const u8, len: usize);
        pub safe fn haptic(side: u32, amplitude: f32, seconds: f32);
        pub safe fn tone(from: f32, to: f32, seconds: f32, volume: f32, noise: f32, x: f32, y: f32, z: f32);
        pub safe fn program(vs: *const u8, vs_len: usize, fs: *const u8, fs_len: usize) -> u32;
        pub safe fn use_program(p: u32);
        pub safe fn program_state(p: u32, wait: u32) -> u32;
        pub safe fn create_buffer() -> u32;
        pub safe fn bind_buffer(target: u32, b: u32);
        pub safe fn buffer_data(target: u32, ptr: *const u8, len: usize, usage: u32);
        pub safe fn buffer_size(target: u32, len: usize, usage: u32);
        pub safe fn buffer_sub_data(target: u32, offset: usize, ptr: *const u8, len: usize);
        pub safe fn bind_uniform_buffer(slot: u32, b: u32);
        pub safe fn create_vao() -> u32;
        pub safe fn bind_vao(v: u32);
        pub safe fn attrib(loc: u32, size: u32, ty: u32, normalized: u32, stride: u32, offset: usize, divisor: u32);
        pub safe fn draw(count: u32, index_type: u32, first_byte: usize, instances: u32);
        pub safe fn simplify(job: u32, all: u32, ptr: *const u8, len: usize);
        pub safe fn buffer_answer(target: u32, usage: u32);
        pub safe fn keep_loading();
        pub safe fn delete(id: u32);
        pub safe fn create_texture(flags: u32) -> u32;
        pub safe fn load_texture(paths: *const u8, len: usize, flags: u32) -> u32;
        pub safe fn texture_pixels(id: u32, width: u32, height: u32, ptr: *const u8);
        pub safe fn texture_canvas(id: u32, width: u32, height: u32, ops: *const u8, len: usize);
        pub safe fn bind_texture(unit: u32, id: u32);
        pub safe fn measure_text(font: *const u8, font_len: usize, text: *const u8, len: usize) -> f32;
        pub safe fn loads() -> u32;
        pub safe fn waiting() -> u32;
        pub safe fn can_multiview() -> u32;
        pub safe fn view_width() -> f32;
        pub safe fn view_height() -> f32;
        pub safe fn draw_fullscreen();
        pub safe fn draw_nowhere();
        pub safe fn create_shadow_map(size: u32) -> u32;
        pub safe fn begin_shadow(id: u32, size: u32);
        pub safe fn end_shadow(id: u32);
        pub safe fn begin_main(view: i32);
        pub safe fn state(bits: u32);
        pub safe fn now() -> f64;
    }
}

/// Stand-ins so the engine's logic can be unit tested without a GPU.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments, unused_variables)]
mod sys {
    use super::PROGRAM_READY;
    pub fn log(level: u32, ptr: *const u8, len: usize) {}
    pub fn request_asset(ptr: *const u8, len: usize) {}
    pub fn haptic(side: u32, amplitude: f32, seconds: f32) {}
    pub fn tone(from: f32, to: f32, seconds: f32, volume: f32, noise: f32, x: f32, y: f32, z: f32) {}
    pub fn program(vs: *const u8, vs_len: usize, fs: *const u8, fs_len: usize) -> u32 { 1 }
    pub fn use_program(p: u32) {}
    pub fn program_state(p: u32, wait: u32) -> u32 { PROGRAM_READY }
    pub fn create_buffer() -> u32 { 1 }
    pub fn bind_buffer(target: u32, b: u32) {}
    pub fn buffer_data(target: u32, ptr: *const u8, len: usize, usage: u32) {}
    pub fn buffer_size(target: u32, len: usize, usage: u32) {}
    pub fn buffer_sub_data(target: u32, offset: usize, ptr: *const u8, len: usize) {}
    pub fn bind_uniform_buffer(slot: u32, b: u32) {}
    pub fn create_vao() -> u32 { 1 }
    pub fn bind_vao(v: u32) {}
    pub fn attrib(loc: u32, size: u32, ty: u32, normalized: u32, stride: u32, offset: usize, divisor: u32) {}
    pub fn draw(count: u32, index_type: u32, first_byte: usize, instances: u32) {}
    pub fn simplify(job: u32, all: u32, ptr: *const u8, len: usize) {}
    pub fn buffer_answer(target: u32, usage: u32) {}
    pub fn keep_loading() {}
    pub fn delete(id: u32) {}
    pub fn create_texture(flags: u32) -> u32 { 1 }
    pub fn load_texture(paths: *const u8, len: usize, flags: u32) -> u32 { 1 }
    pub fn texture_pixels(id: u32, width: u32, height: u32, ptr: *const u8) {}
    pub fn texture_canvas(id: u32, width: u32, height: u32, ops: *const u8, len: usize) {}
    pub fn bind_texture(unit: u32, id: u32) {}
    pub fn measure_text(font: *const u8, font_len: usize, text: *const u8, len: usize) -> f32 { len as f32 * 10.0 }
    pub fn loads() -> u32 { 0 }
    pub fn waiting() -> u32 { 0 }
    pub fn can_multiview() -> u32 { 0 }
    pub fn view_width() -> f32 { 1280.0 }
    pub fn view_height() -> f32 { 720.0 }
    pub fn draw_fullscreen() {}
    pub fn draw_nowhere() {}
    pub fn create_shadow_map(size: u32) -> u32 { 1 }
    pub fn begin_shadow(id: u32, size: u32) {}
    pub fn end_shadow(id: u32) {}
    pub fn begin_main(view: i32) {}
    pub fn state(bits: u32) {}
    pub fn now() -> f64 { 0.0 }
}
pub use sys::*;

pub const ARRAY_BUFFER: u32 = 0x8892;
pub const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
pub const UNIFORM_BUFFER: u32 = 0x8A11;
pub const STATIC_DRAW: u32 = 0x88E4;
pub const DYNAMIC_DRAW: u32 = 0x88E8;
pub const FLOAT: u32 = 0x1406;
pub const UNSIGNED_BYTE: u32 = 0x1401;
pub const BYTE: u32 = 0x1400;
pub const UNSIGNED_SHORT: u32 = 0x1403;
pub const UNSIGNED_INT: u32 = 0x1405;

/// Answers from `program_state`; 0 is "still compiling".
pub const PROGRAM_READY: u32 = 1;
pub const PROGRAM_BROKEN: u32 = 2;

/// Bits for `state`: how the next draws treat what is already there.
pub const SOLID: u32 = 0;
pub const ALPHA: u32 = 1;
pub const ADD: u32 = 2;
pub const PREMULTIPLIED: u32 = 3;
pub const BOTH_SIDES: u32 = 4;
pub const KEEP_DEPTH: u32 = 8;
pub const IGNORE_DEPTH: u32 = 16;
pub const AT_FAR_PLANE: u32 = 32;

/// View any plain `repr(C)` data as bytes for upload.
pub fn bytes<T: Copy>(v: &[T]) -> &[u8] {
    // SAFETY: only used on padding-free repr(C) vertex, instance and uniform types.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

pub fn log_str(level: u32, s: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    println!("{s}");
    log(level, s.as_ptr(), s.len());
}

#[macro_export]
macro_rules! info { ($($t:tt)*) => { $crate::host::log_str(0, &format!($($t)*)) } }
#[macro_export]
macro_rules! error { ($($t:tt)*) => { $crate::host::log_str(1, &format!($($t)*)) } }
