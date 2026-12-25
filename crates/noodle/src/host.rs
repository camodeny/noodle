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
        pub safe fn set_view(p: u32, view: i32);
        pub safe fn create_buffer() -> u32;
        pub safe fn bind_buffer(target: u32, b: u32);
        pub safe fn buffer_data(target: u32, ptr: *const u8, len: usize, usage: u32);
        pub safe fn buffer_size(target: u32, len: usize, usage: u32);
        pub safe fn buffer_sub_data(target: u32, offset: usize, ptr: *const u8, len: usize);
        pub safe fn bind_uniform_buffer(slot: u32, b: u32);
        pub safe fn create_vao() -> u32;
        pub safe fn bind_vao(v: u32);
        pub safe fn attrib(loc: u32, size: u32, ty: u32, normalized: u32, stride: u32, offset: usize, divisor: u32);
        pub safe fn draw(count: u32, first_byte: usize, instances: u32);
        pub safe fn draw_fullscreen();
        pub safe fn create_shadow_map(size: u32) -> u32;
        pub safe fn begin_shadow(id: u32, size: u32);
        pub safe fn end_shadow(id: u32);
        pub safe fn begin_main(view: i32);
        pub safe fn state(pass: u32);
        pub safe fn now() -> f64;
    }
}

/// Stand-ins so the engine's logic can be unit tested without a GPU.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments, unused_variables)]
mod sys {
    pub fn log(level: u32, ptr: *const u8, len: usize) {}
    pub fn request_asset(ptr: *const u8, len: usize) {}
    pub fn haptic(side: u32, amplitude: f32, seconds: f32) {}
    pub fn tone(from: f32, to: f32, seconds: f32, volume: f32, noise: f32, x: f32, y: f32, z: f32) {}
    pub fn program(vs: *const u8, vs_len: usize, fs: *const u8, fs_len: usize) -> u32 { 1 }
    pub fn use_program(p: u32) {}
    pub fn set_view(p: u32, view: i32) {}
    pub fn create_buffer() -> u32 { 1 }
    pub fn bind_buffer(target: u32, b: u32) {}
    pub fn buffer_data(target: u32, ptr: *const u8, len: usize, usage: u32) {}
    pub fn buffer_size(target: u32, len: usize, usage: u32) {}
    pub fn buffer_sub_data(target: u32, offset: usize, ptr: *const u8, len: usize) {}
    pub fn bind_uniform_buffer(slot: u32, b: u32) {}
    pub fn create_vao() -> u32 { 1 }
    pub fn bind_vao(v: u32) {}
    pub fn attrib(loc: u32, size: u32, ty: u32, normalized: u32, stride: u32, offset: usize, divisor: u32) {}
    pub fn draw(count: u32, first_byte: usize, instances: u32) {}
    pub fn draw_fullscreen() {}
    pub fn create_shadow_map(size: u32) -> u32 { 1 }
    pub fn begin_shadow(id: u32, size: u32) {}
    pub fn end_shadow(id: u32) {}
    pub fn begin_main(view: i32) {}
    pub fn state(pass: u32) {}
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
