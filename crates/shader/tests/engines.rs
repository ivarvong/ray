//! One shader, every engine, the same bits: the kernel interpreter, which is
//! the definition, our one-at-a-time runner, the Wasm we write, and the
//! file itself, run by node as it came, which nothing but this test does.

use kernel::{Interpreter, Tiny};
use shader::{door::Stage, run, Shader};
use std::path::PathBuf;

mod node;

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = self.0;
        let z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    }
    pub fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn dir(&mut self) -> [f32; 3] {
        let (a, z) = (self.f() * std::f32::consts::TAU, self.f() * 0.999 + 0.001);
        let r = (1.0 - z * z).sqrt();
        [r * a.cos(), r * a.sin(), z]
    }
}

/// Rows of likely inputs for a stage, with a few unlikely ones.
fn asks(s: Stage, n: usize, r: &mut Rng) -> Vec<u32> {
    use shader::door::In::*;
    let mut out = vec![];
    for i in 0..n {
        let (o, d, nm) =
            (r.dir(), r.dir(), std::array::from_fn::<f32, 4, _>(|_| 360.0 + 470.0 * r.f()));
        for t in s.takes() {
            let v = match t {
                Base => {
                    out.push(0);
                    continue;
                }
                Out(k) => o[k as usize],
                Into(k) | Normal(k) => d[k as usize],
                Nm(k) => nm[k as usize],
                Kept(_) => r.f() * 500.0,
                Random(_) | Uv(_) => r.f(),
                Place(_) => r.f() * 0.2 - 0.1,
                Width => r.f() * 1e-3,
                Time => r.f() * 2.0,
                Way(k) => {
                    if i % 2 == 0 {
                        d[k as usize]
                    } else {
                        o[k as usize] * if k == 2 { -1.0 } else { 1.0 }
                    }
                }
                Which => (i % 9) as f32,
                Film(k) => [0.036 * (r.f() - 0.5), 0.024 * (r.f() - 0.5), 0.036, 0.024][k as usize],
                Asked(k) => [0.05, 0.009, 1.0][k as usize],
            };
            out.push(if i % 97 == 96 {
                [0, 0x8000_0000, 0x7F80_0000, 0x7FC0_0000, 0xFF80_0000, 1, 0x7F7F_FFFF]
                    [(r.next() % 7) as usize]
            } else {
                v.to_bits()
            });
        }
    }
    out
}
fn same(a: u32, b: u32) -> bool {
    a == b || f32::from_bits(a).is_nan() && f32::from_bits(b).is_nan()
}

#[test]
fn every_engine_gives_the_same_bits() {
    if !node::here() {
        return;
    }
    let own = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut seen = 0;
    let mut files: Vec<PathBuf> = ["shaders", "tests/skies", "tests/patterns", "tests/lenses"]
        .iter()
        .flat_map(|d| std::fs::read_dir(own.join(d)).unwrap())
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for path in files {
        // The wrong ones are another test's: they are made safe all over, or run out of turns, which only we count.
        if path.parent().is_some_and(|d| d.ends_with("skies"))
            && !path.file_stem().is_some_and(|n| {
                ["right", "clock", "many", "lamp", "mixed", "plain", "blind"]
                    .iter()
                    .any(|k| n == *k)
            })
        {
            continue;
        }
        if path.parent().is_some_and(|d| d.ends_with("patterns"))
            && !path
                .file_stem()
                .is_some_and(|n| ["right", "clock", "number"].iter().any(|k| n == *k))
        {
            continue;
        }
        if path.parent().is_some_and(|d| d.ends_with("lenses"))
            && !path.file_stem().is_some_and(|n| ["right", "twice", "rare"].iter().any(|k| n == *k))
        {
            continue;
        }
        if path.extension().is_none_or(|x| x != "wasm") {
            continue;
        }
        seen += 1;
        let file = std::fs::read(&path).unwrap();
        let s = Shader::read(&file).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        let row = s.row(&[]).unwrap();
        for (stage, f) in s.stages() {
            const N: usize = 6_000;
            let (w, m) = (f.params.len(), f.body.yields.len());
            let mut asks = asks(stage, N, &mut Rng(7));
            node::repeat(&mut asks, w);
            let mut b = [row.clone(), asks.clone(), vec![0; N * m]];
            Interpreter::new(&s.probe(stage), Tiny::Keep)
                .unwrap()
                .run(&mut b, N as u32)
                .unwrap_or_else(|e| panic!("{path:?} {stage:?}: {e}"));
            let want = &b[2];
            if let Some(e) = node::wrong(&s, stage, &row, &asks, want, same) {
                panic!("{path:?} {stage:?}: {e}");
            }
            let ours = node::ours(&s, stage, &row, &asks);
            for i in 0..N {
                assert!(
                    (0..m).all(|k| same(ours[i * m + k], want[i * m + k])),
                    "{path:?} {stage:?} item {i}: Wasm gives {:x?}, not {:x?}",
                    &ours[i * m..][..m],
                    &want[i * m..][..m]
                );
            }
            let theirs = node::theirs(&file, &s, stage, &row, &asks);
            // As it came, a file gives raw numbers; `safe` only changes those of no use.
            // The file itself does not count turns, which come second to last.
            let odd = (0..N * m).filter(|&k| k % m != m - 2 && !same(theirs[k], want[k])).count();
            println!(
                "{} {stage:?}: {N} items, {odd} of {} numbers were made safe or differ",
                path.file_name().unwrap().to_string_lossy(),
                N * m
            );
            let _ = run::kinds(f);
            assert!(odd * 50 < N * m, "{path:?} {stage:?}: {odd} differ");
        }
    }
    assert!(seen > 0);
}
