//! Where paths begin: film, wavelengths and lens, as `trace::render::start` and
//! `look::camera::Body` have them.

use crate::lanes::*;
use crate::{each, Eight, Follow, Paths};
use look::camera::{Body, Lens, Optics, Viewpoint};
use spectra::*;
use std::f64::consts::TAU;
use trace::render::{start, Sample, Settings};

/// A place on film, in pixels, and the way from a point to the lens.
pub(crate) struct Seen {
    pub film: [F32; 2],
    pub dir: V3,
    pub distance: F32,
    pub weight: F32,
    pub ok: M32,
}

/// An ideal lens, worked out for one focus.
pub(crate) struct Eye<'a> {
    body: &'a Body,
    focal: f64,
    back: f64,
    radius: f64,
    focus: f64,
    blades: (u32, f64, f64, f64),
}

impl<'a> Eye<'a> {
    pub fn of(camera: &'a dyn Camera) -> Option<Eye<'a>> {
        let body = camera.as_any()?.downcast_ref::<Body>()?;
        let Optics::Thin { focal, f_stop, focus, iris } = &body.optics else { return None };
        if body.shutter.ramp != 0.0 {
            return None;
        }
        Some(Eye {
            body,
            focal: *focal,
            back: 1.0 / (1.0 / focal - 1.0 / focus),
            radius: focal / (2.0 * f_stop),
            focus: *focus,
            blades: iris.parts(),
        })
    }

    /// A lens from elsewhere: rays go out through it eight at a time, but none
    /// come back this way.
    pub fn other(camera: &'a dyn Camera) -> Option<(&'a Body, &'a dyn Lens)> {
        let body = camera.as_any()?.downcast_ref::<Body>()?;
        match &body.optics {
            Optics::Other(lens) if body.shutter.ramp == 0.0 => Some((body, &**lens)),
            _ => None,
        }
    }

    /// A point on the lens, and what the iris makes of it.
    #[inline(always)]
    fn lens(&self, [u, v]: [F32; 2]) -> (F32, F32, F32) {
        let (blades, round, turned, mean) = self.blades;
        let rim = if blades == 0 {
            all(1.0)
        } else {
            let n = blades as f32;
            // Sixteenths of a blade past zero, so that rounding down works.
            let t = (u - all((turned / TAU) as f32) + all(2.0)) * all(n);
            let a = (t - t.whole().float() - all(0.5)) * all(1.0 / n);
            let cos = turn(a.abs()).1;
            F32::lerp(
                all((TAU / 2.0 / blades as f64).cos() as f32) / cos,
                all(1.0),
                all(round as f32),
            )
        };
        let (s, c) = turn(u);
        let r = v.sqrt() * rim * all((self.radius / mean.sqrt()) as f32);
        (r * c, r * s, rim * rim * all((1.0 / mean) as f32))
    }

    /// Where points `p` show on film through the lens point that `uv` picks,
    /// as `Body::connect`.
    #[inline(always)]
    pub fn connect(
        &self,
        p: &[Vec3; LANES],
        time: &[f64; LANES],
        uv: [F32; 2],
        s: &Settings,
    ) -> Seen {
        let (px, py, open) = self.lens(uv);
        let v: [Viewpoint; LANES] = std::array::from_fn(|i| (self.body.rig)(time[i]));
        let from =
            |axis: fn(&Viewpoint) -> Vec3| F32::of(|i| (p[i] - v[i].eye).dot(axis(&v[i])) as f32);
        let (dx, dy, ahead) = (from(|v| v.right) - px, from(|v| v.up) - py, from(|v| v.forward));
        let (one, back, near) = (all(1.0), all(self.back as f32), all((1.0 / self.focus) as f32));
        let x = back * (dx / ahead + px * near);
        let y = back * (dy / ahead + py * near);
        let d2 = dx * dx + dy * dy + ahead * ahead;
        let distance = d2.sqrt();
        let to = one / distance;
        let sec = distance / ahead;
        let cos2 = back * back / ((x + px) * (x + px) + (y + py) * (y + py) + back * back);
        let (w, h) = (self.body.width, self.body.height);
        let axis = |f: fn(&Viewpoint) -> Vec3| V3::of(|i| f(&v[i]));
        Seen {
            film: [
                x * all((s.width as f64 / w) as f32) + all(0.5 * s.width as f32),
                all(0.5 * s.height as f32) - y * all((s.height as f64 / h) as f32),
            ],
            dir: (axis(|v| v.right) * dx + axis(|v| v.up) * dy + axis(|v| v.forward) * ahead)
                * (-to),
            distance,
            weight: open
                * all((self.focal / self.back).powi(2) as f32)
                * cos2
                * cos2
                * all((self.back * self.back / (w * h)) as f32)
                * sec
                * sec
                * sec,
            ok: all(0.0).lt(ahead),
        }
    }

    /// Rays from film places `x`, `y` (metres right of and above the middle,
    /// as the scene lies), and their weights.
    #[inline(always)]
    fn rays(&self, x: F32, y: F32, dice: &mut Dice) -> ([Ray; LANES], F32) {
        let moment = dice.one().store().0;
        let (px, py, open) = self.lens(dice.pair());
        let back = all(self.back as f32);
        let (dx, dy) = (x + px, y + py);
        // cos⁴ falloff from the film behind the lens, and bellows loss.
        let cos2 = back * back / (dx * dx + dy * dy + back * back);
        let weight = open * all((self.focal / self.back).powi(2) as f32) * cos2 * cos2;
        let near = all((1.0 / self.focus) as f32);
        let dir = v3(x / back - px * near, y / back - py * near, all(1.0)).normalized().store();
        let (px, py) = (px.store().0, py.store().0);
        (
            std::array::from_fn(|i| {
                let time = self.body.shutter.open + self.body.shutter.duration * moment[i] as f64;
                let v = (self.body.rig)(time);
                let d = dir[i];
                Ray {
                    origin: v.eye + v.right * px[i] as f64 + v.up * py[i] as f64,
                    dir: v.right * d.x + v.up * d.y + v.forward * d.z,
                    t_max: f64::INFINITY,
                    time,
                }
            }),
            weight,
        )
    }
}

/// `Wavelengths::sample`, for one of the carried places.
#[inline(always)]
pub(crate) fn wavelength(u: F32, place: usize) -> F32 {
    let v = u + all(place as f32 / N_LAMBDA as f32);
    let v = v.lt(all(1.0)).pick(v, v - all(1.0));
    let y = all(0.85691062) - all(1.827_502) * v;
    let nm = all(538.0) - ln((all(1.0) + y) / (all(1.0) - y)) * all(0.5 / 0.0072);
    nm.max(all(LAMBDA_MIN as f32)).min(all((LAMBDA_MAX as f32).next_down()))
}

/// Inverts the triangle filter, half as wide as `half` pixels, about 0.
#[inline(always)]
fn offset(u: F32, half: f32) -> F32 {
    let (one, two) = (all(1.0), all(2.0));
    if half <= 0.5 {
        return u - all(0.5);
    }
    let low = (two * u).sqrt() - one;
    let high = one - (two - two * u).max(all(0.0)).sqrt();
    u.lt(all(0.5)).pick(low, high) * all(half)
}

impl Follow<'_> {
    /// Fills in the start of every path and returns those that have one.
    pub(crate) fn set_off(&self, samples: &[Sample], p: &mut Paths) -> Vec<u32> {
        let (camera, s) = (self.shot.camera, self.shot.s);
        let live = match &self.lens {
            Some(eye) => self.many(eye.body, samples, p, |x, y, _, _, dice| {
                let (rays, weight) = eye.rays(x, y, dice);
                (rays, weight, M32::ALL)
            }),
            None if self.other.is_some() => {
                let (body, lens) = self.other.expect("just seen");
                self.many(body, samples, p, |x, y, l, on, dice| {
                    through(body, lens, x, y, l, on, dice)
                })
            }
            None => samples
                .iter()
                .enumerate()
                .filter_map(|(i, at)| {
                    let (l, start) = start(camera, s, at.x, at.y, at.k);
                    for (j, nm) in l.0.into_iter().enumerate() {
                        (p.l[j][i], p.first[j][i]) = (nm as f32, nm as f32);
                    }
                    let start = start?;
                    for c in &mut p.beta {
                        c[i] = start.weight as f32;
                    }
                    (p.rays[i], p.throws[i]) = (start.ray, Throw::of(&start.rng));
                    Some(i as u32)
                })
                .collect::<Vec<_>>(),
        };
        if camera.disperses() {
            live.iter().for_each(|&i| p.collapse(i as usize));
        }
        live
    }

    /// `rays` gives those from places on film, their weights, and which there are.
    fn many(
        &self,
        body: &Body,
        samples: &[Sample],
        p: &mut Paths,
        rays: impl Fn(
            F32,
            F32,
            &dyn Fn() -> [Wavelengths; LANES],
            u32,
            &mut Dice,
        ) -> ([Ray; LANES], F32, u32),
    ) -> Vec<u32> {
        let s = self.shot.s;
        // Samples of one pixel share most of their generator's key.
        let mut last: Option<(u64, Rng)> = None;
        for (i, at) in samples.iter().enumerate() {
            let (pixel, k) = ((at.y * s.width + at.x) as u64, s.first_sample + at.k);
            let rng = match &mut last {
                Some((n, rng)) if *n == pixel => {
                    rng.skip_to(k);
                    rng.clone()
                }
                _ => {
                    let rng = if s.stratified {
                        Rng::stratified(s.seed, s.frame, pixel, k)
                    } else {
                        Rng::new(s.seed, s.frame, pixel, k)
                    };
                    if s.stratified {
                        last = Some((pixel, rng.clone()));
                    }
                    rng
                }
            };
            p.throws[i] = Throw::of(&rng);
        }
        let mut live = Vec::with_capacity(samples.len());
        let numbers: Vec<u32> = (0..samples.len() as u32).collect();
        let (w, h) = (s.width as f64, s.height as f64);
        let (sx, sy) = (body.width / w, body.height / h);
        for e in numbers.chunks(LANES).map(Eight::of) {
            let mut dice = Dice::of(|i| p.throws[e.at[i]]);
            let [u, v] = dice.pair();
            let hero = dice.one();
            for j in 0..N_LAMBDA {
                let nm = wavelength(hero, j);
                e.put(&mut p.l[j], nm, e.on);
                e.put(&mut p.first[j], nm, e.on);
            }
            let half = s.filter as f32;
            // From the middle of the picture, so that no digits go to waste.
            let x = (F32::of(|i| (samples[e.at[i]].x as f64 + 0.5 - 0.5 * w) as f32)
                + offset(u, half))
                * all(sx as f32);
            let y = (F32::of(|i| (0.5 * h - samples[e.at[i]].y as f64 - 0.5) as f32)
                - offset(v, half))
                * all(sy as f32);
            let (rays, weight, there) = rays(x, y, &|| e.at.map(|at| p.waves(at)), e.on, &mut dice);
            for c in &mut p.beta {
                e.put(c, weight, e.on);
            }
            let throws = dice.store();
            for i in each(e.on & there) {
                (p.rays[e.at[i]], p.throws[e.at[i]]) = (rays[i], throws[i]);
                live.push(e.at[i] as u32);
            }
        }
        live
    }
}

/// `Body::ray` through a lens from elsewhere.
fn through(
    body: &Body,
    lens: &dyn Lens,
    x: F32,
    y: F32,
    l: &dyn Fn() -> [Wavelengths; LANES],
    on: u32,
    dice: &mut Dice,
) -> ([Ray; LANES], F32, u32) {
    let (moment, uv) = (dice.one().store().0, dice.pair().map(|v| v.store().0));
    let (x, y) = (x.store().0, y.store().0);
    let out = lens.rays(
        &std::array::from_fn(|i| [x[i] as f64, y[i] as f64]),
        &std::array::from_fn(|i| [uv[0][i] as f64, uv[1][i] as f64]),
        &l(),
        on,
    );
    let there = (0..LANES).fold(0, |m, i| m | u32::from(out[i].is_some()) << i);
    (
        std::array::from_fn(|i| {
            let time = body.shutter.open + body.shutter.duration * moment[i] as f64;
            let (v, (from, dir, _)) = ((body.rig)(time), out[i].unwrap_or_default());
            Ray { origin: v.eye + v.world(from), dir: v.world(dir), t_max: f64::INFINITY, time }
        }),
        F32::of(|i| out[i].map_or(0.0, |o| o.2 as f32)),
        there,
    )
}
