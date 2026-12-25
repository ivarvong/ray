//! Nested coordinates: rays that reach the Moon with 32-bit numbers.
//!
//! A 32-bit float at the Moon's distance steps by 32 m, and the plain sphere
//! test squares that distance. So a far body has a frame of its own: its centre
//! is kept as a sum of two floats, the ray is carried to where it passes the
//! centre in that doubled precision, and everything from there on happens in
//! numbers no larger than the body.

use kernel::math::*;
use kernel::*;

bundle! { pub struct Pair3 { x: Pair, y: Pair, z: Pair } }

impl Pair3 {
    pub fn round(self) -> V3 {
        v3(self.x.round(), self.y.round(), self.z.round())
    }
    /// With a direction, to full doubled precision.
    pub fn along(self, d: V3) -> Pair {
        self.x.times(d.x) + self.y.times(d.y) + self.z.times(d.z)
    }
    pub fn minus(self, d: V3, t: Pair) -> Pair3 {
        Pair3 { x: self.x - t.times(d.x), y: self.y - t.times(d.y), z: self.z - t.times(d.z) }
    }
}

bundle! {
    /// `at` is where the ray enters, seen from the body's centre.
    pub struct Entry { hit: B, at: V3, t: Pair }
}

/// Where a ray from `o` meets the ball of `radius` around `center`. `d` need be
/// unit only to 32 bits: at this distance its last bit is metres, so its true
/// length is worked out and divided away.
pub fn enter(center: Pair3, radius: F, o: V3, d: V3) -> Entry {
    let near = |c: Pair, o: F| c + Pair::from(-o);
    let c = Pair3 { x: near(center.x, o.x), y: near(center.y, o.y), z: near(center.z, o.z) };
    let long = Pair::product(d.x, d.x) + Pair::product(d.y, d.y) + Pair::product(d.z, d.z);
    // 1/|d|² is 1 - e, and -1 + long is e to all the digits that matter.
    let e = (long + Pair::from(f(-1.0))).round();
    let flat = c.along(d);
    let middle = flat - flat.times(e);
    // From the ray's closest point to the centre: no larger than the body.
    let to = c.minus(d, middle);
    let square = |p: Pair| Pair::product(p.hi, p.hi) + Pair::from(2.0 * p.hi * p.lo);
    let room =
        (Pair::product(radius, radius) - (square(to.x) + square(to.y) + square(to.z))).round();
    let half = room.max(0.0).sqrt();
    Entry {
        hit: room.ge(0.0) & middle.hi.gt(half),
        at: -(to.round() + d * half),
        t: middle + Pair::from(-half),
    }
}

/// Tries rays given in `rays` (origin, direction) against one ball, both the
/// usual way and by `enter`. Out come hit and place for each.
pub fn trial() -> Program {
    const RAYS: Input<F> = Input::new("rays");
    const BODY: Input<F> = Input::new("body");
    const OUT: Output<F> = Output::new("out");
    program("far", |i| {
        let r = |k: u32| RAYS.at(i * 6 + k);
        let (o, d) = (v3(r(0), r(1), r(2)), v3(r(3), r(4), r(5)));
        let c = |k: u32| Pair { hi: BODY.at(k * 2), lo: BODY.at(k * 2 + 1) };
        let (center, radius) = (Pair3 { x: c(0), y: c(1), z: c(2) }, BODY.at(6));
        let e = enter(center, radius, o, d);
        // As a renderer would without this.
        let g = o - center.round();
        let b = -g.dot(d);
        let disc = b * b - (g.dot(g) - radius * radius);
        let p = g + d * (b - disc.max(0.0).sqrt());
        let one = |h: B| select(h, f(1.0), f(0.0));
        for (k, v) in [one(e.hit), e.at.x, e.at.y, e.at.z, one(disc.ge(0.0)), p.x, p.y, p.z]
            .into_iter()
            .enumerate()
        {
            OUT.set(i * 8 + k as u32, v);
        }
    })
}

/// How a method did against 64-bit arithmetic: wrong hits as a share of all
/// rays, and how far off the place was, in metres.
#[derive(Clone, Copy, Debug)]
pub struct Score {
    pub wrong: f64,
    pub median: f64,
    pub worst: f64,
}

/// Rays from around an observer to a band across the Moon's edge, a kilometre
/// or `band` metres either side. Returns the scores of `enter` and of the usual way.
pub fn moon(d: &dyn crate::device::Device, n: usize, band: f64) -> Result<[Score; 2], String> {
    use spectra::{vec3, Vec3};
    const RADIUS: f64 = 1_737_400.0;
    let center = vec3(251_437_219.37, -190_662_803.81, 212_998_310.23);
    let mut s = 11;
    let mut random = || crate::exact::random(&mut s) as f64 / 4294967296.0;
    let (a, b) = center.normalized().tangents();
    let mut rays: Vec<f32> = vec![];
    for _ in 0..n {
        let o = vec3(random() - 0.5, random() - 0.5, random() - 0.5) * 20.0;
        let (phi, r) = (random() * std::f64::consts::TAU, RADIUS + (random() * 2.0 - 1.0) * band);
        let d = (center + a * (r * phi.cos()) + b * (r * phi.sin()) - o).normalized();
        rays.extend([o.x, o.y, o.z, d.x, d.y, d.z].map(|v| v as f32));
    }
    let split = |v: f64| {
        let hi = v as f32;
        [hi, (v - hi as f64) as f32]
    };
    let body: Vec<f32> =
        center.to_array().into_iter().flat_map(split).chain([RADIUS as f32]).collect();
    let p = trial();
    let words = |v: &[f32]| v.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    let buffers: Vec<Vec<u32>> = p
        .buffers
        .iter()
        .map(|b| match b.name.as_str() {
            "rays" => words(&rays),
            "body" => words(&body),
            _ => vec![0; n * 8],
        })
        .collect();
    let out = crate::device::run_once(d, &p, &buffers, n as u32)?
        .swap_remove(p.buffer("out").ok_or("the trial has an output")?);
    let out: Vec<f64> = out.into_iter().map(|w| f32::from_bits(w) as f64).collect();
    // The same 32-bit rays, in 64-bit arithmetic.
    let truth: Vec<Option<Vec3>> = rays
        .chunks_exact(6)
        .map(|r| {
            let r: Vec<f64> = r.iter().map(|&v| v as f64).collect();
            let (c, d) = (center - vec3(r[0], r[1], r[2]), vec3(r[3], r[4], r[5]).normalized());
            let to = c - d * c.dot(d);
            let room = RADIUS * RADIUS - to.dot(to);
            (room >= 0.0).then(|| -(to + d * room.sqrt()))
        })
        .collect();
    Ok([0, 4].map(|k| {
        let mut off = vec![];
        let mut wrong = 0;
        for (t, o) in truth.iter().zip(out.chunks_exact(8)) {
            let o = &o[k..k + 4];
            match (t, o[0] != 0.0) {
                (Some(t), true) => off.push((*t - vec3(o[1], o[2], o[3])).length()),
                (None, false) => {}
                _ => wrong += 1,
            }
        }
        off.sort_by(f64::total_cmp);
        Score {
            wrong: wrong as f64 / n as f64,
            median: off.get(off.len() / 2).copied().unwrap_or(f64::NAN),
            worst: off.last().copied().unwrap_or(f64::NAN),
        }
    }))
}
