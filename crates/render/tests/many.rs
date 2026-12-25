//! Hundreds of small lamps and polished things: picked from a tree, not asked
//! one by one. The light is that of the same lamps in one piece.

use look::{
    material::{Conductor, Diffuse},
    optics::Metal,
};
use spectra::*;
use std::sync::Arc;
use trace::basic::{EvenSky, Glow, Pinhole};
use trace::*;

fn object(shape: impl Shape + 'static, material: impl Material + 'static) -> Object {
    Object { shape: Arc::new(shape), material: Arc::new(material) }
}

/// A glowing square above a floor with a row of silver balls, cut into `n` by `n` lamps.
fn scene(n: usize, balls: usize) -> World {
    let mut all = vec![object(
        Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) },
        Diffuse::new(0.5),
    )];
    let side = 1.2 / n as f64;
    for i in 0..n {
        for j in 0..n {
            all.push(object(
                Quad::new(
                    vec3(-0.6 + side * i as f64, -0.6 + side * j as f64, 1.0),
                    vec3(0.0, side, 0.0),
                    vec3(side, 0.0, 0.0),
                )
                .unwrap(),
                Glow { radiance: Arc::new(3.0), two_sided: false },
            ));
        }
    }
    for k in 0..balls {
        all.push(object(
            Sphere { center: vec3(-0.9 + 1.8 * k as f64 / balls as f64, -0.2, 0.02), radius: 0.02 },
            Conductor::new(Metal::Silver, 0.0),
        ));
    }
    World::new(all, Arc::new(EvenSky(Arc::new(0.01))))
}

#[test]
fn a_lamp_in_pieces_gives_the_same_light() {
    let cam = Pinhole::look_at(
        vec3(0.0, -2.0, 1.4),
        vec3(0.0, -0.1, 0.0),
        vec3(0.0, 0.0, 1.0),
        40.0,
        1.5,
    );
    let pixels = |w: &World, tracer: Option<Arc<dyn trace::render::Tracer>>| {
        const RUNS: usize = 16;
        let runs: Vec<f64> = (0..RUNS)
            .map(|k| {
                let s = Settings {
                    width: 48,
                    height: 32,
                    samples: 64,
                    light_paths: 32.0,
                    max_depth: 5,
                    seed: k as u64,
                    stratified: false,
                    gather: true,
                    tracer: tracer.clone(),
                    ..Settings::default()
                };
                render(w, &cam, &s).frame.xyz.iter().map(|p| p[1] as f64).sum::<f64>() / 1536.0
            })
            .collect();
        let mean = runs.iter().sum::<f64>() / RUNS as f64;
        (
            mean,
            (runs.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (RUNS * (RUNS - 1)) as f64)
                .sqrt(),
        )
    };
    for balls in [5, 60] {
        let (whole, cut) = (scene(1, balls), scene(20, balls));
        for tracer in
            [None, Some(Arc::new(stream::Stream::default()) as Arc<dyn trace::render::Tracer>)]
        {
            let (a, b) = (pixels(&whole, tracer.clone()), pixels(&cut, tracer));
            println!(
                "{balls} balls: {:.5} +- {:.5} whole, {:.5} +- {:.5} in 400 pieces",
                a.0, a.1, b.0, b.1
            );
            assert!((a.0 - b.0).abs() < 4.0 * a.1.hypot(b.1), "{balls} balls");
            assert!(a.1.hypot(b.1) < 0.01 * a.0);
        }
    }
}

#[test]
fn a_lamp_not_aimed_at_gives_the_same_light() {
    let mean = |aimed: bool| {
        let text = format!(
            r#"{{
            "film": {{ "width": 32, "height": 24, "samples": 256, "bounces": 4, "denoise": false }},
            "camera": {{ "views": [{{ "eye": [0, -3, 1.5], "target": [0, 0, 0.2] }}] }},
            "materials": {{ "grey": {{ "matte": {{ "color": {{ "rgb": [0.5, 0.5, 0.5] }} }} }}, "glow": {{ "light": {{ "light": {{ "color": {{ "blackbody": 6500 }}, "nits": 500 }}, "aimed": {aimed} }} }} }},
            "objects": [ {{ "name": "floor", "shape": {{ "plane": {{ "point": [0, 0, 0], "normal": [0, 0, 1] }} }}, "material": "grey" }},
                {{ "name": "ball", "shape": {{ "sphere": {{ "center": [0, 0, 1], "radius": 0.7 }} }}, "material": "glow" }} ] }}"#
        );
        let stage =
            ::render::stage::Stage::read(&text, std::path::Path::new(".")).unwrap_or_else(|p| {
                panic!("{}", p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
            });
        let world = stage.world(0);
        assert_eq!(world.lights().len(), aimed as usize);
        let picture = trace::render(&world, &stage.camera(0), &stage.settings(0));
        picture.frame.xyz.iter().map(|p| p[1] as f64).sum::<f64>()
    };
    let (a, b) = (mean(true), mean(false));
    println!("{a} aimed at, {b} not");
    assert!((a / b - 1.0).abs() < 0.01);
}
