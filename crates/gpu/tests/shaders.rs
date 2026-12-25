//! Materials that people write as Wasm modules, on every device here.

use gpu::device::{Device, Reference};
use gpu::{
    agree,
    picture::Renderer,
    scene::{flatten, Flat},
    standin::{StandIn, Way},
    vulkan::Vulkan,
    wasm::{Fused, Wasm},
};
use kernel::Tiny;
use std::path::Path;

fn devices() -> Vec<Box<dyn Device>> {
    let mut d: Vec<Box<dyn Device>> = vec![Box::new(StandIn::open(Way::Metal).expect("clang++"))];
    for n in [4, 8, 16] {
        if let Ok(s) = StandIn::open(Way::Simd(n)) {
            d.push(Box::new(s));
        }
    }
    if let Ok(v) = Vulkan::open() {
        d.push(Box::new(v));
    }
    if let Ok(w) = Wasm::open(Fused::Emulated) {
        d.push(Box::new(w));
        d.push(Box::new(Wasm { fused: Fused::Emulated, apart: true }));
    }
    d
}

fn flat(text: &str, size: (u32, u32)) -> Flat {
    let base = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scenes"));
    flatten(&agree::stage(text, base, Some(size)).unwrap(), 0, base).unwrap()
}

/// Three balls that wear a shader, and a glass one that throws light on them.
fn titanium() -> String {
    let s = include_str!("../../../scenes/titanium.json");
    let s = s.replacen("\"materials\": {", "\"materials\": { \"glass\": { \"glass\": {} },", 1);
    s.replacen("\"objects\": [", "\"objects\": [ { \"name\": \"ball\", \"shape\": { \"sphere\": { \"center\": [0.0, -0.06, 0.12], \"radius\": 0.03 } }, \"material\": \"glass\" },", 1)
}

/// A satin ring and ball from a shader file that throw light on the floor, which
/// light paths follow by way of them.
fn ring() -> String {
    r#"{ "camera": { "focal_mm": 40, "views": [{ "eye": [0, -0.6, 0.35], "target": [0, 0.02, 0.02] }] }, "sky": { "even": { "nits": 20 } },
        "materials": { "metal": { "shader": { "file": "shaders/metal.wasm", "with": { "roughness": 0.1 } } }, "floor": { "matte": { "color": 0.6 } }, "lamp": { "light": { "light": { "nits": 100000 } } } },
        "objects": [{ "name": "floor", "shape": { "plane": {} }, "material": "floor" }, { "name": "ball", "shape": { "sphere": { "center": [0.18, 0.05, 0.03], "radius": 0.03 } }, "material": "metal" },
            { "name": "ring", "shape": { "lathe": { "profile": [[0.1, 0], [0.104, 0], [0.104, 0.05], [0.1, 0.05]], "closed": true, "smooth": false, "around": 24 } }, "material": "metal" },
            { "name": "lamp", "shape": { "quad": { "corner": [-0.3, 0.1, 0.4], "u": [0, 0.04, 0], "v": [0.04, 0, 0.02] } }, "material": "lamp" }] }"#.into()
}

/// Lava, as a ball and as triangles, under a shader's sky, with a silver ball
/// that light paths are sent to and a built-in lamp beside.
fn dusk() -> String {
    let s = include_str!("../../../scenes/dusk.json");
    let s = s.replacen(
        "\"materials\": {",
        "\"materials\": { \"lamp\": { \"light\": { \"light\": { \"nits\": 3000 } } },",
        1,
    );
    s.replacen("\"objects\": [", "\"objects\": [ { \"name\": \"lamp\", \"shape\": { \"disk\": { \"center\": [0.05, 0.1, 0.2], \"normal\": [0, 0, -1], \"radius\": 0.03 } }, \"material\": \"lamp\" },", 1)
}

/// Our matte and our varnish, coloured by a pattern file, turned, scaled and on
/// triangles, beside one with an even colour, and lit by way of a silver ball.
fn boards() -> String {
    r#"{ "camera": { "focal_mm": 40, "views": [{ "eye": [0, -0.6, 0.35], "target": [0, 0.02, 0.02] }] }, "sky": { "even": { "nits": 20 } }, "clock": { "frames": 2, "fps": 24 },
        "materials": { "raw": { "matte": { "color": { "shader": { "file": "shaders/wood.wasm", "with": { "ring": 0.02 } } } } }, "varnish": { "glossy": { "color": { "shader": { "file": "shaders/wood.wasm" } }, "roughness": 0.1 } },
            "grey": { "glossy": { "color": 0.4 } }, "silver": { "metal": { "kind": "silver", "roughness": 0.05 } }, "lamp": { "light": { "light": { "nits": 100000 } } } },
        "objects": [{ "name": "floor", "shape": { "plane": {} }, "material": "raw" }, { "name": "ball", "shape": { "sphere": { "radius": 0.02 } }, "place": [{ "scale": [2, 2, 2], "turns": [{ "axis": [1, 0, 1], "degrees": 30 }], "move_to": [0.1, 0.05, 0.04] }, { "time": 0.5, "scale": [2, 2, 2], "turns": [{ "axis": [1, 0, 1], "degrees": 60 }], "move_to": [0.3, 0.05, 0.04] }], "material": "varnish" },
            { "name": "box", "shape": { "box": { "size": [0.08, 0.06, 0.04], "bevel": 0.004 } }, "place": [{ "move_to": [-0.08, 0, 0.02] }], "material": "varnish" }, { "name": "grey", "shape": { "sphere": { "center": [0, -0.12, 0.03], "radius": 0.03 } }, "material": "grey" },
            { "name": "mirror", "shape": { "sphere": { "center": [0, 0.12, 0.05], "radius": 0.05 } }, "material": "silver" },
            { "name": "lamp", "shape": { "quad": { "corner": [-0.3, 0.1, 0.4], "u": [0, 0.04, 0], "v": [0.04, 0, 0.02] } }, "material": "lamp" }] }"#.into()
}
#[test]
fn a_pattern_on_our_materials_gives_the_same_bits_everywhere() {
    assert_eq!(flat(&boards(), (8, 4)).needs.patterns, 1);
    same_bits(&boards());
}

#[test]
fn a_shader_gives_the_same_bits_everywhere() {
    same_bits(&titanium());
}
#[test]
fn a_sky_and_lamps_from_shaders_give_the_same_bits_everywhere() {
    same_bits(&dusk());
}

#[test]
fn light_thrown_by_a_sharp_shader_is_the_same_everywhere() {
    assert!(flat(&ring(), (8, 4)).needs.sharp_shaders);
    same_bits(&ring());
}

/// The interpreter refuses to read past the end of a map, whichever its size and
/// however many bright places it has. Compiled code would do it unseen.
#[test]
fn no_sky_is_read_past_its_end() {
    let old = r#""file": "shaders/air.wasm", "with": { "height": 3, "towards": 40 }"#;
    assert!(dusk().contains(old));
    let mut kinds = std::collections::BTreeSet::new();
    for sky in [
        r#""file": "shaders/air.wasm", "with": { "height": 40 }"#,
        r#""file": "shaders/air.wasm", "with": { "height": -3 }"#,
        r#""file": "shaders/dome.wasm""#,
        r#""file": "../crates/shader/tests/skies/right.wasm""#,
        r#""file": "../crates/shader/tests/skies/many.wasm""#,
        r#""file": "../crates/shader/tests/skies/small.wasm""#,
        r#""file": "../crates/shader/tests/skies/plain.wasm""#,
    ] {
        let flat = flat(&dusk().replace(old, sky), (32, 18));
        let map = &flat.buffers["heaven"];
        kinds.insert((map[0], map[1]));
        Renderer::new(&Reference(Tiny::Keep), &flat)
            .unwrap()
            .slice(2, 5, 12)
            .unwrap_or_else(|e| panic!("{sky}: {e}"));
    }
    eprintln!("cells a side and places: {kinds:?}");
    assert!(kinds.len() >= 3);
}

/// The ring, seen through a lens from a shader file.
fn through(lens: &str) -> String {
    ring().replacen(
        r#""focal_mm": 40,"#,
        &format!(
            r#""focal_mm": 40, "f_number": 2, "lens": {{ "shader": {{ "file": {lens:?} }} }},"#
        ),
        1,
    )
}
#[test]
fn a_lens_gives_the_same_bits_everywhere() {
    let one = through("shaders/cinema.wasm");
    assert!(flat(&one, (8, 4)).follows);
    same_bits(&one);
}
#[test]
fn a_lens_that_parts_colours_gives_the_same_bits_everywhere() {
    // With things that move, and light that a mirror throws.
    let one = boards().replacen(
        r#""focal_mm": 40,"#,
        r#""focal_mm": 40, "f_number": 2, "lens": { "shader": { "file": "shaders/loupe.wasm" } },"#,
        1,
    );
    assert!(flat(&one, (8, 4)).needs.fringes);
    same_bits(&one);
}

/// Light that a metal ring throws, seen through a lens: as much of it when it is
/// followed from the lamp back through the lens as when only the camera looks
/// for it. And our own ideal lens, written as a shader, is as bright as itself.
#[test]
fn light_comes_back_through_a_lens() {
    let d = StandIn::open(Way::Simd(16)).or_else(|_| StandIn::open(Way::Simd(8))).unwrap();
    let light = |flat: &Flat, rate: f32, samples: u32| {
        const RUNS: u32 = 8;
        let flat = flat.clone();
        let mut r = Renderer::new(&d, &flat).unwrap();
        assert_eq!(r.follow_light(&d, &flat, rate).unwrap(), rate > 0.0 && flat.follows);
        let all: Vec<f64> = (0..RUNS)
            .map(|k| r.render(7 + k, samples).unwrap().frame.xyz.iter().map(|p| p[1] as f64).sum())
            .collect();
        let mean = all.iter().sum::<f64>() / RUNS as f64;
        (
            mean,
            (all.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (RUNS * (RUNS - 1)) as f64)
                .sqrt(),
        )
    };
    let near = |what: &str, (a, ea): (f64, f64), (b, eb): (f64, f64)| {
        let error = ea.hypot(eb) / a;
        println!(
            "{what}: light in ratio {:.4} +- {error:.4}, errors {:.5} and {:.5}",
            b / a,
            ea / a,
            eb / b
        );
        assert!(
            a > 0.0 && error < 0.015 && (b / a - 1.0).abs() < 4.0 * error + 0.001,
            "{what}: {a} against {b}"
        );
    };
    for lens in ["fisheye", "cinema", "tilt", "loupe"] {
        let f = flat(&through(&format!("shaders/{lens}.wasm")), (48, 32));
        near(lens, light(&f, 0.0, 1024), light(&f, 2.0, 128));
    }
    let own = flat(
        &ring().replacen(r#""focal_mm": 40,"#, r#""focal_mm": 40, "f_number": 2,"#, 1),
        (48, 32),
    );
    let same = flat(&through("../crates/shader/tests/lenses/right.wasm"), (48, 32));
    near("ideal, camera alone", light(&own, 0.0, 1024), light(&same, 0.0, 1024));
    near("ideal, both ways", light(&own, 2.0, 256), light(&same, 2.0, 256));
    // One that cannot be run backwards goes without, and loses nothing.
    let twice = flat(&through("../crates/shader/tests/lenses/twice.wasm"), (48, 32));
    assert!(!twice.follows);
    near("twice", light(&twice, 0.0, 1024), light(&twice, 2.0, 1024));
}

fn same_bits(scene: &str) {
    let flat = flat(scene, (32, 18));
    let film = |d: &dyn Device| Renderer::new(d, &flat).unwrap().slice(2, 5, 12).unwrap().0;
    let light = |d: &dyn Device| {
        let mut k = Renderer::new(d, &flat).unwrap();
        k.follow_light(d, &flat, 1.0).unwrap();
        k.sparks(3, 0, 4_000).unwrap().0
    };
    let r = Reference(Tiny::Keep);
    let (want, sparks) = (film(&r), light(&r));
    assert!(sparks.iter().any(|w| *w != 0), "no light path arrived");
    for d in devices() {
        eprintln!("{}", d.name());
        assert!(film(&*d) == want, "{}", d.name());
        assert!(light(&*d) == sparks, "{}: light paths", d.name());
    }
}

/// Light that a shader's metal throws on a shader's table, seen in a mirror: as
/// much of it when what landed close by is added up as when it is not.
#[test]
fn light_that_lands_on_a_shader_is_kept_as_bright() {
    let text = r#"{ "camera": { "focal_mm": 190, "f_number": 1000, "views": [{ "eye": [0, -4, 2.6], "target": [1, 4, 0] }] }, "sky": { "even": { "nits": 6 } },
        "materials": { "table": { "shader": { "file": "../crates/shader/shaders/matte.wasm" } }, "ball": { "shader": { "file": "shaders/metal.wasm", "with": { "roughness": 0.1 } } }, "mirror": { "metal": { "kind": "silver", "roughness": 0 } }, "lamp": { "light": { "light": { "nits": 9000 } } } },
        "objects": [{ "name": "table", "shape": { "disk": { "center": [0, 0, 0], "normal": [0, 0, 1], "radius": 1.8 } }, "material": "table" }, { "name": "ball", "shape": { "sphere": { "center": [0, 0, 0.7], "radius": 0.4 } }, "material": "ball" },
            { "name": "mirror", "shape": { "disk": { "center": [0, 2, 1], "normal": [0, -1, 0], "radius": 2 } }, "material": "mirror" }, { "name": "lamp", "shape": { "disk": { "center": [-2, 0, 2.2], "normal": [1.3, 0, -1], "radius": 0.5 } }, "material": "lamp" }] }"#;
    let flat = flat(text, (96, 64));
    assert!(flat.gathers);
    let d = StandIn::open(Way::Simd(8)).unwrap();
    const RUNS: u32 = 16;
    let [(a, va), (b, vb)] = [false, true].map(|gathers| {
        let flat = Flat { gathers, ..flat.clone() };
        let mut r = Renderer::new(&d, &flat).unwrap();
        assert!(r.follow_light(&d, &flat, 0.25).unwrap());
        let all: Vec<f64> = (0..RUNS)
            .map(|k| r.render(7 + k, 64).unwrap().frame.xyz.iter().map(|p| p[1] as f64).sum())
            .collect();
        let mean = all.iter().sum::<f64>() / RUNS as f64;
        (mean, all.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (RUNS * (RUNS - 1)) as f64)
    });
    let error = (va + vb).sqrt() / a;
    println!("light in ratio {:.4} +- {error:.4}", b / a);
    assert!(a > 0.0 && (b / a - 1.0).abs() < 4.0 * error + 0.003, "{a} against {b}");
}

/// A sky that the camera sees dimmer, or brighter, than its light is: what is
/// seen of it straight from the camera changes, and not one bit of the rest, not
/// even what shows in a mirror or through glass. Without `spread`, which goes by
/// how bright the whole picture is.
#[test]
fn a_sky_seen_dimmer_casts_the_same_light() {
    const SIZE: (u32, u32) = (96, 54);
    let base = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scenes"));
    let scene = |sky: &str, seen: f64| {
        let s = dusk().replacen(r#""shader": { "file": "shaders/air.wasm", "with": { "height": 3, "towards": 40 } }"#, sky, 1).replacen("\"materials\": {", &format!("\"sky_seen\": {seen}, \"materials\": {{ \"glass\": {{ \"glass\": {{}} }},"), 1);
        assert!(s.contains(sky));
        let s = s.replacen("\"objects\": [", "\"objects\": [ { \"name\": \"drop\", \"shape\": { \"sphere\": { \"center\": [-0.2, 0.0, 0.05], \"radius\": 0.04 } }, \"material\": \"glass\" },", 1);
        agree::stage(&s, base, Some(SIZE)).unwrap()
    };
    let d = StandIn::open(Way::Simd(16)).or_else(|_| StandIn::open(Way::Simd(8))).unwrap();
    let fast = |s: &render::stage::Stage| {
        let f = flatten(s, 0, base).unwrap();
        let mut r = Renderer::new(&d, &f).unwrap();
        r.follow_light(&d, &f, 1.0).unwrap();
        r.filter(0.5).unwrap();
        r.render(3, 32).unwrap().frame.xyz
    };
    let exact = |s: &render::stage::Stage, batched: bool| {
        let own = s.settings(0);
        trace::render(
            &s.world(0),
            &s.camera(0),
            &trace::Settings {
                filter: 0.5,
                seed: 3,
                samples: 32,
                adaptive: false,
                spread: false,
                tracer: if batched { own.tracer.clone() } else { None },
                ..own
            },
        )
        .frame
        .xyz
    };
    let engines: [(&str, &dyn Fn(&render::stage::Stage) -> Vec<[f32; 3]>); 3] = [
        ("the kernels", &fast),
        ("trace", &|s| exact(s, false)),
        ("trace, in batches", &|s| exact(s, true)),
    ];
    for (name, sky) in [
        (
            "a shader's",
            r#""shader": { "file": "shaders/air.wasm", "with": { "height": 3, "towards": 40 } }"#,
        ),
        ("an even", r#""even": { "nits": 90 }"#),
        ("a gradient", r#""gradient": { "horizon": { "nits": 200 }, "zenith": { "nits": 50 } }"#),
    ] {
        for (engine, draw) in engines {
            let [one, none, dim, bright] =
                [1.0, 0.0, 0.25, 3.0].map(|seen| draw(&scene(sky, seen)));
            let (mut covered, mut open) = (0, 0);
            for i in 0..one.len() {
                if one[i] == none[i] {
                    covered += 1;
                    assert!(dim[i] == one[i] && bright[i] == one[i], "{name}, {engine}: pixel {i}");
                } else {
                    open += (none[i] == [0.0; 3]) as u32;
                    for (seen, got) in [(0.25, &dim), (3.0, &bright)] {
                        for c in 0..3 {
                            let want = none[i][c] + seen * (one[i][c] - none[i][c]);
                            assert!(
                                (got[i][c] - want).abs() <= 1e-4 * want.abs().max(one[i][c].abs()),
                                "{name}, {engine}: pixel {i} is {:?} for {want}",
                                got[i]
                            );
                        }
                    }
                }
            }
            println!("{name}, {engine}: {covered} pixels without a straight view of the sky, {open} with nothing else, of {}", one.len());
            assert!(covered > one.len() / 4 && open as usize > one.len() / 10);
        }
    }
}
#[test]
fn a_sky_seen_dimmer_gives_the_same_bits_everywhere() {
    same_bits(&dusk().replacen("\"materials\": {", "\"sky_seen\": 0.25, \"materials\": {", 1));
}

/// Metal and varnish as rough as a pattern says, one with its colour from another,
/// on a sea that a shader moves with the time, while the ball turns.
fn worn() -> String {
    let rough = |with: &str| {
        format!(r#"{{ "shader": {{ "file": "shaders/smudge.wasm", "with": {{ {with} }} }} }}"#)
    };
    boards().replacen(r#""roughness": 0.1 }"#, &format!(r#""roughness": {} }}"#, rough("\"clean\": 0.02")), 1).replacen(r#""roughness": 0.05 }"#, &format!(r#""roughness": {} }}"#, rough("\"cover\": 0.2")), 1)
        .replacen(r#""raw": { "matte": { "color": { "shader": { "file": "shaders/wood.wasm", "with": { "ring": 0.02 } } } } }"#, r#""raw": { "shader": { "file": "shaders/water.wasm" } }"#, 1)
}
#[test]
fn roughness_from_a_pattern_and_time_give_the_same_bits_everywhere() {
    let f = flat(&worn(), (8, 4));
    assert!(f.needs.rubs && f.needs.clock && f.needs.patterns == 2, "{:?}", f.needs);
    same_bits(&worn());
}
/// Those that give the same everywhere are the surface that is as rough all over,
/// at a roughness that was worked out and at others.
#[test]
fn an_even_roughness_from_a_pattern_is_that_roughness() {
    let d = StandIn::open(Way::Simd(16)).or_else(|_| StandIn::open(Way::Simd(8))).unwrap();
    let scene = |rough: &str| {
        format!(
            r#"{{ "camera": {{ "focal_mm": 40, "views": [{{ "eye": [0, -0.6, 0.35], "target": [0, 0.02, 0.02] }}] }}, "sky": {{ "gradient": {{ "horizon": {{ "nits": 200 }}, "zenith": {{ "nits": 20 }} }} }},
        "materials": {{ "floor": {{ "glossy": {{ "color": 0.4, "roughness": {rough} }} }}, "metal": {{ "metal": {{ "kind": "copper", "roughness": {rough} }} }}, "lamp": {{ "light": {{ "light": {{ "nits": 10000 }} }} }} }},
        "objects": [{{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }}, {{ "name": "ball", "shape": {{ "sphere": {{ "center": [0, 0, 0.06], "radius": 0.06 }} }}, "material": "metal" }},
            {{ "name": "lamp", "shape": {{ "quad": {{ "corner": [-0.3, 0.1, 0.4], "u": [0, 0.1, 0], "v": [0.1, 0, 0.05] }} }}, "material": "lamp" }}] }}"#
        )
    };
    for v in [0.0625, 0.13, 0.31, 0.8] {
        let light = |rough: String| {
            let f = flat(&scene(&rough), (96, 54));
            let mut r = Renderer::new(&d, &f).unwrap();
            r.follow_light(&d, &f, 1.0).unwrap();
            r.render(3, 256).unwrap().frame.xyz.iter().map(|p| p[1] as f64).sum::<f64>()
        };
        let (a, b) = (
            light(v.to_string()),
            light(format!(
                r#"{{ "shader": {{ "file": "../crates/shader/tests/patterns/number.wasm", "with": {{ "much": {v} }} }} }}"#
            )),
        );
        println!("{v}: {:.5}", b / a);
        assert!((b / a - 1.0).abs() < 1e-3, "{v}: {a} {b}");
    }
}

/// Lamps that glow from fine cracks, of every kind a lamp can be, over gold that
/// throws their light on.
fn cracked() -> String {
    let lava = r#""shader": { "file": "../crates/shader/shaders/lava.wasm", "with": { "size": 0.03, "cool": 300, "crack": 0.08, "strength": 30 } }"#;
    format!(
        r#"{{ "film": {{ "bounces": 6, "light_paths": 16 }}, "camera": {{ "focal_mm": 35, "views": [{{ "eye": [0, -0.9, 0.5], "target": [0, 0.05, 0.05] }}] }}, "sky": {{ "even": {{ "nits": 0.05 }} }},
        "materials": {{ "lava": {{ {lava} }}, "gold": {{ "metal": {{ "kind": "gold", "roughness": 0.1 }} }}, "white": {{ "matte": {{ "color": 0.7 }} }} }},
        "objects": [{{ "name": "ball", "shape": {{ "sphere": {{ "center": [0.1, -0.02, 0.25], "radius": 0.05 }} }}, "material": "lava" }},
            {{ "name": "sheet", "shape": {{ "quad": {{ "corner": [-0.3, 0.3, 0.3], "u": [0.2, 0, 0], "v": [0, 0, -0.15] }} }}, "material": "lava" }},
            {{ "name": "plate", "shape": {{ "disk": {{ "center": [0.3, 0.2, 0.3], "normal": [-1, -1, -1], "radius": 0.06 }} }}, "material": "lava" }},
            {{ "name": "box", "shape": {{ "box": {{ "size": [0.06, 0.06, 0.06] }} }}, "place": [{{ "move_to": [-0.15, -0.05, 0.25], "turns": [{{ "axis": [0, 1, 0.3], "degrees": 30 }}] }}], "material": "lava" }},
            {{ "name": "coin", "shape": {{ "sphere": {{ "center": [0, 0.1, 0.06], "radius": 0.06 }} }}, "material": "gold" }},
            {{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "white" }}] }}"#
    )
}
#[test]
fn lamps_that_are_far_from_even_give_the_same_bits_everywhere() {
    assert!(flat(&cracked(), (8, 4)).needs.spots);
    same_bits(&cracked());
}
