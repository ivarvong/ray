//! The layered coat: exact where a closed form exists, lawful everywhere.
use look::coat::Coated;
use look::material::Conductor;
use look::optics::{fresnel, Metal};
use spectra::{vec3, Hit, Material, Rng, Vec3, Wavelengths};
use std::f64::consts::PI;

fn flat() -> Hit {
    let n = vec3(0.0, 0.0, 1.0);
    Hit { t: 1.0, p: vec3(0.0, 0.0, 0.0), ng: n, ns: n, uv: [0.0; 2], time: 0.0 }
}
fn dir(mu: f64, phi: f64) -> Vec3 {
    let s = (1.0 - mu * mu).sqrt();
    vec3(s * phi.cos(), s * phi.sin(), mu)
}
fn cases() -> Vec<(&'static str, Coated)> {
    vec![
        ("plastic", Coated::matte(1.5, 0.0, 0.8)),
        ("satin plastic", Coated::matte(1.5, 0.2, 0.8)),
        ("lacquered gold", Coated::metal(1.5, 0.0, Metal::Gold, 0.25)),
        ("satin lacquer on copper", Coated::metal(1.5, 0.15, Metal::Copper, 0.4).tinted(0.2)),
        ("rough coat, mirror base", Coated::metal(1.5, 0.3, Metal::Silver, 0.0)),
    ]
}

/// Mean and standard error of a sampled quantity.
fn estimate(n: u32, mut f: impl FnMut(&mut Rng) -> f64) -> (f64, f64) {
    let (s, q) = (0..n).fold((0.0, 0.0), |(s, q), k| {
        let v = f(&mut Rng::new(9, 0, 0, k));
        (s + v, q + v * v)
    });
    let n = n as f64;
    (s / n, ((q / n - (s / n).powi(2)).max(0.0) / n).sqrt())
}
/// Wavelengths fixed up to a hair, so each call draws a fresh walk.
fn near(rng: &mut Rng) -> Wavelengths {
    Wavelengths::sample(0.4 + 1e-9 * rng.f64())
}

#[test]
fn smooth_coat_on_matte_has_its_closed_form() {
    // (1−F(o))(1−F(i))·ρ/(π n² (1 − ρ F̄_inside)), with F̄ by quadrature.
    let (n, rho) = (1.5, 0.8);
    let k = 20_000;
    let inside = (0..k)
        .map(|i| (i as f64 + 0.5) / k as f64)
        .map(|mu| 2.0 * mu * fresnel(mu, 1.0 / n).reflectance)
        .sum::<f64>()
        / k as f64;
    let m = Coated::matte(n, 0.0, rho);
    for (a, b) in [(0.9, 0.8), (0.3, 0.6), (0.1, 0.95)] {
        let want = (1.0 - fresnel(a, n).reflectance) * (1.0 - fresnel(b, n).reflectance) * rho
            / (PI * n * n * (1.0 - rho * inside))
            * b;
        let (got, sd) =
            estimate(200_000, |r| m.eval(&flat(), dir(a, 0.0), dir(b, 2.0), &near(r)).0[0]);
        assert!((got - want).abs() < 5.0 * sd + 1e-6, "{a} {b}: {got} vs {want} ± {sd}");
        assert!(sd < 0.01 * want);
    }
}

#[test]
fn lossless_coats_lose_nothing() {
    for (alpha, tol) in [(0.0, 0.002), (0.2, 0.01), (0.6, 0.015)] {
        for mu in [0.95, 0.5, 0.15] {
            let m = Coated::matte(1.5, alpha, 1.0);
            let (e, sd) = estimate(200_000, |r| {
                let l = near(r);
                m.sample(&flat(), dir(mu, 0.0), &l, r).map_or(0.0, |s| s.weight[0])
            });
            assert!((e - 1.0).abs() < tol + 4.0 * sd, "{alpha} {mu}: {e} ± {sd}");
        }
    }
}

#[test]
fn sampling_and_evaluating_integrate_to_the_same() {
    for (name, m) in cases() {
        for mu in [0.9, 0.35] {
            let probes: [fn(Vec3) -> f64; 3] = [|_| 1.0, |w| 1.0 + w.x, |w| w.y * w.y + w.z];
            for g in probes {
                let (a, sa) = estimate(300_000, |r| {
                    let l = near(r);
                    m.sample(&flat(), dir(mu, 0.0), &l, r)
                        .filter(|s| s.pdf.is_some())
                        .map_or(0.0, |s| s.weight.mean() * g(s.dir))
                });
                let (b, sb) = estimate(300_000, |r| {
                    let l = near(r);
                    let [u, v] = r.pair();
                    let w = dir(u, 2.0 * PI * v);
                    m.eval(&flat(), dir(mu, 0.0), w, &l).0.mean() * g(w) * 2.0 * PI
                });
                assert!(
                    (a - b).abs() < 5.0 * sa.hypot(sb),
                    "{name} {mu}: {a} vs {b} ± {}",
                    sa.hypot(sb)
                );
            }
        }
    }
}

#[test]
fn coats_reverse() {
    for (name, m) in cases() {
        for (a, b) in [(dir(0.9, 0.0), dir(0.5, 2.8)), (dir(0.3, 0.0), dir(0.7, 1.0))] {
            let f = |x: Vec3, y: Vec3| {
                estimate(200_000, |r| m.eval(&flat(), x, y, &near(r)).0[1] / y.z)
            };
            let ((p, sp), (q, sq)) = (f(a, b), f(b, a));
            assert!(
                (p - q).abs() < 5.0 * sp.hypot(sq) + 1e-9,
                "{name}: {p} vs {q} ± {}",
                sp.hypot(sq)
            );
        }
    }
}

#[test]
fn an_index_matched_coat_is_invisible() {
    // Index 1 bends and reflects nothing: only the metal remains.
    let (c, m) = (Coated::metal(1.0, 0.0, Metal::Gold, 0.3), Conductor::new(Metal::Gold, 0.3));
    let l = Wavelengths::sample(0.4);
    let (a, b) = (dir(0.8, 0.0), dir(0.6, 2.5));
    let (x, y) = (c.eval(&flat(), a, b, &l).0, m.eval(&flat(), a, b, &l).0);
    for i in 0..4 {
        assert!((x[i] - y[i]).abs() < 1e-9 * y[i].max(1.0), "{x:?} {y:?}")
    }
}
