//! Light transport on the CPU in f64. This is the ground truth that faster
//! backends must match, so it favours plain, checkable code. It knows nothing
//! about files, scenes as text, or any particular material.

pub mod basic;
pub mod bvh;
pub mod caustics;
mod cover;
pub mod exact;
pub mod glint;
pub mod glow;
pub mod ground;
pub mod instance;
pub mod medium;
pub mod mesh;
pub mod near;
pub mod path;
pub mod pick;
mod reach;
pub mod relief;
pub mod render;
pub mod shapes;
pub mod split;
pub mod through;
pub mod tree;
pub mod wide;
pub mod work;
pub mod world;

pub use instance::{Instance, Pose, Quat};
pub use mesh::{Mesh, MeshData, MeshError};
pub use relief::Relief;
pub use render::{explain, render, render_with, Crop, Image, Pixel, Settings, Shot, Stats};
pub use shapes::{Disk, Plane, Quad, Sphere};
pub use world::{Object, World};

pub mod spread;
/// Following the work from outside.
pub mod watch;
pub mod weigh;
pub use render::render_watched;
pub use watch::{Watch, Work};
