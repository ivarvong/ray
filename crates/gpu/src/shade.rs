//! The path tracer, as kernels: `path` from the camera, `light` from the lamps.
//! The same transport as `trace`: one path, a lamp sampled at every surface
//! that can use it, both weighed by the power heuristic. World space here is
//! 32-bit with the eye at the origin, so numbers are finest where the picture is.

use kernel::math::*;
use kernel::*;
use trace::glow;

mod basics;
mod custom;
pub mod fine;
mod glass_lens;
mod glint;
mod lacquer;
mod lamps;
mod lens;
pub mod light;
mod matter;
mod moving;
mod near;
mod paint;
mod path;
mod sky;
mod walk;
mod words;

/// What a scene asks of the kernels beyond the basics. `scene::flatten` finds
/// out; code for what is not needed is never built, so a scene without it keeps
/// its speed and its bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /** things or the camera move while the shutter is open */
    pub motion: bool,
    /** some of it is rough glass */
    pub frosted: bool,
    /** some has a clear coat over metal */
    pub lacquer: bool,
    /** the iris is no circle */
    pub blades: bool,
    /** the lens is real glass */
    pub glass_lens: bool,
    /** which parts colours */
    pub fringes: bool,
    /** a lamp is made of triangles */
    pub mesh_lamps: bool,
    /** the last of the scene's shaders is its sky */
    pub shader_sky: bool,
    /** a material from a shader file throws light like a mirror */
    pub sharp_shaders: bool,
    /** how many of the scene's shaders colour materials of ours; they come after the materials */
    pub patterns: u32,
    /** the very last of the scene's shaders is the lens */
    pub shader_lens: bool,
    /** the camera sees the sky brighter or darker than its light is */
    pub sky_seen: bool,
    /** a shader asks what time it is */
    pub clock: bool,
    /** a pattern says how rough some of it is */
    pub rubs: bool,
    /** a lamp is far from even, and there is a map of where it is bright */
    pub spots: bool,
    /** lamp light is kept where it lands, for paths from the camera */
    pub gather: bool,
    /** a picture colours some of it */
    pub pictures: bool,
    /** small lamps are searched for in some balls */
    pub glints: bool,
}

std::thread_local! { static NEEDS: std::cell::Cell<Needs> = const { std::cell::Cell::new(Needs { motion: false, frosted: false, lacquer: false, blades: false, glass_lens: false, fringes: false, mesh_lamps: false, shader_sky: false, sharp_shaders: false, patterns: 0, shader_lens: false, sky_seen: false, clock: false, rubs: false, spots: false, gather: false, pictures: false, glints: false }) }; }
/// What the kernel being built has to do; known while it is built, like `what`.
fn needs() -> Needs {
    NEEDS.get()
}
/// Whether surfaces aim for the sky.
fn aims() -> bool {
    needs().shader_sky
}

/// The kernel for paths from the camera.
pub fn kernel(n: Needs) -> Program {
    kernel_with(n, &[])
}
/// The kernel for paths from the lamps.
pub fn light_kernel(n: Needs) -> Program {
    light_kernel_with(n, &[])
}
/// The same for a scene that brings shaders of its own.
pub fn kernel_with(n: Needs, shaders: &[Arc<Shader>]) -> Program {
    NEEDS.set(n);
    wear(shaders);
    path::kernel()
}
pub fn light_kernel_with(n: Needs, shaders: &[Arc<Shader>]) -> Program {
    NEEDS.set(n);
    wear(shaders);
    light::kernel(false)
}
/// The kernel for paths from the lamps to where they land.
pub fn land_kernel_with(n: Needs, shaders: &[Arc<Shader>]) -> Program {
    NEEDS.set(n);
    wear(shaders);
    light::kernel(true)
}

pub use custom::MOST as MOST_SHADERS;
use shader::Shader;
use std::sync::Arc;
pub use words::*;
use {
    basics::*, custom::*, glass_lens::*, glint::*, lacquer::*, lamps::*, lens::*, matter::*,
    moving::*, paint::*, path::*, sky::*, walk::*,
};
