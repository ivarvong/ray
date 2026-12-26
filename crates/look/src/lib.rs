//! What makes the image look photographed: materials, lens and shutter, sensor
//! and grade, files, and denoising. Everything here is plain data and pure
//! functions; the integrator meets it through the traits in `spectra`.
pub mod camera;
pub mod clip;
pub mod coat;
pub mod color;
pub mod crust;
pub mod deep;
pub mod deflate;
pub mod denoise;
pub mod film;
pub mod ggx;
pub mod glare;
pub mod image;
pub mod inflate;
pub mod interface;
pub mod lens;
pub mod material;
pub mod math;
pub mod optics;
pub mod paint;
pub mod raster;
pub mod relief;
pub mod sensor;
pub mod snow;
pub mod sparkle;
pub mod texture;
pub mod worn;
