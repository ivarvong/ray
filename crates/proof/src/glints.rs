//! Lamps seen in polished things by way of what is not quite a mirror, against
//! `routes::plain`, which only follows luck. `trace` searches for these glints; the
//! first version of that search took a mirror's own rim for something in the way
//! and lost up to 13% beside it, so mirrors touch, move and hold a lamp between them here.
#![cfg(feature = "render")]
use crate::{report::Check, routes::*};

const HEAD: &str = r#""film": { "width": 48, "height": 28, "samples": 256, "adaptive": false, "denoise": false },
  "sky": { "even": { "nits": 30 } }"#;
fn text(objects: &str, slab: &str, extra: &str) -> String {
    format!(
        r#"{{ {HEAD}{extra}, "materials": {{ "slab": {slab}, "mirror": {{ "metal": {{ "kind": "silver" }} }}, "gold": {{ "metal": {{ "kind": "gold" }} }}, "flint": {{ "glass": {{ "kind": "flint" }} }}, "crown": {{ "glass": {{ "kind": "crown" }} }},
    "satin": {{ "metal": {{ "kind": "silver", "roughness": 0.12 }} }},
    "lamp": {{ "light": {{ "light": {{ "color": {{ "blackbody": 4500 }}, "nits": 6000 }} }} }}, "sheet": {{ "light": {{ "light": {{ "color": {{ "blackbody": 9000 }}, "nits": 6000 }}, "two_sided": true }} }} }},
  "objects": [ {{ "name": "slab", "shape": {{ "plane": {{}} }}, "material": "slab" }}, {objects} ] }}"#
    )
}
pub fn scenes() -> Vec<(&'static str, String)> {
    let cam = r#", "camera": { "focal_mm": 52, "f_number": 11, "views": [{ "eye": [0.02, -0.5, 0.3], "target": [0, 0, 0.03] }] }"#;
    let ball = |n: &str, c: &str, r: f64, m: &str| {
        format!(
            r#"{{ "name": "{n}", "shape": {{ "sphere": {{ "center": {c}, "radius": {r} }} }}, "material": "{m}" }}"#
        )
    };
    let satin = r#"{ "metal": { "kind": "silver", "roughness": 0.12 } }"#;
    let gloss = r#"{ "glossy": { "color": 0.3, "roughness": 0.15 } }"#;
    let frosted = r#"{ "glass": { "kind": "crown", "roughness": 0.15 } }"#;
    // An egg of triangles with smooth normals.
    let (mut p, mut nn, mut t) = (vec![], vec![], vec![]);
    const N: usize = 16;
    for i in 0..=N {
        for j in 0..=2 * N {
            let (a, b) = (
                std::f64::consts::PI * i as f64 / N as f64,
                std::f64::consts::PI * j as f64 / N as f64,
            );
            let n = [a.sin() * b.cos(), a.sin() * b.sin(), a.cos()];
            p.push(format!("[{:.6}, {:.6}, {:.6}]", 0.05 * n[0], 0.035 * n[1], 0.06 + 0.05 * n[2]));
            let m = [n[0] / 0.05, n[1] / 0.035, n[2] / 0.05];
            let l = m.iter().map(|v| v * v).sum::<f64>().sqrt();
            nn.push(format!("[{:.6}, {:.6}, {:.6}]", m[0] / l, m[1] / l, m[2] / l));
            if i < N && j < 2 * N {
                let k = i * (2 * N + 1) + j;
                for q in [[k, k + 2 * N + 1, k + 1], [k + 1, k + 2 * N + 1, k + 2 * N + 2]] {
                    t.push(format!("{q:?}"));
                }
            }
        }
    }
    let egg = |m: &str| {
        format!(
            r#"{{ "name": "egg", "shape": {{ "mesh": {{ "positions": [{}], "normals": [{}], "triangles": [{}] }} }}, "material": "{m}" }}"#,
            p.join(","),
            nn.join(","),
            t.join(",")
        )
    };
    let disk = r#"{ "name": "disk", "shape": { "disk": { "center": [0.05, 0.2, 0.25], "normal": [0, -1, -0.6], "radius": 0.07 } }, "material": "sheet" }"#;
    let quad = r#"{ "name": "quad", "shape": { "quad": { "corner": [-0.25, -0.1, 0.25], "u": [0, 0.15, 0], "v": [0.1, 0, 0.05] } }, "material": "sheet" }"#;
    let tri = r#"{ "name": "triangle", "shape": { "mesh": { "positions": [[-0.04, -0.25, 0.3], [0.12, -0.25, 0.3], [0.04, -0.09, 0.33]], "triangles": [[0, 2, 1]] } }, "material": "sheet" }"#;
    vec![
        ("two mirrors, satin", text(&[ball("a", "[-0.07, 0.02, 0.05]", 0.05, "mirror"), ball("b", "[0.07, 0.03, 0.05]", 0.05, "gold"), ball("lamp", "[0.0, -0.2, 0.3]", 0.06, "lamp"), disk.into()].join(","), satin, cam)),
        ("glass balls, coat", text(&[ball("a", "[-0.07, 0.02, 0.05]", 0.05, "flint"), ball("b", "[0.07, 0.03, 0.05]", 0.05, "crown"), ball("lamp", "[0.0, -0.2, 0.3]", 0.06, "lamp"), quad.into()].join(","), gloss, cam)),
        ("egg, satin", text(&[egg("mirror"), disk.into(), tri.into()].join(","), satin, cam)),
        ("mirror over satin glass", text(&[ball("frosted", "[-0.06, -0.03, 0.04]", 0.04, "slab"), ball("a", "[0.05, 0.05, 0.06]", 0.06, "mirror"), ball("lamp", "[-0.1, 0.1, 0.25]", 0.06, "lamp"), quad.into()].join(","), frosted, cam)),
        ("lamp between mirrors", text(&[ball("a", "[-0.09, 0.02, 0.05]", 0.05, "mirror"), ball("b", "[0.09, 0.02, 0.05]", 0.05, "mirror"), ball("lamp", "[0.0, 0.04, 0.05]", 0.025, "lamp"), ball("satin", "[0, -0.06, 0.03]", 0.03, "satin")].join(","), satin, cam)),
        ("moving mirror and lamp", text(&[
            r#"{ "name": "a", "shape": { "sphere": { "center": [0, 0, 0], "radius": 0.05 } }, "material": "mirror", "place": [{ "move_to": [-0.06, 0.02, 0.05] }, { "time": 1, "move_to": [0.03, 0.02, 0.05] }] }"#.to_string(),
            r#"{ "name": "lamp", "shape": { "sphere": { "center": [0, 0, 0], "radius": 0.05 } }, "material": "lamp", "place": [{ "move_to": [0.1, -0.2, 0.25] }, { "time": 1, "move_to": [-0.1, -0.1, 0.25] }] }"#.to_string(), disk.into()].join(","), satin, &format!(r#"{cam}, "clock": {{ "fps": 1, "shutter_degrees": 360 }}"#))),
    ]
}

pub fn check(subject: &str, change: impl Fn(&mut trace::Settings)) -> Vec<Check> {
    scenes()
        .iter()
        .flat_map(|(what, text)| {
            let s = stage(text);
            let answer: Vec<_> = (0..24).map(|k| plain(&s, 4096, 70_000 + k).blocks).collect();
            verdicts(
                subject,
                &format!("glints: {what}"),
                &rendered(&s, 1024, 8000, 24, |s| {
                    s.gather = false;
                    s.light_paths = 16.0;
                    change(s)
                }),
                &answer,
            )
        })
        .collect()
}
