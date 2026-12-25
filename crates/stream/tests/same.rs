//! Batches against `trace`'s own way, one path at a time: the same random
//! numbers, so the same picture but for the last digits of f32.

use look::camera::{tripod, Body, Iris, Optics, Shutter, Viewpoint};
use look::material::{Conductor, Dielectric, Diffuse};
use look::optics::{Index, Metal};
use spectra::*;
use std::sync::Arc;
use trace::basic::{EvenSky, Glow};
use trace::{render, Disk, Instance, Object, Plane, Pose, Quad, Settings, Sphere, World};

fn camera() -> Body {
    let v = Viewpoint::look_at(vec3(0.0, -4.0, 1.6), vec3(0.0, 0.0, 0.4), vec3(0.0, 0.0, 1.0));
    let shutter = Shutter { open: 0.0, duration: 0.02, ramp: 0.0 };
    Body::full_frame(
        tripod(v),
        1.5,
        shutter,
        Optics::Thin { focal: 0.05, f_stop: 2.0, focus: 4.2, iris: Iris::new(7, 0.3, 0.4) },
    )
}

fn world(round_lamp: bool) -> World {
    let ball = |x: f64, y: f64, r: f64| {
        Arc::new(Sphere { center: vec3(x, y, r), radius: r }) as Arc<dyn Shape>
    };
    let glow =
        |v: f64| Arc::new(Glow { radiance: Arc::new(v), two_sided: false }) as Arc<dyn Material>;
    let glass = |alpha: f64| {
        Arc::new(Dielectric::rough(Index::Abbe { nd: 1.62, vd: 36.0 }, alpha)) as Arc<dyn Material>
    };
    let metal = |m: Metal, alpha: f64| Arc::new(Conductor::new(m, alpha)) as Arc<dyn Material>;
    let slide = vec![
        (0.0, Pose::IDENTITY),
        (0.02, Pose { translate: vec3(0.05, 0.0, 0.02), ..Pose::IDENTITY }),
    ];
    let mut all = vec![
        Object {
            shape: Arc::new(Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) }),
            material: Arc::new(Diffuse::new(0.6)),
        },
        Object { shape: ball(0.0, 0.0, 0.5), material: glass(0.0) },
        Object { shape: ball(1.1, 0.3, 0.4), material: metal(Metal::Gold, 0.08) },
        Object {
            shape: Arc::new(
                Instance::moving(ball(-1.1, 0.2, 0.4), slide, (0.0, 0.02)).expect("two keys"),
            ),
            material: metal(Metal::Copper, 0.3),
        },
        Object { shape: ball(-0.5, -1.0, 0.2), material: metal(Metal::Silver, 0.0) },
        Object { shape: ball(0.6, -0.9, 0.2), material: glass(0.1) },
        Object {
            shape: Arc::new(
                Quad::new(vec3(-1.0, -1.0, 3.0), vec3(0.0, 0.8, 0.0), vec3(0.8, 0.0, 0.0))
                    .expect("a square"),
            ),
            material: glow(12.0),
        },
        Object {
            shape: Arc::new(Disk {
                center: vec3(2.0, -1.0, 2.0),
                normal: vec3(-2.0, 1.0, -1.5).normalized(),
                radius: 0.3,
            }),
            material: glow(20.0),
        },
        // A lamp sealed in glass.
        Object { shape: ball(-0.9, 1.3, 0.3), material: glass(0.0) },
        Object {
            shape: Arc::new(Disk {
                center: vec3(-0.9, 1.3, 0.3),
                normal: vec3(0.0, -1.0, -0.5).normalized(),
                radius: 0.1,
            }),
            material: glow(20.0),
        },
    ];
    // A shape that the lamps' vector code doesn't know, so all go the slow way.
    if round_lamp {
        all.push(Object { shape: ball(0.0, 2.0, 0.15), material: glow(9.0) });
    }
    World::new(all, Arc::new(EvenSky(Arc::new(0.05))))
}

/// Pictures agree when all but a few pixels do, those few being paths that a
/// rounding sent another way, and their light does on average.
fn agree(world: &World, s: Settings) {
    let camera = camera();
    let one = render(world, &camera, &s);
    let many = render(
        world,
        &camera,
        &Settings { tracer: Some(Arc::new(stream::Stream::default())), ..s },
    );
    let sum = |f: &Frame| f.xyz.iter().map(|p| p[1] as f64).sum::<f64>();
    let ratio = sum(&many.frame) / sum(&one.frame);
    let off = one
        .frame
        .xyz
        .iter()
        .zip(&many.frame.xyz)
        .filter(|(a, b)| (0..3).any(|c| (a[c] - b[c]).abs() > 1e-3 * a[c].abs().max(1e-4)))
        .count();
    let share = off as f64 / one.frame.xyz.len() as f64;
    assert!(
        (ratio - 1.0).abs() < 2e-3 && share < 0.02,
        "light in ratio {ratio}, {:.2}% of pixels differ",
        100.0 * share
    );
    assert!(
        (many.stats.rays as f64 / one.stats.rays as f64 - 1.0).abs() < 2e-3,
        "{} rays for {}",
        many.stats.rays,
        one.stats.rays
    );
    let close = |a: &[[f32; 3]], b: &[[f32; 3]]| {
        a.iter().zip(b).filter(|(a, b)| (0..3).any(|c| (a[c] - b[c]).abs() > 1e-2)).count()
    };
    assert!(
        close(&one.guides.normal, &many.guides.normal) < one.guides.normal.len() / 50,
        "normals differ"
    );
    assert!(
        close(&one.guides.albedo, &many.guides.albedo) < one.guides.albedo.len() / 50,
        "albedo differs"
    );
}

fn settings() -> Settings {
    Settings { width: 90, height: 60, samples: 16, light_paths: 4.0, ..Settings::default() }
}

#[test]
fn batches_match_single_paths() {
    agree(&world(false), settings());
}
#[test]
fn without_light_paths() {
    agree(&world(false), Settings { light_paths: 0.0, seed: 3, ..settings() });
}
#[test]
fn with_light_gathered_where_it_landed() {
    agree(&world(false), Settings { gather: true, seed: 6, ..settings() });
}
#[test]
fn with_a_lamp_that_has_no_vector_code() {
    agree(&world(true), Settings { gather: true, seed: 4, ..settings() });
}
#[test]
fn with_independent_samples() {
    agree(&world(false), Settings { stratified: false, seed: 5, filter: 0.5, ..settings() });
}

#[test]
fn batch_size_and_threads_leave_no_trace() {
    let (world, camera) = (world(false), camera());
    let take = |size, threads| {
        render(
            &world,
            &camera,
            &Settings { tracer: Some(Arc::new(stream::Stream { size })), threads, ..settings() },
        )
        .frame
        .xyz
    };
    let want = take(1024, 0);
    assert!(take(37, 1) == want && take(5000, 3) == want);
}
