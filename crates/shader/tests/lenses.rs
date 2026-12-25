//! Lenses: what is wrong with one is named, and light finds its way back
//! through those that can be run backwards.

use shader::{
    honest,
    lens::{Asked, Lens},
    material::Ready,
    Kind, Shader,
};
use spectra::{Rng, Vec3};
use std::sync::Arc;

fn read(name: &str) -> Arc<Shader> {
    Arc::new(
        Shader::read(
            &std::fs::read(format!("{}/{name}.wasm", env!("CARGO_MANIFEST_DIR"))).unwrap(),
        )
        .unwrap(),
    )
}
fn lens(name: &str) -> Lens {
    let s = read(name);
    let row = s.row(&[]).unwrap();
    Lens::new(Ready::new(s, row).unwrap(), Asked::USUAL)
}
const OURS: [&str; 5] =
    ["tests/lenses/right", "shaders/fisheye", "shaders/cinema", "shaders/tilt", "shaders/loupe"];

#[test]
fn what_is_wrong_is_named() {
    // One lens serves the whole scene, so it cannot ask what time it is.
    let e = Shader::read(
        &std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/lenses/clock.wasm")).unwrap(),
    )
    .err()
    .expect("it is refused");
    assert!(e.why.contains("time") && e.why.contains("made ready once"), "{e}");
    for (name, says) in [
        ("nan", "gives NaN for `weight`"),
        ("negative", "light is never below zero"),
        ("heavy", "the most is 1e3"),
        ("dark", "no ray gets through"),
        ("trap", "nothing comes out of `ray`"),
        ("endless", "ran out of turns"),
        ("far", "m from the eye"),
    ] {
        let s = read(&format!("tests/lenses/{name}"));
        let start = std::time::Instant::now();
        let f = honest::check(&s, &s.row(&[]).unwrap());
        println!("{name}: {:?} {:?}, {:.2} s", f.faults, f.notes, start.elapsed().as_secs_f64());
        assert!(f.faults.iter().any(|m| m.contains(says)), "{name}: {:?}", f.faults);
    }
    for (name, says) in
        [("bright", "7.02"), ("rare", "count so differently"), ("twice", "cannot be run backwards")]
    {
        let s = read(&format!("tests/lenses/{name}"));
        let f = honest::check(&s, &s.row(&[]).unwrap());
        println!("{name}: {:?}", f.notes);
        assert!(f.faults.is_empty() && f.notes.iter().any(|m| m.contains(says)), "{name}: {f:?}");
    }
    for name in OURS {
        let s = read(name);
        assert_eq!(s.kind, Kind::Lens);
        let f = honest::check(&s, &s.row(&[]).unwrap());
        println!("{name}: {:.2} get through, noise {:.2}, {:?}", f.returns, f.noise, f.notes);
        assert!(f.faults.is_empty() && f.runs_back == Some(true), "{name}: {f:?}");
        assert_eq!(s.parts_colours(), name.ends_with("loupe"));
    }
}

/// What the film gets from a lamp is the same counted from either side: rays that
/// leave the film and land in a small patch, or points of the patch joined to the
/// lens, each with the area of film it stands for.
#[test]
fn both_ways_count_the_same_light() {
    for name in OURS {
        let l = lens(name);
        assert!(l.returns, "{name}");
        let a = l.asked;
        // Upright patches in front, at half, once and thrice the focus, to the side.
        for (z, x, half) in [(0.5, 0.05, 0.05), (1.0, -0.2, 0.08), (3.0, 0.5, 0.3)] {
            const N: u32 = 400_000;
            let (mut there, mut back) = ([0.0; 2], [0.0; 2]);
            for k in 0..N {
                let mut r = Rng::stratified(5, 0, 0, k);
                let ([p, q], uv, nm) =
                    (r.pair(), r.pair().map(|v| v as f32), [420.0, 520.0, 600.0, 700.0]);
                let film = [((p - 0.5) * a.width) as f32, ((q - 0.5) * a.height) as f32];
                if let Some(o) = l.ray(film, uv, nm) {
                    let t = (z - o.from.z) / o.dir.z;
                    let at = o.from + o.dir * t;
                    if t > 0.0 && (at.x - x).abs() < half && at.y.abs() < half {
                        there[0] += o.weight;
                        there[1] += o.weight * o.weight;
                    }
                }
                let at = Vec3::from([x + (2.0 * p - 1.0) * half, (2.0 * q - 1.0) * half, z]);
                if let Some(c) = l.connect(at, uv, nm) {
                    if c.film[0].abs() < 0.5 * a.width && c.film[1].abs() < 0.5 * a.height {
                        let d = at - c.from;
                        // Film per steradian, by steradians per area of the patch.
                        let v = c.weight * (d.z / d.length()) / d.dot(d) * 4.0 * half * half
                            / (a.width * a.height);
                        back[0] += v;
                        back[1] += v * v;
                    }
                }
            }
            let mean = |s: [f64; 2]| {
                let m = s[0] / N as f64;
                (m, ((s[1] / N as f64 - m * m) / N as f64).sqrt())
            };
            let ((m, e), (n, f)) = (mean(there), mean(back));
            println!(
                "{name} at {z} m: {m:.6} there, {n:.6} back, {:.2} errors apart",
                (m - n) / e.hypot(f)
            );
            assert!(m > 0.0 && (m - n).abs() < 4.0 * e.hypot(f) + 1e-3 * m, "{name} at {z}");
        }
    }
}
