//! Materials, lens and integrator as one: routes that light can take must add
//! up to the same picture whichever end they are traced from.
use look::camera::{tripod, Body, Iris, Optics, Shutter, Viewpoint};
use look::coat::Coated;
use look::color::Blackbody;
use look::lens::{Elements, DOUBLE_GAUSS};
use look::material::{Conductor, Dielectric, Diffuse};
use look::optics::{Index, Metal};
use spectra::*;
use std::sync::Arc;
use trace::basic::{EvenSky, Glow};
use trace::{render, Object, Plane, Quad, Settings, Sphere, World};

struct Dim(Blackbody, f64);
impl SpectralFn for Dim {
    fn at(&self, nm: f64) -> f64 {
        self.0.at(nm) * self.1
    }
}

fn world(m: Arc<dyn Material>) -> World {
    let up = vec3(0.0, 0.0, 1.0);
    let lamp = Quad::new(vec3(-0.25, 0.0, 0.5), vec3(0.0, 0.2, 0.0), vec3(0.2, 0.0, 0.1)).unwrap();
    World::new(
        vec![
            Object {
                shape: Arc::new(Plane { point: vec3(0.0, 0.0, 0.0), normal: up }),
                material: Arc::new(Diffuse::new(0.5)),
            },
            Object {
                shape: Arc::new(Sphere { center: vec3(0.0, 0.0, 0.05), radius: 0.05 }),
                material: m,
            },
            Object {
                shape: Arc::new(lamp),
                material: Arc::new(Glow {
                    radiance: Arc::new(Dim(Blackbody { kelvin: 4000.0 }, 1e-3)),
                    two_sided: true,
                }),
            },
        ],
        Arc::new(EvenSky(Arc::new(0.02))),
    )
}
fn view() -> Viewpoint {
    Viewpoint::look_at(vec3(0.1, -0.5, 0.3), vec3(0.03, 0.0, 0.02), vec3(0.0, 0.0, 1.0))
}
fn thin() -> Body {
    Body::full_frame(
        tripod(view()),
        1.0,
        Shutter::FROZEN,
        Optics::Thin { focal: 0.05, f_stop: 4.0, focus: 0.55, iris: Iris::new(6, 0.2, 0.0) },
    )
}
/// Mean XYZ over the frame, and the standard error of its Y.
fn mean(w: &World, c: &dyn Camera, light_paths: f64) -> ([f64; 3], f64) {
    let s = Settings {
        width: 48,
        height: 48,
        samples: 1200,
        light_paths,
        stratified: false,
        ..Settings::default()
    };
    let f = render(w, c, &s).frame;
    let n = f.xyz.len() as f64;
    let sum =
        f.xyz.iter().fold([0.0; 3], |a, p| std::array::from_fn(|k| a[k] + f64::from(p[k]) / n));
    (sum, f.variance_y.iter().map(|&v| f64::from(v)).sum::<f64>().sqrt() / n)
}

fn double_gauss() -> Body {
    let lens =
        Elements::new(&DOUBLE_GAUSS, 0.05, 4.0, 0.62, Iris::new(6, 0.2, 0.3), 0.026).unwrap();
    Body::full_frame(tripod(view()), 1.0, Shutter::FROZEN, Optics::Elements(Arc::new(lens)))
}

fn both_ends_agree(name: &str, m: Arc<dyn Material>) {
    both_ends_agree_through(name, m, &thin())
}
fn both_ends_agree_through(name: &str, m: Arc<dyn Material>, camera: &dyn Camera) {
    let w = world(m);
    let ((a, sa), (b, sb)) = (mean(&w, camera, 0.0), mean(&w, camera, 8.0));
    let sd = sa.hypot(sb);
    println!("{name}: camera only {:.5} ± {sa:.5}, with light paths {:.5} ± {sb:.5}", a[1], b[1]);
    for k in 0..3 {
        assert!(
            (a[k] - b[k]).abs() < 5.0 * sd * (a[k] / a[1]).max(1.0) + 0.002 * a[k],
            "{name} channel {k}: {a:?} {b:?} ± {sd}"
        )
    }
}
#[test]
fn clear_glass() {
    both_ends_agree("clear glass", Arc::new(Dielectric::polished(Index::N_SF11)))
}
#[test]
fn satin_glass() {
    both_ends_agree("satin glass", Arc::new(Dielectric::rough(Index::N_BK7, 0.12)))
}
#[test]
fn frosted_constant_glass() {
    both_ends_agree("frosted glass", Arc::new(Dielectric::rough(Index::Constant(1.5), 0.2)))
}
#[test]
fn satin_gold() {
    both_ends_agree("satin gold", Arc::new(Conductor::new(Metal::Gold, 0.12)))
}
#[test]
fn lacquered_copper() {
    both_ends_agree("lacquered copper", Arc::new(Coated::metal(1.5, 0.0, Metal::Copper, 0.2)))
}

#[test]
fn clear_glass_through_the_real_lens() {
    both_ends_agree_through(
        "clear glass, real lens",
        Arc::new(Dielectric::polished(Index::N_SF11)),
        &double_gauss(),
    )
}

/// Turned so the light under the ball falls near the frame's edge, wide open,
/// where rays reach the glass at a slant. `lens.rs` tests that part exactly.
#[test]
fn both_ends_agree_near_the_edge_of_the_frame() {
    let lens =
        Elements::new(&DOUBLE_GAUSS, 0.05, 2.0, 0.62, Iris::new(5, 0.0, 0.3), 0.026).unwrap();
    let aside =
        Viewpoint::look_at(vec3(0.1, -0.5, 0.3), vec3(0.18, 0.12, 0.02), vec3(0.0, 0.0, 1.0));
    let b = Body::full_frame(tripod(aside), 1.0, Shutter::FROZEN, Optics::Elements(Arc::new(lens)));
    both_ends_agree_through(
        "clear glass, edge of the frame",
        Arc::new(Dielectric::polished(Index::N_SF11)),
        &b,
    );
}

/// Colour fringes must come out the same when light is traced to the lens, and
/// must not change how much light arrives.
#[test]
fn a_lens_with_colour_fringes_agrees_from_both_ends() {
    let mut b = double_gauss();
    let Optics::Elements(e) = &b.optics else { unreachable!() };
    b.optics = Optics::Elements(Arc::new((**e).clone().chromatic()));
    assert!(b.disperses() && !double_gauss().disperses());
    both_ends_agree_through(
        "clear glass, fringing lens",
        Arc::new(Dielectric::polished(Index::N_SF11)),
        &b,
    );
    let w = world(Arc::new(Diffuse::new(0.3)));
    let ((plain, a), (fringed, c)) = (mean(&w, &double_gauss(), 0.0), mean(&w, &b, 0.0));
    for k in 0..3 {
        assert!(
            (plain[k] - fringed[k]).abs() < 5.0 * a.hypot(c) * 2.0 + 0.003 * plain[k],
            "{plain:?} {fringed:?}"
        )
    }
}

#[test]
fn the_real_lens_takes_the_same_picture() {
    let w = world(Arc::new(Diffuse::new(0.3)));
    // Same viewpoint for the entrance pupil is not the front glass, so compare
    // exposure of a wide flat field, not framing.
    let real = double_gauss();
    let ((a, _), (b, _)) = (mean(&w, &thin(), 0.0), mean(&w, &real, 0.0));
    println!("ideal {:.5} real {:.5}", a[1], b[1]);
    assert!((b[1] / a[1] - 1.0).abs() < 0.1, "{a:?} {b:?}");
}
