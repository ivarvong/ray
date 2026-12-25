//! Small lamps in polished balls: found by searching (`shade::glint`), as bright as by
//! luck, with less noise, and the same bits everywhere.

use gpu::{
    agree,
    device::{Device, Reference},
    picture::Renderer,
    scene::{flatten, flatten_for, Search},
    standin::{StandIn, Way},
    vulkan::Vulkan,
};
use kernel::Tiny;
use proof::{image::blocks, report::level};
use render::stage::Stage;
use std::path::Path;

fn stage(text: &str) -> Stage {
    agree::stage(text, Path::new("."), None).unwrap()
}
fn runs(s: &Stage, search: Search, light: f32, samples: u32, seeds: u32) -> agree::Runs {
    let d = StandIn::open(Way::Simd(8)).unwrap();
    let mut flat = flatten_for(s, 0, Path::new("."), search).unwrap();
    assert_eq!(flat.needs.glints, search == Search::All);
    flat.gathers = false;
    let mut r = Renderer::new(&d, &flat).unwrap();
    r.follow_light(&d, &flat, light / samples as f32).unwrap();
    r.filter(0.5).unwrap();
    (0..seeds)
        .map(|k| {
            let shot = r.render(300 + k, samples).unwrap();
            assert_eq!(shot.broken, 0);
            blocks(&shot.frame, [1.0; 3])
        })
        .collect()
}

/// The scenes that `trace`'s own search is tested on, with mirrors that touch, move and
/// hold a lamp between them, against `trace` where it leaves all of it to luck. Once
/// without light paths, and once where those bring some of the same light.
#[test]
fn as_bright_as_by_luck() {
    let mut checks = vec![];
    for (what, text) in proof::glints::scenes() {
        if what.starts_with("egg") {
            continue;
        }
        let s = stage(&text);
        let (world, camera) = (agree::world(&s, Search::Never), s.camera(0));
        let theirs: agree::Runs = (0..12)
            .map(|k| {
                blocks(
                    &trace::render(
                        &world,
                        &camera,
                        &trace::Settings {
                            filter: 0.5,
                            seed: 900 + k,
                            samples: 512,
                            light_paths: 16.0,
                            adaptive: false,
                            gather: false,
                            spread: false,
                            weigh: false,
                            tracer: None,
                            ..s.settings(0)
                        },
                    )
                    .frame,
                    [1.0; 3],
                )
            })
            .collect();
        for light in [0.0, 16.0] {
            checks.extend(agree::verdicts(
                &format!("{what}, {light} light paths"),
                &runs(&s, Search::All, light, 512, 12),
                &theirs,
                s.scene.film.width,
            ));
        }
    }
    for c in &checks {
        println!("{} {}: {}", c.name, c.number(), c.note);
    }
    assert!(checks.iter().all(|c| c.pass(level(&checks))));
}

/// A silver ball over a small lamp that faces it, so that all the light on the table is
/// what the ball sends back. Without light paths, luck finds that rarely.
const MIRRORED: &str = r#"{ "film": { "width": 48, "height": 32 }, "camera": { "focal_mm": 60, "f_number": 1000, "views": [{ "eye": [0.5, -0.9, 0.6], "target": [0.1, 0, 0.05] }] }, "sky": { "even": { "nits": 0.5 } },
    "materials": { "table": { "matte": { "color": 0.5 } }, "ball": { "metal": { "kind": "silver", "roughness": 0 } }, "lamp": { "light": { "light": { "color": { "blackbody": 5200 }, "nits": 100000 } } } },
    "objects": [ { "name": "table", "shape": { "plane": {} }, "material": "table" }, { "name": "ball", "shape": { "sphere": { "center": [0, 0, 0.2], "radius": 0.08 } }, "material": "ball" },
      { "name": "lamp", "shape": { "disk": { "center": [0.02, 0, 0.01], "normal": [0, 0, 1], "radius": 0.03 } }, "material": "lamp" } ] }"#;
#[test]
fn less_noise_than_by_luck() {
    let s = stage(MIRRORED);
    let seen: Vec<[f64; 2]> = [Search::All, Search::Never]
        .into_iter()
        .map(|how| {
            let all = runs(&s, how, 0.0, 256, 64);
            let n = all.len() as f64;
            let (mut light, mut noise) = (0.0, 0.0);
            for b in 0..all[0].len() {
                let m = all.iter().map(|r| r[b][1]).sum::<f64>() / n;
                light += m;
                noise += all.iter().map(|r| (r[b][1] / m - 1.0).powi(2)).sum::<f64>() / (n - 1.0);
            }
            [light, noise / all[0].len() as f64]
        })
        .collect();
    println!(
        "light {:.4} of that by luck, variance {:.3} of it",
        seen[0][0] / seen[1][0],
        seen[0][1] / seen[1][1]
    );
    assert!((seen[0][0] / seen[1][0] - 1.0).abs() < 0.01 && seen[0][1] < 0.5 * seen[1][1]);
}

/// By the rule of `trace`: where luck does nearly as well, light is kept where it lands,
/// or there is nothing to search, the kernels are the ones without any of this.
#[test]
fn only_where_it_is_worth_its_time() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes");
    for (name, gather, want) in [
        ("first", false, false),
        ("gimbal", false, true),
        ("gimbal", true, false),
        ("titanium", false, false),
        ("knot", false, false),
    ] {
        let mut s = agree::stage(
            &std::fs::read_to_string(folder.join(format!("{name}.json"))).unwrap(),
            &folder,
            Some((480, 270)),
        )
        .unwrap();
        s.scene.film.gather = gather;
        assert_eq!(flatten(&s, 0, &folder).unwrap().needs.glints, want, "{name}");
    }
}

#[test]
fn pictures_match_bit_for_bit() {
    let scenes = proof::glints::scenes();
    let all: Vec<_> = [0, 1, 3, 5]
        .iter()
        .map(|&k: &usize| {
            (
                scenes[k].0,
                flatten_for(
                    &agree::stage(&scenes[k].1, Path::new("."), Some((32, 18))).unwrap(),
                    0,
                    Path::new("."),
                    Search::All,
                )
                .unwrap(),
            )
        })
        .collect();
    std::thread::scope(|s| {
        for (name, flat) in &all {
            s.spawn(move || {
                assert!(flat.needs.glints);
                let shot = |d: &dyn Device| {
                    let mut r = Renderer::new(d, flat).unwrap();
                    r.follow_light(d, flat, 0.5).unwrap();
                    let s = r.render(3, 16).unwrap();
                    (
                        s.frame.xyz.iter().flatten().map(|v| v.to_bits()).collect::<Vec<u32>>(),
                        s.rays,
                    )
                };
                let want = shot(&Reference(Tiny::Keep));
                let mut devices: Vec<Box<dyn Device>> = vec![
                    Box::new(StandIn::open(Way::Metal).unwrap()),
                    Box::new(StandIn::open(Way::Simd(4)).unwrap()),
                ];
                for n in [8, 16] {
                    if let Ok(s) = StandIn::open(Way::Simd(n)) {
                        devices.push(Box::new(s));
                    }
                }
                if let Ok(v) = Vulkan::open() {
                    devices.push(Box::new(v));
                }
                for d in devices {
                    assert!(shot(&*d) == want, "{name}: {}", d.name());
                }
            });
        }
    });
}
