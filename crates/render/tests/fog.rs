//! Fog in scenes: what lies in a file or a pattern is as thick as it says, and
//! what is said of mistakes in it.

use render::{limits::Limits, scene, stage::Stage};
use spectra::{host::Handed, *};

fn text(fog: &str, shape: &str) -> String {
    format!(
        r#"{{ "film": {{ "width": 32, "height": 18, "samples": 4 }}, "camera": {{ "views": [{{ "eye": [0, -8, 0], "target": [0, 0, 0] }}] }}, "sky": {{ "even": {{ "nits": 100 }} }},
        "materials": {{ "m": {{ "fog": {{ {fog} }} }} }}, "objects": [{{ "name": "cloud", "shape": {shape}, "material": "m" }}] }}"#
    )
}
const BOX: &str = r#"{ "box": { "size": [2, 2, 2] } }"#;
/// Twice as thick at each step along y.
fn files() -> Handed {
    let values: Vec<u8> = [1.0f32, 1.0, 2.0, 2.0, 4.0, 4.0]
        .repeat(2)
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    let smudge =
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader/shaders/smudge.wasm"))
            .unwrap();
    let stone = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader/shaders/stone.wasm"))
        .unwrap();
    Handed::new([
        ("steps.f32".into(), values),
        ("smudge.wasm".into(), smudge),
        ("stone.wasm".into(), stone),
    ])
}
fn said(fog: &str, shape: &str) -> Vec<String> {
    Stage::read_within(&text(fog, shape), files(), &Limits::OPEN)
        .err()
        .map_or(vec![], |p| p.iter().map(|p| p.to_string()).collect())
}

#[test]
fn fog_lets_through_what_its_numbers_say() {
    // 1 to 2 to 4 along y, straight between, over two metres: 1.5 and then 3.
    let grid = r#""scatter": 0, "absorb": 0.2, "density": { "grid": { "file": "steps.f32", "size": [2, 3, 2], "low": [-1, -1, -1], "high": [1, 1, 1] } }"#;
    for (fog, thick) in [(r#""scatter": 0, "absorb": 0.25"#, 0.5), (grid, 0.2 * 4.5)] {
        let t = text(fog, BOX);
        let parsed = scene::parse(&t).unwrap();
        assert_eq!(scene::parse(&scene::write(&parsed)).unwrap(), parsed);
        let stage = Stage::read(&t, files()).unwrap_or_else(|p| panic!("{p:#?}"));
        let world = stage.world(0);
        assert!(world.has_media());
        let limit =
            trace::path::Limit { max_depth: 4, split: None, near: None, one_wavelength: false };
        let through = |z: f64| {
            let n = 100_000;
            (0..n)
                .map(|i| {
                    let l = Wavelengths::sample((i as f64 + 0.5) / n as f64);
                    let ray = Ray {
                        origin: vec3(0.3, -8.0, z),
                        dir: vec3(0.0, 1.0, 0.0),
                        t_max: f64::INFINITY,
                        time: 0.0,
                    };
                    l.to_xyz(
                        trace::through::trace(
                            &world,
                            ray,
                            1.0,
                            &l,
                            &mut Rng::new(1, 0, i, 0),
                            limit,
                            &mut (),
                        )
                        .radiance,
                    )[1]
                })
                .sum::<f64>()
                / n as f64
        };
        let (got, all) = (through(0.2), through(1.5));
        assert!(
            (got / all / f64::exp(-thick) - 1.0).abs() < 0.015,
            "{} got through, not {}",
            got / all,
            f64::exp(-thick)
        );
    }
}

#[test]
fn a_pattern_can_say_how_thick() {
    let t = text(r#""scatter": 1, "density": { "shader": { "file": "smudge.wasm" } }"#, BOX);
    let stage = Stage::read(&t, files()).unwrap_or_else(|p| panic!("{p:#?}"));
    let world = stage.world(0);
    let m = world.objects[0].material.fills().expect("a fog");
    let (l, mut seen) = (Wavelengths::sample(0.3), Vec::new());
    for i in 0..50 {
        seen.push(m.at(vec3(0.04 * i as f64 - 1.0, 0.1, 0.2), 0.0, &l).scatter[0]);
    }
    assert!(
        seen.iter().all(|v| (0.0..=1.0).contains(v)) && seen.iter().any(|v| *v != seen[0]),
        "{seen:?}"
    );
}

#[test]
fn mistakes_in_fog_are_explained() {
    let has = |p: Vec<String>, what: &str| {
        assert!(p.len() == 1 && p[0].contains(what), "want {what:?} in {p:#?}")
    };
    has(said(r#""scatter": -1"#, BOX), "per metre");
    has(
        Stage::read_within(&text(r#""scatter": 1"#, BOX), files(), &Limits::HOSTED)
            .err()
            .unwrap()
            .iter()
            .map(|p| p.to_string())
            .collect(),
        "any number of steps",
    );
    has(said(r#""scatter": 1, "lean": 1"#, BOX), "lean");
    has(
        said(
            r#""scatter": 1"#,
            r#"{ "quad": { "corner": [0, 0, 0], "u": [1, 0, 0], "v": [0, 1, 0] } }"#,
        ),
        "closed shape",
    );
    let grid = |size: &str, high: &str| {
        said(
            &format!(
                r#""scatter": 1, "density": {{ "grid": {{ "file": "steps.f32", "size": {size}, "low": [0, 0, 0], "high": {high} }} }}"#
            ),
            BOX,
        )
    };
    has(grid("[2, 2, 2]", "[1, 1, 1]"), "bytes");
    has(grid("[1, 6, 2]", "[1, 1, 1]"), "at least 2");
    has(grid("[2, 3, 2]", "[1, 0, 1]"), "beyond low");
    has(
        said(
            r#""scatter": 0, "glow": { "nits": 5 }, "density": { "shader": { "file": "smudge.wasm" } }"#,
            BOX,
        ),
        "glows",
    );
    has(said(r#""scatter": 1, "density": { "shader": { "file": "stone.wasm" } }"#, BOX), "number");
}
