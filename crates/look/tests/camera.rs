//! Lens and shutter against geometric optics.
use look::camera::{tripod, Body, Iris, Optics, Shutter, Viewpoint};
use look::lens::{Elements, DOUBLE_GAUSS};
use spectra::{vec3, Camera, Rng, Vec3, Wavelengths};
use std::f64::consts::PI;
use std::sync::Arc;

fn body(optics: Optics) -> Body {
    // Looking down +y from the origin: x is right, z is up.
    let v = Viewpoint::look_at(vec3(0.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0));
    Body::full_frame(tripod(v), 1.5, Shutter::FROZEN, optics)
}
fn thin(focus: f64, iris: Iris) -> Body {
    body(Optics::Thin { focal: 0.05, f_stop: 2.0, focus, iris })
}
fn gauss(f_stop: f64, focus: f64) -> Body {
    body(Optics::Elements(Arc::new(
        Elements::new(&DOUBLE_GAUSS, 0.05, f_stop, focus, Iris::ROUND, 0.022).unwrap(),
    )))
}

/// Where rays from one film point cross the plane y = `at`, and mean weight.
fn cross(b: &Body, film: [f64; 2], at: f64) -> (Vec<Vec3>, f64) {
    let l = Wavelengths::sample(0.5);
    const N: u32 = 20_000;
    let mut sum = 0.0;
    let points = (0..N)
        .filter_map(|s| b.ray(film, &l, &mut Rng::stratified(1, 0, 0, s)))
        .map(|(r, w)| {
            sum += w;
            r.at((at - r.origin.y) / r.dir.y)
        })
        .collect();
    (points, sum / N as f64)
}
fn mean(p: &[Vec3]) -> Vec3 {
    p.iter().fold(vec3(0.0, 0.0, 0.0), |a, &b| a + b) / p.len() as f64
}
fn spread(p: &[Vec3]) -> f64 {
    let c = mean(p);
    p.iter().map(|&q| (q - c).length()).fold(0.0, f64::max)
}

#[test]
fn thin_lens_is_sharp_where_focused_and_blurs_by_the_book() {
    for iris in [Iris::ROUND, Iris::new(6, 0.0, 0.2)] {
        let b = thin(2.0, iris);
        let film = [0.8, 0.3];
        let (p, _) = cross(&b, film, 2.0);
        assert!(spread(&p) < 1e-9);
        // Film position over image distance is object position over distance.
        let back = 1.0 / (1.0 / 0.05 - 1.0 / 2.0);
        assert!(
            (mean(&p) - vec3(0.3 * 0.036 / back * 2.0, 2.0, 0.2 * 0.024 / back * 2.0)).length()
                < 1e-9
        );
    }
    // At twice the focus distance the disc is as wide as the aperture.
    let (p, _) = cross(&thin(2.0, Iris::ROUND), [0.5, 0.5], 4.0);
    assert!((spread(&p) - 0.0125).abs() < 1e-4, "{}", spread(&p));
}

#[test]
fn light_reaching_the_film_matches_the_f_number() {
    // f/2 is wide enough that cos⁴ over the pupil matters: the exact axial
    // irradiance is πL·sin²θ, and 4N²·sin²θ = 1/(1 + 1/(4N²)) at infinity.
    let exact = 1.0 / (1.0 + 1.0 / 16.0);
    for iris in [Iris::ROUND, Iris::new(5, 0.3, 0.0)] {
        let (_, w) = cross(&thin(f64::INFINITY, iris), [0.5, 0.5], 1.0);
        assert!((w - exact).abs() < 0.004, "{w} vs {exact}");
    }
    let (_, corner) = cross(&thin(f64::INFINITY, Iris::ROUND), [1.0, 0.5], 1.0);
    let cos4 = (0.05f64 / 0.05f64.hypot(0.018)).powi(4);
    assert!((corner / exact - cos4).abs() < 0.03, "{corner} {cos4}");
}

#[test]
fn real_lens_focuses_exposes_and_vignettes() {
    // Focus is measured from the film; the front glass, 69.5 mm nearer, is the
    // origin here. Stopped down, so spherical aberration does not move it.
    let small = gauss(16.0, 2.0);
    let sharp = |y: f64| spread(&cross(&small, [0.5, 0.5], y).0);
    let best = (0..60)
        .map(|i| 1.86 + 0.0025 * i as f64)
        .min_by(|&a, &c| sharp(a).total_cmp(&sharp(c)))
        .unwrap();
    assert!((best - 1.9305).abs() < 0.008, "sharp at {best}");
    let b = gauss(4.0, 2.0);
    let (p, w) = cross(&b, [0.5, 0.5], best);
    assert!(spread(&p) < 0.003 && mean(&p).x.abs() < 1e-4, "{} {:?}", spread(&p), mean(&p));
    assert!((0.88..1.01).contains(&w), "axial weight {w}");
    // Same picture as an ideal lens, to within its distortion.
    let film = [0.75, 0.35];
    let (real, ideal) =
        (mean(&cross(&b, film, 50.0).0), mean(&cross(&thin(2.0, Iris::ROUND), film, 50.0).0));
    assert!(
        (real.x / ideal.x - 1.0).abs() < 0.03 && (real.z / ideal.z - 1.0).abs() < 0.03,
        "{real:?} {ideal:?}"
    );
    // Wide open, glass edges cut the corner by more than cos⁴; stopped down they do not.
    let fall = |b: &Body| cross(b, [0.02, 0.05], 1.0).1 / cross(b, [0.5, 0.5], 1.0).1;
    let cos4 = (0.05f64 / 0.05f64.hypot(0.0204)).powi(4);
    assert!(fall(&gauss(2.0, 1e6)) < 0.8 * cos4, "open {}", fall(&gauss(2.0, 1e6)));
    assert!(fall(&gauss(8.0, 1e6)) > 0.85 * cos4, "closed {}", fall(&gauss(8.0, 1e6)));
}

#[test]
fn shutter_and_iris_have_the_stated_shape() {
    let s = Shutter { open: 1.0, duration: 0.5, ramp: 0.25 };
    let n = 100_000;
    let mut bins = [0.0; 10];
    for i in 0..n {
        bins[(((s.time((i as f64 + 0.5) / n as f64) - 1.0) / 0.5) * 10.0) as usize] +=
            10.0 / n as f64
    }
    // Trapezoid of height 1/0.75: centre bins full, first bin's mean 0.2 of it.
    assert!((bins[5] - 1.0 / 0.75).abs() < 1e-3 && (bins[0] - 0.2 / 0.75).abs() < 1e-3, "{bins:?}");
    assert_eq!(
        Shutter::angle(24, 24.0, 180.0),
        Shutter { open: 1.0, duration: 1.0 / 48.0, ramp: 0.0 }
    );

    let iris = Iris::new(5, 0.0, 0.0);
    let (mut w, mut wx, mut wr) = (0.0, 0.0, 0.0);
    for i in 0..200_000 {
        let (p, k) = iris.sample(Rng::new(0, 0, i, 0).pair());
        assert!(iris.passes([p[0] * 0.999, p[1] * 0.999]));
        w += k;
        wx += k * p[0];
        wr += k * (p[0] * p[0] + p[1] * p[1])
    }
    let n = 200_000.0;
    // Second moment of a regular pentagon with area π: (a²/3)(1 + tan²(π/5)/3)·3/2, a its inradius.
    let t = (PI / 5.0).tan();
    let a2 = PI / (5.0 * t);
    assert!((w / n - 1.0).abs() < 2e-3 && (wx / n).abs() < 5e-3);
    assert!(
        (wr / n - 0.5 * a2 * (1.0 + t * t / 3.0)).abs() < 5e-3,
        "{} {}",
        wr / n,
        0.5 * a2 * (1.0 + t * t / 3.0)
    );
}

#[test]
fn connecting_back_to_the_lens_undoes_a_ray() {
    let b = Body {
        shutter: Shutter { open: 0.0, duration: 1.0, ramp: 0.3 },
        ..thin(1.2, Iris::new(7, 0.4, 0.1))
    };
    let l = Wavelengths::sample(0.5);
    for s in 0..500 {
        let rng = Rng::new(3, 0, s, 0);
        let mut pick = Rng::new(4, 0, s, 0);
        let film = pick.pair();
        let (r, w) = b.ray(film, &l, &mut rng.clone()).unwrap();
        // The same lens point: skip the shutter's draw.
        let same = || {
            let mut g = rng.clone();
            g.f64();
            g
        };
        let see = |q: Vec3| b.connect(q, 0.5, &l, &mut same()).unwrap();
        let p = r.at(0.3 + 5.0 * pick.f64());
        let c = see(p);
        assert!(
            (c.film[0] - film[0]).abs() < 1e-9
                && (c.film[1] - film[1]).abs() < 1e-9
                && (c.lens - r.origin).length() < 1e-12
        );
        // Film area per steradian, by nudging the point across the ray.
        let u = r.dir.cross(vec3(0.0, 0.0, 1.0)).normalized();
        let v = r.dir.cross(u);
        let h = 1e-5 * (p - r.origin).length();
        let (a, e) = (see(p + u * h).film, see(p + v * h).film);
        let area = ((a[0] - film[0]) * (e[1] - film[1]) - (a[1] - film[1]) * (e[0] - film[0]))
            .abs()
            / 1e-10;
        let admitted = 1.0 / 0.7;
        assert!((c.weight / (w * area * admitted) - 1.0).abs() < 1e-3, "{} {}", c.weight, w * area);
    }
}
