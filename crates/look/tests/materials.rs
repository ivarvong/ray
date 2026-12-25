//! Every material against the laws it must obey: samples agree with eval,
//! energy is conserved, and light paths reverse.
use look::material::{Conductor, Dielectric, Diffuse};
use look::optics::{ComplexIndex, Index, Metal};
use spectra::{vec3, Hit, Material, Rng, SpectralFn, Vec3, Wavelengths, N_LAMBDA};
use std::f64::consts::PI;
use std::sync::Arc;

fn flat() -> Hit {
    let n = vec3(0.0, 0.0, 1.0);
    Hit { t: 1.0, p: vec3(0.0, 0.0, 0.0), ng: n, ns: n, uv: [0.0; 2], time: 0.0 }
}
/// Direction at cosine `mu`; negative is inside.
fn dir(mu: f64) -> Vec3 {
    vec3((1.0 - mu * mu).sqrt(), 0.0, mu)
}
fn sphere([u, v]: [f64; 2]) -> Vec3 {
    let z = 2.0 * u - 1.0;
    let r = (1.0 - z * z).max(0.0).sqrt();
    vec3(r * (2.0 * PI * v).cos(), r * (2.0 * PI * v).sin(), z)
}
fn mirror(alpha: f64) -> Conductor {
    Conductor::from_index(ComplexIndex { n: Arc::new(0.0), k: Arc::new(1e6) }, alpha)
}

struct Case {
    name: &'static str,
    m: Box<dyn Material>,
    two_sided: bool,
}
fn cases() -> Vec<Case> {
    let c = |name, m: Box<dyn Material>, two_sided| Case { name, m, two_sided };
    vec![
        c("diffuse", Box::new(Diffuse::new(0.8)), false),
        c("gold 0.1", Box::new(Conductor::new(Metal::Gold, 0.1)), false),
        c("copper 0.5", Box::new(Conductor::new(Metal::Copper, 0.5)), false),
        c("aluminium 1.0", Box::new(Conductor::new(Metal::Aluminium, 1.0)), false),
        c("bk7 0.2", Box::new(Dielectric::rough(Index::N_BK7, 0.2)), true),
        c("bk7 0.6", Box::new(Dielectric::rough(Index::N_BK7, 0.6)), true),
        c("sf11 0.4", Box::new(Dielectric::rough(Index::N_SF11, 0.4)), true),
        c("sf11 0.1 split", Box::new(Dielectric::rough(Index::N_SF11, 0.1)), true),
        c("water 0.3", Box::new(Dielectric::rough(Index::Constant(1.33), 0.3)), true),
    ]
}
const MUS: [f64; 4] = [0.95, 0.7, 0.35, 0.1];
fn views(c: &Case) -> impl Iterator<Item = f64> {
    let s = if c.two_sided { vec![1.0, -1.0] } else { vec![1.0] };
    MUS.into_iter().flat_map(move |m| s.clone().into_iter().map(move |k| m * k))
}

#[test]
fn sample_weight_is_eval_over_pdf() {
    let (h, l) = (flat(), Wavelengths::sample(0.3));
    for c in cases() {
        for mu in views(&c) {
            for s in 0..500 {
                let Some(x) = c.m.sample(&h, dir(mu), &l, &mut Rng::new(1, 0, 0, s)) else {
                    continue;
                };
                let Some(p) = x.pdf else {
                    assert!(x.dispersive, "{}", c.name);
                    continue;
                };
                let (f, q) = c.m.eval(&h, dir(mu), x.dir, &l);
                assert!((p - q).abs() <= 1e-6 * p, "{} {mu}: pdf {p} vs {q}", c.name);
                for i in 0..N_LAMBDA {
                    assert!(
                        (x.weight[i] * p - f[i]).abs() <= 1e-6 * f[i].max(1e-9),
                        "{} {mu}",
                        c.name
                    )
                }
            }
        }
    }
}

/// The same integrals of f·cos and of the density, once by sampling the
/// material and once by scanning the sphere evenly.
#[test]
fn sampled_directions_follow_the_stated_density() {
    let (h, l) = (flat(), Wavelengths::sample(0.6));
    const N: u32 = 400_000;
    let probes: [(&str, fn(Vec3) -> f64); 4] = [
        ("up", |w| w.z.max(0.0).ceil()),
        ("down", |w| (-w.z).max(0.0).ceil()),
        ("x", |w| 1.0 + w.x),
        ("y²", |w| w.y * w.y),
    ];
    for c in cases() {
        for mu in views(&c) {
            let mut stat = vec![[0.0f64; 4]; probes.len() * 2]; // sums and squares: sampled, scanned
            for s in 0..N {
                let mut rng = Rng::new(7, 0, 1, s);
                let hit = c.m.sample(&h, dir(mu), &l, &mut rng).filter(|x| x.pdf.is_some());
                let w = sphere(rng.pair());
                let (f, p) = c.m.eval(&h, dir(mu), w, &l);
                for (k, (_, g)) in probes.iter().enumerate() {
                    let a = hit.map_or([0.0; 2], |x| [g(x.dir), g(x.dir) * x.weight.mean()]);
                    let b = [g(w) * p * 4.0 * PI, g(w) * f.mean() * 4.0 * PI];
                    for j in 0..2 {
                        let t = &mut stat[k * 2 + j];
                        t[0] += a[j];
                        t[1] += a[j] * a[j];
                        t[2] += b[j];
                        t[3] += b[j] * b[j];
                    }
                }
            }
            for (k, t) in stat.iter().enumerate() {
                let n = N as f64;
                let (a, b) = (t[0] / n, t[2] / n);
                let sd = (((t[1] / n - a * a) + (t[3] / n - b * b)) / n).sqrt();
                assert!(
                    (a - b).abs() < 5.0 * sd + 1e-9,
                    "{} mu {mu} probe {} {}: {a} vs {b} (sd {sd})",
                    c.name,
                    probes[k / 2].0,
                    ["pdf", "f"][k % 2]
                );
            }
        }
    }
}

/// In a uniformly bright room a lossless surface is invisible.
#[test]
fn white_furnace() {
    let (h, l) = (flat(), Wavelengths::sample(0.4));
    const N: u32 = 400_000;
    let furnace = |m: &dyn Material, mu: f64, eta: f64| {
        (0..N)
            .map(|s| {
                m.sample(&h, dir(mu), &l, &mut Rng::new(3, 0, 2, s)).map_or(0.0, |x| {
                    // Undo the radiance squeeze so photons are counted.
                    let k = if (x.dir.z > 0.0) == (mu > 0.0) {
                        1.0
                    } else if mu > 0.0 {
                        eta * eta
                    } else {
                        1.0 / (eta * eta)
                    };
                    x.weight.0[0] * k
                })
            })
            .sum::<f64>()
            / N as f64
    };
    for alpha in [0.0, 0.05, 0.1, 0.3, 0.7, 1.0] {
        for mu in MUS {
            let e = furnace(&mirror(alpha), mu, 1.0);
            assert!((e - 1.0).abs() < 0.004, "mirror {alpha} {mu}: {e}");
            for n in [1.33, 1.5, 2.4] {
                for side in [1.0, -1.0] {
                    let e = furnace(&Dielectric::rough(Index::Constant(n), alpha), mu * side, n);
                    assert!((e - 1.0).abs() < 0.008, "glass {n} {alpha} {}: {e}", mu * side);
                }
            }
        }
    }
}

#[test]
fn paths_reverse() {
    let h = flat();
    for c in cases() {
        for s in 0..4000 {
            let mut rng = Rng::new(5, 0, 3, s);
            let l = Wavelengths::sample(rng.f64());
            let (a, b) = (sphere(rng.pair()), sphere(rng.pair()));
            let (f, g) = (c.m.eval(&h, a, b, &l).0, c.m.eval(&h, b, a, &l).0);
            let index = match c.name {
                n if n.starts_with("bk7") => Index::N_BK7,
                n if n.starts_with("sf11") => Index::N_SF11,
                _ => Index::Constant(1.33),
            };
            for i in 0..N_LAMBDA {
                let n2 = |w: Vec3| if w.z > 0.0 { 1.0 } else { index.at(l.0[i]).powi(2) };
                let (x, y) = (f[i] / b.z.abs() * n2(b), g[i] / a.z.abs() * n2(a));
                assert!((x - y).abs() <= 1e-6 * x.max(y).max(1e-9), "{} {x} {y}", c.name);
            }
        }
    }
}

// 10 nm bins, so the 500 nm split between halves falls on an edge.
/// Four wavelengths per path must give the answer that one wavelength at a
/// time gives, colour by colour and direction by direction.
fn dispersion_is_unbiased(alpha: f64) {
    let h = flat();
    const N: u32 = 1_000_000;
    {
        let glass = Dielectric::rough(Index::N_SF11, alpha);
        let singles: Vec<_> = (0..47)
            .map(|i| {
                let nm = 360.0 + 470.0 * (i as f64 + 0.5) / 47.0;
                (nm, Dielectric::rough(Index::Constant(Index::N_SF11.at(nm)), alpha))
            })
            .collect();
        for mu in [0.6, -0.86] {
            // Blue and red halves, crossing light only, weighted by where it goes.
            let probe = |nm: f64, w: Vec3| -> [f64; 2] {
                let g = if (w.z > 0.0) == (mu > 0.0) { 0.3 } else { 2.0 + 5.0 * w.x };
                if nm < 500.0 {
                    [g, 0.0]
                } else {
                    [0.0, g]
                }
            };
            let mut t = [[0.0f64; 4]; 2];
            for s in 0..N {
                let mut rng = Rng::new(11, 0, 4, s);
                let l = Wavelengths::sample(rng.f64());
                if let Some(x) = glass.sample(&h, dir(mu), &l, &mut rng) {
                    let w = if x.dispersive { x.weight.hero_only() } else { x.weight };
                    let mut v = [0.0; 2];
                    for i in 0..N_LAMBDA {
                        let p = probe(l.0[i], x.dir);
                        for k in 0..2 {
                            v[k] +=
                                w[i] * p[k] / (N_LAMBDA as f64 * 470.0 * Wavelengths::pdf(l.0[i]))
                        }
                    }
                    for k in 0..2 {
                        t[k][0] += v[k];
                        t[k][1] += v[k] * v[k]
                    }
                }
                let (nm, one) = &singles[s as usize % 47];
                if let Some(x) = one.sample(&h, dir(mu), &Wavelengths([*nm; N_LAMBDA]), &mut rng) {
                    let p = probe(*nm, x.dir);
                    for k in 0..2 {
                        let v = x.weight[0] * p[k];
                        t[k][2] += v;
                        t[k][3] += v * v
                    }
                }
            }
            for k in 0..2 {
                let n = N as f64;
                let (a, b) = (t[k][0] / n, t[k][2] / n);
                let sd = ((t[k][1] / n - a * a + t[k][3] / n - b * b) / n).sqrt();
                assert!(
                    (a - b).abs() < 4.5 * sd + 0.002 * b.abs(),
                    "alpha {alpha} mu {mu} half {k}: {a} vs {b} sd {sd}"
                );
            }
        }
    }
}

#[test]
fn dispersion_polished() {
    dispersion_is_unbiased(0.0)
}
#[test]
fn dispersion_satin() {
    dispersion_is_unbiased(0.1)
}
#[test]
fn dispersion_frosted() {
    dispersion_is_unbiased(0.45)
}
