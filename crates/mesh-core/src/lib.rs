//! Geometry core shared by the app, the CLI and the thumbnail handler.
//! Has no GUI or platform dependencies.

pub mod analysis;
pub mod mesh;
pub mod primitives;
pub mod stl;
pub mod topology;

pub use analysis::{Report, analyze};
pub use glam;
pub use mesh::{Aabb, Mesh};
pub use stl::{StlError, Triangle};
