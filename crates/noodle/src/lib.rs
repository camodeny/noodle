//! Noodle: a VR engine written from scratch for the Quest browser.
//!
//! Nothing here depends on another crate. The whole engine is meant to be read.

pub mod app;
pub mod assets;
pub mod canvas;
pub mod detail;
pub mod ecs;
pub mod glb;
pub mod heights;
pub mod host;
pub mod input;
pub mod interact;
pub mod look;
pub mod math;
pub mod mesh;
mod paint;
pub mod particles;
pub mod physics;
pub mod player;
pub mod render;
pub mod ron;
pub mod scene;
pub mod scenery;
pub mod shape;
pub mod simd;
pub mod texture;
#[cfg(not(target_arch = "wasm32"))]
pub mod trial;

pub mod prelude {
    pub use crate::app::*;
    pub use crate::canvas::*;
    pub use crate::glb::*;
    pub use crate::input::*;
    pub use crate::math::*;
    pub use crate::mesh::{Mesh, Vertex, pack_normal, pack_shade};
    pub use crate::particles::*;
    pub use crate::physics::*;
    pub use crate::player::*;
    pub use crate::render::*;
    pub use crate::scenery::*;
    pub use crate::shape::Shape;
    pub use crate::texture::*;
    pub use crate::{error, info};
}

#[cfg(test)]
mod torture;
#[cfg(test)]
mod torture_changes;
