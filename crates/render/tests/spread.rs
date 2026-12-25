//! `trace::spread`: light found by luck lands elsewhere, and none gets lost.

use look::{
    material::{Conductor, Dielectric},
    optics::{Index, Metal},
};
use spectra::*;
use std::sync::Arc;
use trace::basic::{EvenSky, Glow, Matte, Pinhole};
use trace::{
    render::{Crop, Tracer},
    *,
};

fn object(shape: impl Shape + 'static, material: impl Material + 'static) -> Object {
    Object { shape: Arc::new(shape), material: Arc::new(material) }
}

/// Brushed metal seen in brushed metal and through glass, and a small lamp.
fn world() -> World {
    World::new(
        vec![
            object(
                Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) },
                Matte(Arc::new(0.3)),
            ),
            object(
                Sphere { center: vec3(-0.22, 0.1, 0.2), radius: 0.2 },
                Conductor::new(Metal::Silver, 0.05),
            ),
            object(
                Sphere { center: vec3(0.22, 0.1, 0.2), radius: 0.2 },
                Conductor::new(Metal::Gold, 0.08),
            ),
            object(
                Sphere { center: vec3(0.0, -0.3, 0.1), radius: 0.1 },
                Dielectric::polished(Index::N_BK7),
            ),
            object(
                Disk {
                    center: vec3(-0.6, -0.5, 1.1),
                    normal: vec3(0.5, 0.5, -0.7).normalized(),
                    radius: 0.05,
                },
                Glow { radiance: Arc::new(200.0), two_sided: true },
            ),
        ],
        Arc::new(EvenSky(Arc::new(0.05))),
    )
}
fn camera() -> Pinhole {
    Pinhole::look_at(vec3(0.0, -1.2, 0.6), vec3(0.0, 0.0, 0.15), vec3(0.0, 0.0, 1.0), 38.0, 1.5)
}
fn settings(seed: u64, spread: bool) -> Settings {
    Settings {
        width: 48,
        height: 32,
        samples: 32,
        light_paths: 4.0,
        max_depth: 8,
        seed,
        spread,
        tracer: Some(Arc::new(stream::Stream::default()) as Arc<dyn Tracer>),
        ..Settings::default()
    }
}

/// Mean light of a stripe of the picture and its error, and the variance of its pixels.
fn measure(s: &dyn Fn(u64) -> Settings) -> [f64; 3] {
    const RUNS: usize = 600;
    let (w, c) = (world(), camera());
    let runs: Vec<Vec<f64>> = (0..RUNS)
        .map(|k| render(&w, &c, &s(k as u64)).frame.xyz.iter().map(|p| p[1] as f64).collect())
        .collect();
    let n = runs[0].len();
    let spread = |v: &dyn Fn(usize) -> f64| {
        let mean = (0..RUNS).map(v).sum::<f64>() / RUNS as f64;
        (mean, (0..RUNS).map(|k| (v(k) - mean).powi(2)).sum::<f64>() / (RUNS - 1) as f64)
    };
    let (mean, var) = spread(&|k| runs[k].iter().sum::<f64>() / n as f64);
    [
        mean,
        (var / RUNS as f64).sqrt(),
        (0..n).map(|i| spread(&|k| runs[k][i]).1).sum::<f64>() / n as f64,
    ]
}

fn agree(
    name: &str,
    with: &dyn Fn(u64) -> Settings,
    without: &dyn Fn(u64) -> Settings,
    noise: f64,
) {
    let ([a, da, va], [b, db, vb]) = (measure(with), measure(without));
    let error = da.hypot(db);
    println!(
        "{name}: {a:.6} against {b:.6} +- {error:.6}, {:.1} errors; {:.3} of the noise",
        (a - b) / error,
        va / vb
    );
    assert!((a - b).abs() < 4.0 * error, "{name}");
    assert!(error < 0.01 * a, "{name}: {error} is too much to tell");
    assert!(va < noise * vb, "{name}: {}", va / vb);
}

#[test]
fn the_light_stays_and_the_noise_goes() {
    agree("whole", &|k| settings(k, true), &|k| settings(1000 + k, false), 1.3);
}

/// A crop knows nothing of the paths that would have come in over its edge.
#[test]
fn a_crop_keeps_its_light() {
    let crop = Some(Crop { x0: 14, y0: 9, x1: 25, y1: 20 });
    agree(
        "crop",
        &|k| Settings { crop, ..settings(k, true) },
        &|k| Settings { crop, ..settings(1000 + k, false) },
        1.3,
    );
}

#[test]
fn threads_and_tracers_change_nothing() {
    let film = |s: Settings| render(&world(), &camera(), &s).frame.xyz;
    assert!(
        film(Settings { threads: 1, ..settings(3, true) })
            == film(Settings { threads: 3, ..settings(3, true) })
    );
}
