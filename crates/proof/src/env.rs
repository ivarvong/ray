//! What every `Environment` must satisfy.
use crate::{geom::*, par, report::Check, stats::*};
use spectra::*;
use std::f64::consts::PI;

const NC: usize = 32;
const NP: usize = 64;

/// `axis` points at the brightest part, so a small Sun still gets fine cells.
pub fn check(name: &str, env: &dyn Environment, axis: Vec3, from: Vec3) -> Vec<Check> {
    const N: usize = 400_000;
    let fr = Onb::new(axis.normalized());
    // Cells even in log angle from the axis, down to 0.01 degree.
    let edge =
        |i: usize| if i == 0 { 0.0 } else { PI * 10f64.powf(-4.2 * (1.0 - i as f64 / NC as f64)) };
    let find = |d: Vec3| {
        let l = fr.local(d);
        let th = l.x.hypot(l.y).atan2(l.z);
        let i = (1..NC).find(|&i| th < edge(i)).unwrap_or(NC) - 1;
        i * NP + ((l.y.atan2(l.x) / (2.0 * PI)).rem_euclid(1.0) * NP as f64) as usize % NP
    };
    let l = Wavelengths::sample(0.37);
    let zero = || (vec![0.0; NC * NP], 0.0f64, 0u64, 0u64);
    let (hist, mism, bad, none) = par::sum(
        N,
        zero,
        |a, b| {
            (a.0.iter().zip(&b.0).map(|(x, y)| x + y).collect(), a.1.max(b.1), a.2 + b.2, a.3 + b.3)
        },
        |i, a| {
            let mut rng = Rng::new(21, 0, i as u64, 0);
            let Some((d, p)) = env.sample(from, 0.0, &mut rng) else {
                a.3 += 1;
                return;
            };
            let ray = Ray { origin: from, dir: d, t_max: f64::INFINITY, time: 0.0 };
            if !(p.is_finite()
                && p > 0.0
                && (d.length() - 1.0).abs() < 1e-9
                && env.radiance(&ray, &l).0.iter().all(|r| r.is_finite() && *r >= 0.0))
            {
                a.2 += 1;
                return;
            }
            a.1 = a.1.max((env.pdf(from, d, 0.0) - p).abs() / p);
            a.0[find(d).min(NC * NP - 1)] += 1.0;
        },
    );
    const Q: usize = 24;
    let want = par::map(NC * NP, |k| {
        let (i, j) = (k / NP, k % NP);
        let (z0, z1) = (edge(i).cos(), edge(i + 1).cos());
        // Small angles: 1-cos keeps its digits as 2 sin²(θ/2).
        let (a0, a1) =
            ((edge(i) / 2.0).sin().powi(2) * 2.0, (edge(i + 1) / 2.0).sin().powi(2) * 2.0);
        debug_assert!(z0 >= z1);
        let mut s = 0.0;
        for a in 0..Q {
            for b in 0..Q {
                let w = a0 + (a1 - a0) * (a as f64 + 0.5) / Q as f64;
                let ph = 2.0 * PI * (j as f64 + (b as f64 + 0.5) / Q as f64) / NP as f64;
                let r = (w * (2.0 - w)).max(0.0).sqrt();
                s += env.pdf(from, fr.world(vec3(r * ph.cos(), r * ph.sin(), 1.0 - w)), 0.0);
            }
        }
        s * (a1 - a0) * 2.0 * PI / (NP * Q * Q) as f64 * N as f64
    });
    let (stat, dof, p) = histogram_p(&hist, &want);
    let mass = want.iter().sum::<f64>() / N as f64;
    vec![
        Check::err(
            name,
            "finite, unit, non-negative",
            bad as f64,
            0.0,
            format!("{bad} bad, {none} empty of {N}"),
        ),
        Check::err(name, "sample agrees with pdf", mism, 1e-6, "worst relative difference"),
        Check::p(
            name,
            "samples follow pdf",
            p,
            format!("chi2 {stat:.0} on {dof:.0}, pdf mass {mass:.5}"),
        ),
    ]
}
