//! Hundreds of lamps, most of them hidden from any one place: learning which can
//! be seen leaves the light as it was, and less noise.

use look::material::Diffuse;
use spectra::*;
use std::sync::Arc;
use trace::basic::{EvenSky, Glow, Pinhole};
use trace::*;

fn object(shape: impl Shape + 'static, material: impl Material + 'static) -> Object {
    Object { shape: Arc::new(shape), material: Arc::new(material) }
}

/// A floor with walls across it, and a row of lamps in every lane between them. They
/// shine down, so that the camera above sees only what they light. `town` puts more
/// lamps than that on the horizon, bright, but too far off to light anything.
fn lanes(town: bool) -> World {
    let up = vec3(0.0, 0.0, 1.0);
    let mut all = vec![object(Plane { point: vec3(0.0, 0.0, 0.0), normal: up }, Diffuse::new(0.6))];
    for lane in 0..16 {
        let y = lane as f64 * 0.25;
        for side in [0.0, 0.01] {
            all.push(object(
                Quad::new(vec3(-1.5, y + side, 0.0), vec3(3.0, 0.0, 0.0), vec3(0.0, 0.0, 0.4))
                    .unwrap(),
                Diffuse::new(0.4),
            ));
        }
        for k in 0..12 {
            // Every third one is far brighter, to draw picks to where they are not seen.
            let nits = if (lane + k) % 3 == 0 { 9.0 } else { 1.0 };
            all.push(object(
                Quad::new(
                    vec3(-1.1 + 0.2 * k as f64, y + 0.11, 0.2),
                    vec3(0.0, 0.02, 0.0),
                    vec3(0.02, 0.0, 0.0),
                )
                .unwrap(),
                Glow { radiance: Arc::new(nits), two_sided: false },
            ));
        }
    }
    for k in 0..if town { 300 } else { 0 } {
        let a = k as f64 * std::f64::consts::TAU / 300.0;
        all.push(object(
            Quad::new(
                vec3(900.0 * a.cos(), 900.0 * a.sin(), 30.0),
                vec3(0.0, 0.3, 0.0),
                vec3(0.3, 0.0, 0.0),
            )
            .unwrap(),
            Glow { radiance: Arc::new(200.0), two_sided: true },
        ));
    }
    World::new(all, Arc::new(EvenSky(Arc::new(0.0))))
}

#[test]
fn what_is_learned_changes_noise_and_not_light() {
    learns(lanes(false));
}
#[test]
fn a_town_on_the_horizon_does_not_spoil_it() {
    learns(lanes(true));
}

fn learns(plain: World) {
    let cam =
        Pinhole::look_at(vec3(0.3, 1.5, 6.0), vec3(0.0, 1.9, 0.0), vec3(0.0, 1.0, 0.0), 40.0, 1.5);
    let mut learned = plain.clone();
    learned.learn(&cam);
    // Mean over runs, its error, and how far runs differ pixel by pixel.
    let look = |w: &World, tracer: Option<Arc<dyn trace::render::Tracer>>| {
        const RUNS: usize = 12;
        let runs: Vec<Vec<f64>> = (0..RUNS)
            .map(|k| {
                let s = Settings {
                    width: 48,
                    height: 32,
                    samples: 32,
                    light_paths: 0.0,
                    max_depth: 3,
                    seed: k as u64,
                    stratified: false,
                    tracer: tracer.clone(),
                    ..Settings::default()
                };
                render(w, &cam, &s).frame.xyz.iter().map(|p| p[1] as f64).collect()
            })
            .collect();
        let of = |v: &[f64]| {
            let m = v.iter().sum::<f64>() / v.len() as f64;
            (m, v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len() - 1) as f64)
        };
        let means: Vec<f64> = runs.iter().map(|r| of(r).0).collect();
        let noise = (0..runs[0].len())
            .map(|i| of(&runs.iter().map(|r| r[i]).collect::<Vec<_>>()).1)
            .sum::<f64>();
        let (mean, spread) = of(&means);
        (mean, (spread / RUNS as f64).sqrt(), noise)
    };
    for tracer in
        [None, Some(Arc::new(stream::Stream::default()) as Arc<dyn trace::render::Tracer>)]
    {
        let ((a, ea, na), (b, eb, nb)) = (look(&plain, tracer.clone()), look(&learned, tracer));
        let off = (a - b).abs() / ea.hypot(eb);
        assert!(off < 4.0, "{a} without and {b} with: {off:.1} standard errors apart");
        assert!(nb < 0.5 * na, "noise {na} without and {nb} with");
    }
}
