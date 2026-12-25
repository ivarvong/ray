//! What every `Material` must satisfy, whatever it looks like.

use crate::{geom::*, par, report::Check, stats::*};
use spectra::*;
use std::f64::consts::PI;

pub struct Spec<'a> {
    pub name: &'a str,
    pub mat: &'a dyn Material,
    /// Exact directional albedo where one is known (1 for lossless).
    pub albedo: Option<f64>,
    /// Refractive index if it lets light through; then seen from inside too.
    pub glass: Option<&'a dyn SpectralFn>,
    /// No roughness: Snell and Fresnel are checked on every sample.
    pub polished: bool,
    pub reciprocal: bool,
    /// The reported density is a stand-in that samples need not follow. Light
    /// sampling stays unbiased as long as sample and eval agree on f·cos.
    pub stand_in: bool,
}

const N: usize = 400_000;
/// cos(theta) of the outgoing directions tried.
const COS: [f64; 3] = [0.95, 0.5, 0.12];

fn hit() -> Hit {
    // A tilted normal, so a material that assumes z-up is caught.
    let n = vec3(0.3, -0.5, 0.81).normalized();
    Hit { t: 1.0, p: vec3(0.1, 0.2, 0.3), ng: n, ns: n, uv: [0.3, 0.7], time: 0.0 }
}

pub fn check(s: &Spec) -> Vec<Check> {
    let h = hit();
    let frame = Onb::new(h.ns);
    let sides: &[f64] = if s.glass.is_some() { &[1.0, -1.0] } else { &[1.0] };
    sides
        .iter()
        .flat_map(|&side| COS.iter().map(move |&c| (side, c)))
        .flat_map(|(side, c)| {
            let sin = (1.0 - c * c).sqrt();
            let wo = frame.world(vec3(sin * 0.8, sin * 0.6, c * side));
            one_angle(s, &h, &frame, wo, &format!("cos {}", c * side))
        })
        .collect()
}

const NC: usize = 24;
const NP: usize = 24;
/// Cells per side for comparing energy by direction.
const COARSE: usize = 8;
fn coarse(c: usize) -> usize {
    c / NP * COARSE / NC * COARSE + c % NP * COARSE / NP
}
fn cell(l: Vec3) -> usize {
    let i = (((l.z + 1.0) / 2.0 * NC as f64) as usize).min(NC - 1);
    let j = (((l.y.atan2(l.x) / (2.0 * PI)).rem_euclid(1.0) * NP as f64) as usize).min(NP - 1);
    i * NP + j
}

#[derive(Clone)]
struct Tally {
    weight: Acc,
    any: Acc,
    mism: f64,
    bad: u64,
    hist: Vec<f64>,
    flux: Vec<Acc>,
    delta: f64,
    snell: f64,
    refl: Acc,
    fres: Acc,
}
impl Tally {
    fn new() -> Self {
        Tally {
            weight: Acc::default(),
            any: Acc::default(),
            mism: 0.0,
            bad: 0,
            hist: vec![0.0; NC * NP],
            flux: vec![Acc::default(); COARSE * COARSE],
            delta: 0.0,
            snell: 0.0,
            refl: Acc::default(),
            fres: Acc::default(),
        }
    }
    fn merge(mut self, o: Tally) -> Tally {
        self.weight = self.weight.merge(o.weight);
        self.any = self.any.merge(o.any);
        self.mism = self.mism.max(o.mism);
        self.bad += o.bad;
        self.hist.iter_mut().zip(o.hist).for_each(|(a, b)| *a += b);
        for (a, b) in self.flux.iter_mut().zip(o.flux) {
            *a = a.merge(b);
        }
        self.delta += o.delta;
        self.snell = self.snell.max(o.snell);
        self.refl = self.refl.merge(o.refl);
        self.fres = self.fres.merge(o.fres);
        self
    }
}

fn rel(a: f64, b: f64) -> f64 {
    if a == b {
        0.0
    } else {
        (a - b).abs() / a.abs().max(b.abs())
    }
}

fn one_angle(s: &Spec, h: &Hit, fr: &Onb, wo: Vec3, at: &str) -> Vec<Check> {
    // Fixed wavelengths for the histogram (a pdf may depend on them), a fresh
    // set per sample for energy.
    let l0 = Wavelengths::sample(0.37);
    let t = par::sum(N, Tally::new, Tally::merge, |i, t| {
        let mut rng = Rng::new(11, 0, i as u64, 0);
        let x = s.mat.sample(h, wo, &l0, &mut rng);
        // Light carried in each direction. Every cell gets an entry from every
        // draw, so the spread of the mean is honest.
        let carried =
            x.filter(|x| x.pdf.is_some()).map(|x| (coarse(cell(fr.local(x.dir))), x.weight[0]));
        for k in 0..COARSE * COARSE {
            t.flux[k].push(carried.map_or(0.0, |c| if c.0 == k { c.1 } else { 0.0 }));
        }
        if let Some(x) = x {
            if !(x.weight.0.iter().all(|w| w.is_finite() && *w >= 0.0)
                && (x.dir.length() - 1.0).abs() < 1e-9
                && x.pdf.is_none_or(|p| p.is_finite() && p > 0.0))
            {
                t.bad += 1;
                return;
            }
            match x.pdf {
                None => t.delta += 1.0,
                Some(p) => {
                    let (f, q) = s.mat.eval(h, wo, x.dir, &l0);
                    t.mism = t.mism.max(rel(p, q));
                    (0..N_LAMBDA).for_each(|k| t.mism = t.mism.max(rel(x.weight[k] * p, f[k])));
                    t.hist[cell(fr.local(x.dir))] += 1.0;
                }
            }
        }
        let mut rng = Rng::new(12, 0, i as u64, 0);
        let l = Wavelengths::sample(rng.f64());
        let x = s.mat.sample(h, wo, &l, &mut rng);
        let c = fr.local(wo).z;
        let eta = s.glass.map_or(1.0, |g| {
            let n = g.at(l.0[0]);
            if c > 0.0 {
                1.0 / n
            } else {
                n
            }
        });
        // Component 0 is the hero, valid whether or not the lobe is dispersive.
        // Refracted radiance carries η²; energy does not, so take it out.
        t.weight.push(x.map_or(0.0, |x| {
            if fr.local(x.dir).z * c > 0.0 {
                x.weight[0]
            } else {
                x.weight[0] / (eta * eta)
            }
        }));
        if let (true, Some(x)) = (s.polished, x) {
            let f = fresnel(c.abs(), 1.0 / eta);
            let mirror = h.ns * (2.0 * c) - wo;
            let reflected = fr.local(x.dir).z * c > 0.0;
            // Weight carries whatever the choice probability does not.
            t.refl.push(if reflected { x.weight[0] } else { 0.0 } - f);
            let want = if reflected {
                mirror
            } else {
                let st2 = eta * eta * (1.0 - c * c);
                let par = (h.ns * c - wo) * eta;
                par - h.ns * (c.signum() * (1.0 - st2).max(0.0).sqrt())
            };
            t.snell = t.snell.max((x.dir - want).length());
        }
    });
    let mut out = vec![
        Check::err(
            s.name,
            format!("finite, unit, non-negative, {at}"),
            t.bad as f64,
            0.0,
            format!("{} bad of {N}", t.bad),
        ),
        Check::p(
            s.name,
            format!("no energy gain, {at}"),
            at_most_p(&t.weight, 1.0, 1e-9),
            format!("albedo {:.5} ± {:.5}", t.weight.mean, t.weight.sem()),
        ),
    ];
    if let Some(a) = s.albedo {
        out.push(Check::p(
            s.name,
            format!("albedo {a}, {at}"),
            mean_p(&t.weight, a, 1e-9),
            format!("{:.5} ± {:.5}", t.weight.mean, t.weight.sem()),
        ));
    }
    if s.polished {
        out.push(Check::err(
            s.name,
            format!("Snell per wavelength, {at}"),
            t.snell,
            1e-9,
            "largest direction error, hero wavelength random",
        ));
        out.push(Check::p(
            s.name,
            format!("Fresnel reflectance, {at}"),
            mean_p(&t.refl, 0.0, 0.0),
            format!("excess {:.2e} ± {:.2e}", t.refl.mean, t.refl.sem()),
        ));
    }
    if t.hist.iter().sum::<f64>() == 0.0 {
        return out;
    }
    // Expected counts: the pdf integrated over each cell, jittered midpoints.
    const Q: usize = 48;
    let cells: Vec<(f64, Acc)> = par::map(NC * NP, |k| {
        let (i, j) = (k / NP, k % NP);
        let (mut p, mut f) = (0.0, Acc::default());
        for a in 0..Q {
            for b in 0..Q {
                let z = -1.0 + 2.0 * (i as f64 + (a as f64 + 0.5) / Q as f64) / NC as f64;
                let ph = 2.0 * PI * (j as f64 + (b as f64 + 0.5) / Q as f64) / NP as f64;
                let r = (1.0 - z * z).max(0.0).sqrt();
                let (e, q) = s.mat.eval(h, wo, fr.world(vec3(r * ph.cos(), r * ph.sin(), z)), &l0);
                p += q;
                f.push(e[0] * 4.0 * PI / (COARSE * COARSE) as f64);
            }
        }
        let da = 4.0 * PI / (NC * NP * Q * Q) as f64;
        (p * da, f)
    });
    let mut evald = vec![Acc::default(); COARSE * COARSE];
    for (k, c) in cells.iter().enumerate() {
        let e = &mut evald[coarse(k)];
        *e = e.merge(c.1);
    }
    // Joint test over cells, on the normal scale; cells with light in them.
    let gaps: Vec<f64> = t
        .flux
        .iter()
        .zip(&evald)
        .filter(|(a, b)| a.mean > 1e-4 && a.sem() < 0.1 * a.mean && b.sem() < 0.1 * b.mean)
        .map(|(a, b)| (a.mean - b.mean).powi(2) / (a.sem().powi(2) + b.sem().powi(2)))
        .collect();
    if !gaps.is_empty() {
        let (z, n) = (gaps.iter().sum::<f64>(), gaps.len() as f64);
        out.push(Check::p(
            s.name,
            format!("samples carry the light eval says, {at}"),
            chi2_p(z, n),
            format!("chi2 {z:.0} on {n:.0} directions"),
        ));
    }
    if s.stand_in {
        return out;
    }
    out.push(Check::err(
        s.name,
        format!("sample agrees with eval, {at}"),
        t.mism,
        1e-6,
        "worst of pdf and weight·pdf = f·cos",
    ));

    let total: f64 = cells.iter().map(|c| c.0).sum();
    // Quadrature error grows with lobe sharpness; a cell is trusted to 0.3%.
    let want: Vec<f64> = cells.iter().map(|c| c.0 * N as f64).collect();
    let lost = N as f64 - t.delta - t.hist.iter().sum::<f64>();
    let (stat, dof, p) = histogram_p(&t.hist, &want);
    out.push(Check::p(
        s.name,
        format!("samples follow pdf, {at}"),
        p,
        format!("chi2 {stat:.0} on {dof:.0}, pdf mass {total:.5}, {lost:.0} rejected"),
    ));
    let mass = total + t.delta / N as f64;
    out.push(Check::err(
        s.name,
        format!("pdf mass at most 1, {at}"),
        (mass - 1.0).max(0.0),
        3e-3,
        format!("{mass:.5}"),
    ));

    if s.reciprocal {
        // Through glass, f/n² of the viewer's side is what is symmetric.
        let n = |w: Vec3| match s.glass {
            Some(g) if w.dot(h.ns) < 0.0 => g.at(l0.0[0]),
            _ => 1.0,
        };
        let mut worst: f64 = 0.0;
        for i in 0..20_000 {
            let wi = fr.world(sphere_dir(Rng::new(13, 0, i, 0).pair()));
            let f =
                |o: Vec3, i: Vec3| s.mat.eval(h, o, i, &l0).0[0] / i.dot(h.ns).abs() / n(o).powi(2);
            worst = worst.max(rel(f(wo, wi), f(wi, wo)));
        }
        out.push(Check::err(
            s.name,
            format!("reciprocal, {at}"),
            worst,
            1e-6,
            "f(wo,wi) against f(wi,wo), 20000 pairs",
        ));
    }
    out
}

/// Unpolarised Fresnel reflectance; `n` is transmitted over incident index.
pub fn fresnel(ci: f64, n: f64) -> f64 {
    // Written from the textbook, not from the crates under test.
    let st2 = (1.0 - ci * ci) / (n * n);
    if st2 >= 1.0 {
        return 1.0;
    }
    let ct = (1.0 - st2).sqrt();
    let (rs, rp) = ((ci - n * ct) / (ci + n * ct), (n * ci - ct) / (n * ci + ct));
    (rs * rs + rp * rp) / 2.0
}
