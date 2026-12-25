//! `look`'s materials inside `trace`'s integrator.

use look::{material::Dielectric, optics::Index};
use spectra::*;
use std::sync::Arc;
use trace::basic::{ClearGlass, EvenSky, Pinhole};
use trace::*;

/// Near the rim light bounces many times inside. Choosing each bounce by all
/// four wavelengths when only one is left once made blue noise grow without
/// bound; the two glasses must now be equally quiet, and both keep all light.
#[test]
fn dispersive_glass_is_as_quiet_as_the_plain_one_near_the_rim() {
    let see = |glass: Arc<dyn Material>| {
        let ball = Object {
            shape: Arc::new(Sphere { center: vec3(0.0, 0.0, 0.0), radius: 1.0 }),
            material: glass,
        };
        let w = World::new(vec![ball], Arc::new(EvenSky(Arc::new(1.0))));
        let cam = Pinhole::look_at(
            vec3(0.985, 0.0, 5.0),
            vec3(0.985, 0.0, 0.0),
            vec3(0.0, 1.0, 0.0),
            0.01,
            1.0,
        );
        // Blue alone, so that the variance reported is that of Z.
        struct Blue;
        impl Sensor for Blue {
            fn response(&self, nm: f64) -> [f64; 3] {
                [spectra::cie::xyz(nm)[2] / spectra::cie::Y_INTEGRAL; 3]
            }
        }
        let s = Settings {
            width: 1,
            height: 1,
            samples: 200_000,
            stratified: false,
            max_depth: 200,
            sensor: Arc::new(Blue),
            ..Settings::default()
        };
        let f = render(&w, &cam, &s).frame;
        (f.xyz[0][1] as f64, f.variance_y[0] as f64)
    };
    let index = Index::N_SF11;
    let ((a, va), (b, vb)) = (
        see(Arc::new(Dielectric::polished(index.clone()))),
        see(Arc::new(ClearGlass { ior: Arc::new(index) })),
    );
    println!("look {a} ± {}, plain {b} ± {}", va.sqrt(), vb.sqrt());
    for (y, v) in [(a, va), (b, vb)] {
        assert!((y - 1.0).abs() < 5.0 * v.sqrt() + 1e-3, "{y} ± {}", v.sqrt());
    }
    assert!(va < 1.5 * vb, "variance {va} against {vb}");
}
