//! What every device here must pass. Devices that do not open are left out,
//! but the clang one must be there, or Metal source would go untested.

use gpu::device::{run_once, Device, Reference};
use gpu::{
    agree, exact, far,
    picture::Renderer,
    scene::flatten,
    standin::{StandIn, Way},
    tree,
    vulkan::Vulkan,
};
use kernel::Tiny;
use spectra::vec3;
use std::path::Path;

const FIRST: &str = include_str!("../../../scenes/first.json");

fn devices() -> Vec<Box<dyn Device>> {
    let mut d: Vec<Box<dyn Device>> = vec![
        Box::new(StandIn::open(Way::Metal).expect("clang++")),
        Box::new(StandIn::open(Way::Simd(4)).expect("clang++")),
    ];
    for n in [8, 16] {
        if let Ok(s) = StandIn::open(Way::Simd(n)) {
            d.push(Box::new(s));
        }
    }
    if let Ok(v) = Vulkan::open() {
        d.push(Box::new(v));
    }
    if let Ok(m) = gpu::metal::Metal::open() {
        d.push(Box::new(m));
    }
    d
}

#[test]
fn every_operation_is_tested_and_exact() {
    assert!(exact::covers());
    for d in devices() {
        let tiny = exact::tiny(&*d).unwrap();
        for c in exact::cases() {
            let v = exact::compare(&*d, &c, 40_000, tiny, 5).unwrap();
            assert_eq!(v.wrong, 0, "{}: {v:x?}", d.name());
        }
    }
}

#[test]
fn a_wrong_operation_would_be_noticed() {
    // Fast math on the stand-in breaks exactly the cases that need care.
    let fast = StandIn { way: Way::MetalFastMath };
    let wrong: Vec<String> = exact::cases()
        .iter()
        .filter(|c| exact::compare(&fast, c, 40_000, Tiny::Keep, 5).unwrap().wrong > 0)
        .map(|c| c.name.clone())
        .collect();
    assert!(wrong.iter().any(|n| n == "rounding error of a sum"), "{wrong:?}");
}

#[test]
fn scenes_match_bit_for_bit() {
    let fringes = FIRST
        .replace(r#""f_number": 4"#, r#""f_number": 4, "lens": "double gauss", "fringes": true"#);
    for text in [FIRST, proof::pipeline::GEM, agree::KINDS, agree::MOVING, &fringes] {
        let flat = flatten(
            &agree::stage(text, Path::new("."), Some((32, 18))).unwrap(),
            0,
            Path::new("."),
        )
        .unwrap();
        let film = |d: &dyn Device| Renderer::new(d, &flat).unwrap().slice(2, 5, 12).unwrap().0;
        let want = film(&Reference(Tiny::Keep));
        for d in devices() {
            assert!(film(&*d) == want, "{}", d.name());
        }
    }
}

#[test]
fn slices_add_up_to_the_same_paths() {
    let flat =
        flatten(&agree::stage(FIRST, Path::new("."), Some((16, 8))).unwrap(), 0, Path::new("."))
            .unwrap();
    let mut k = Renderer::new(&StandIn::open(Way::Metal).unwrap(), &flat).unwrap();
    let rays = |w: Vec<u32>| {
        w.chunks_exact(gpu::shade::film::STRIDE as usize)
            .map(|p| f32::from_bits(p[5]) as u64)
            .sum::<u64>()
    };
    let whole = rays(k.slice(1, 0, 8).unwrap().0);
    assert_eq!(whole, rays(k.slice(1, 0, 3).unwrap().0) + rays(k.slice(1, 3, 5).unwrap().0));
}

#[test]
fn light_agrees_with_the_64_bit_renderer_and_a_small_error_would_not() {
    let d = StandIn::open(Way::Metal).unwrap();
    let s = agree::stage(FIRST, Path::new("."), Some((64, 36))).unwrap();
    let theirs = agree::reference(&s, 256, 8);
    let p = |ours: &agree::Runs| {
        agree::verdicts("first", ours, &theirs, 64)
            .iter()
            .map(|c| match c.verdict {
                proof::report::Verdict::P(p) => p,
                _ => 0.0,
            })
            .fold(1.0, f64::min)
    };
    let ours = agree::kernel(&d, &s, Path::new("."), 1024, 8, 0.5).unwrap();
    assert!(p(&ours) > 1e-4, "{}", p(&ours));
    // One part in fifty more light.
    let bright: agree::Runs =
        ours.iter().map(|r| r.iter().map(|b| b.map(|v| v * 1.02)).collect()).collect();
    assert!(p(&bright) < 1e-4, "{}", p(&bright));
}

#[test]
fn the_moon_is_where_64_bits_put_it() {
    for d in devices() {
        for band in [1000.0, 1e6] {
            let [ours, usual] = far::moon(&*d, 50_000, band).unwrap();
            assert!(ours.wrong == 0.0 && ours.worst < 0.5, "{ours:?}");
            assert!(usual.median > 100.0, "the test is too easy: {usual:?}");
        }
    }
}

#[test]
fn trees_hold_everything_within_the_stack() {
    let mut s = 3;
    let mut r = || exact::random(&mut s) as f64 / 4294967296.0;
    for n in [0usize, 1, 4, 5, 300, 5000] {
        // Half in one spot, which no plane can split.
        let boxes: Vec<_> = (0..n)
            .map(|i| {
                let p = if i % 2 == 0 { vec3(1.0, 2.0, 3.0) } else { vec3(r(), r(), r() * 1e-3) };
                tree::box_of(&[p, p + vec3(r() * 0.01, 0.0, 0.0)])
            })
            .collect();
        let t = tree::build(&boxes, 7, &[]);
        assert!(tree::covers(&t, &boxes, 7), "{n}");
        if n == 0 {
            continue;
        }
        // After nodes that were there before, as for things that move.
        let mut nodes = vec![0; 3 * gpu::shade::NODE as usize];
        let root = tree::graft(&mut nodes, &t);
        assert_eq!(
            tree::holds(&nodes, root, 0, &|i| boxes[t.order[i as usize - 7] as usize]).map(|h| h.1),
            Some(n)
        );
    }
}

#[test]
fn what_the_kernel_cannot_do_is_said() {
    let refuse = |from: &str, to: &str, why: &str| {
        assert!(agree::MOVING.contains(from));
        let e = flatten(
            &agree::stage(&agree::MOVING.replace(from, to), Path::new("."), None).unwrap(),
            0,
            Path::new("."),
        )
        .err()
        .expect("refused");
        assert!(e.contains(why), "{e}");
    };
    refuse(
        r#""move_to": [0.7, -0.4, 0.8]"#,
        r#""move_to": [0.7, -0.4, 0.8], "scale": [2, 2, 2]"#,
        "changes size",
    );
}

/// Items of very different length, with scratch space that must stay with its
/// item however lanes are shared out, for a full pool, a few items and one.
#[test]
fn turns_keep_items_apart() {
    use kernel::{program, select, turns, u, Array, Input, Output, F, U};
    const IN: Input<U> = Input::new("a");
    const OUT: Output<F> = Output::new("out");
    let p = program("walk", |i| {
        let slots = Array::<U>::new(8);
        let start = IN.at(i) + 1;
        let (x, n, sum) = turns(
            (start, u(0), u(0)),
            &[
                &|(x, n, sum): (U, U, U)| {
                    slots.set(n & 7, x);
                    (select(x.le(1), u(3), select((x & 1).eq(0), u(1), u(2))), (x, n + 1, sum))
                },
                &|(x, n, sum)| (u(0), (x >> 1, n, sum)),
                &|(x, n, sum)| (u(0), (x * 3 + 1, n, sum + slots.get((n - 1) & 7))),
            ],
        );
        OUT.set(i, (x + n * 2 + ((sum ^ start) & 0xFFFF)).to_f());
    });
    for d in devices() {
        for n in [1usize, 5, 3000] {
            let b: Vec<Vec<u32>> = p
                .buffers
                .iter()
                .map(|b| {
                    if b.output {
                        vec![0; n]
                    } else {
                        (0..n as u32).map(|i| i * 7919 % 5000).collect()
                    }
                })
                .collect();
            let [want, got] = [&Reference(Tiny::Keep) as &dyn Device, &*d]
                .map(|d| run_once(d, &p, &b, n as u32).unwrap());
            assert_eq!(want, got, "{n} items on {}", d.name());
        }
    }
}

/// A machine that says it took as long as it is told to.
struct Paced(Box<dyn Device>, f64);
struct PacedKernel(Box<dyn gpu::device::Compiled>, f64);
impl Device for Paced {
    fn name(&self) -> String {
        "paced".into()
    }
    fn compile(&self, p: &kernel::Program) -> Result<Box<dyn gpu::device::Compiled>, String> {
        Ok(Box::new(PacedKernel(self.0.compile(p)?, self.1)))
    }
    fn source(&self, p: &kernel::Program) -> String {
        self.0.source(p)
    }
}
impl gpu::device::Compiled for PacedKernel {
    fn load(&mut self, buffer: usize, words: &[u32]) -> Result<(), String> {
        self.0.load(buffer, words)
    }
    fn run(&mut self, items: u32) -> Result<f64, String> {
        self.0.run(items)?;
        Ok(self.1 * items as f64)
    }
    fn read(&self, buffer: usize) -> Vec<u32> {
        self.0.read(buffer)
    }
}

#[test]
fn a_picture_does_not_depend_on_the_pace() {
    let s = agree::stage(agree::KINDS, Path::new("."), Some((40, 24))).unwrap();
    let flat = flatten(&s, 0, Path::new(".")).unwrap();
    let shoot = |pace: f64| {
        let d = Paced(Box::new(StandIn::open(Way::Simd(4)).unwrap()), pace);
        let mut r = Renderer::new(&d, &flat).unwrap();
        r.follow_light(&d, &flat, 0.1).unwrap();
        [r.render(4, 40).unwrap(), r.adapt(4, 70).unwrap()]
            .map(|s| (s.frame.xyz.iter().map(|c| c.map(f32::to_bits)).collect::<Vec<_>>(), s.paths))
    };
    let (slow, fast) = (shoot(1.0), shoot(1e-9));
    assert!(slow == fast);
    // The budget is kept to, on average.
    assert!((slow[1].1 as f64 / (40.0 * 24.0 * 70.0) - 1.0).abs() < 0.1, "{} paths", slow[1].1);
}

/// Samples go where the noise is, but not where luck was: judged by its own first
/// samples, a pixel makes this picture 0.24% too dark.
#[test]
fn sampling_by_noise_does_not_darken() {
    let s = agree::stage(FIRST, Path::new("."), Some((240, 135))).unwrap();
    let flat = flatten(&s, 0, Path::new(".")).unwrap();
    let d = StandIn::open(Way::Simd(8)).unwrap();
    let mut r = Renderer::new(&d, &flat).unwrap();
    r.follow_light(&d, &flat, 0.0625).unwrap();
    let light = |s: gpu::picture::Shot| s.frame.xyz.iter().map(|c| c[1] as f64).sum::<f64>();
    // Both start with the same samples, so most of the noise is in both.
    let lean: Vec<f64> = (0..32)
        .map(|k| light(r.adapt(k, 64).unwrap()) / light(r.render(k, 64).unwrap()) - 1.0)
        .collect();
    let mean = lean.iter().sum::<f64>() / 32.0;
    let off = (lean.iter().map(|l| (l - mean).powi(2)).sum::<f64>() / 31.0 / 32.0).sqrt();
    assert!(off < 4e-4, "too noisy to tell: {off:.6}");
    assert!(mean.abs() < 1.2e-3, "{mean:.6} +- {off:.6}");
}

/// Light that crosses glass an odd number of times is as bright found from the
/// lamp as from the camera: the lamp may be inside, or the camera and what it sees.
#[test]
fn light_through_glass_is_as_bright_from_both_sides() {
    let lamp =
        |shape: &str| format!(r#"{{ "name": "lamp", "shape": {shape}, "material": "lamp" }}"#);
    let far = lamp(r#"{ "sphere": { "center": [0.03, 0, 0.5], "radius": 0.2 } }"#);
    let sealed = lamp(r#"{ "sphere": { "center": [0, 0, 0.08], "radius": 0.025 } }"#);
    let (glass, floor) = (
        r#"{ "name": "glass", "shape": { "sphere": { "center": [0, 0, Z], "radius": R } }, "material": "glass" }"#,
        r#"{ "name": "floor", "shape": { "plane": {} }, "material": "even" }"#,
    );
    let disk = r#"{ "name": "floor", "shape": { "disk": { "center": [0, 0, -0.05], "normal": [0, 0, 1], "radius": 0.15 } }, "material": "even" }"#;
    let at = |z: &str, r: &str| glass.replace('Z', z).replace('R', r);
    let (outside, within) = ("[0, -0.5, 0.25]", "[0, -0.12, 0.08]");
    let simd = StandIn::open(Way::Simd(4)).unwrap();
    for rough in [0.0, 0.1] {
        for (what, eye, target, objects) in [
            (
                "a lamp in glass",
                outside,
                "[0, -0.05, 0.02]",
                [floor.to_string(), at("0.08", "0.05"), sealed.clone()].join(","),
            ),
            (
                "a camera in glass",
                within,
                "[0, 0, -0.05]",
                [disk.to_string(), at("0", "0.2"), far.clone()].join(","),
            ),
        ] {
            let text = format!(
                r#"{{ "camera": {{ "focal_mm": 35, "f_number": 16, "views": [{{ "eye": {eye}, "target": {target} }}] }}, "sky": {{ "even": {{ "nits": 0 }} }},
                "materials": {{ "even": {{ "matte": {{ "color": 0.6 }} }}, "glass": {{ "glass": {{ "kind": "crown", "roughness": {rough} }} }}, "lamp": {{ "light": {{ "light": {{ "color": {{ "blackbody": 5600 }}, "nits": 9000 }} }} }} }},
                "objects": [{objects}] }}"#
            );
            let flat = flatten(
                &agree::stage(&text, Path::new("."), Some((32, 16))).unwrap(),
                0,
                Path::new("."),
            )
            .unwrap();
            // The mean of a few pictures' light, and how sure that is.
            let light = |paths: f32, seed: u32| {
                let mut r = Renderer::new(&simd, &flat).unwrap();
                r.follow_light(&simd, &flat, paths).unwrap();
                let all: Vec<f64> = (0..8)
                    .map(|k| {
                        r.render(seed + k, 1024)
                            .unwrap()
                            .frame
                            .xyz
                            .iter()
                            .map(|p| p[1] as f64)
                            .sum()
                    })
                    .collect();
                let mean = all.iter().sum::<f64>() / 8.0;
                (mean, all.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / 56.0)
            };
            let ((slow, a), (fast, b)) = (light(0.0, 30), light(2.0, 40));
            let sure = (a + b).sqrt();
            assert!(
                slow > 0.0 && (slow - fast).abs() < 4.5 * sure && sure < 0.05 * slow,
                "{what}, roughness {rough}: camera {slow}, lamp {fast}, within {sure}"
            );
        }
    }
}
