//! Lenses from shader files. One is our own ideal lens written as theirs, so both must
//! draw the same: brightness, falloff to the corners, blur in front of and behind what is
//! sharp. For lenses with no twin here, light that glass throws is found in two ways, by
//! the camera's own paths and by paths from the lamps that run the lens backwards, and
//! turning those on may not change the light.
#![cfg(feature = "render")]
use crate::{
    report::Check,
    routes::{rendered, verdicts},
    stats::Acc,
};
use render::stage::Stage;
use std::path::Path;
use trace::Settings;

/// (name, its file and settings, focal length and f-number)
pub const LENSES: [(&str, &str, &str); 5] = [
    (
        "ideal lens, as a shader file",
        r#"{ "shader": { "file": "right.wasm" } }"#,
        r#""focal_mm": 28, "f_number": 1.4"#,
    ),
    (
        "tilted lens",
        r#"{ "shader": { "file": "tilt.wasm", "with": { "lean": 60 } } }"#,
        r#""focal_mm": 35, "f_number": 2"#,
    ),
    (
        "cinema lens",
        r#"{ "shader": { "file": "cinema.wasm" } }"#,
        r#""focal_mm": 35, "f_number": 1.4"#,
    ),
    (
        "fisheye",
        r#"{ "shader": { "file": "fisheye.wasm", "with": { "degrees": 150 } } }"#,
        r#""focal_mm": 28, "f_number": 5.6"#,
    ),
    ("loupe", r#"{ "shader": { "file": "loupe.wasm" } }"#, r#""focal_mm": 35, "f_number": 2"#),
];

pub fn scene(lens: &str, focal: &str) -> Stage {
    let text = format!(
        r#"{{
  "film": {{ "width": 48, "height": 32, "samples": 256, "adaptive": false, "denoise": false }},
  "camera": {{ {focal}, "lens": {lens}, "views": [{{ "eye": [0.03, -0.4, 0.22], "target": [0, 0, 0.03] }}] }},
  "sky": {{ "even": {{ "nits": 40 }} }},
  "materials": {{ "floor": {{ "matte": {{ "color": 0.6 }} }}, "crown": {{ "glass": {{ "kind": "crown" }} }}, "silver": {{ "metal": {{ "kind": "silver" }} }}, "red": {{ "matte": {{ "color": {{ "rgb": [0.6, 0.1, 0.05] }} }} }},
    "lamp": {{ "light": {{ "light": {{ "color": {{ "blackbody": 5600 }}, "nits": 6000 }} }} }} }},
  "objects": [
    {{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }},
    {{ "name": "glass", "shape": {{ "sphere": {{ "center": [-0.05, 0.0, 0.045], "radius": 0.04 }} }}, "material": "crown" }},
    {{ "name": "near", "shape": {{ "sphere": {{ "center": [0.06, -0.14, 0.03], "radius": 0.03 }} }}, "material": "red" }},
    {{ "name": "mirror", "shape": {{ "sphere": {{ "center": [0.08, 0.1, 0.05], "radius": 0.05 }} }}, "material": "silver" }},
    {{ "name": "lamp", "shape": {{ "sphere": {{ "center": [-0.2, 0.1, 0.4], "radius": 0.07 }} }}, "material": "lamp" }}
  ] }}"#
    );
    Stage::read(&text, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/scenes/lens")))
        .unwrap_or_else(|p| panic!("{:?}", p.iter().map(|p| p.to_string()).collect::<Vec<_>>()))
}

/// Our own lens traced glass by glass, with light kept where it lands and without. It reaches
/// as far as a pixel is wide there, and the lens says how wide: if that is wrong,
/// the picture comes out too dark or smeared, and if the ray that asks is blocked by the lens's
/// own stop, nothing is kept at all. The two sharp edges show either.
pub fn check_real(subject: &str, runs: u32, change: impl Fn(&mut Settings)) -> Vec<Check> {
    let mut s = scene("\"double gauss\"", r#""focal_mm": 50, "f_number": 4"#);
    (s.scene.film.width, s.scene.film.height) = (96, 64);
    let total = |gather: bool, light: f64, first| {
        let mut a = Acc::default();
        for r in rendered(&s, 128, first, runs, |s| {
            s.gather = gather;
            s.light_paths = light;
            if gather {
                change(s)
            }
        }) {
            a.push(r.iter().map(|b| b[1]).sum());
        }
        a
    };
    let (plain, paths, kept) =
        (total(false, 0.0, 51_000), total(false, 32.0, 52_000), total(true, 32.0, 53_000));
    [
        ("lamp paths on against off", paths, plain, 0.004),
        ("light kept where it lands, against not", kept, paths, 0.004),
    ]
    .map(|(what, a, b, most)| {
        let (d, e) = (
            a.mean / b.mean - 1.0,
            ((a.sem() / a.mean).powi(2) + (b.sem() / b.mean).powi(2)).sqrt(),
        );
        Check::err(
            subject,
            format!("double gauss lens, {what}"),
            d.abs(),
            most,
            format!("{:+.2} \u{b1} {:.2}% of the light", d * 100.0, e * 100.0),
        )
    })
    .to_vec()
    .into_iter()
    .chain(edges(subject, 540, &mut |text, crop, run| crate::edge::part(text, 540, crop, 128, run)))
    .collect()
}

/// At f/16 and 960 pixels wide, where the lens is sharp enough and that ray was blocked.
/// `shoot` renders that part of a picture `h` pixels high.
pub fn edges(
    subject: &str,
    h: usize,
    shoot: &mut dyn FnMut(&str, trace::Crop, u64) -> Vec<Vec<f64>>,
) -> Vec<Check> {
    (0..2)
        .flat_map(|v| {
            let (r, l, ..) = crate::edge::spread_real(v, h, 3, shoot);
            let name = crate::edge::VIEWS[v].0;
            [
                Check::err(
                    subject,
                    format!("double gauss lens, sharp edge of thrown light {name}"),
                    r.mean,
                    2.8,
                    format!("blurred over a radius of {:.1} pixels", r.mean),
                ),
                Check::err(
                    subject,
                    format!("double gauss lens, thrown light {name}"),
                    (l.mean - 1.0).abs(),
                    0.06,
                    format!("{:.3} \u{b1} {:.3} of what the edge should have", l.mean, l.sem()),
                ),
            ]
        })
        .collect()
}

pub fn check(subject: &str, change: impl Fn(&mut Settings)) -> Vec<Check> {
    let shoot = |s: &Stage, light: f64, first: u64| {
        rendered(s, 1024, first, 24, |s| {
            s.gather = false;
            s.light_paths = light;
            change(s)
        })
    };
    let mut c = vec![];
    for (i, (name, lens, focal)) in LENSES.iter().enumerate() {
        let s = scene(lens, focal);
        let with = shoot(&s, 64.0, 11_000);
        if i == 0 {
            let ours = scene("\"ideal\"", focal);
            c.extend(verdicts(
                subject,
                &format!("{name}, against ours"),
                &with,
                &shoot(&ours, 64.0, 12_000),
            ));
            c.extend(verdicts(
                subject,
                &format!("{name}, against ours, no lamp paths"),
                &shoot(&s, 0.0, 13_000),
                &shoot(&ours, 0.0, 14_000),
            ));
        } else {
            c.extend(verdicts(
                subject,
                &format!("{name}, lamp paths on and off"),
                &with,
                &shoot(&s, 0.0, 15_000),
            ));
        }
    }
    c.extend(check_real(subject, 64, |s| change(s)));
    c
}

/// How much less noise lamp paths leave with each lens: if they never run, none.
pub fn noise(light: f64, lens: &str, focal: &str) -> f64 {
    let r = rendered(&scene(lens, focal), 256, 500, 16, |s| {
        s.gather = false;
        s.light_paths = light
    });
    let mut n: Vec<f64> = (0..r[0].len())
        .map(|b| {
            let mut a = Acc::default();
            r.iter().for_each(|r| a.push(r[b][1]));
            a
        })
        .filter(|a| a.mean > 0.0)
        .map(|a| a.var().sqrt() / a.mean)
        .collect();
    n.sort_by(f64::total_cmp);
    n[n.len() * 9 / 10]
}
