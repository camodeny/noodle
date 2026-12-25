//! Anvil: a VR engine written from scratch for the Quest browser.
//!
//! Nothing here depends on another crate. The whole engine is meant to be read.

pub mod app;
pub mod ecs;
pub mod heights;
pub mod host;
pub mod input;
pub mod interact;
pub mod math;
pub mod mesh;
pub mod particles;
pub mod physics;
pub mod player;
pub mod render;
pub mod ron;
pub mod scene;
pub mod shape;
pub mod simd;

pub mod prelude {
    pub use crate::app::*;
    pub use crate::input::*;
    pub use crate::math::*;
    pub use crate::mesh::Mesh;
    pub use crate::particles::*;
    pub use crate::physics::*;
    pub use crate::player::*;
    pub use crate::render::*;
    pub use crate::shape::Shape;
    pub use crate::{error, info};
}

#[cfg(test)]
mod torture;
#[cfg(test)]
mod torture_changes;
