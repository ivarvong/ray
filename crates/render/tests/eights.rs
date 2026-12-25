//! Shaders for eight rays at a time against one by one: the same stages with the
//! same bits, so the same picture but for the last digits of the f32 around them.

use ::render::{limits::Limits, stage::Stage};
use std::{path::Path, sync::Arc};
use trace::render::Tracer;
use trace::{render, Settings};

fn stage(ball: &str, floor: &str, extra: &str, lens: &str) -> Stage {
    // Two balls share the shader and stand in spaces of their own; one moves.
    let text = format!(
        r#"{{ "film": {{ "width": 72, "height": 48, "bounces": 7 }}, "camera": {{ "focal_mm": 40, "f_number": 4, {lens} "views": [{{ "eye": [0, -0.9, 0.45], "target": [0, 0, 0.08] }}] }},
        {extra}
        "materials": {{ "ball": {ball}, "floor": {floor}, "gold": {{ "metal": {{ "kind": "gold", "roughness": 0.2 }} }}, "lamp": {{ "light": {{ "light": {{ "nits": 9000 }} }} }} }},
        "objects": [
            {{ "name": "a", "shape": {{ "sphere": {{ "radius": 0.1 }} }}, "place": [{{ "move_to": [-0.14, 0, 0.1] }}], "material": "ball" }},
            {{ "name": "b", "shape": {{ "sphere": {{ "radius": 0.08 }} }}, "place": [{{ "move_to": [0.12, 0.05, 0.08] }}, {{ "time": 1, "move_to": [0.4, 0.05, 0.2] }}], "material": "ball" }},
            {{ "name": "c", "shape": {{ "sphere": {{ "center": [0, -0.2, 0.05], "radius": 0.05 }} }}, "material": "gold" }},
            {{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }},
            {{ "name": "lamp", "shape": {{ "quad": {{ "corner": [-0.3, 0.02, 0.6], "u": [0, 0.2, 0], "v": [0.2, 0, 0.05] }} }}, "material": "lamp" }}] }}"#
    );
    Stage::read_within(
        &text,
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shader")),
        &Limits::OPEN,
    )
    .unwrap_or_else(|p| {
        panic!("{}", p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
    })
}
fn agree(name: &str, s: &Stage, light_paths: f64) {
    let (world, camera) = (s.world(0), s.camera(0));
    let take = |tracer: Option<Arc<dyn Tracer>>, threads| {
        render(
            &world,
            &camera,
            &Settings {
                samples: 24,
                light_paths,
                weigh: false,
                adaptive: false,
                tracer,
                threads,
                ..s.settings(0)
            },
        )
    };
    let batches = |size| Some(Arc::new(stream::Stream { size }) as Arc<dyn Tracer>);
    let (one, many) = (take(None, 0), take(batches(1024), 0));
    let sum = |f: &spectra::Frame| f.xyz.iter().map(|p| p[1] as f64).sum::<f64>();
    let ratio = sum(&many.frame) / sum(&one.frame);
    let off = one
        .frame
        .xyz
        .iter()
        .zip(&many.frame.xyz)
        .filter(|(a, b)| (0..3).any(|c| (a[c] - b[c]).abs() > 2e-3 * a[c].abs().max(1e-4)))
        .count() as f64
        / one.frame.xyz.len() as f64;
    // Lava's cracks are so fine that a last digit moves a ray across one, whoever asks.
    let rays = many.stats.rays as f64 / one.stats.rays as f64;
    println!("{name}, {light_paths} light paths: light in ratio {ratio:.5}, {:.2}% of pixels differ, rays {rays:.5}", 100.0 * off);
    assert!(
        (ratio - 1.0).abs() < 4e-3
            && off < if name == "lava" { 0.25 } else { 0.04 }
            && (rays - 1.0).abs() < 2e-3,
        "{name}: light in ratio {ratio}, {:.2}% of pixels differ, rays {rays}",
        100.0 * off
    );
    // Who shares the eight with whom leaves no trace.
    assert!(take(batches(37), 1).frame.xyz == many.frame.xyz, "{name}: the size of a batch shows");
}
const PLAIN: &str = r#"{ "matte": { "color": 0.5 } }"#;
const EVEN: &str = r#""sky": { "even": { "nits": 100 } },"#;

#[test]
fn materials() {
    // Tilted normals, loops and forks, light of its own, a cosine of ours and one of theirs.
    for (file, light) in [
        ("tempered", 4.0),
        ("tempered", 0.0),
        ("stone", 0.0),
        ("lava", 0.0),
        ("water", 2.0),
        ("matte", 0.0),
    ] {
        let it = format!(r#"{{ "shader": {{ "file": "shaders/{file}.wasm" }} }}"#);
        agree(file, &stage(&it, if file == "stone" { &it } else { PLAIN }, EVEN, ""), light);
    }
}
#[test]
fn patterns() {
    let wood = r#"{ "matte": { "color": { "shader": { "file": "shaders/wood.wasm" } } } }"#;
    agree("wood", &stage(wood, wood, EVEN, ""), 2.0);
    let smudged = r#"{ "metal": { "kind": "gold", "roughness": { "shader": { "file": "shaders/smudge.wasm" } } } }"#;
    agree("smudged gold", &stage(smudged, PLAIN, EVEN, ""), 4.0);
}
#[test]
fn skies() {
    let sky = r#""sky": { "shader": { "file": "shaders/dome.wasm" } },"#;
    agree("dome", &stage(PLAIN, PLAIN, sky, ""), 0.0);
    agree(
        "sun",
        &stage(PLAIN, PLAIN, r#""sky": { "shader": { "file": "tests/skies/right.wasm" } },"#, ""),
        0.0,
    );
}
#[test]
fn lenses() {
    for file in ["shaders/cinema", "shaders/fisheye", "tests/lenses/right"] {
        agree(
            file,
            &stage(
                PLAIN,
                PLAIN,
                EVEN,
                &format!(r#""lens": {{ "shader": {{ "file": "{file}.wasm" }} }},"#),
            ),
            2.0,
        );
    }
}
