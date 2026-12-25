//! Wood: rings around the trunk, bent by how it grew, rays that cross them and
//! fibres along it. A colour for one of our own materials: matte for raw wood,
//! glossy for varnish. The trunk runs along x.
include!("render.rs");

params! { "\
ring number 0.006 from 0.0001 to 10     from one year to the next, in metres
across number 0.05 from -100 to 100     how far the heart is below the origin, in metres
bend number 1.2 from 0 to 10            how unevenly it grew, in rings
fibre number 0.35 from 0 to 1           how much the fibres show
early curve 420:0.13 500:0.24 580:0.45 660:0.58  wood of spring, pale
late curve 420:0.03 500:0.05 580:0.13 660:0.25   and of late summer, dark
" }
const RING: i32 = 0; const ACROSS: i32 = 1; const BEND: i32 = 2; const FIBRE: i32 = 3; const EARLY: i32 = 4; const LATE: i32 = 5;

/// 1 for what is much wider than a pixel, 0 for what is finer than one and
/// would only flicker.
#[inline(always)]
fn seen(size: f32) -> f32 { (1.5 - 1.5 * width() / size).max(0.0).min(1.0) }

#[no_mangle]
pub extern "C" fn color() {
    let ring = param(RING);
    let p = place() * (1.0 / ring);
    let (y, z) = (p.y, p.z + param(ACROSS) / ring);
    // It grows slowly along the trunk and faster around it.
    let grew = noise(p.x * 0.04, y * 0.12, z * 0.12) + 0.4 * noise(p.x * 0.11 + 7.0, y * 0.4, z * 0.4);
    let r = (y * y + z * z).sqrt() + param(BEND) * grew;
    let year = r.floor();
    let t = r - year;
    // Slowly darker over the summer, then the winter's sharp edge, a pixel wide at least.
    let edge = (0.06 + width() / ring).min(1.0);
    let summer = t * t * t;
    let dark = if t > 1.0 - edge { summer * ((1.0 - t) / edge) } else { summer };
    // Too far away to tell the years apart: their mean.
    let dark = 0.24 + (dark - 0.24) * seen(ring);
    // No two years are alike.
    let dark = dark * (1.0 + 0.6 * noise(year * 0.73, 3.1, 9.7));
    // Fibres are long and thin; pores stand open in pale wood.
    let f = noise(p.x * 0.35, y * 9.0, z * 9.0) * seen(ring * 0.11) + 0.6 * noise(p.x * 0.8, y * 23.0, z * 23.0) * seen(ring * 0.043);
    let dark = (dark + param(FIBRE) * f * 0.7).max(0.0).min(1.0);
    for k in 0..4 { tint(k, curve(EARLY, k) + (curve(LATE, k) - curve(EARLY, k)) * dark); }
}
