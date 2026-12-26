//! Flashes from single flat faces of ice, each at its own place with its own tilt.
//!
//! Faces are strewn evenly over the surface and over all tilts, so those that can flash
//! from a lamp to the eye lie in one small cell of (place, tilt), and only the few faces in
//! there have to be made up, always the same ones. Nothing is stored, the same faces are
//! met from near and from far, and all light paths of a pixel see the whole pixel's
//! faces, so a flash is not a matter of luck and stays put as the camera moves on.
use crate::camera::Rig;
use crate::optics::fresnel;
use spectra::{vec3, Hit, Spectrum, Vec3, Wavelengths};
use std::f64::consts::PI;

/// Flat faces come in three kinds. How far a face's light spreads is measured on its
/// normal, in radians.
struct Kind {
    /// Widths over the widest of all. Each halving in width covers as much as the last.
    wide: (f64, f64),
    /// Part of the cover.
    part: f64,
    spread: f64,
}
const KINDS: [Kind; 3] = [
    // Large flat ones, few and bright. Bending of light at the rim gives 0.0005 for half a
    // millimetre and 0.004 for a twentieth, growth steps and slight curves the rest.
    Kind { wide: (0.25, 1.0), part: 0.04, spread: 0.0065 },
    // Those between: what glitters some metres away. Spread judged by eye, as the next.
    Kind { wide: (0.08, 0.32), part: 0.1, spread: 0.018 },
    // Small ones on grains that have begun to round, many and faint.
    Kind { wide: (0.06, 0.24), part: 0.86, spread: 0.06 },
];
/// Side of a cell of tilts over the spread, about.
const TILT: f64 = 2.5;
/// Part of the flashes that come from inside: light goes in by one face, is mirrored whole
/// by another and leaves by a third, as in a prism. Brighter than what the outside mirrors,
/// and in colours. How many there are is judged by eye, and so is what is left of the
/// light: `LEFT` at most and a quarter of that on average, so few are strong.
const INNER: f64 = 0.45;
const LEFT: f64 = 0.3;
/// How far such a flash moves, on the normal, for each unit of the index, at most.
pub const COLORS: f64 = 1.6;
/// More flashes of one kind than this in a pixel melt into the even sheen they add up to.
const MANY: f64 = 2.5;
/// Part of the faces that lie as they like; the others lie down, more or less, as flat
/// crystals do. Judged by eye.
const ANYHOW: f64 = 0.3;

/// Who looks, for the size of a pixel on the snow.
#[derive(Clone)]
pub struct Eye {
    pub rig: Rig,
    /** radius of the lens opening, metres */
    pub lens: f64,
    /** a pixel's width over its distance */
    pub pixel: f64,
}

impl Eye {
    /// A pixel's width at a place seen straight from the camera, and `None` for one seen
    /// any other way: paths from there cover so much that single grains are lost.
    pub fn pixel_at(&self, hit: &Hit, wo: Vec3) -> Option<f64> {
        let from = (self.rig)(hit.time).eye;
        let slack = 1.5 * self.lens + 1e-6 * hit.t + 1e-9;
        ((hit.p + wo * hit.t - from).length() <= slack).then_some(self.pixel * hit.t)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Faces {
    /// Part of the surface that is flat faces.
    pub cover: f64,
    /// Across, in metres, of the widest. There are many more small ones, down to a fortieth.
    pub size: f64,
    /// How far flashes from inside move, on the normal, for each unit of the index, at most.
    pub colors: f64,
}

impl Kind {
    /// Mean of width² over all, over the square of the widest of any kind.
    fn squares(&self) -> f64 {
        let (a, b) = self.wide;
        2.0 * (b / a).ln() / (1.0 / (a * a) - 1.0 / (b * b))
    }
    /// The ball of tilts is cut into this many rings, as wide as the cells they are cut into.
    fn rings(&self) -> f64 {
        (PI / (TILT * self.spread)).floor()
    }
}
/// How many normals lie at an angle with cosine `c` to the snow's own, against as many
/// everywhere. Its mean over a half ball is 1.
fn lying(c: f64) -> f64 {
    ANYHOW + (1.0 - ANYHOW) * 9.0 * c.max(0.0).powi(8)
}

/// Of ice: Warren & Brandt (2008), within 0.0004 from 400 to 800 nm.
pub fn index(nm: f64) -> f64 {
    1.30084 + 2970.0 / (nm * nm)
}
const INDEX: f64 = 1.31;

/// `parts` is which way and how far its colours part, if it flashes from inside.
struct Face {
    place: [f64; 2],
    normal: Vec3,
    half: f64,
    turn: f64,
    parts: Option<(Vec3, f64)>,
}

impl Faces {
    /// Faces of a kind per square metre.
    fn many(&self, kind: &Kind) -> f64 {
        kind.part * self.cover / (PI / 4.0 * self.size * self.size * kind.squares())
    }
    /// Side of a cell on the surface: one face, on average, in each cell of place and tilt.
    fn cell(&self, kind: &Kind) -> f64 {
        (2.0 * PI / (self.many(kind) * (PI / kind.rings()).powi(2))).sqrt()
    }

    /// The faces in one cell: `at` on the surface seen along an axis, and in tilt from
    /// `turn[0]`, `turn[1]` wide, between the heights `z`. `none` is the chance that it is
    /// empty and `mean` how many there are on average, so that with a little more of them
    /// there are the same ones and now and then one more. Only those near `h` count.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn faces(
        &self,
        kind: &Kind,
        side: f64,
        key: u64,
        at: [i64; 2],
        turn: [f64; 2],
        z: [f64; 2],
        (mean, none): (f64, f64),
        near: impl Fn(Vec3) -> bool,
        mut f: impl FnMut(Face),
    ) {
        let key = bits(bits(key ^ at[0] as u64) ^ at[1] as u64);
        // As many as Poisson has it.
        let (mut u, mut p) = (pair(key)[0], none);
        let mut n = 0u64;
        while u >= p && n < 200 {
            u -= p;
            n += 1;
            p *= mean / n as f64;
        }
        for k in 1..=n {
            let more = |i: u64| pair(bits(key.wrapping_add(k * 8 + i)));
            let t = more(0);
            let (up, (s, c)) = (z[0] + (z[1] - z[0]) * t[0], (turn[0] + turn[1] * t[1]).sin_cos());
            let out = (1.0 - up * up).max(0.0).sqrt();
            let normal = vec3(out * c, out * s, up);
            if !near(normal) {
                continue;
            }
            let (x, y, w, v) = (more(1), more(2), more(3), more(4));
            let (narrow, wide) =
                (1.0 / (kind.wide.0 * kind.wide.0), 1.0 / (kind.wide.1 * kind.wide.1));
            f(Face {
                place: [(at[0] as f64 + x[0]) * side, (at[1] as f64 + x[1]) * side],
                normal,
                half: 0.5 * self.size / (wide + y[0] * (narrow - wide)).sqrt(),
                turn: y[1] * PI,
                parts: (w[0] < INNER).then(|| {
                    let way = vec3(2.0 * w[1] - 1.0, 2.0 * v[0] - 1.0, 2.0 * v[1] - 1.0)
                        * (self.colors / 3f64.sqrt());
                    (way - normal * way.dot(normal), LEFT * more(5)[0].powi(3))
                }),
            });
        }
    }

    /// Part of the light from everywhere above that they send to where the cosine is `o`,
    /// for snow that lies even: for 33 cosines from 0 to 1.
    pub fn sends(&self) -> [f64; 33] {
        let l = Wavelengths([550.0; 4]);
        let up = vec3(0.0, 0.0, 1.0);
        std::array::from_fn(|k| {
            let o = (k as f64 / 32.0).max(1e-3);
            let wo = vec3((1.0 - o * o).sqrt(), 0.0, o);
            let (n, m) = (48, 48);
            (0..n * m)
                .map(|j| {
                    let (z, turn) =
                        (((j / m) as f64 + 0.5) / n as f64, ((j % m) as f64 + 0.5) / m as f64 * PI);
                    let r = (1.0 - z * z).sqrt();
                    self.flash(
                        up,
                        up,
                        up,
                        wo,
                        vec3(r * turn.cos(), r * turn.sin(), z),
                        None,
                        1.0,
                        &l,
                    )[0]
                })
                .sum::<f64>()
                * 2.0
                * PI
                / (n * m) as f64
        })
    }

    /// f times the cosine for light from `wi` to `wo`, both above the surface with normal
    /// `ng`, and above the grains', `ns`. `pixel` is how wide a pixel is there, if single
    /// flashes are to be seen, and `rich` how many crystals there are against the average.
    #[allow(clippy::too_many_arguments)]
    pub fn flash(
        &self,
        p: Vec3,
        ng: Vec3,
        ns: Vec3,
        wo: Vec3,
        wi: Vec3,
        pixel: Option<f64>,
        rich: f64,
        l: &Wavelengths,
    ) -> Spectrum {
        let (o, i) = (wo.dot(ng), wi.dot(ng));
        if self.cover <= 0.0 || !(o > 0.0 && i > 0.0) {
            return Spectrum::ZERO;
        }
        let h = (wo + wi).normalized();
        let front = fresnel(wo.dot(h), INDEX).reflectance;
        // Low over the snow, faces hide each other.
        let hidden = |c: f64| c / (c + 0.2 * self.cover);
        let shown = hidden(o) * hidden(i);
        let rich = rich * lying(h.dot(ns));
        let sheen = Spectrum::ONE
            * ((front * (1.0 - INNER) + 0.25 * LEFT * INNER) * self.cover * rich / (8.0 * PI * o)
                * shown);
        let Some(pixel) = pixel else { return sheen };
        // The pixel as a disc across the view.
        let radius = 0.6 * pixel;
        let (axis, a, b) = crate::relief::axes(ng);
        let (at, m, w) = (p.to_array(), ng.to_array(), wo.to_array());
        let parting = l.0.map(|nm| index(nm) - index(550.0));
        let mut all = Spectrum::ZERO;
        for (k, kind) in KINDS.iter().enumerate() {
            let spread = kind.spread;
            let far = spread + self.colors * 0.0095;
            let expected =
                self.many(kind) * rich * PI * radius * radius / o * spread * spread / 2.0;
            let melt = ((expected / MANY - 0.5) * 2.0).clamp(0.0, 1.0);
            if melt > 0.0 {
                all = all + sheen * (melt * kind.part);
            }
            if melt >= 1.0 {
                continue;
            }
            let side = self.cell(kind);
            let most = radius + 0.5 * self.size * kind.wide.1;
            // How far the disc's shadow on the surface reaches along both.
            let reach = |k: usize| most * (1.0 + (w[k] / o).abs().min(50.0));
            let (ra, rb) = (reach(a), reach(b));
            let cells =
                |x: f64, r: f64| ((x - r) / side).floor() as i64..=((x + r) / side).floor() as i64;
            // A slanted surface has more of them over each square metre of the grid.
            let rich = rich / m[axis].abs();
            let mut sum = Spectrum::ZERO;
            // The cells of tilt that come near: rings round the up axis, each cut evenly.
            let ring = PI / kind.rings();
            let (from_up, round) = (h.z.clamp(-1.0, 1.0).acos(), h.y.atan2(h.x));
            for j in ((from_up - far) / ring).floor().max(0.0) as i64
                ..=((from_up + far) / ring).floor().min(kind.rings() - 1.0) as i64
            {
                let z = [(j as f64 * ring).cos(), ((j + 1) as f64 * ring).cos()];
                let cuts = (2.0 * PI * ((j as f64 + 0.5) * ring).sin() / ring).ceil();
                let wide = 2.0 * PI / cuts;
                // How far round the lobe reaches: all the way where it holds the axis.
                let reach = far.sin() / (1.0 - h.z * h.z).max(0.0).sqrt();
                let reach = if reach < 1.0 { reach.asin() } else { PI };
                let first = ((round - reach) / wide).floor() as i64;
                let last = (((round + reach) / wide).floor() as i64).min(first + cuts as i64 - 1);
                let mean = self.many(kind) / (2.0 * PI) * rich * side * side * wide * (z[0] - z[1]);
                let none = (-mean).exp();
                for q in first..=last {
                    for u in cells(at[a], ra) {
                        for v in cells(at[b], rb) {
                            let q = q.rem_euclid(cuts as i64);
                            let key =
                                bits((axis + 3 * k) as u64 | (j as u64) << 8 | (q as u64) << 32);
                            self.faces(
                                kind,
                                side,
                                key,
                                [u, v],
                                [q as f64 * wide, wide],
                                z,
                                (mean, none),
                                |n| {
                                    let gap = n - h;
                                    gap.dot(gap) <= far * far
                                },
                                |f| {
                                    let gap = f.normal - h;
                                    let lobe = |gap: Vec3| {
                                        let off = (1.0 - gap.dot(gap) / (spread * spread)).max(0.0);
                                        3.0 * off * off / (PI * spread * spread)
                                    };
                                    let light = match f.parts {
                                        None => Spectrum::ONE * (front * lobe(gap)),
                                        Some((way, left)) => {
                                            Spectrum(parting.map(|n| left * lobe(gap + way * n)))
                                        }
                                    };
                                    if light == Spectrum::ZERO {
                                        return;
                                    }
                                    let (x, y) = (f.place[0] - at[a], f.place[1] - at[b]);
                                    let mut d = [0.0; 3];
                                    (d[a], d[b], d[axis]) =
                                        (x, y, -(x * m[a] + y * m[b]) / m[axis]);
                                    let d = vec3(d[0], d[1], d[2]);
                                    // Across the view, where a face is a hexagon.
                                    let far = hexagon(d - wo * d.dot(wo), wo, f.turn);
                                    let (big, small) = (radius.max(f.half), radius.min(f.half));
                                    let edge =
                                        ((radius + f.half - far) / (2.0 * small)).clamp(0.0, 1.0);
                                    if edge > 0.0 {
                                        sum = sum
                                            + light
                                                * (f.half * f.half
                                                    / (big * big + small * small / 3.0)
                                                    * edge);
                                    }
                                },
                            );
                        }
                    }
                }
            }
            all = all + sum * (0.25 * shown * (1.0 - melt));
        }
        all
    }
}

/// Mixes a key: every bit of it changes half of the bits (splitmix64).
pub(crate) fn bits(k: u64) -> u64 {
    let k = k.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let k = (k ^ k >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let k = (k ^ k >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    k ^ k >> 31
}
/// Two numbers from 0 to 1 out of mixed bits.
pub(crate) fn pair(k: u64) -> [f64; 2] {
    [(k >> 32) as f64, (k & 0xffff_ffff) as f64].map(|v| (v + 0.5) / 4294967296.0)
}

/// How far out `d` is, across `w`, by a hexagon's measure: its area for a reach of r is πr².
fn hexagon(d: Vec3, w: Vec3, turn: f64) -> f64 {
    let b = crate::math::Basis::around(w);
    let (x, y) = (d.dot(b.s), d.dot(b.t));
    let most = (0..3)
        .map(|k| {
            let (s, c) = (turn + k as f64 * PI / 3.0).sin_cos();
            (x * c + y * s).abs()
        })
        .fold(0.0, f64::max);
    most * (2.0 * 3f64.sqrt() / PI).sqrt()
}
