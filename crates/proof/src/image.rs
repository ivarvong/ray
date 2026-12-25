//! Whole-image checks: scenes whose exact radiance is known on paper, and a
//! busy scene against the brute-force oracle.
use crate::{refs::*, report::Check, stats::*};
use spectra::*;

const O: Vec3 = vec3(0.0, 0.0, 0.0);
fn ball(c: Vec3, r: f64) -> Prim {
    Prim::Ball { c, r, v: O }
}
/// So narrow that the exact answer at the centre holds over the whole view.
fn view(things: Vec<(Prim, Mat)>, sky: f64, eye: Vec3, at: Vec3) -> Scene {
    Scene { things, sky, eye, at, tan_half: 1e-7 }
}

/// (name, scene, exact radiance everywhere in view, samples per pixel).
pub fn exact() -> Vec<(&'static str, Scene, f64, u32)> {
    let eye = vec3(0.0, 0.0, 4.0);
    let light = |x: f64| {
        view(
            vec![
                (Prim::Floor { y: 0.0, half: 50.0 }, Mat::Lambert(0.5)),
                (ball(vec3(0.0, 2.0, 0.0), 0.5), Mat::Glow { e: 1.0, rho: 0.0, inward: false }),
            ],
            0.0,
            vec3(x, 1.0, 3.0),
            vec3(x, 0.0, 0.0),
        )
    };
    // Fully visible sphere light: E = πL (r/d)² cosθ, so radiance = ρL (r/d)² cosθ.
    let e = |x: f64| {
        let d = (4.0 + x * x).sqrt();
        0.5 * (0.25 / (d * d)) * (2.0 / d)
    };
    let glass = Cauchy(1.5, 0.02);
    vec![
        (
            "white furnace, albedo 1",
            view(vec![(ball(O, 1.0), Mat::Lambert(1.0))], 1.0, eye, O),
            1.0,
            256,
        ),
        (
            "white furnace, albedo 0.5",
            view(vec![(ball(O, 1.0), Mat::Lambert(0.5))], 1.0, eye, O),
            0.5,
            256,
        ),
        (
            "glass in a furnace is invisible",
            view(vec![(ball(O, 1.0), Mat::Glass(glass))], 1.0, eye, vec3(0.6, 0.0, 0.0)),
            1.0,
            1024,
        ),
        (
            "closed furnace, 2 bounces mean",
            view(
                vec![(ball(O, 1.0), Mat::Glow { e: 1.0, rho: 0.5, inward: true })],
                0.0,
                vec3(0.1, 0.2, 0.3),
                O,
            ),
            2.0,
            256,
        ),
        (
            "closed furnace, 10 bounces mean",
            view(
                vec![(ball(O, 1.0), Mat::Glow { e: 1.0, rho: 0.9, inward: true })],
                0.0,
                vec3(0.1, 0.2, 0.3),
                O,
            ),
            10.0,
            256,
        ),
        ("sphere light, overhead", light(0.0), e(0.0), 2048),
        ("sphere light, 45 degrees", light(2.0), e(2.0), 2048),
        // Ray along z, ball crossing 4 m in one shutter: covered 2r/|v| of the time.
        (
            "motion blur of a crossing ball",
            view(
                vec![(
                    Prim::Ball { c: vec3(-2.0, 0.0, 0.0), r: 0.6, v: vec3(4.0, 0.0, 0.0) },
                    Mat::Lambert(0.0),
                )],
                1.0,
                eye,
                O,
            ),
            0.7,
            512,
        ),
    ]
}

/// Glass, a moving ball, a small light, a floor and a dim sky.
pub fn busy() -> Scene {
    Scene {
        things: vec![
            (Prim::Floor { y: -1.0, half: 6.0 }, Mat::Lambert(0.6)),
            (ball(vec3(-0.9, -0.2, 0.0), 0.8), Mat::Glass(Cauchy(1.45, 0.03))),
            (
                Prim::Ball { c: vec3(0.5, -0.5, 0.3), r: 0.5, v: vec3(0.8, 0.0, 0.0) },
                Mat::Lambert(0.8),
            ),
            (ball(vec3(-1.5, 2.5, -1.0), 0.6), Mat::Glow { e: 6.0, rho: 0.0, inward: false }),
        ],
        sky: 0.3,
        eye: vec3(0.0, 0.8, 5.0),
        at: vec3(0.0, -0.3, 0.0),
        tan_half: 0.45,
    }
}

/// Mean of every 4x4 block, for each seed, relative to a unit sky.
pub fn blocks(f: &Frame, unit: [f64; 3]) -> Vec<[f64; 3]> {
    let (n, w) = (f.width / 4, f.width);
    (0..n * (f.height / 4))
        .map(|b| {
            std::array::from_fn(|c| {
                (0..16)
                    .map(|k| f.xyz[(b / n * 4 + k / 4) * w + b % n * 4 + k % 4][c] as f64)
                    .sum::<f64>()
                    / 16.0
                    / unit[c]
            })
        })
        .collect()
}
pub fn seeds(
    r: &dyn Renderer,
    s: &Scene,
    size: usize,
    spp: u32,
    first: u64,
    reps: u64,
) -> Vec<Vec<[f64; 3]>> {
    let sky = r.render(&view(vec![], 1.0, O, vec3(0.0, 0.0, -1.0)), 64, 4096, 1);
    let unit = std::array::from_fn(|c| {
        sky.xyz.iter().map(|p| p[c] as f64).sum::<f64>() / sky.xyz.len() as f64
    });
    (0..reps).map(|k| blocks(&r.render(s, size, spp, first + k), unit)).collect()
}

/// Against images written by `mitsuba/reference.py`. One check per CIE
/// channel, so a colour error cannot hide in brightness.
pub fn against_file(
    r: &dyn Renderer,
    text: &str,
    what: &str,
    s: &Scene,
    spp: u32,
    first: u64,
) -> Vec<Check> {
    let mut lines = text.lines();
    let head: Vec<usize> = lines.next().unwrap().split(' ').map(|x| x.parse().unwrap()).collect();
    let rows: Vec<[f64; 3]> = lines
        .map(|l| {
            let mut v = l.split(' ').map(|x| x.parse().unwrap());
            std::array::from_fn(|_| v.next().unwrap())
        })
        .collect();
    let theirs: Vec<Vec<[f64; 3]>> =
        rows.chunks((head[0] / 4).pow(2)).map(|c| c.to_vec()).collect();
    assert_eq!(theirs.len(), head[1]);
    let ours = seeds(r, s, head[0], spp, first, 8);
    (0..3)
        .map(|c| {
            compare(
                r.name(),
                &format!("{what}, {}", ["X", "Y", "Z"][c]),
                &ours,
                &theirs,
                head[0] / 4,
                c,
            )
        })
        .collect()
}

/// Strongly dispersive glass in front of a small light: colour fringes, little
/// noise. Carrying one wavelength's path for all four shows up here.
pub fn fringes() -> Scene {
    Scene {
        things: vec![
            (ball(O, 1.0), Mat::Glass(Cauchy(1.45, 0.05))),
            (ball(vec3(0.5, 0.3, -5.0), 0.5), Mat::Glow { e: 1.0, rho: 0.0, inward: false }),
        ],
        sky: 0.02,
        eye: vec3(0.0, 0.0, 5.0),
        at: O,
        tan_half: 0.22,
    }
}

/// Scenes with a stored Mitsuba 3 reference.
pub fn mitsuba() -> [(&'static str, Scene, &'static str); 2] {
    [
        ("busy", busy(), include_str!("../refs/busy.txt")),
        ("fringes", fringes(), include_str!("../refs/fringes.txt")),
    ]
}

fn mean_y(f: &Frame) -> Acc {
    let mut a = Acc::default();
    f.xyz.iter().for_each(|p| a.push(p[1] as f64));
    a
}
const SIZE: usize = 32;

pub fn check(r: &dyn Renderer) -> Vec<Check> {
    let name = r.name();
    let mut out = vec![];
    // Y of unit radiance as this renderer defines it. Everything is a ratio to it.
    let unit = mean_y(&r.render(&view(vec![], 1.0, O, vec3(0.0, 0.0, -1.0)), 64, 1024, 1));
    out.push(Check::p(
        name,
        "unit radiance gives Y = 1",
        mean_p(&unit, 1.0, 2e-4),
        format!("{:.5} ± {:.5}", unit.mean, unit.sem()),
    ));
    let ratio = |a: &Acc, want: f64| {
        let m = a.mean / unit.mean;
        let se = m * ((a.sem() / a.mean).powi(2) + (unit.sem() / unit.mean).powi(2)).sqrt();
        // f32 frames carry about 1e-7 relative.
        let p = if (m - want).abs() < 1e-6 * want { 1.0 } else { z_p((m - want) / se) };
        (p, format!("{m:.5} ± {se:.5}, exact {want:.5}"))
    };
    for (what, s, want, spp) in exact() {
        let f = r.render(&s, SIZE, spp, 2);
        let bad = f.xyz.iter().flatten().filter(|v| !v.is_finite()).count();
        let (p, note) = ratio(&mean_y(&f), want);
        out.push(Check::p(name, what, if bad > 0 { 0.0 } else { p }, note));
    }
    out.extend(convergence(r, unit.mean));
    out.push(against(
        r,
        &Oracle(Bug::None),
        "busy scene matches brute force",
        &busy(),
        40,
        2048,
        8,
    ));
    for (what, s, text) in mitsuba() {
        out.extend(against_file(
            r,
            text,
            &format!("{what} scene matches Mitsuba 3"),
            &s,
            2048,
            3000,
        ));
    }
    out
}

/// The same renderer with independent samples, where its variance must be exact.
pub fn check_variance(r: &dyn Renderer) -> Vec<Check> {
    let u = mean_y(&r.render(&view(vec![], 1.0, O, vec3(0.0, 0.0, -1.0)), 64, 1024, 1)).mean;
    convergence(r, u)
}

/// Error must fall at least as fast as 1/sqrt(samples), and the renderer's own
/// variance must match the error it really makes.
fn convergence(r: &dyn Renderer, unit: f64) -> Vec<Check> {
    // The closed furnace: noise far above f32 rounding for any sampler.
    let (_, s, want, _) = exact().swap_remove(3);
    let want = want * unit;
    let pts: Vec<(f64, f64, f64, f64, f64)> = [16u32, 64, 256, 1024]
        .iter()
        .map(|&spp| {
            let f = r.render(&s, 64, spp, 100 + spp as u64);
            let (mut e2, mut d) = (Acc::default(), Acc::default());
            f.xyz.iter().for_each(|p| e2.push((p[1] as f64 - want).powi(2)));
            f.variance_y.iter().for_each(|&v| d.push(v as f64));
            (
                (spp as f64).ln(),
                e2.mean.ln(),
                e2.sem() / e2.mean,
                e2.mean / d.mean,
                ((e2.sem() / e2.mean).powi(2) + (d.sem() / d.mean).powi(2)).sqrt(),
            )
        })
        .collect();
    // Weighted least squares on ln MSE against ln spp.
    let w: Vec<f64> = pts.iter().map(|p| p.2.powi(-2)).collect();
    let sw: f64 = w.iter().sum();
    let (mx, my) = (
        pts.iter().zip(&w).map(|(p, w)| p.0 * w).sum::<f64>() / sw,
        pts.iter().zip(&w).map(|(p, w)| p.1 * w).sum::<f64>() / sw,
    );
    let sxx: f64 = pts.iter().zip(&w).map(|(p, w)| w * (p.0 - mx).powi(2)).sum();
    let slope =
        pts.iter().zip(&w).map(|(p, w)| w * (p.0 - mx) * (p.1 - my)).sum::<f64>() / sxx / 2.0;
    let se = sxx.recip().sqrt() / 2.0;
    let p = if slope <= -0.5 { 1.0 } else { 0.5 * z_p((slope + 0.5) / se) };
    let last = pts.last().unwrap();
    vec![
        Check::p(
            r.name(),
            "error falls as 1/sqrt(samples) or faster",
            p,
            format!("exponent {slope:.3} ± {se:.3}"),
        ),
        Check::p(
            r.name(),
            if r.stratified() {
                "reported variance is not too low"
            } else {
                "reported variance is the real one"
            },
            if r.stratified() && last.3 <= 1.0 {
                1.0
            } else {
                z_p((last.3 - 1.0) / (last.3 * last.4))
            },
            format!("real over reported {:.3} ± {:.3} at 1024 samples", last.3, last.3 * last.4),
        ),
    ]
}

/// Two renderers, same scene, `reps` independent seeds each.
pub fn against(
    a: &dyn Renderer,
    b: &dyn Renderer,
    what: &str,
    s: &Scene,
    size: usize,
    spp: u32,
    reps: u64,
) -> Check {
    compare(
        a.name(),
        what,
        &seeds(a, s, size, spp, 1000, reps),
        &seeds(b, s, size, spp, 2000, reps),
        size / 4,
        1,
    )
}

/// Relative differences below this are rounding, not light.
const ROUNDING: f64 = 2e-5;

/// `x[seed][block][channel]`, `side` blocks to a row. Each block gives a Welch t-test on its spread
/// between seeds, so pixels that share a random number (Mitsuba's time slices)
/// cost nothing in honesty. Fisher's method joins them, which sees faint errors
/// everywhere; the smallest one, times the number of blocks, sees a strong
/// error in one place. The answer is twice the lesser.
pub fn compare(
    subject: &str,
    what: &str,
    x: &[Vec<[f64; 3]>],
    y: &[Vec<[f64; 3]>],
    side: usize,
    c: usize,
) -> Check {
    let n = x[0].len();
    let (mut fisher, mut sx, mut sy, mut low) = (0.0, 0.0, 0.0, (1.0f64, 0));
    let mut gaps = vec![];
    for b in 0..n {
        let acc = |v: &[Vec<[f64; 3]>]| {
            let mut a = Acc::default();
            v.iter().for_each(|s| a.push(s[b][c]));
            a
        };
        let (a, r) = (acc(x), acc(y));
        let (va, vr) = (a.sem().powi(2), r.sem().powi(2));
        // Flat sky has no noise left, only f32 rounding and the shared unit.
        let (d, v) = (a.mean - r.mean, va + vr + (ROUNDING * r.mean).powi(2));
        gaps.push((d / r.mean).abs());
        let nu = v * v / (va * va / (a.n - 1.0) + vr * vr / (r.n - 1.0));
        let p = if v > 0.0 {
            t_p(d / v.sqrt(), nu)
        } else if d.abs() < 1e-6 {
            1.0
        } else {
            0.0
        };
        sx += a.mean;
        sy += r.mean;
        fisher -= 2.0 * p.max(1e-300).ln();
        if p < low.0 {
            low = (p, b);
        }
    }
    gaps.sort_by(f64::total_cmp);
    let p = (2.0 * chi2_p(fisher, 2.0 * n as f64).min(low.0 * n as f64)).min(1.0);
    Check::p(subject, what, p, format!("brightness ratio {:.5}; typical block differs {:.3}%, chi2 {fisher:.0} on {}; least likely block p={:.1e} at pixel {},{}", sx / sy, gaps[n / 2] * 100.0, 2 * n, low.0, low.1 % side * 4, low.1 / side * 4))
}
