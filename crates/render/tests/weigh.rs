//! `trace::weigh`: how many paths start at the lamps, scene by scene.

use look::{
    material::{Conductor, Dielectric},
    optics::{Index, Metal},
};
use spectra::*;
use std::sync::Arc;
use trace::basic::{EvenSky, Glow, Matte, Pinhole};
use trace::{weigh, *};

fn object(shape: impl Shape + 'static, material: impl Material + 'static) -> Object {
    Object { shape: Arc::new(shape), material: Arc::new(material) }
}

/// A matte floor, a ball of `material` on it, and a small lamp.
fn world(material: impl Material + 'static, radius: f64) -> World {
    World::new(
        vec![
            object(
                Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) },
                Matte(Arc::new(0.5)),
            ),
            object(Sphere { center: vec3(0.0, 0.0, 0.2), radius }, material),
            object(
                Disk {
                    center: vec3(-0.6, -0.5, 1.1),
                    normal: vec3(0.5, 0.5, -0.7).normalized(),
                    radius: 0.05,
                },
                Glow { radiance: Arc::new(40.0), two_sided: true },
            ),
        ],
        Arc::new(EvenSky(Arc::new(0.02))),
    )
}
fn camera() -> Pinhole {
    Pinhole::look_at(vec3(0.0, -1.0, 0.7), vec3(0.0, 0.0, 0.05), vec3(0.0, 0.0, 1.0), 45.0, 1.5)
}
fn settings(samples: u32, light_paths: f64) -> Settings {
    Settings {
        width: 96,
        height: 64,
        samples,
        light_paths,
        weigh: true,
        seed: 3,
        tracer: Some(Arc::new(stream::Stream::default())),
        ..Settings::default()
    }
}

/// Glass throws light that only light paths find, a speck of silver hardly any.
#[test]
fn glass_gets_more_than_a_speck_of_silver() {
    let pick = |w: &World| weigh::light_paths(w, &camera(), &settings(256, 43.0));
    let (glass, speck) = (
        pick(&world(Dielectric::polished(Index::N_BK7), 0.2)),
        pick(&world(Conductor::new(Metal::Silver, 0.0), 0.01)),
    );
    println!("glass {glass:.1}, a speck of silver {speck:.1}");
    assert!(glass > 2.0 * speck && speck < 10.0, "{glass} {speck}");
}

/// It counts rays, not time: the same choice each time, and on any threads.
#[test]
fn the_choice_is_the_same_everywhere() {
    let w = world(Conductor::new(Metal::Silver, 0.0), 0.01);
    let film = |threads: usize| {
        render(&w, &camera(), &Settings { threads, ..settings(32, 16.0) }).frame.xyz
    };
    assert!(film(1) == film(3));
}
