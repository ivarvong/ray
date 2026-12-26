//! Ground without triangles, against answers known some other way.

use spectra::*;
use std::sync::Arc;
use trace::basic::*;
use trace::ground::*;
use trace::world::leave;
use trace::*;

struct Dice(Rng);
impl Dice {
    fn new(seed: u64) -> Dice {
        Dice(Rng::new(seed, 0, 0, 0))
    }
    fn within(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.0.f64()
    }
    fn way(&mut self) -> Vec3 {
        loop {
            let v = vec3(self.within(-1.0, 1.0), self.within(-1.0, 1.0), self.within(-1.0, 1.0));
            if v.dot(v) < 1.0 && v.dot(v) > 1e-3 {
                return v.normalized();
            }
        }
    }
}
fn ray(origin: Vec3, dir: Vec3) -> Ray {
    Ray { origin, dir, t_max: f64::INFINITY, time: 0.0 }
}

/// k·(u² + v²) + s·u, by the formula.
struct Bowl {
    k: f64,
    s: f64,
}
impl Height for Bowl {
    fn at(&self, u: f64, v: f64) -> [f64; 3] {
        [self.k * (u * u + v * v) + self.s * u, 2.0 * self.k * u + self.s, 2.0 * self.k * v]
    }
    fn over(&self, r: Spot, _: &dyn Fn(&Over, [f64; 2]) -> bool) -> Over {
        let [h, du, dv] = self.at(r.u, r.v);
        let k = self.k.abs();
        Over {
            h,
            s: [du, dv],
            err: k * (r.a * r.a + r.b * r.b),
            tilt: [2.0 * k * r.a, 2.0 * k * r.b],
        }
    }
}

const DETAIL: Detail = Detail { least: 0.004, near: [3.0, -5.0, 1.6], fades: 0.002 };
fn hills(n: usize, step: f64, size: f64, tall: f64, base: f64, at: [f64; 2]) -> Vec<f32> {
    let (u, v) =
        (|i: usize| at[0] + (i % n) as f64 * step, |i: usize| at[1] + (i / n) as f64 * step);
    (0..n * n)
        .map(|i| {
            (base
                + tall
                    * ((u(i) / size).sin() * (v(i) / size * 1.3 + 0.4).cos()
                        + 0.3 * (u(i) / size * 3.1 + v(i) / size * 2.2).sin())) as f32
        })
        .collect()
}
/// A map of 256 m, a finer one of 32 m in it that differs, bumps and craters.
fn country(base: f64, detail: Detail) -> Ground {
    let maps = vec![
        Map::new([-128.0, -128.0], 4.0, 65, 65, hills(65, 4.0, 20.0, 6.0, base, [-128.0, -128.0]))
            .unwrap(),
        Map::new([-16.0, -16.0], 0.5, 65, 65, hills(65, 0.5, 9.0, 2.0, base + 1.0, [-16.0, -16.0]))
            .unwrap()
            .rim(4.0),
    ];
    Ground::new(
        maps,
        Some(Rough { size: 4.0, height: 0.15, keeps: 0.45 }),
        Some(Craters { size: 6.0, crowded: 0.5 }),
        detail,
        7,
    )
    .unwrap()
}
fn piece(g: impl Height + 'static, half: f64, radius: Option<f64>) -> Relief {
    Relief::new(Arc::new(g), [-half, -half], [half, half], radius).unwrap()
}

#[test]
fn level_ground_is_a_plane() {
    let g = piece(Ground::new(vec![], None, None, DETAIL, 0).unwrap(), 50.0, None);
    let quad =
        Quad::new(vec3(-50.0, -50.0, 0.0), vec3(100.0, 0.0, 0.0), vec3(0.0, 100.0, 0.0)).unwrap();
    let mut d = Dice::new(1);
    let mut hits = 0;
    for _ in 0..100_000 {
        let r =
            ray(vec3(d.within(-60.0, 60.0), d.within(-60.0, 60.0), d.within(-3.0, 30.0)), d.way());
        match (g.hit(&r), quad.hit(&r)) {
            (Some(a), Some(b)) => {
                hits += 1;
                assert!((a.t - b.t).abs() < 1e-14 * (1.0 + b.t) * 4.0, "{} {}", a.t, b.t);
                assert!((a.p - b.p).length() < 1e-12);
                assert_eq!(a.ng, vec3(0.0, 0.0, 1.0));
            }
            (a, b) => assert_eq!(a.is_some(), b.is_some()),
        }
    }
    assert!(hits > 20_000);
}

#[test]
fn level_ground_on_a_ball_is_the_ball() {
    for radius in [3.0, 1_737_400.0] {
        let half = if radius < 10.0 { 2.0 } else { 50_000.0 };
        let g = piece(Ground::new(vec![], None, None, DETAIL, 0).unwrap(), half, Some(radius));
        let ball = Sphere { center: vec3(0.0, 0.0, -radius), radius };
        let mut d = Dice::new(2);
        let (mut hits, mut worst) = (0, 0.0f64);
        for _ in 0..50_000 {
            let mut o = g.point(d.within(-half, half), d.within(-half, half));
            o.z += d.within(0.001, 1.0) * half;
            let r = ray(o, d.way());
            let Some(b) = ball.hit(&r) else {
                assert!(g.hit(&r).is_none());
                continue;
            };
            // Only a piece of the ball is there.
            let k = radius / (b.p.z + radius);
            if b.p.z + radius <= 0.0
                || (b.p.x * k).abs().max((b.p.y * k).abs()) > half * (1.0 - 1e-9)
            {
                continue;
            }
            let a = g.hit(&r).expect("the ground is there");
            hits += 1;
            // Grazing, a hair of height is a long way along the ray.
            worst = worst.max((a.t - b.t).abs() * r.dir.dot(b.ng).abs() / radius);
            assert!((a.ng - b.ng).length() < 1e-9);
        }
        println!("radius {radius}: {hits} hits, {worst:e} of the radius off");
        assert!(hits > 5_000 && worst < 1e-14);
    }
}

#[test]
fn a_bowl_is_hit_where_the_formula_says() {
    for (k, s) in [(0.2, 0.0), (-0.07, 0.3), (0.0, 0.5), (1e-5, 0.0)] {
        let half = 10.0;
        let g = piece(Bowl { k, s }, half, None);
        let mut d = Dice::new(3);
        let mut hits = 0;
        for _ in 0..100_000 {
            let r =
                ray(vec3(d.within(-9.0, 9.0), d.within(-9.0, 9.0), d.within(-5.0, 25.0)), d.way());
            let (o, w) = (r.origin, r.dir);
            // z − k(x² + y²) − s·x = 0 along the ray.
            let (a, b, c) = (
                -k * (w.x * w.x + w.y * w.y),
                w.z - 2.0 * k * (o.x * w.x + o.y * w.y) - s * w.x,
                o.z - k * (o.x * o.x + o.y * o.y) - s * o.x,
            );
            let disc = b * b - 4.0 * a * c;
            let mut want = None;
            if disc >= 0.0 {
                let q = -0.5 * (b + disc.sqrt().copysign(b));
                let mut t = [q / a, c / q];
                t.sort_by(f64::total_cmp);
                want = t.into_iter().find(|t| {
                    let p = r.at(*t);
                    *t > 0.0 && t.is_finite() && p.x.abs() <= half && p.y.abs() <= half
                });
            }
            let got = g.hit(&r).map(|h| h.t);
            // Two roots all but in one: either answer is right.
            if disc.abs() < 1e-9 {
                continue;
            }
            match (got, want) {
                (Some(a), Some(b)) => {
                    hits += 1;
                    assert!((a - b).abs() * disc.sqrt() < 1e-11 * (1.0 + b), "{a} {b}");
                }
                (a, b) => assert!(
                    a.is_none() && b.is_none(),
                    "k {k}, s {s}: got {a:?}, want {b:?}, {r:?}"
                ),
            }
            assert_eq!(g.occludes(&r), got.is_some());
        }
        assert!(hits > 10_000);
    }
}

#[test]
fn a_map_runs_through_its_points_and_its_slope_is_its_own() {
    let h = hills(65, 4.0, 20.0, 6.0, -2600.0, [-128.0, -128.0]);
    let g = Ground::new(
        vec![Map::new([-128.0, -128.0], 4.0, 65, 65, h.clone()).unwrap()],
        None,
        None,
        DETAIL,
        0,
    )
    .unwrap();
    for (i, h) in h.iter().enumerate() {
        let got = g.at(-128.0 + (i % 65) as f64 * 4.0, -128.0 + (i / 65) as f64 * 4.0)[0];
        assert!((got - *h as f64).abs() < 1e-3, "{got} {h}");
    }
    for g in [
        g,
        country(0.0, DETAIL).with_rings(64, 200.0),
        country(0.0, DETAIL),
        country(0.0, Detail { fades: 0.05, ..DETAIL }),
    ] {
        let mut d = Dice::new(4);
        for _ in 0..100_000 {
            let (u, v, e) = (d.within(-127.0, 127.0), d.within(-127.0, 127.0), 1e-6);
            let [_, du, dv] = g.at(u, v);
            let slope = [
                (g.at(u + e, v)[0] - g.at(u - e, v)[0]) / (2.0 * e),
                (g.at(u, v + e)[0] - g.at(u, v - e)[0]) / (2.0 * e),
            ];
            assert!(
                (du - slope[0]).abs().max((dv - slope[1]).abs()) < 2e-3,
                "at {u}, {v}: {du}, {dv} against {slope:?}"
            );
        }
    }
}

/// What is said of a box holds at every point of it.
#[test]
fn limits_are_true() {
    let near = Detail { fades: 0.05, ..DETAIL };
    let only = |rough, craters, detail| Ground::new(vec![], rough, craters, detail, 3).unwrap();
    let (bumps, craters) = (
        Some(Rough { size: 8.0, height: 0.5, keeps: 0.6 }),
        Some(Craters { size: 8.0, crowded: 1.0 }),
    );
    let grounds = [
        country(-2600.0, DETAIL),
        country(3.0, near).with_rings(64, 100.0),
        only(bumps, craters, DETAIL).with_rings(48, 1e3),
        country(5.0, near),
        only(bumps, None, DETAIL),
        only(None, craters, DETAIL),
        only(bumps, craters, near),
        only(None, None, near),
    ];
    let mut d = Dice::new(5);
    for (k, g) in grounds.iter().enumerate() {
        let mut tight = [0.0f64; 3];
        for _ in 0..30_000 {
            let size = 10f64.powf(d.within(-4.0, 2.0));
            let r = Spot {
                u: d.within(-30.0, 30.0),
                v: d.within(-30.0, 30.0),
                a: size * d.0.f64(),
                b: size * d.0.f64(),
            };
            let enough = if d.0.f64() < 0.5 { 0.0 } else { size * 0.1 * d.0.f64() };
            let o = g.over(r, &|_, rest| rest[0] < enough);
            for i in 0..12 {
                // Corners too.
                let (x, y) = if i < 4 {
                    ([-1.0, 1.0][i & 1], [-1.0, 1.0][i >> 1])
                } else {
                    (d.within(-1.0, 1.0), d.within(-1.0, 1.0))
                };
                let (x, y) = (x * r.a, y * r.b);
                let [h, du, dv] = g.at(r.u + x, r.v + y);
                let off = (h - o.h - o.s[0] * x - o.s[1] * y).abs();
                let round = 1e-11 * (1.0 + h.abs());
                assert!(
                    off <= o.err * (1.0 + 1e-9) + round,
                    "ground {k}: {off} of {} in {r:?}",
                    o.err
                );
                assert!(
                    (du - o.s[0]).abs() <= o.tilt[0] * (1.0 + 1e-9) + round
                        && (dv - o.s[1]).abs() <= o.tilt[1] * (1.0 + 1e-9) + round,
                    "ground {k}: slope {du}, {dv}, {o:?} in {r:?}"
                );
                if enough == 0.0 && o.err > 0.0 {
                    tight[if size < 0.1 {
                        0
                    } else if size < 4.0 {
                        1
                    } else {
                        2
                    }] = tight[if size < 0.1 {
                        0
                    } else if size < 4.0 {
                        1
                    } else {
                        2
                    }]
                    .max(off / o.err);
                }
            }
        }
        println!("ground {k}: up to {tight:.2?} of the limit in small, middling and large boxes");
    }
}

/// The first change of side, by steps so small that little can hide between them.
fn plod(g: &Ground, half: f64, r: &Ray, far: f64, step: f64) -> Option<(f64, f64)> {
    let gap = |t: f64| {
        let p = r.at(t);
        (p.x.abs() <= half && p.y.abs() <= half).then(|| p.z - g.at(p.x, p.y)[0])
    };
    let mut last: Option<f64> = None;
    for i in 0..(far / step) as usize {
        let t = i as f64 * step;
        let now = gap(t);
        if let (Some(a), Some(b)) = (last, now) {
            if (a >= 0.0) != (b >= 0.0) {
                return Some((t - step, t));
            }
        }
        last = now;
    }
    None
}

#[test]
fn rough_ground_is_hit_where_small_steps_find_it() {
    for (detail, rings) in [(DETAIL, 0), (Detail { fades: 0.05, ..DETAIL }, 0), (DETAIL, 100)] {
        let make = || {
            if rings == 0 {
                country(0.0, detail)
            } else {
                country(0.0, detail).with_rings(rings, 200.0)
            }
        };
        let (g, plain) = (piece(make(), 100.0, None), make());
        let mut d = Dice::new(6);
        let (mut hits, mut hidden) = (0, 0);
        for i in 0..4000 {
            let (u, v) = (d.within(-40.0, 40.0), d.within(-40.0, 40.0));
            let mut w = d.way();
            // Half of them graze.
            if i % 2 == 0 {
                w.z *= 0.05;
                w = w.normalized();
            }
            let r = ray(vec3(u, v, plain.at(u, v)[0] + 10f64.powf(d.within(-3.0, 1.0))), w);
            let got = g.hit(&r);
            assert_eq!(got.is_some(), g.occludes(&r));
            let step = 0.002;
            match (got.filter(|h| h.t < 20.0), plod(&plain, 100.0, &r, 20.0, step)) {
                (Some(h), Some((a, b))) if h.t > a - 1e-9 && h.t < b + 1e-9 => hits += 1,
                (None, None) => {}
                // Steps jump over a corner that sticks out by less than one of them: it must be there.
                (Some(h), later) => {
                    assert!(later.is_none_or(|l| h.t < l.0), "late: {} after {later:?}", h.t);
                    let p = |t: f64| {
                        let p = r.at(t);
                        (p.z - plain.at(p.x, p.y)[0]) >= 0.0
                    };
                    let near = 1e-7 * (1.0 + h.t);
                    assert!(
                        p(h.t - near) != p(h.t + near) || p(h.t - near) == p(h.t + step),
                        "no change of side at {}",
                        h.t
                    );
                    hidden += 1;
                }
                (None, Some(b)) => panic!("missed one at {b:?}: {r:?}"),
            }
        }
        println!("{hits} hits as small steps have them, {hidden} between two of those steps");
        assert!(hits > 1500 && hidden < 40);
    }
}

/// From above to below there is always a hit, wherever and however flat; one
/// that leaves the ground does not meet it where it stands.
#[test]
fn nothing_leaks() {
    for (radius, base, rings) in [
        (None, 0.0, 0),
        (Some(1_737_400.0), -2600.0, 0),
        (None, 9000.0, 0),
        (Some(1_737_400.0), -2600.0, 100),
    ] {
        let half = 127.0;
        let g = country(base, DETAIL);
        let g = piece(if rings == 0 { g } else { g.with_rings(rings, 200.0) }, half, radius);
        let mut d = Dice::new(8);
        let (mut again, mut close) = (0, 0);
        for i in 0..30_000 {
            // Some right on lines of the maps, where pieces would join if there were any.
            let snap = |x: f64| if i % 3 == 0 { (x / 4.0).round() * 4.0 } else { x };
            let (u, v) = (snap(d.within(-120.0, 120.0)), snap(d.within(-120.0, 120.0)));
            let below = g.point(u, v) - vec3(0.0, 0.0, 10f64.powf(d.within(-5.0, 0.0)));
            let mut from = g.point(
                (u + d.within(-1.0, 1.0) * 60.0).clamp(-half, half),
                (v + d.within(-1.0, 1.0) * 60.0).clamp(-half, half),
            );
            from.z += 10f64.powf(d.within(-3.0, 1.5));
            let way = below - from;
            let r = Ray { t_max: way.length(), ..ray(from, way.normalized()) };
            let h = g.hit(&r).unwrap_or_else(|| panic!("a ray got through at {u}, {v}: {r:?}"));
            assert!(g.occludes(&r) && h.ng.z > 0.0 && (h.ng.length() - 1.0).abs() < 1e-12);
            let o = d.way();
            let o = if o.dot(h.ng) < 0.0 { -o } else { o };
            let on = leave(&h, o, 0.0);
            if let Some(b) = g.hit(&on) {
                again += 1;
                // Only a ray along the ground can be back this soon.
                if b.t < 1e-5 {
                    close += 1;
                    assert!(
                        o.dot(h.ng) < 1e-2,
                        "left at {} from the ground, back after {}",
                        o.dot(h.ng),
                        b.t
                    );
                }
            }
            // Down into it from the other side of the step is a miss of this very spot, too.
            let under = g.hit(&leave(&h, -o, 0.0));
            assert!(under.is_none_or(|b| b.t > 1e-9));
        }
        println!("radius {radius:?}: {again} of 30000 met the ground again, {close} at once");
    }
}

/// `n` by `n` points of the ground as triangles.
fn triangles(g: &Relief, half: f64, n: usize) -> Mesh {
    let at = |i: usize| -half + 2.0 * half * i as f64 / (n - 1) as f64;
    let mut m = MeshData {
        positions: (0..n * n).map(|k| g.point(at(k % n), at(k / n))).collect(),
        ..MeshData::default()
    };
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let k = (j * n + i) as u32;
            let n = n as u32;
            m.triangles.extend([[k, k + 1, k + n + 1], [k, k + n + 1, k + n]]);
        }
    }
    Mesh::new(m).unwrap()
}

#[test]
fn many_triangles_come_to_the_same() {
    // Nothing smaller than 1/8 m, so that triangles of 1 cm can follow it.
    let ground = || {
        Ground::new(
            vec![Map::new(
                [-16.0, -16.0],
                0.5,
                65,
                65,
                hills(65, 0.5, 2.0, 0.4, 0.0, [-16.0, -16.0]),
            )
            .unwrap()],
            Some(Rough { size: 0.5, height: 0.03, keeps: 0.5 }),
            Some(Craters { size: 1.0, crowded: 0.6 }),
            Detail { least: 0.125, near: [0.0; 3], fades: 0.0 },
            1,
        )
        .unwrap()
    };
    for radius in [None, Some(20.0)] {
        let (g, half) = (piece(ground(), 5.0, radius), 5.0);
        let m = triangles(&g, half, 1001);
        let mut d = Dice::new(9);
        let (mut hits, mut odd, mut worst) = (0, 0, 0.0f64);
        for _ in 0..100_000 {
            let mut from = g.point(d.within(-5.0, 5.0), d.within(-5.0, 5.0));
            from.z += d.within(0.01, 4.0);
            let r = ray(from, d.way());
            match (g.hit(&r), m.hit(&r)) {
                (Some(a), Some(b)) => {
                    hits += 1;
                    // How far apart the two surfaces are there, not the hits.
                    let off = (a.t - b.t).abs() * r.dir.dot(a.ng).abs();
                    if off > 1e-3 {
                        odd += 1;
                    } else {
                        worst = worst.max(off);
                    }
                }
                (None, None) => {}
                _ => odd += 1,
            }
        }
        println!("radius {radius:?}: {hits} hits within {worst:.1e} m, {odd} past an edge that only one of them met");
        assert!(hits > 20_000 && odd < 60);
    }
}

/// One matte country under an even sky, as ground and as triangles.
#[test]
fn it_is_lit_as_triangles_are() {
    let ground = Ground::new(
        vec![Map::new([-16.0, -16.0], 0.5, 65, 65, hills(65, 0.5, 2.0, 0.8, 0.0, [-16.0, -16.0]))
            .unwrap()],
        None,
        Some(Craters { size: 2.0, crowded: 1.0 }),
        Detail { least: 0.25, near: [0.0; 3], fades: 0.0 },
        1,
    )
    .unwrap();
    let g = piece(ground, 5.0, None);
    let m = triangles(&g, 5.0, 801);
    let camera =
        Pinhole::look_at(vec3(0.0, -9.0, 5.0), vec3(0.0, 0.0, 0.0), vec3(0.0, 0.0, 1.0), 25.0, 1.0);
    let s = Settings {
        width: 32,
        height: 32,
        samples: 256,
        max_depth: 64,
        threads: 2,
        ..Settings::default()
    };
    let light = |shape: Arc<dyn Shape>, albedo: f64| {
        let w = World::new(
            vec![Object { shape, material: Arc::new(Matte(Arc::new(albedo))) }],
            Arc::new(EvenSky(Arc::new(1.0))),
        );
        render(&w, &camera, &s).frame
    };
    // Matte white gives back all it gets.
    let white = light(Arc::new(g.clone()), 1.0);
    let mean = |f: &Frame| f.xyz.iter().map(|c| c[1] as f64).sum::<f64>() / f.xyz.len() as f64;
    let noise =
        |f: &Frame| f.variance_y.iter().map(|v| *v as f64).sum::<f64>().sqrt() / f.xyz.len() as f64;
    println!("white: {} ± {}", mean(&white), noise(&white));
    assert!((mean(&white) - 1.0).abs() < 4.0 * noise(&white) + 1e-3);
    let (a, b) = (light(Arc::new(g), 0.6), light(Arc::new(m), 0.6));
    let (x, y, e) = (mean(&a), mean(&b), noise(&a).hypot(noise(&b)));
    println!("grey: {x} as ground, {y} as triangles, ± {e}");
    assert!(x < 1.0 && (x - y).abs() < 4.0 * e && e < 0.004 * y);
}
