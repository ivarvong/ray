//! Roughness from a pattern: at each place the same surface as one that is as
//! rough all over.
use look::{
    coat::{self, Coated},
    material::{Conductor, Diffuse},
    optics::Metal,
    paint::{Eye, Place},
    worn,
    worn::{Amount, Rub, Stuff, Worn},
};
use spectra::*;
use std::sync::Arc;

struct By(fn(&Place) -> f64);
impl Amount for By {
    fn amount(&self, at: &Place) -> f64 {
        (self.0)(at)
    }
}

fn hit(x: f64) -> Hit {
    let n = vec3(0.0, 0.0, 1.0);
    Hit { t: 1.0, p: vec3(x, 0.0, 0.0), ng: n, ns: n, uv: [0.0; 2], time: 0.0 }
}
fn dir(mu: f64, phi: f64) -> Vec3 {
    let s = (1.0 - mu * mu).sqrt();
    vec3(s * phi.cos(), s * phi.sin(), mu)
}
fn made(body: Stuff, amount: fn(&Place) -> f64) -> Worn {
    Worn {
        rub: Rub { amount: Arc::new(By(amount)), eye: Eye::SHARP, own: None },
        body: Arc::new(body),
        paint: None,
        focuses: false,
    }
}

/// What it gives back of light from `mu`, over a fixed set of points.
fn albedo(m: &dyn Material, at: &Hit, mu: f64, l: &Wavelengths) -> Spectrum {
    const N: u32 = 40_000;
    let sum = (0..N).fold(Spectrum::ZERO, |s, k| {
        s + m
            .sample(at, dir(mu, 0.3), l, &mut Rng::new(5, 1, 0, k))
            .map_or(Spectrum::ZERO, |s| s.weight)
    });
    sum * (1.0 / N as f64)
}

#[test]
fn a_place_is_as_a_surface_that_is_as_rough_all_over() {
    let l = Wavelengths::sample(0.37);
    let started = std::time::Instant::now();
    let gold = made(Stuff::metal(Metal::Gold.constants()), |p| p.p.x);
    let metal = started.elapsed();
    let varnish = made(
        Stuff::Coat {
            index: 1.5,
            losses: worn::coats(1.5),
            base: coat::Base::Matte(Diffuse::new(0.6)),
        },
        |p| p.p.x,
    );
    println!("metal {metal:?}, varnish {:?}", started.elapsed() - metal);
    let (mut worst, mut light) = (0f64, 0f64);
    for alpha in [0.0011, 0.004, 0.013, 0.05, 0.12, 0.2, 0.33, 0.47, 0.71, 0.93, 1.0] {
        let even: [(&Worn, Box<dyn Material>); 2] = [
            (&gold, Box::new(Conductor::new(Metal::Gold, alpha))),
            (&varnish, Box::new(Coated::matte(1.5, alpha, 0.6))),
        ];
        for (m, even) in &even {
            let at = hit(alpha);
            for (a, b) in [
                ((0.9, 0.0), (0.88, 3.2)),
                ((0.4, 0.0), (0.45, 3.0)),
                ((0.15, 1.0), (0.7, 2.0)),
                ((0.08, 0.0), (0.09, 3.1)),
            ] {
                let (o, i) = (dir(a.0, a.1), dir(b.0, b.1));
                let ((f, p), (g, q)) = (m.eval(&at, o, i, &l), even.eval(&at, o, i, &l));
                // Each walk under a varnish ends by chance, so what a loss changes there shows in the mean, below.
                if std::ptr::eq(*m, &gold) {
                    for k in 0..N_LAMBDA {
                        let d = (f[k] - g[k]).abs() / (g[k] + 0.05);
                        assert!(d < 0.02, "{alpha}: {} {}", f[k], g[k]);
                        worst = worst.max(d);
                    }
                }
                assert!((p - q).abs() < 0.02 * (q + 0.05), "{alpha}: {p} {q}");
            }
            for mu in [0.95, 0.5, 0.15, 0.04] {
                let (a, b) = (albedo(*m, &at, mu, &l), albedo(&**even, &at, mu, &l));
                for k in 0..N_LAMBDA {
                    let d = (a[k] - b[k]).abs();
                    assert!(d < 1.2e-3, "{alpha} at {mu}: {} {}", a[k], b[k]);
                    light = light.max(d);
                }
            }
        }
    }
    println!("farthest apart: {worst:.5} in one direction, {light:.5} of the light in all");
}

/// Numbers that are none, or out of range, still give a surface.
#[test]
fn nonsense_is_kept_in_bounds() {
    for (amount, alpha) in [
        ((|_| f64::NAN) as fn(&Place) -> f64, 1e-3),
        (|_| -3.0, 1e-3),
        (|_| f64::INFINITY, 1.0),
        (|_| 7.0, 1.0),
    ] {
        assert_eq!(made(Stuff::metal(Metal::Silver.constants()), amount).alpha(&hit(0.0)), alpha);
    }
}
