//! Light that bounces off metal or through glass onto a glossy surface: paths
//! from the camera and from the lamp share it, and the shares must add up.

use look::{
    coat::Coated,
    material::{Conductor, Dielectric, Diffuse},
    optics::{Index, Metal},
};
use spectra::*;
use std::sync::Arc;
use trace::basic::{EvenSky, Glow, Pinhole};
use trace::*;

fn object(shape: impl Shape + 'static, material: impl Material + 'static) -> Object {
    Object { shape: Arc::new(shape), material: Arc::new(material) }
}

/// A floor under a lamp, with one ball that throws light at it.
fn scene(floor: impl Material + 'static, ball: impl Material + 'static) -> (World, Pinhole) {
    let up = vec3(0.0, 0.0, 1.0);
    let w = World::new(
        vec![
            object(Disk { center: vec3(0.0, 0.0, 0.0), normal: up, radius: 3.0 }, floor),
            object(Sphere { center: vec3(0.0, 0.3, 0.6), radius: 0.45 }, ball),
            object(
                Disk {
                    center: vec3(-1.0, 0.5, 3.0),
                    normal: vec3(0.3, 0.0, -1.0).normalized(),
                    radius: 0.35,
                },
                Glow { radiance: Arc::new(30.0), two_sided: false },
            ),
        ],
        Arc::new(EvenSky(Arc::new(0.02))),
    );
    (w, Pinhole::look_at(vec3(0.0, -4.0, 2.4), vec3(0.0, 0.0, 0.2), up, 30.0, 1.5))
}

/// Mean brightness of the floor beside the ball and its noise, from many small
/// pictures: a single one can miss rare light and not know it.
fn floor((w, cam): &(World, Pinhole), light_paths: f64, samples: u32, runs: u32) -> (f64, f64) {
    let s = Settings {
        width: 24,
        height: 16,
        samples,
        light_paths,
        max_depth: 6,
        stratified: false,
        crop: Some(Crop { x0: 15, y0: 5, x1: 24, y1: 16 }),
        ..Settings::default()
    };
    let seen: Vec<f64> = (0..runs)
        .map(|k| {
            render(w, cam, &Settings { seed: 5 + k as u64, ..s.clone() })
                .frame
                .xyz
                .iter()
                .map(|p| p[1] as f64)
                .sum()
        })
        .collect();
    let mean = seen.iter().sum::<f64>() / runs as f64;
    (mean, seen.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (runs - 1) as f64)
}

/// Checks that both ways agree, and that sharing leaves less than `noise` of
/// the variance at the same number of camera paths.
fn agree(name: &str, mut scene: (World, Pinhole), noise: f64) {
    let (b, vb) = floor(&scene, 40.0, 400, 40);
    // Chance alone, as `trace::glint` would leave little noise by itself.
    scene.0.forget_mirrors();
    let (a, va) = floor(&scene, 0.0, 2000, 40);
    let left = vb * 400.0 / (va * 2000.0);
    println!("{name}: camera {a:.4}, both {b:.4}; noise left {left:.3}");
    assert!(
        (a - b).abs() < 4.0 * ((va + vb) / 40.0).sqrt() + 0.0005 * a,
        "{name}: {a} against {b}"
    );
    assert!(left < noise, "{name}: {left} of the noise is left");
}

#[test]
fn satin_metal_sees_metal() {
    agree(
        "satin under mirror",
        scene(Conductor::new(Metal::Gold, 0.1), Conductor::new(Metal::Silver, 0.0)),
        0.2,
    );
}
#[test]
fn satin_metal_sees_satin_metal() {
    agree(
        "satin under satin",
        scene(Conductor::new(Metal::Gold, 0.12), Conductor::new(Metal::Silver, 0.05)),
        0.5,
    );
}
#[test]
fn satin_metal_sees_dispersive_glass() {
    agree(
        "satin under glass",
        scene(Conductor::new(Metal::Silver, 0.1), Dielectric::polished(Index::N_SF11)),
        0.2,
    );
}
#[test]
fn satin_metal_sees_frosted_glass() {
    agree(
        "satin under frosted glass",
        scene(Conductor::new(Metal::Silver, 0.1), Dielectric::rough(Index::N_SF11, 0.06)),
        0.5,
    );
}
/// The clear coat mirrors the mirror: nothing the lamp's paths can join, so
/// the camera's must keep it.
#[test]
fn coated_matte_shows_the_lamp_in_a_mirror() {
    let up = vec3(0.0, 0.0, 1.0);
    let w = World::new(
        vec![
            object(
                Disk { center: vec3(0.0, 0.0, 0.0), normal: up, radius: 3.0 },
                Coated::matte(1.5, 0.0, 0.05),
            ),
            object(
                Disk { center: vec3(0.0, 1.0, 1.0), normal: vec3(0.0, -1.0, 0.0), radius: 2.0 },
                Conductor::new(Metal::Silver, 0.0),
            ),
            object(
                Disk { center: vec3(1.6, -2.0, 2.0), normal: vec3(0.0, 1.0, 0.0), radius: 0.5 },
                Glow { radiance: Arc::new(30.0), two_sided: false },
            ),
        ],
        Arc::new(EvenSky(Arc::new(0.0))),
    );
    let cam = Pinhole::look_at(vec3(0.0, -4.0, 2.4), vec3(0.0, 0.0, 0.0), up, 30.0, 1.5);
    agree("clear coat under mirror", (w, cam), 2.0);
}
#[test]
fn matte_sees_satin_metal() {
    agree("matte under satin", scene(Diffuse::new(0.5), Conductor::new(Metal::Silver, 0.05)), 0.5);
}
