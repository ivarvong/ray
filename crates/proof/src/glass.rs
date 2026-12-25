//! Lamps of any size through clear glass, on a floor that the camera sees in a mirror and
//! through glass. Two searches bring that light, going on from the floor and adding up what
//! lamp paths left there, and their shares must add up to one. The total says whether they do.
#![cfg(feature = "render")]
use crate::{
    report::Check,
    routes::{rendered, stage},
    stats::Acc,
};
use trace::Settings;

pub fn scene(lamp: f64, floor: &str, ball: &str) -> String {
    let nits = 40.0 / (lamp * lamp);
    format!(
        r#"{{
  "film": {{ "width": 48, "height": 28, "samples": 256, "adaptive": false, "denoise": false }},
  "camera": {{ "focal_mm": 60, "f_number": 11, "views": [{{ "eye": [0.03, -0.62, 0.26], "target": [0, 0, 0.03] }}] }},
  "sky": {{ "even": {{ "nits": 20 }} }},
  "materials": {{ "floor": {floor}, "glass": {{ "glass": {{ "kind": "{ball}" }} }}, "silver": {{ "metal": {{ "kind": "silver" }} }},
    "lamp": {{ "light": {{ "light": {{ "color": {{ "blackbody": 5600 }}, "nits": {nits} }} }} }} }},
  "objects": [
    {{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }},
    {{ "name": "thrower", "shape": {{ "sphere": {{ "center": [-0.06, 0.0, 0.05], "radius": 0.035 }} }}, "material": "glass" }},
    {{ "name": "other thrower", "shape": {{ "sphere": {{ "center": [0.09, 0.0, 0.05], "radius": 0.035 }} }}, "material": "glass" }},
    {{ "name": "near ball", "shape": {{ "sphere": {{ "center": [0.045, -0.2, 0.09], "radius": 0.045 }} }}, "material": "glass" }},
    {{ "name": "mirror", "shape": {{ "quad": {{ "corner": [-0.2, 0.14, 0], "u": [0.4, 0, 0], "v": [0, -0.05, 0.13] }} }}, "material": "silver" }},
    {{ "name": "lamp", "shape": {{ "sphere": {{ "center": [0.14, -0.36, 0.5], "radius": {lamp} }} }}, "material": "lamp" }}
  ] }}"#
    )
}

/// (what, lamp's radius, glass)
pub const LAMPS: [(&str, f64, &str); 2] = [("big", 0.18, "crown"), ("middling", 0.08, "flint")];
pub const FLOOR: &str = r#"{ "matte": { "color": 0.6 } }"#;

/// `total` gives the light of whole pictures, 96x56, with the cleanup on or off, one entry
/// a run. The blur itself moves a little light out of sight: 0.12% at this size, less in
/// bigger pictures.
pub fn check_by(
    subject: &str,
    mut total: impl FnMut(&render::stage::Stage, bool) -> Acc,
) -> Vec<Check> {
    LAMPS
        .map(|(size, lamp, ball)| {
            let mut s = stage(&scene(lamp, FLOOR, ball));
            (s.scene.film.width, s.scene.film.height) = (96, 56);
            let (on, off) = (total(&s, true), total(&s, false));
            let (d, e) = (
                on.mean / off.mean - 1.0,
                ((on.sem() / on.mean).powi(2) + (off.sem() / off.mean).powi(2)).sqrt(),
            );
            Check::err(
                subject,
                format!("light of a {size} lamp through clear glass"),
                d.abs(),
                0.01,
                format!(
                    "{:+.2} \u{b1} {:.2}% with the cleanup on against off",
                    d * 100.0,
                    e * 100.0
                ),
            )
        })
        .to_vec()
}

/// `change` applies to the side with `gather`.
pub fn check(subject: &str, change: impl Fn(&mut Settings)) -> Vec<Check> {
    check_by(subject, |s, on| {
        let mut a = Acc::default();
        for r in rendered(s, 64, if on { 20_000 } else { 30_000 }, 120, |s| {
            s.gather = on;
            if on {
                change(s)
            }
        }) {
            a.push(r.iter().map(|b| b[1]).sum());
        }
        a
    })
}
