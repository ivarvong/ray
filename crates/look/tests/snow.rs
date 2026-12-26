//! Snow against known answers: energy, Chandrasekhar's H, formulas that field
//! measurements confirmed, and a plain walk through grains that shares no code.
use look::deep::{law, Deep};
use look::snow::{Drift, Ice, Snow, AHEAD};
use spectra::{vec3, Hit, Material, Rng, SpectralFn, Vec3, Wavelengths};
use std::f64::consts::PI;

#[test]
fn a_deep_layer_keeps_no_light() {
    for g in [0.0, 0.3, AHEAD, 0.75] {
        let start = std::time::Instant::now();
        let d = Deep::new(g);
        eprintln!("g {g}: {:?}", start.elapsed());
        for mu in [0.01, 0.05, 0.2, 0.5, 0.8, 1.0] {
            eprintln!("  {mu}: {:.5}", d.whole(mu));
        }
        for mu in [0.05, 0.1, 0.2, 0.35, 0.5, 0.8, 0.95, 1.0] {
            let w = d.whole(mu);
            assert!((w - 1.0).abs() < 3e-3, "g {g}, {mu}: {w}");
        }
    }
}

/// H solves H(μ) = 1 + μ H(μ)/2 ∫ H(x)/(μ+x) dx, and R = H H₀ / 4(μ+μ₀).
#[test]
fn even_turning_gives_chandrasekhars_h() {
    let n = 2000;
    let x: Vec<f64> = (0..n).map(|i| ((i as f64 + 0.5) / n as f64).powi(2)).collect();
    let w: Vec<f64> = (0..n).map(|i| 2.0 * (i as f64 + 0.5) / (n * n) as f64).collect();
    // Averaging both sides converges for a layer that loses nothing, if slowly.
    let mut h = vec![1.0; n];
    for _ in 0..400 {
        let next: Vec<f64> = (0..n)
            .map(|i| {
                1.0 / (0.5 * (0..n).map(|j| w[j] * x[j] * h[j] / (x[i] + x[j])).sum::<f64>())
                    .max(1e-9)
            })
            .collect();
        for i in 0..n {
            h[i] = 0.5 * (h[i] + next[i]);
        }
    }
    assert!((h[n - 1] - 2.9078).abs() < 2e-3, "{}", h[n - 1]);
    let d = Deep::new(0.0);
    for i in [300, 900, 1400, 1999] {
        for j in [500, 1100, 1900] {
            let (a, b) = (d.reflects(x[i], x[j], 0.3), h[i] * h[j] / (4.0 * (x[i] + x[j])));
            assert!((a / b - 1.0).abs() < 4e-3, "{} {}: {a} {b}", x[i], x[j]);
        }
    }
    for i in [300, 1000, 1999] {
        let (a, b) = (d.escapes(x[i]), 3f64.sqrt() / 4.0 * h[i]);
        assert!((a / b - 1.0).abs() < 3e-3, "{}: {a} {b}", x[i]);
    }
}

/// Light in at μ₀, until it leaves or has lost all but nothing: how much comes out in
/// each of `bins` of (μ², φ), over what a white matte sheet would send there.
fn walk(g: f64, keeps: f64, mu0: f64, n: u64, bins: (usize, usize)) -> Vec<f64> {
    let threads = 4;
    let parts: Vec<Vec<f64>> = std::thread::scope(|s| {
        (0..threads)
            .map(|t| {
                s.spawn(move || {
                    let mut sum = vec![0.0; bins.0 * bins.1];
                    for k in 0..n / threads {
                        let mut rng = Rng::new(77 + t, 0, k, 0);
                        let mut d = [(1.0 - mu0 * mu0).sqrt(), 0.0, -mu0];
                        let (mut deep, mut left) = (0.0f64, 1.0f64);
                        loop {
                            deep -= d[2] * -(1.0 - rng.f64()).ln();
                            if deep < 0.0 {
                                break;
                            }
                            left *= keeps;
                            if left < 0.05 {
                                if rng.f64() < 0.5 {
                                    left = 0.0;
                                    break;
                                }
                                left *= 2.0;
                            }
                            // Henyey and Greenstein's own way to draw the angle.
                            let u = rng.f64();
                            let c = if g == 0.0 {
                                1.0 - 2.0 * u
                            } else {
                                let q = (1.0 - g * g) / (1.0 - g + 2.0 * g * u);
                                (1.0 + g * g - q * q) / (2.0 * g)
                            };
                            let (s, phi) = ((1.0 - c * c).max(0.0).sqrt(), 2.0 * PI * rng.f64());
                            let (sp, cp) = phi.sin_cos();
                            let [x, y, z] = d;
                            let r = (1.0 - z * z).sqrt();
                            d = if r < 1e-6 {
                                [s * cp, s * sp, c * z.signum()]
                            } else {
                                [
                                    s * (x * z * cp - y * sp) / r + x * c,
                                    s * (y * z * cp + x * sp) / r + y * c,
                                    -s * cp * r + z * c,
                                ]
                            };
                            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                            d = d.map(|v| v / len);
                        }
                        if left > 0.0 {
                            // φ from the lamp's side, as `Deep` has it.
                            let (a, b) = (
                                d[2] * d[2],
                                (-d[0] / (d[0] * d[0] + d[1] * d[1]).sqrt())
                                    .clamp(-1.0, 1.0)
                                    .acos()
                                    / PI,
                            );
                            sum[((a * bins.0 as f64) as usize).min(bins.0 - 1) * bins.1
                                + ((b * bins.1 as f64) as usize).min(bins.1 - 1)] += left;
                        }
                    }
                    sum
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect()
    });
    (0..bins.0 * bins.1)
        .map(|i| parts.iter().map(|p| p[i]).sum::<f64>() * (bins.0 * bins.1) as f64 / n as f64)
        .collect()
}

/// `f` over the same bins.
fn binned(bins: (usize, usize), f: impl Fn(f64, f64) -> f64) -> Vec<f64> {
    let n = 12;
    (0..bins.0 * bins.1)
        .map(|k| {
            let (a, b) = (k / bins.1, k % bins.1);
            (0..n * n)
                .map(|i| {
                    f(
                        ((a as f64 + ((i / n) as f64 + 0.5) / n as f64) / bins.0 as f64).sqrt(),
                        (PI * (b as f64 + ((i % n) as f64 + 0.5) / n as f64) / bins.1 as f64).cos(),
                    )
                })
                .sum::<f64>()
                / (n * n) as f64
        })
        .collect()
}

/// Losing a little, so that every walk ends: 0.998 is snow in the near infrared.
#[test]
fn a_plain_walk_agrees() {
    let bins = (6, 4);
    let d = Deep::new(AHEAD);
    let keeps: f64 = 0.998;
    let y = 4.0 * ((1.0 - keeps) / (3.0 * (1.0 - AHEAD))).sqrt();
    for mu0 in [0.2, 0.6, 1.0] {
        let n = 400_000;
        let out = walk(AHEAD, keeps, mu0, n, bins);
        let want = binned(bins, |mu, c| {
            let r = d.reflects(mu0, mu, c);
            r * (-y * d.escapes(mu) * d.escapes(mu0) / r).exp()
        });
        for (k, (a, b)) in out.iter().zip(&want).enumerate() {
            let noise = (b * (bins.0 * bins.1) as f64 / n as f64).sqrt();
            assert!(
                (a - b).abs() < 0.02 * b + 4.0 * noise,
                "μ₀ {mu0}, bin {k}: walk {a:.4}, solved {b:.4}, noise {noise:.4}"
            );
        }
        let (a, b) = (out.iter().sum::<f64>() / 24.0, want.iter().sum::<f64>() / 24.0);
        eprintln!("μ₀ {mu0}: walk {a:.4}, solved {b:.4}");
        assert!((a - b).abs() < 4e-3, "μ₀ {mu0}: walk {a}, solved {b}");
    }
}

/// Kokhanovsky's u and R₀ for snow, which fit what was measured on snow fields.
#[test]
fn fits_what_is_used_for_real_snow() {
    let d = Deep::new(AHEAD);
    for mu in [0.3, 0.5, 0.7, 0.9, 1.0] {
        let (a, b) = (d.escapes(mu), 3.0 / 7.0 * (1.0 + 2.0 * mu));
        eprintln!("u({mu}) = {a:.3}, fitted {b:.3}");
        assert!((a / b - 1.0).abs() < 0.03, "{mu}: {a} {b}");
    }
    for (mu0, mu, phi) in [
        (0.5, 1.0, 0.0),
        (0.5, 0.7, 0.0),
        (0.5, 0.7, 90.0),
        (0.5, 0.7, 180.0),
        (0.5, 0.5, 180.0),
        (0.7, 1.0, 0.0),
        (1.0, 1.0, 0.0),
        (0.5, 0.3, 180.0),
    ] {
        let c = (phi as f64).to_radians().cos();
        let s = ((1.0 - mu0 * mu0) * (1.0 - mu * mu) as f64).sqrt();
        let t = (-(mu0 * mu + s * c)).acos().to_degrees();
        let p = 11.1 * (-0.087 * t).exp() + 1.1 * (-0.014 * t).exp();
        let r = (1.247 + 1.186 * (mu0 + mu) + 5.157 * mu0 * mu + p) / (4.0 * (mu0 + mu));
        eprintln!("R0({mu0}, {mu}, {phi}) = {:.3}, fitted {r:.3}", d.reflects(mu0, mu, c));
    }
}

fn up() -> Hit {
    Hit {
        t: 1.0,
        p: vec3(0.0, 0.0, 0.0),
        ng: vec3(0.0, 0.0, 1.0),
        ns: vec3(0.0, 0.0, 1.0),
        uv: [0.0; 2],
        time: 0.0,
    }
}
fn dir(mu: f64, phi: f64) -> Vec3 {
    let r = (1.0 - mu * mu).sqrt();
    vec3(r * phi.cos(), r * phi.sin(), mu)
}

#[test]
fn drawing_and_asking_agree() {
    let m = Drift::new(Snow::default());
    let l = Wavelengths::sample(0.4);
    for mu in [0.05, 0.3, 0.8, 1.0] {
        let wo = dir(mu, 0.7);
        let n = 200_000;
        let (mut sum, mut most, mut density) = (0.0, 0.0f64, 0.0);
        for k in 0..n {
            let mut rng = Rng::stratified(3, 0, 1, k);
            let Some(s) = m.sample(&up(), wo, &l, &mut rng) else { continue };
            let (f, pdf) = m.eval(&up(), wo, s.dir, &l);
            assert!(
                (pdf / s.pdf.unwrap() - 1.0).abs() < 1e-6
                    && (f[0] / pdf / s.weight[0] - 1.0).abs() < 1e-6
            );
            let back = m.eval(&up(), s.dir, wo, &l).0;
            assert!(
                (back[1] / wo.z - f[1] / s.dir.z).abs() < 1e-6 * f[1] / s.dir.z,
                "not the same both ways"
            );
            sum += s.weight[0];
            most = most.max(s.weight[0]);
            let mut other = Rng::new(9, 0, k as u64, 0);
            let [a, b] = other.pair();
            density += m.eval(&up(), wo, dir(a.max(1e-9), 2.0 * PI * b), &l).1 * 2.0 * PI;
        }
        let (mean, density) = (sum / n as f64, density / n as f64);
        eprintln!("μ {mu}: {mean:.4}, highest weight {most:.2}, density adds to {density:.4}");
        assert!(mean < 1.003 && mean > 0.96, "{mean}");
        assert!((density - 1.0).abs() < 0.02, "{density}");
        assert!(most < if mu < 0.1 { 6.0 } else { 3.0 }, "{most}");
    }
}

/// Measured: 0.98 to 0.99 in the visible for clean snow (Grenfell, Warren & Mullen 1994).
#[test]
fn clean_snow_is_white_and_a_little_blue() {
    let s = Snow::default();
    let back = |nm: f64| (-s.loses(nm)).exp();
    eprintln!("{:.4} {:.4} {:.4} {:.4}", back(420.0), back(550.0), back(600.0), back(700.0));
    assert!(
        back(450.0) > 0.99
            && back(550.0) > 0.985
            && back(700.0) > 0.96
            && back(700.0) < back(450.0)
    );
    assert!((Ice.at(550.0) - 0.06399).abs() < 1e-9 && law(0.0, 0.3) == 1.0);
}

/// Over many places, flashes add up to the sheen that stands in for them from afar, in
/// every colour, and the same place always shows the same.
#[test]
fn flashes_add_up_to_the_sheen() {
    use look::sparkle::Faces;
    let l = Wavelengths([420.0, 530.0, 610.0, 690.0]);
    let faces = Faces { cover: 0.4, size: 2.0e-3, colors: look::sparkle::COLORS };
    for (case, pixel, rich) in [(0, 4e-3, 6.0), (1, 4e-3, 1.0), (2, 4e-3, 10.0), (3, 0.03, 1.0)] {
        let mut q = Rng::new(99, 0, case, 0);
        let mut tilted = |up: f64| vec3(q.f64() - 0.5, q.f64() - 0.5, up).normalized();
        let ng = tilted(0.9);
        let (ns, wo, wi) = (
            (ng + tilted(0.5) * 0.2).normalized(),
            (ng + tilted(0.3) * 0.6).normalized(),
            (ng + tilted(0.3) * 0.6).normalized(),
        );
        let b = look::math::Basis::around(ng);
        let n = if pixel < 0.01 { 400_000 } else { 30_000 };
        let (mut sum, mut want) = ([0.0; 4], [0.0; 4]);
        for k in 0..n {
            let mut r = Rng::new(8 + case, 0, k, 0);
            let [x, y] = r.pair();
            let p = b.s * (x * 40.0) + b.t * (y * 40.0);
            let i = (wi + vec3(r.f64(), r.f64(), r.f64()) * 0.2).normalized();
            let f = |pixel| faces.flash(p, ng, ns, wo, i, pixel, rich, &l);
            let (a, e) = (f(Some(pixel)), f(None));
            for j in 0..4 {
                sum[j] += a[j];
                want[j] += e[j];
            }
            if k < 100 {
                assert_eq!(a, f(Some(pixel)));
            }
        }
        let share: [f64; 4] = std::array::from_fn(|j| sum[j] / want[j]);
        eprintln!("pixel {pixel}, {rich} times as many: {share:.3?}");
        assert!(share.iter().all(|s| (s - 1.0).abs() < 0.06), "pixel {pixel}, {rich}: {share:?}");
    }
}

/// Grains tilt the surface to all sides alike, less from further away, and differ from
/// place to place around the same average.
#[test]
fn grains_are_even_on_average_and_fade_with_distance() {
    use look::relief::Relief;
    let n = vec3(0.2, 0.1, 1.0).normalized();
    let r = Relief::new(0.06e-3, 0.6);
    let slope = |width: f64| {
        let (mut lean, mut rough) = (vec3(0.0, 0.0, 0.0), 0.0);
        for k in 0..40_000 {
            let mut q = Rng::new(3, 0, k, 0);
            let d = r.normal(vec3(q.f64(), q.f64(), q.f64()) * 3.0, n, width) - n;
            lean = lean + d * (1.0 / 40_000.0);
            rough += d.dot(d) / 40_000.0;
        }
        (lean - n * lean.dot(n), rough.sqrt())
    };
    let (near, far) = (slope(0.2e-3), slope(0.02));
    eprintln!("slopes {:.3} near, {:.4} far, lean {:.4}", near.1, far.1, near.0.length());
    assert!(
        near.0.length() < 0.01 && near.1 > 0.05 && near.1 < 0.5 && far.1 < 0.2 * near.1,
        "{near:?} {far:?}"
    );
    for what in [1, 2] {
        let mean = (0..100_000)
            .map(|k| {
                let mut q = Rng::new(4, 0, k, 0);
                r.here(vec3(q.f64(), q.f64(), q.f64()) * 20.0, what)
            })
            .sum::<f64>()
            / 100_000.0;
        eprintln!("here {what}: {mean:.3}");
        assert!((mean - 1.0).abs() < 0.12, "{mean}");
    }
    let mean = (0..100_000)
        .map(|k| {
            let mut q = Rng::new(5, 0, k, 0);
            r.crystals(vec3(q.f64(), q.f64(), q.f64()) * 20.0)
        })
        .sum::<f64>()
        / 100_000.0;
    eprintln!("crystals: {mean:.3}");
    assert!((mean - 1.0).abs() < 0.15, "{mean}");
}

/// The tile repeats without a seam, its crystals lie on it, and it is the same each time.
#[test]
fn a_crust_repeats_and_holds_its_crystals() {
    use look::crust::{Crust, Fall};
    let f = Fall { side: 0.02, cells: 256, ..Fall::default() };
    let (a, b) = (Crust::new(f), Crust::new(f));
    let cell = f.side / 256.0;
    let mut steep = 0.0f64;
    for k in 0..256 {
        let y = (k as f64 + 0.5) * cell;
        assert_eq!(a.bed(0.013, y), b.bed(0.013, y));
        assert!((a.bed(0.003, y) - a.bed(0.003 + f.side, y - f.side)).abs() < 1e-9);
        steep = steep.max((a.bed(0.0, y) - a.bed(-cell, y)).abs() / cell);
    }
    assert!(steep < 3.0, "a step of {steep} at the seam");
    assert!(a.crystals.len() > 1000);
    let most = a.finest().1.iter().fold(0.0f32, |m, h| m.max(h.abs())) as f64;
    assert!(a.crystals.iter().all(|c| c.at.z.abs() < most + f.crystal && c.outline().len() >= 6));
    let mean = (0..4096).map(|k| a.height(k as f64 * 1.7e-4, k as f64 * 0.9e-4, 0.0)).sum::<f64>()
        / 4096.0;
    assert!(mean.abs() < 0.3e-3, "{mean}");
}

/// Grain and flashes move light about and lose none: under a white sky, snow with them is
/// as bright as without, near and far.
#[test]
fn grain_and_flashes_keep_the_light() {
    use look::{
        camera::{tripod, Viewpoint},
        sparkle::Eye,
    };
    let (up, wo) = (vec3(0.0, 0.0, 1.0), vec3(0.3, 0.5, 0.7).normalized());
    let light = |m: &dyn Material| {
        (0..150_000u64)
            .map(|k| {
                let mut r = Rng::new(21, 0, k, 0);
                let [x, y] = r.pair();
                let hit = Hit {
                    t: 1.0,
                    p: vec3(30.0 * x, 30.0 * y, 0.0),
                    ng: up,
                    ns: up,
                    uv: [0.0; 2],
                    time: 0.0,
                };
                m.sample(&hit, wo, &Wavelengths([450.0, 550.0, 600.0, 650.0]), &mut r)
                    .map_or(0.0, |s| s.weight.mean())
            })
            .sum::<f64>()
            / 150_000.0
    };
    let plain = light(&Drift::new(Snow::default()));
    for (what, snow) in [
        ("flashes", Drift::new(Snow::default()).sparkling(0.7, 2e-3)),
        ("both", Drift::new(Snow::default()).sparkling(0.7, 2e-3).grained(0.02e-3, 0.6)),
    ] {
        for pixel in [1e-3, 0.05] {
            let seen = snow.seen(Eye {
                rig: tripod(Viewpoint::look_at(wo, vec3(0.0, 0.0, 0.0), up)),
                lens: 1e9,
                pixel,
            });
            let share = light(&seen) / plain;
            eprintln!("{what}, pixel {pixel}: {share:.4}");
            assert!((share - 1.0).abs() < 0.01, "{what}, {pixel}: {share}");
        }
    }
}
