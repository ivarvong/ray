//! Shapes and colours from shader files, each with a twin of ours: a ball, a block
//! and an even colour. Both must draw the same, in glass, as a mirror, as a lamp and while
//! they move.
#![cfg(feature = "render")]
use crate::{
    report::Check,
    routes::{rendered, verdicts},
};
use render::stage::Stage;
use std::path::Path;
use trace::Settings;

/// `theirs`: the shaders' things in place of ours.
pub fn scene(theirs: bool) -> Stage {
    let ball = |r: f64| {
        if theirs {
            format!(
                r#"{{ "shader": {{ "file": "ball.wasm", "with": {{ "size": {r} }}, "detail": {} }} }}"#,
                r / 40.0
            )
        } else {
            format!(r#"{{ "sphere": {{ "center": [0, 0, 0], "radius": {r} }} }}"#)
        }
    };
    let block = |r: f64| {
        if theirs {
            format!(
                r#"{{ "shader": {{ "file": "block.wasm", "with": {{ "size": {r} }}, "detail": {} }} }}"#,
                r / 20.0
            )
        } else {
            // Corners by bits, x lowest; two triangles a side, counter-clockwise from outside.
            let p: Vec<[f64; 3]> =
                (0..8).map(|i| [0, 1, 2].map(|k| if i >> k & 1 == 1 { r } else { -r })).collect();
            let t = [
                [0, 4, 6, 2],
                [1, 3, 7, 5],
                [0, 1, 5, 4],
                [2, 6, 7, 3],
                [0, 2, 3, 1],
                [4, 5, 7, 6],
            ]
            .iter()
            .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
            .collect::<Vec<_>>();
            format!(r#"{{ "mesh": {{ "positions": {p:?}, "triangles": {t:?} }} }}"#)
        }
    };
    let color = |c: &str| {
        if theirs {
            format!(r#"{{ "shader": {{ "file": "even.wasm", "with": {{ "base": {c} }} }} }}"#)
        } else {
            c.into()
        }
    };
    let text = format!(
        r#"{{
  "film": {{ "width": 48, "height": 28, "samples": 256, "adaptive": false, "denoise": false }},
  "camera": {{ "focal_mm": 38, "f_number": 11, "views": [{{ "eye": [0.03, -0.55, 0.3], "target": [0, 0, 0.04] }}] }},
  "clock": {{ "fps": 1, "shutter_degrees": 360 }},
  "sky": {{ "even": {{ "nits": 60 }} }},
  "materials": {{ "floor": {{ "matte": {{ "color": {} }} }}, "gloss": {{ "glossy": {{ "color": {}, "roughness": 0.2 }} }}, "crown": {{ "glass": {{ "kind": "crown" }} }}, "silver": {{ "metal": {{ "kind": "silver" }} }},
    "lamp": {{ "light": {{ "light": {{ "color": {{ "blackbody": 5600 }}, "nits": 9000 }} }} }} }},
  "objects": [
    {{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }},
    {{ "name": "glass", "shape": {}, "material": "crown", "place": [{{ "move_to": [-0.11, 0.0, 0.05] }}] }},
    {{ "name": "mirror", "shape": {}, "material": "silver", "place": [{{ "move_to": [0.02, 0.06, 0.045] }}] }},
    {{ "name": "moving", "shape": {}, "material": "gloss", "place": [{{ "move_to": [0.08, -0.08, 0.03] }}, {{ "time": 1, "move_to": [0.12, -0.05, 0.05] }}] }},
    {{ "name": "block", "shape": {}, "material": "gloss", "place": [{{ "move_to": [0.14, 0.09, 0.0401] }}] }},
    {{ "name": "glass block", "shape": {}, "material": "crown", "place": [{{ "move_to": [-0.04, -0.12, 0.0251] }}] }},
    {{ "name": "lamp", "shape": {}, "material": "lamp", "place": [{{ "move_to": [-0.15, 0.1, 0.4] }}] }}
  ] }}"#,
        color(r#"{ "rgb": [0.55, 0.5, 0.3] }"#),
        color(r#"{ "rgb": [0.2, 0.35, 0.6] }"#),
        ball(0.05),
        ball(0.045),
        ball(0.03),
        block(0.04),
        block(0.025),
        ball(0.07)
    );
    Stage::read(&text, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/scenes/custom")))
        .unwrap_or_else(|p| panic!("{:?}", p.iter().map(|p| p.to_string()).collect::<Vec<_>>()))
}

pub fn check(subject: &str, change: impl Fn(&mut Settings)) -> Vec<Check> {
    let (theirs, ours) = (scene(true), scene(false));
    [("", 64.0), (", no lamp paths", 0.0)]
        .iter()
        .flat_map(|(how, light)| {
            let shoot = |s: &Stage, first| {
                rendered(s, 512, first, 24, |s| {
                    s.gather = false;
                    s.light_paths = *light;
                    change(s)
                })
            };
            verdicts(
                subject,
                &format!("shader files' balls, blocks and colors, against ours{how}"),
                &shoot(&theirs, 31_000),
                &shoot(&ours, 32_000),
            )
        })
        .collect()
}

fn read(text: &str) -> Stage {
    Stage::read(text, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/scenes/custom")))
        .unwrap_or_else(|p| panic!("{:?}", p.iter().map(|p| p.to_string()).collect::<Vec<_>>()))
}
/// Two triangles from (x0, y0) to (x1, y1) at height z, seen from above or from below.
fn panel([x0, y0, x1, y1]: [f64; 4], z: f64, down: bool) -> String {
    format!(
        r#"{{ "mesh": {{ "positions": [[{x0:?}, {y0:?}, {z:?}], [{x1:?}, {y0:?}, {z:?}], [{x1:?}, {y1:?}, {z:?}], [{x0:?}, {y1:?}, {z:?}]], "triangles": {} }} }}"#,
        if down { "[[0, 2, 1], [0, 3, 2]]" } else { "[[0, 1, 2], [0, 2, 3]]" }
    )
}

/// Roughness from a pattern, against roughness that the scene file gives. The floor is
/// smooth on one side and dull on the other: one floor with a step, or two floors.
pub fn worn(pattern: bool) -> Stage {
    let rough = |l: f64, r: f64| {
        if pattern {
            format!(
                r#"{{ "shader": {{ "file": "steps.wasm", "with": {{ "left": {l}, "right": {r} }} }} }}"#
            )
        } else {
            format!("{l}")
        }
    };
    let floor = |r: String| format!(r#"{{ "glossy": {{ "color": 0.4, "roughness": {r} }} }}"#);
    let floors = if pattern {
        format!(
            r#"{{ "name": "floor", "shape": {}, "material": "floor" }}"#,
            panel([-1.0, -1.0, 1.0, 1.0], 0.0, false)
        )
    } else {
        format!(
            r#"{{ "name": "floor", "shape": {}, "material": "floor" }}, {{ "name": "right", "shape": {}, "material": "right" }}"#,
            panel([-1.0, -1.0, 0.0, 1.0], 0.0, false),
            panel([0.0, -1.0, 1.0, 1.0], 0.0, false)
        )
    };
    read(&format!(
        r#"{{
  "film": {{ "width": 48, "height": 28, "samples": 256, "adaptive": false, "denoise": false }},
  "camera": {{ "focal_mm": 38, "f_number": 11, "views": [{{ "eye": [0.03, -0.55, 0.3], "target": [0, 0, 0.04] }}] }},
  "sky": {{ "even": {{ "nits": 60 }} }},
  "materials": {{ "floor": {}, "right": {}, "silver": {{ "metal": {{ "kind": "silver", "roughness": {} }} }}, "copper": {{ "metal": {{ "kind": "copper", "roughness": {} }} }}, "crown": {{ "glass": {{ "kind": "crown" }} }},
    "lamp": {{ "light": {{ "light": {{ "color": {{ "blackbody": 5600 }}, "nits": 9000 }} }} }} }},
  "objects": [ {floors},
    {{ "name": "satin", "shape": {{ "sphere": {{ "center": [-0.09, 0.04, 0.05], "radius": 0.05 }} }}, "material": "silver" }},
    {{ "name": "dull", "shape": {{ "sphere": {{ "center": [0.05, 0.07, 0.045], "radius": 0.045 }} }}, "material": "copper" }},
    {{ "name": "glass", "shape": {{ "sphere": {{ "center": [0.1, -0.06, 0.035], "radius": 0.035 }} }}, "material": "crown" }},
    {{ "name": "lamp", "shape": {{ "sphere": {{ "center": [-0.15, 0.1, 0.4], "radius": 0.07 }} }}, "material": "lamp" }}
  ] }}"#,
        floor(rough(0.08, 0.35)),
        floor("0.35".into()),
        rough(0.1, 0.1),
        rough(0.45, 0.45)
    ))
}

/// A panel that is dark but for a bright stripe, a fortieth of it, against a lamp as small as
/// the stripe: the engine looks for the bright places of the first and aims there.
pub fn stripe(whole: bool) -> Stage {
    let shape = if whole {
        panel([-0.2, -0.1, 0.2, 0.1], 0.35, true)
    } else {
        panel([-0.005, -0.1, 0.005, 0.1], 0.35, true)
    };
    let dark = if whole {
        String::new()
    } else {
        format!(
            r#", {{ "name": "left", "shape": {}, "material": "dark" }}, {{ "name": "right", "shape": {}, "material": "dark" }}"#,
            panel([-0.2, -0.1, -0.005, 0.1], 0.35, true),
            panel([0.005, -0.1, 0.2, 0.1], 0.35, true)
        )
    };
    read(&format!(
        r#"{{
  "film": {{ "width": 48, "height": 28, "samples": 256, "adaptive": false, "denoise": false }},
  "camera": {{ "focal_mm": 38, "f_number": 11, "views": [{{ "eye": [0.03, -0.55, 0.3], "target": [0, 0, 0.04] }}] }},
  "sky": {{ "even": {{ "nits": 0 }} }},
  "materials": {{ "floor": {{ "matte": {{ "color": 0.5 }} }}, "satin": {{ "metal": {{ "kind": "copper", "roughness": 0.3 }} }}, "crown": {{ "glass": {{ "kind": "crown" }} }}, "dark": {{ "matte": {{ "color": 0 }} }},
    "lamp": {{ "shader": {{ "file": "stripe.wasm", "with": {{ "half": 0.005, "bright": 1 }} }} }} }},
  "objects": [
    {{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }},
    {{ "name": "satin", "shape": {{ "sphere": {{ "center": [-0.09, 0.04, 0.05], "radius": 0.05 }} }}, "material": "satin" }},
    {{ "name": "glass", "shape": {{ "sphere": {{ "center": [0.08, -0.02, 0.05], "radius": 0.05 }} }}, "material": "crown" }},
    {{ "name": "lamp", "shape": {shape}, "material": "lamp" }}{dark}
  ] }}"#
    ))
}

pub fn check_new(subject: &str, change: impl Fn(&mut Settings)) -> Vec<Check> {
    let pairs = [
        ("roughness from a pattern, against ours", worn(true), worn(false)),
        ("a lamp with one bright stripe, against the stripe alone", stripe(true), stripe(false)),
    ];
    pairs
        .iter()
        .flat_map(|(what, theirs, ours)| {
            [("", 64.0), (", no lamp paths", 0.0)]
                .iter()
                .flat_map(|(how, light)| {
                    let shoot = |s: &Stage, first| {
                        rendered(s, 512, first, 24, |s| {
                            s.gather = false;
                            s.light_paths = *light;
                            change(s)
                        })
                    };
                    verdicts(
                        subject,
                        &format!("{what}{how}"),
                        &shoot(theirs, 33_000),
                        &shoot(ours, 34_000),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A whole material from a shader file, matte, against ours: on the floor, which light
/// from glass and a mirror falls on, and on two balls, one of them moving.
pub fn matte(theirs: bool) -> Stage {
    let m = |c: &str| {
        if theirs {
            format!(r#"{{ "shader": {{ "file": "matte.wasm", "with": {{ "colour": {c} }} }} }}"#)
        } else {
            format!(r#"{{ "matte": {{ "color": {c} }} }}"#)
        }
    };
    read(&format!(
        r#"{{
  "film": {{ "width": 48, "height": 28, "samples": 256, "adaptive": false, "denoise": false }},
  "camera": {{ "focal_mm": 38, "f_number": 11, "views": [{{ "eye": [0.03, -0.55, 0.3], "target": [0, 0, 0.04] }}] }},
  "clock": {{ "fps": 1, "shutter_degrees": 360 }},
  "sky": {{ "even": {{ "nits": 60 }} }},
  "materials": {{ "floor": {}, "red": {}, "crown": {{ "glass": {{ "kind": "crown" }} }}, "silver": {{ "metal": {{ "kind": "silver" }} }},
    "lamp": {{ "light": {{ "light": {{ "color": {{ "blackbody": 5600 }}, "nits": 9000 }} }} }} }},
  "objects": [
    {{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }},
    {{ "name": "glass", "shape": {{ "sphere": {{ "center": [-0.1, 0.0, 0.05], "radius": 0.05 }} }}, "material": "crown" }},
    {{ "name": "mirror", "shape": {{ "sphere": {{ "center": [0.02, 0.08, 0.045], "radius": 0.045 }} }}, "material": "silver" }},
    {{ "name": "red", "shape": {{ "sphere": {{ "center": [0.12, 0.0, 0.035], "radius": 0.035 }} }}, "material": "red" }},
    {{ "name": "moving", "shape": {{ "sphere": {{ "center": [0, 0, 0], "radius": 0.025 }} }}, "material": "red", "place": [{{ "move_to": [0.0, -0.1, 0.03] }}, {{ "time": 1, "move_to": [0.05, -0.12, 0.04] }}] }},
    {{ "name": "lamp", "shape": {{ "sphere": {{ "center": [-0.15, 0.1, 0.4], "radius": 0.07 }} }}, "material": "lamp" }}
  ] }}"#,
        m("0.5"),
        m(r#"{ "rgb": [0.6, 0.15, 0.1] }"#)
    ))
}
pub fn check_matte(subject: &str) -> Vec<Check> {
    [("", 64.0), (", no lamp paths", 0.0)]
        .iter()
        .flat_map(|(how, light)| {
            let shoot = |s: &Stage, first| {
                rendered(s, 512, first, 24, |s| {
                    s.gather = false;
                    s.light_paths = *light
                })
            };
            verdicts(
                subject,
                &format!("a matte from a shader, against ours{how}"),
                &shoot(&matte(true), 35_000),
                &shoot(&matte(false), 36_000),
            )
        })
        .collect()
}
