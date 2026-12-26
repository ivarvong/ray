//! One pixel, explained in the scene's own names.

use crate::data::Data;
use crate::json::Json;
use crate::stage::Stage;
use trace::path::{Bounce, Source};
use trace::Settings;

fn object(fields: Vec<(&str, Json)>) -> Json {
    Json::Object(fields.into_iter().map(|(k, v)| (k.into(), v.into())).collect())
}
fn text(s: impl Into<String>) -> Json {
    Json::Text(s.into())
}
fn list(v: impl Iterator<Item = Json>) -> Json {
    Json::List(v.map(Into::into).collect())
}
/// Four significant digits; more would be noise.
fn short(v: f64) -> Json {
    if v == 0.0 || !v.is_finite() {
        return Json::Number(if v.is_finite() { 0.0 } else { f64::NAN });
    }
    let k = 10f64.powi(3 - v.abs().log10().floor() as i32);
    Json::Number((v * k).round() / k)
}

/// Routes past this many are summed up in one line.
const ROUTES: usize = 12;

pub fn explain(stage: &Stage, s: &Settings, x: usize, y: usize) -> Json {
    let world = stage.world(s.frame);
    let e = trace::explain(&world, &stage.camera(s.frame), s, x, y);
    let name = |i: u32| stage.scene.objects.get(i as usize).map_or("?".into(), |o| o.name.clone());
    // The picture holds radiance; people read luminance.
    let unit = look::color::luminance_unit();
    let nits = e.xyz[1] * unit;
    let route = |r: &trace::render::Route| {
        let steps = r.bounces.iter().map(|b| match b.kind {
            Bounce::Refract => format!("through {}", name(b.object)),
            Bounce::Mirror => format!("mirrored by {}", name(b.object)),
            Bounce::Reflect => format!("off {}", name(b.object)),
            Bounce::Turn => format!("turned in {}", name(b.object)),
        });
        let end = match r.source {
            Source::Sky => "sky".into(),
            Source::Object(i) => name(i),
        };
        object(vec![
            ("route", text(steps.chain([end]).collect::<Vec<_>>().join(", then "))),
            ("nits", short(r.value * unit)),
            ("error", short(r.error * unit)),
            ("share", short(r.value * unit / nits.max(1e-300))),
        ])
    };
    let rest: f64 = e.routes.iter().skip(ROUTES).map(|r| r.value).sum();
    object(vec![
        ("pixel", [x as f64, y as f64].write()),
        ("frame", Json::Number(s.frame as f64)),
        ("samples", Json::Number(s.samples as f64)),
        ("xyz", list(e.xyz.iter().map(|v| short(*v)))),
        ("nits", short(nits)),
        ("error", short(e.error * unit)),
        (
            "first_hits",
            list(e.first_hits.iter().map(|h| {
                object(vec![
                    ("object", text(name(h.object))),
                    (
                        "material",
                        text(
                            stage
                                .scene
                                .objects
                                .get(h.object as usize)
                                .map_or("?".into(), |o| o.material.clone()),
                        ),
                    ),
                    ("share", short(h.share)),
                    ("distance", short(h.distance)),
                    ("point", list(h.point.to_array().into_iter().map(short))),
                    ("normal", list(h.normal.to_array().into_iter().map(short))),
                ])
            })),
        ),
        ("routes", list(e.routes.iter().take(ROUTES).map(route))),
        (
            "other_routes",
            object(vec![
                ("count", Json::Number(e.routes.len().saturating_sub(ROUTES) as f64)),
                ("nits", short(rest * unit)),
            ]),
        ),
    ])
}
