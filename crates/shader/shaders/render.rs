// What `render` offers a shader, for Rust. Put this file beside yours and start
// yours with `include!("render.rs");`. Nothing here is special: it is imports,
// and arithmetic that is compiled into your file like your own.

#[allow(dead_code)]
mod door {
    #[link(wasm_import_module = "render")]
    extern "C" {
        pub fn place_x() -> f32; pub fn place_y() -> f32; pub fn place_z() -> f32;
        pub fn normal_x() -> f32; pub fn normal_y() -> f32; pub fn normal_z() -> f32;
        pub fn u() -> f32; pub fn v() -> f32; pub fn width() -> f32; pub fn time() -> f32;
        pub fn nm(k: i32) -> f32; pub fn kept(i: i32) -> f32; pub fn random(i: i32) -> f32;
        pub fn out_x() -> f32; pub fn out_y() -> f32; pub fn out_z() -> f32;
        pub fn in_x() -> f32; pub fn in_y() -> f32; pub fn in_z() -> f32;
        pub fn way_x() -> f32; pub fn way_y() -> f32; pub fn way_z() -> f32; pub fn which() -> f32;
        pub fn param(i: i32) -> f32; pub fn curve(i: i32, k: i32) -> f32; pub fn table(i: i32, x: f32) -> f32;
        pub fn keep(i: i32, v: f32); pub fn tilt(x: f32, y: f32, z: f32);
        pub fn value(k: i32, v: f32); pub fn density(v: f32); pub fn go(x: f32, y: f32, z: f32);
        pub fn color(k: i32, v: f32); pub fn number(v: f32); pub fn shine(k: i32, v: f32); pub fn radius(r: f32); pub fn away(d: f32);
        pub fn film_x() -> f32; pub fn film_y() -> f32; pub fn film_width() -> f32; pub fn film_height() -> f32; pub fn focal() -> f32; pub fn aperture() -> f32; pub fn focus() -> f32;
        pub fn from(x: f32, y: f32, z: f32); pub fn weight(w: f32);
        pub fn sin(x: f32) -> f32; pub fn cos(x: f32) -> f32; pub fn sin_turns(t: f32) -> f32; pub fn cos_turns(t: f32) -> f32; pub fn turns_of(x: f32, y: f32) -> f32;
        pub fn exp(x: f32) -> f32; pub fn ln(x: f32) -> f32; pub fn pow(x: f32, y: f32) -> f32; pub fn noise(x: f32, y: f32, z: f32) -> f32;
        pub fn fresnel(c: f32, eta: f32) -> f32; pub fn fresnel_metal(c: f32, n: f32, k: f32) -> f32;
    }
}
macro_rules! offers { ($($name:ident($($p:ident: $t:ty),*) $(-> $r:ty)?;)*) => { $(#[allow(dead_code)] #[inline(always)] fn $name($($p: $t),*) $(-> $r)? { unsafe { door::$name($($p),*) } })* } }
offers! {
    width() -> f32; time() -> f32; nm(k: i32) -> f32; kept(i: i32) -> f32; random(i: i32) -> f32; param(i: i32) -> f32; curve(i: i32, k: i32) -> f32; table(i: i32, x: f32) -> f32;
    keep(i: i32, v: f32); value(k: i32, v: f32); density(v: f32); shine(k: i32, v: f32); radius(r: f32); away(d: f32); which() -> f32;
    film_x() -> f32; film_y() -> f32; film_width() -> f32; film_height() -> f32; focal() -> f32; aperture() -> f32; focus() -> f32; weight(w: f32);
    sin(x: f32) -> f32; cos(x: f32) -> f32; sin_turns(t: f32) -> f32; cos_turns(t: f32) -> f32; turns_of(x: f32, y: f32) -> f32;
    exp(x: f32) -> f32; ln(x: f32) -> f32; pow(x: f32, y: f32) -> f32; noise(x: f32, y: f32, z: f32) -> f32;
    fresnel(c: f32, eta: f32) -> f32; fresnel_metal(c: f32, n: f32, k: f32) -> f32;
}

const PI: f32 = core::f32::consts::PI;

#[derive(Clone, Copy)]
struct V3 { x: f32, y: f32, z: f32 }
#[allow(dead_code)]
fn v3(x: f32, y: f32, z: f32) -> V3 { V3 { x, y, z } }
impl core::ops::Add for V3 { type Output = V3; fn add(self, o: V3) -> V3 { v3(self.x + o.x, self.y + o.y, self.z + o.z) } }
impl core::ops::Sub for V3 { type Output = V3; fn sub(self, o: V3) -> V3 { v3(self.x - o.x, self.y - o.y, self.z - o.z) } }
impl core::ops::Mul<f32> for V3 { type Output = V3; fn mul(self, s: f32) -> V3 { v3(self.x * s, self.y * s, self.z * s) } }
#[allow(dead_code)]
impl V3 {
    fn dot(self, o: V3) -> f32 { self.x * o.x + self.y * o.y + self.z * o.z }
    fn unit(self) -> V3 { self * (1.0 / self.dot(self).sqrt()) }
}
#[allow(dead_code)] fn place() -> V3 { unsafe { v3(door::place_x(), door::place_y(), door::place_z()) } }
#[allow(dead_code)] fn normal() -> V3 { unsafe { v3(door::normal_x(), door::normal_y(), door::normal_z()) } }
#[allow(dead_code)] fn uv() -> (f32, f32) { unsafe { (door::u(), door::v()) } }
/// Towards where the path came from, and towards where light comes from.
#[allow(dead_code)] fn out() -> V3 { unsafe { v3(door::out_x(), door::out_y(), door::out_z()) } }
#[allow(dead_code)] fn into() -> V3 { unsafe { v3(door::in_x(), door::in_y(), door::in_z()) } }
/// Out of the scene, for a sky: z is up.
#[allow(dead_code)] fn way() -> V3 { unsafe { v3(door::way_x(), door::way_y(), door::way_z()) } }
#[allow(dead_code)] fn go(d: V3) { unsafe { door::go(d.x, d.y, d.z) } }
/// Where a ray leaves the lens: right of the eye, above it, ahead of it.
#[allow(dead_code)] fn from(p: V3) { unsafe { door::from(p.x, p.y, p.z) } }
/// An even point of a round opening one wide from its middle, from `random(0)` and `random(1)`.
#[allow(dead_code)] fn opening() -> V3 { let r = random(1).sqrt(); v3(r * cos_turns(random(0)), r * sin_turns(random(0)), 0.0) }
#[allow(dead_code)] fn tilt(n: V3) { unsafe { door::tilt(n.x, n.y, n.z) } }

/// Rough surfaces as tiny mirrors (GGX): what most satin and brushed looks are.
#[allow(dead_code)]
mod ggx {
    use super::*;
    /// How much of the surface hides behind itself, seen from `w`.
    pub fn hidden(a: f32, w: V3) -> f32 { 0.5 * ((1.0 + a * a * (w.x * w.x + w.y * w.y) / (w.z * w.z)).sqrt() - 1.0) }
    /// How many of the tiny mirrors face `m`.
    pub fn facing(a: f32, m: V3) -> f32 { let a2 = a * a; let t = (m.x * m.x + m.y * m.y) / a2 + m.z * m.z; 1.0 / (PI * a2 * t * t) }
    /// One of the mirrors that `o` can see (Dupuy & Benyoub 2023).
    pub fn sample(a: f32, o: V3, x: f32, y: f32) -> V3 {
        let s = v3(a * o.x, a * o.y, o.z).unit();
        let z = (1.0 - y) * (1.0 + s.z) - s.z;
        let r = ((1.0 - z) * (1.0 + z)).max(0.0).sqrt();
        let h = v3(r * cos_turns(x), r * sin_turns(x), z) + s;
        v3(a * h.x, a * h.y, if h.z > 1e-12 { h.z } else { 1e-12 }).unit()
    }
    pub fn mirror(w: V3, m: V3) -> V3 { m * (2.0 * w.dot(m)) - w }
}
/// The share of light a pattern reflects at wavelength k, and a pattern's number.
/// Named apart from the stages `color` and `number` that give them.
#[allow(dead_code)] #[inline(always)] fn tint(k: i32, v: f32) { unsafe { door::color(k, v) } }
#[allow(dead_code)] #[inline(always)] fn amount(v: f32) { unsafe { door::number(v) } }
/// A direction as likely as its cosine: right for anything matte.
#[allow(dead_code)]
fn cosine(x: f32, y: f32) -> V3 { let r = x.sqrt(); v3(r * cos_turns(y), r * sin_turns(y), (1.0 - x).max(0.0).sqrt()) }

/// What anything black sends at `kelvin`, over what it sends at 560 nm there:
/// the colour of fire, lava, lamps and suns, for when a light says how bright.
#[allow(dead_code)]
fn ember(nm: f32, kelvin: f32) -> f32 { let r = 560.0 / nm; let r2 = r * r; r2 * r2 * r * (exp(25_692.4 / kelvin) - 1.0) / (exp(14_387_769.0 / nm / kelvin) - 1.0) }
/// What anything black sends at `nm` and `kelvin`, in W/(m2 sr nm).
#[allow(dead_code)]
fn black(nm: f32, kelvin: f32) -> f32 { let r = 560.0 / nm; let r2 = r * r; 2_162_655.0 * r2 * r2 * r / (exp(14_387_769.0 / nm / kelvin) - 1.0) }

/// Lists the shader's parameters, one a line; see the guide.
#[allow(unused_macros)]
macro_rules! params { ($text:literal) => { #[link_section = "render.params"] #[used] static PARAMS: [u8; $text.len()] = { let from = $text.as_bytes(); let mut to = [0; $text.len()]; let mut i = 0; while i < to.len() { to[i] = from[i]; i += 1; } to }; } }
