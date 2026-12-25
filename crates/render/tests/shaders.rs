//! Materials, lamps and skies from shader files, as a scene names them.

use render::{limits::Limits, stage::Stage};
use std::path::Path;

fn read(shader: &str, limits: &Limits) -> Result<Stage, String> {
    let text = format!(
        r#"{{ "camera": {{ "views": [{{ "eye": [0, -1, 0.3], "target": [0, 0, 0] }}] }},
        "sky": {{ "even": {{ "nits": 100 }} }},
        "materials": {{ "it": {{ "shader": {shader} }} }},
        "objects": [{{ "name": "ball", "shape": {{ "sphere": {{ "radius": 0.1 }} }}, "material": "it" }}] }}"#
    );
    Stage::read_within(&text, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader")), limits)
        .map_err(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
}
fn wrong(shader: &str) -> String {
    read(shader, &Limits::OPEN).err().expect("it is refused")
}

#[test]
fn a_mistake_is_told_where_it_is() {
    assert!(read(r#"{ "file": "shaders/tempered.wasm", "with": { "thickness": 200, "n": { "points": [[400, 2.1], [700, 2.8]] } } }"#, &Limits::OPEN).is_ok());
    for (shader, at, says) in [
        (r#"{ "file": "shaders/nowhere.wasm" }"#, "materials.it.shader.file", "cannot read"),
        (r#"{ "file": "shaders/tempered.rs" }"#, "materials.it.shader.file", "not a Wasm file"),
        (
            r#"{ "file": "shaders/tempered.wasm", "with": { "thicknes": 1 } }"#,
            "materials.it.shader.with",
            "it has thickness, drift",
        ),
        (
            r#"{ "file": "shaders/tempered.wasm", "with": { "thickness": 5000 } }"#,
            "materials.it.shader.with",
            "from 0 to 2000",
        ),
        (
            r#"{ "file": "tests/wrong/bright.wasm" }"#,
            "materials.it.shader",
            "times the light it gets",
        ),
        (r#"{ "file": "tests/wrong/density.wasm" }"#, "materials.it.shader", "disagree"),
        (
            r#"{ "file": "shaders/stone.wasm", "turns": 3 }"#,
            "materials.it.shader",
            "ran out of turns",
        ),
    ] {
        let e = wrong(shader);
        assert!(e.contains(at) && e.contains(says), "{shader}\n{e}");
    }
}

#[test]
fn limits_set_the_most() {
    assert!(read(r#"{ "file": "shaders/stone.wasm" }"#, &Limits::HOSTED).is_ok());
    let e =
        read(r#"{ "file": "shaders/stone.wasm", "turns": 4096 }"#, &Limits::HOSTED).err().unwrap();
    assert!(e.contains("the most is 250000"), "{e}");
    let e = read(r#"{ "file": "shaders/stone.wasm", "turns": 100000 }"#, &Limits::HOSTED)
        .err()
        .unwrap();
    assert!(e.contains("turns"), "{e}");
}

/// What a scene writes comes back the same.
#[test]
fn it_is_written_as_it_was_read() {
    let s = read(r#"{ "file": "shaders/tempered.wasm", "turns": 9, "with": { "thickness": 200, "k": 3.5 } }"#, &Limits::OPEN).unwrap();
    let again = render::scene::write(&s.scene);
    let t =
        Stage::read(&again, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader"))).unwrap();
    assert_eq!(render::scene::write(&t.scene), again);
    assert_eq!(s.shaders["it"].row, t.shaders["it"].row);
}

/// Paint covers a shader as it does anything else.
#[test]
fn paint_goes_over_a_shader() {
    use trace::basic::Glow;
    let mut s = read(r#"{ "file": "shaders/tempered.wasm" }"#, &Limits::OPEN).unwrap();
    assert!(!s.world(0).objects[0].material.emits());
    assert!(s.paint(
        "it",
        std::sync::Arc::new(Glow { radiance: std::sync::Arc::new(1.0), two_sided: true })
    ));
    assert!(s.world(0).objects[0].material.emits(), "the shader still shows");
    assert!(!s.paint(
        "nothing of that name",
        std::sync::Arc::new(Glow { radiance: std::sync::Arc::new(1.0), two_sided: true })
    ));
}

/// `read_with` may leave out one trial, for scenes that went through it before.
#[test]
fn trust_covers_the_light_alone() {
    let folder = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader"));
    let scene = |shader: &str| {
        format!(
            r#"{{ "camera": {{ "views": [{{ "eye": [0, -1, 0.3], "target": [0, 0, 0] }}] }}, "materials": {{ "it": {{ "shader": {shader} }} }},
        "objects": [{{ "name": "ball", "shape": {{ "sphere": {{ "radius": 0.1 }} }}, "material": "it" }}] }}"#
        )
    };
    let read = |shader: &str, trusting| {
        Stage::read_with(&scene(shader), folder, &Limits::HOSTED, trusting).is_ok()
    };
    let bright = r#"{ "file": "tests/wrong/bright.wasm" }"#;
    assert!(!read(bright, false) && read(bright, true));
    // The limits hold all the same, and so do the rules for files.
    assert!(!read(r#"{ "file": "shaders/stone.wasm", "turns": 4096 }"#, true));
    assert!(!read(r#"{ "file": "shaders/tempered.rs" }"#, true));
}

fn under(sky: &str, limits: &Limits) -> Result<Stage, String> {
    let text = format!(
        r#"{{ "camera": {{ "views": [{{ "eye": [0, -1, 0.3], "target": [0, 0, 0] }}] }}, "sky": {{ "shader": {sky} }}, "materials": {{ "it": {{ "matte": {{ "color": 0.5 }} }} }},
        "objects": [{{ "name": "ball", "shape": {{ "sphere": {{ "radius": 0.1 }} }}, "material": "it" }}] }}"#
    );
    Stage::read_within(&text, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader")), limits)
        .map_err(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
}

#[test]
fn a_sky_is_read_and_its_mistakes_told() {
    let s = under(r#"{ "file": "shaders/dome.wasm", "with": { "sun": { "color": { "blackbody": 5778 }, "nits": 1.6e9 }, "zenith": 800 } }"#, &Limits::OPEN).unwrap();
    let again = render::scene::write(&s.scene);
    let t =
        Stage::read(&again, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader"))).unwrap();
    assert_eq!(render::scene::write(&t.scene), again);
    let (a, b) = (s.heaven.unwrap(), t.heaven.unwrap());
    assert_eq!((&a.ready.row, a.map.places.len()), (&b.ready.row, 1));
    for (sky, at, says) in [
        (
            r#"{ "file": "shaders/tempered.wasm" }"#,
            "sky.shader.file",
            "is a material; what is wanted here is a sky",
        ),
        (r#"{ "file": "tests/skies/nan.wasm" }"#, "sky.shader", "gives NaN"),
        (r#"{ "file": "tests/skies/endless.wasm" }"#, "sky.shader", "ran out of turns"),
        (
            r#"{ "file": "shaders/dome.wasm", "with": { "sun": { "points": [[400, 1], [700, 2]] } } }"#,
            "sky.shader.with",
            "sun is a light",
        ),
        (
            r#"{ "file": "shaders/dome.wasm", "with": { "height": { "nits": 3 } } }"#,
            "sky.shader.with",
            "height is a single number",
        ),
    ] {
        let e = under(sky, &Limits::OPEN).err().expect("it is refused");
        assert!(e.contains(at) && e.contains(says), "{sky}\n{e}");
    }
    assert!(wrong(r#"{ "file": "shaders/dome.wasm" }"#)
        .contains("is a sky; what is wanted here is a material"));
    assert!(read(r#"{ "file": "shaders/lava.wasm" }"#, &Limits::OPEN).is_ok());
}

#[test]
fn limits_hold_for_skies_too() {
    let e =
        under(r#"{ "file": "shaders/air.wasm", "turns": 4096 }"#, &Limits::HOSTED).err().unwrap();
    assert!(e.contains("the most is 250000"), "{e}");
    assert!(under(r#"{ "file": "shaders/air.wasm", "turns": 48 }"#, &Limits::HOSTED).is_ok());
}

fn painted(material: &str, limits: &Limits) -> Result<Stage, String> {
    let text = format!(
        r#"{{ "camera": {{ "views": [{{ "eye": [0, -1, 0.3], "target": [0, 0, 0] }}] }}, "sky": {{ "even": {{ "nits": 100 }} }}, "materials": {{ "it": {material} }},
        "objects": [{{ "name": "ball", "shape": {{ "sphere": {{ "radius": 0.1 }} }}, "material": "it" }}] }}"#
    );
    Stage::read_within(&text, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader")), limits)
        .map_err(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
}
#[test]
fn a_pattern_colours_our_materials_and_its_mistakes_are_told() {
    let matte = |file: &str| {
        format!(r#"{{ "matte": {{ "color": {{ "shader": {{ "file": "{file}" }} }} }} }}"#)
    };
    let glossy = r#"{ "glossy": { "color": { "shader": { "file": "shaders/wood.wasm", "with": { "ring": 0.01, "early": { "rgb": [0.7, 0.5, 0.3] } } } }, "roughness": 0.2 } }"#;
    for m in [&matte("shaders/wood.wasm")[..], glossy] {
        let s = painted(m, &Limits::HOSTED).unwrap();
        let again = render::scene::write(&s.scene);
        let t = Stage::read(&again, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader")))
            .unwrap();
        assert_eq!(render::scene::write(&t.scene), again);
        assert_eq!(s.dyes["it"].row, t.dyes["it"].row);
    }
    for (m, at, says) in [
        (matte("shaders/metal.wasm"), "materials.it.matte.color.shader.file", "is a material; what is wanted here is a pattern"),
        (matte("tests/patterns/number.wasm"), "materials.it.matte.color.shader.file", "exports no `color`"),
        (matte("tests/patterns/nan.wasm"), "materials.it.matte.color.shader", "gives NaN"),
        (matte("tests/patterns/endless.wasm"), "materials.it.matte.color.shader", "ran out of turns"),
        (r#"{ "shader": { "file": "shaders/wood.wasm" } }"#.into(), "materials.it.shader.file", "is a pattern"),
        (r#"{ "metal": { "kind": "gold", "roughness": { "shader": { "file": "shaders/wood.wasm" } } } }"#.into(), "materials.it.metal.roughness.shader.file", "exports no `number`"),
        (r#"{ "glossy": { "color": 0.5, "roughness": { "shader": { "file": "shaders/metal.wasm" } } } }"#.into(), "materials.it.glossy.roughness.shader.file", "is a material"),
        (r#"{ "glossy": { "color": 0.5, "roughness": "dull" } }"#.into(), "materials.it.glossy.roughness", "expected a number"),
        (r#"{ "lacquered": { "metal": { "kind": "gold", "roughness": { "shader": { "file": "tests/patterns/number.wasm" } } } } }"#.into(), "materials.it.lacquered.metal.roughness", "works on bare metal"),
    ] { let e = painted(&m, &Limits::OPEN).err().expect("it is refused"); assert!(e.contains(at) && e.contains(says), "{m}\n{e}"); }
}

/// A pattern in a scene looks the same in `trace` as the colour it gives.
#[test]
fn an_even_pattern_is_an_even_colour() {
    let mean = |m: &str| {
        let s = painted(m, &Limits::OPEN).unwrap();
        let shot = trace::render(
            &s.world(0),
            &s.camera(0),
            &trace::Settings { width: 32, height: 24, samples: 64, ..s.settings(0) },
        );
        shot.frame.xyz.iter().map(|p| p[1] as f64).sum::<f64>()
    };
    let (a, b) = (
        mean(
            r#"{ "glossy": { "color": { "shader": { "file": "tests/patterns/right.wasm", "with": { "base": 0.4 } } }, "roughness": 0.2 } }"#,
        ),
        mean(r#"{ "glossy": { "color": 0.4, "roughness": 0.2 } }"#),
    );
    assert!((a / b - 1.0).abs() < 1e-6, "{a} {b}");
}

/// One that gives the same roughness everywhere is that roughness, alone and with
/// a colour from another pattern.
#[test]
fn an_even_roughness_is_that_roughness() {
    let mean = |m: &str| {
        let s = painted(m, &Limits::HOSTED).unwrap();
        assert_eq!(
            render::scene::write(&render::scene::parse(&render::scene::write(&s.scene)).unwrap()),
            render::scene::write(&s.scene)
        );
        let shot = trace::render(
            &s.world(0),
            &s.camera(0),
            &trace::Settings {
                width: 32,
                height: 24,
                samples: 256,
                adaptive: false,
                ..s.settings(0)
            },
        );
        (shot.frame.xyz.iter().map(|p| p[1] as f64).sum::<f64>(), s)
    };
    let even = |v: f64| {
        format!(
            r#"{{ "shader": {{ "file": "tests/patterns/number.wasm", "with": {{ "much": {v} }} }} }}"#
        )
    };
    for v in [0.0, 0.07, 0.3, 0.77] {
        for (what, form) in [
            ("metal", r#"{ "metal": { "kind": "copper", "roughness": ROUGH } }"#),
            ("varnish", r#"{ "glossy": { "color": 0.4, "roughness": ROUGH } }"#),
            (
                "both",
                r#"{ "glossy": { "color": { "shader": { "file": "tests/patterns/right.wasm", "with": { "base": 0.4 } } }, "roughness": ROUGH } }"#,
            ),
        ] {
            let ((a, s), (b, _)) = (
                mean(&form.replace("ROUGH", &even(v))),
                mean(&form.replace("ROUGH", &v.max(0.001).to_string())),
            );
            println!("{what} {v}: {:.5}", a / b);
            assert!((a / b - 1.0).abs() < 2e-3, "{what} {v}: {a} {b}");
            assert_eq!((s.rubs.len(), s.dyes.len()), (1, (what == "both") as usize));
            assert_eq!(s.world(0).objects[0].material.focuses(), what == "metal" && v <= 0.25);
        }
    }
}

fn carved(shape: &str, limits: &Limits) -> Result<Stage, String> {
    let text = format!(
        r#"{{ "camera": {{ "views": [{{ "eye": [0, -1, 0.3], "target": [0, 0, 0] }}] }}, "sky": {{ "even": {{ "nits": 100 }} }}, "materials": {{ "it": {{ "matte": {{ "color": 0.5 }} }} }},
        "objects": [{{ "name": "a", "shape": {{ "shader": {shape} }}, "material": "it" }}, {{ "name": "b", "shape": {{ "shader": {shape} }}, "material": "it", "place": [{{ "move_to": [0.2, 0, 0] }}] }}] }}"#
    );
    Stage::read_within(&text, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader")), limits)
        .map_err(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
}
#[test]
fn a_shape_is_made_once_and_its_mistakes_are_told() {
    let s = carved(
        r#"{ "file": "tests/shapes/ball.wasm", "with": { "size": 0.04 }, "detail": 0.002 }"#,
        &Limits::HOSTED,
    )
    .unwrap();
    let again = render::scene::write(&s.scene);
    assert_eq!(render::scene::write(&render::scene::parse(&again).unwrap()), again);
    let [Some(a), Some(b)] = &s.solids[..] else { panic!("two shapes") };
    assert!(
        std::sync::Arc::ptr_eq(&a.mesh, &b.mesh)
            && a.mesh.positions.iter().all(|p| (p.length() - 0.04).abs() < 1e-4)
    );
    for (shape, limits, at, says) in [
        (
            r#"{ "file": "shaders/metal.wasm" }"#,
            Limits::OPEN,
            "objects[0].shape.shader.file",
            "is a material; what is wanted here is a shape",
        ),
        (
            r#"{ "file": "tests/shapes/jump.wasm" }"#,
            Limits::OPEN,
            "objects[0].shape.shader",
            "it jumps",
        ),
        (
            r#"{ "file": "tests/shapes/ball.wasm", "with": { "sise": 1 } }"#,
            Limits::OPEN,
            "objects[0].shape.shader.with",
            "it has size",
        ),
        (
            r#"{ "file": "tests/shapes/ball.wasm", "detail": 0 }"#,
            Limits::OPEN,
            "objects[0].shape.shader",
            "at least 4",
        ),
        (
            r#"{ "file": "tests/shapes/ball.wasm", "detail": 0.00001 }"#,
            Limits::HOSTED,
            "objects[0].shape.shader",
            "A larger `detail` takes fewer",
        ),
        (
            r#"{ "file": "shaders/bulb.wasm" }"#,
            Limits::HOSTED,
            "objects[0].shape.shader",
            "more than 4e9 operations",
        ),
    ] {
        let e = carved(shape, &limits).err().expect("it is refused");
        assert!(e.contains(at) && e.contains(says), "{shape}\n{e}");
    }
    assert!(wrong(r#"{ "file": "tests/shapes/ball.wasm" }"#)
        .contains("is a shape; what is wanted here is a material"));
}

/// Time runs through the clip, and on while the shutter is open: what grows by
/// the second is as bright as at the middle of its frame. In frames of a second,
/// open for half of it, the first ends up as at 0.25 s and the third at 2.25 s.
#[test]
fn a_shader_knows_the_time() {
    let scene = |sky: &str, ball: &str| {
        format!(
            r#"{{ "film": {{ "width": 32, "height": 24 }}, "clock": {{ "fps": 1, "frames": 3 }}, "camera": {{ "views": [{{ "eye": [0, -0.3, 0.05], "target": [0, 0, 0] }}] }},
        "sky": {sky}, "materials": {{ "it": {{ "matte": {{ "color": {ball} }} }} }}, "objects": [{{ "name": "ball", "shape": {{ "sphere": {{ "radius": 0.1 }} }}, "material": "it" }}] }}"#
        )
    };
    let middle = |text: &str, frame: u32| {
        let s = Stage::read(text, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader")))
            .map_err(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
            .unwrap();
        let shot = trace::render(
            &s.world(frame),
            &s.camera(frame),
            &trace::Settings { samples: 256, adaptive: false, ..s.settings(frame) },
        );
        (10..14)
            .flat_map(|y| (12..20).map(move |x| y * 32 + x))
            .map(|i| shot.frame.xyz[i][1] as f64)
            .sum::<f64>()
    };
    let (even, half) = (
        r#"{ "even": { "nits": 100 } }"#,
        r#"{ "shader": { "file": "tests/patterns/clock.wasm", "with": { "base": 0.4 } } }"#,
    );
    let still = middle(&scene(even, "0.4"), 0);
    for (frame, at) in [(0, 0.25), (2, 2.25)] {
        let share = middle(&scene(even, half), frame) / still;
        println!("pattern, frame {frame}: {share:.4}");
        assert!((share / at - 1.0).abs() < 0.02, "frame {frame}: {share}");
    }
    let sky = |file: &str| format!(r#"{{ "shader": {{ "file": "tests/skies/{file}.wasm" }} }}"#);
    let still = middle(&scene(&sky("right"), "0.5"), 0);
    for (frame, at) in [(0, 0.25), (2, 2.25)] {
        let share = middle(&scene(&sky("clock"), "0.5"), frame) / still;
        println!("sky, frame {frame}: {share:.4}");
        assert!((share / at - 1.0).abs() < 0.02, "frame {frame}: {share}");
    }
}

/// So are forty of them, picked by the tree of lamps, that light a floor both
/// straight and over a gold mirror.
#[test]
fn cracks_of_many_lamps_are_aimed_at() {
    let balls: Vec<String> = (0..40).map(|k| format!(r#"{{ "name": "{k}", "shape": {{ "sphere": {{ "center": [{:?}, {:?}, 0.3], "radius": 0.03 }} }}, "material": "lava" }}"#, 0.09 * (k % 8) as f64 - 0.3, 0.12 * (k / 8) as f64 - 0.24)).collect();
    let text = format!(
        r#"{{ "film": {{ "light_paths": 32 }}, "camera": {{ "views": [{{ "eye": [0, 0, 0.2], "target": [0, 0.001, 0] }}] }}, "sky": {{ "even": {{ "nits": 0.001 }} }},
        "materials": {{ "lava": {{ "shader": {{ "file": "shaders/lava.wasm", "with": {{ "size": 0.02, "cool": 300, "crack": 0.06 }} }} }}, "floor": {{ "matte": {{ "color": 0.5 }} }}, "gold": {{ "metal": {{ "kind": "gold", "roughness": 0.02 }} }} }},
        "objects": [{}, {{ "name": "mirror", "shape": {{ "sphere": {{ "center": [0.15, 0, 0.05], "radius": 0.05 }} }}, "material": "gold" }}, {{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }}] }}"#,
        balls.join(", ")
    );
    let s = Stage::read(&text, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader")))
        .map_err(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
        .unwrap();
    let mapped = s.world(0);
    let mut plain = s.world(0);
    plain.map_lamps(0.0, |_| 0);
    assert!(mapped.lights().len() == 40 && mapped.lights().iter().all(|l| l.spot.is_some()));
    // Eight seeds of each, by the light of a whole picture.
    let shoot = |w: &trace::World, first: u64| {
        let all: Vec<f64> = (first..first + 8)
            .map(|seed| {
                trace::render(
                    w,
                    &s.camera(0),
                    &trace::Settings {
                        width: 48,
                        height: 32,
                        samples: 64,
                        adaptive: false,
                        seed,
                        ..s.settings(0)
                    },
                )
                .frame
                .xyz
                .iter()
                .map(|p| p[1] as f64)
                .sum()
            })
            .collect();
        let mean = all.iter().sum::<f64>() / 8.0;
        (mean, all.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / 7.0 / 8.0)
    };
    let ((a, noise), (b, before)) = (shoot(&mapped, 1), shoot(&plain, 9));
    println!(
        "light {:.5} +- {:.5}, variance {:.4} of the plain one's",
        a / b,
        (noise + before).sqrt() / b,
        noise / before
    );
    assert!((a / b - 1.0).abs() < 5.0 * (noise + before).sqrt() / b, "{a} {b}");
}
/// A lamp that glows from fine cracks is aimed at where it is bright: the same
/// light, with well under the noise. One that is even is left alone.
#[test]
fn cracks_are_aimed_at() {
    let scene = |crack: f64| {
        format!(
            r#"{{ "film": {{ "light_paths": 0 }}, "camera": {{ "views": [{{ "eye": [0, 0, 0.3], "target": [0, 0.001, 0] }}] }}, "sky": {{ "even": {{ "nits": 0.001 }} }},
        "materials": {{ "lava": {{ "shader": {{ "file": "shaders/lava.wasm", "with": {{ "size": 0.03, "cool": 300, "crack": {crack} }} }} }}, "floor": {{ "matte": {{ "color": 0.5 }} }} }},
        "objects": [{{ "name": "ball", "shape": {{ "sphere": {{ "center": [0, 0, 0.4], "radius": 0.05 }} }}, "material": "lava" }}, {{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }}] }}"#
        )
    };
    let read = |crack: f64| {
        Stage::read(&scene(crack), Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader")))
            .map_err(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
            .unwrap()
    };
    let s = read(0.06);
    let mapped = s.world(0);
    let mut plain = s.world(0);
    plain.map_lamps(0.0, |_| 0);
    assert!(mapped.lights()[0].spot.is_some() && plain.lights()[0].spot.is_none());
    assert!(read(1.0).world(0).lights()[0].spot.is_none());
    // Mean over the pixels, all much the same, and how far they lie apart.
    let shoot = |w: &trace::World, seed: u64| {
        let shot = trace::render(
            w,
            &s.camera(0),
            &trace::Settings {
                width: 48,
                height: 32,
                samples: 64,
                adaptive: false,
                seed,
                ..s.settings(0)
            },
        );
        let y: Vec<f64> = shot.frame.xyz.iter().map(|p| p[1] as f64).collect();
        let mean = y.iter().sum::<f64>() / y.len() as f64;
        (mean, y.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / y.len() as f64 / (mean * mean))
    };
    let ((a, noise), (b, before)) = (shoot(&mapped, 1), shoot(&plain, 2));
    println!("light {:.4}, variance {noise:.4} against {before:.4}", a / b);
    assert!((a / b - 1.0).abs() < 4.0 * ((noise + before) / (48.0 * 32.0)).sqrt(), "{a} {b}");
    assert!(noise < 0.6 * before, "{noise} {before}");
}
