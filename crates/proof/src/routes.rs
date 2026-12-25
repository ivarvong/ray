//! Every way light can reach the camera, one at a time.
//!
//! `plain` follows light by chance alone: it calls `Material::sample` and looks
//! at what glows where the path ends. No aiming at lamps, no paths from lamps,
//! no weights, so there is nothing in it that could forget a route. It also
//! keeps the light of each route apart, which answers a question that a
//! passing check cannot: had the renderer lost this route, would we know?
#![cfg(feature = "render")]
use crate::{
    image::{blocks, compare},
    par,
    report::Check,
    stats::{t_p, Acc},
};
use render::stage::Stage;
use spectra::*;
use std::collections::BTreeMap;
use std::path::Path;

pub const WIDTH: usize = 48;
pub const HEIGHT: usize = 28;
pub const BLOCKS: usize = WIDTH * HEIGHT / 16;

/// Surfaces to look at. Each is a slab under all the lamps and beside all the
/// things that throw light: (name, material, whether the 32-bit engine has it).
pub const SURFACES: [(&str, &str, bool); 12] = [
    ("matte", r#"{ "matte": { "color": 0.5 } }"#, true),
    ("polished gold", r#"{ "metal": { "kind": "gold" } }"#, true),
    ("satin copper", r#"{ "metal": { "kind": "copper", "roughness": 0.12 } }"#, true),
    ("brushed titanium", r#"{ "metal": { "kind": "titanium", "roughness": 0.35 } }"#, true),
    ("polished flint", r#"{ "glass": { "kind": "flint" } }"#, true),
    (
        "green crown glass",
        r#"{ "glass": { "kind": "crown", "absorption": { "points": [[400, 30], [530, 2], [700, 25]] } } }"#,
        true,
    ),
    ("satin glass", r#"{ "glass": { "kind": "crystal", "roughness": 0.1 } }"#, false),
    ("frosted glass", r#"{ "glass": { "kind": "crown", "roughness": 0.35 } }"#, false),
    ("clear coat on paint", r#"{ "glossy": { "color": 0.3 } }"#, true),
    ("satin coat on paint", r#"{ "glossy": { "color": 0.3, "roughness": 0.2 } }"#, true),
    (
        "clear coat on satin silver",
        r#"{ "lacquered": { "metal": { "kind": "silver", "roughness": 0.15 } } }"#,
        false,
    ),
    (
        "satin coat on polished silver",
        r#"{ "lacquered": { "metal": { "kind": "silver" }, "roughness": 0.15 } }"#,
        false,
    ),
];

/// `all` adds the throwers that only the 64-bit engine has.
pub fn scene(material: &str, all: bool) -> String {
    let more = if all {
        r#",
    { "name": "satin glass", "shape": { "sphere": { "center": [0.012, -0.075, 0.034], "radius": 0.026 } }, "material": "satin glass" },
    { "name": "coated ball", "shape": { "sphere": { "center": [-0.135, -0.06, 0.032], "radius": 0.024 } }, "material": "coated" }"#
    } else {
        ""
    };
    let extra = if all {
        r#",
    "satin glass": { "glass": { "kind": "crystal", "roughness": 0.08 } },
    "coated": { "glossy": { "color": 0.3 } }"#
    } else {
        ""
    };
    format!(
        r#"{{
  "film": {{ "width": {WIDTH}, "height": {HEIGHT}, "samples": 1024, "adaptive": false, "denoise": false }},
  "camera": {{ "focal_mm": 52, "f_number": 11, "views": [{{ "eye": [0.02, -0.62, 0.36], "target": [0, 0.0, 0.035] }}] }},
  "sky": {{ "gradient": {{ "horizon": {{ "nits": 300 }}, "zenith": {{ "nits": 80 }}, "below": {{ "nits": 150 }} }} }},
  "materials": {{
    "looked at": {material},
    "mirror": {{ "metal": {{ "kind": "silver" }} }},
    "satin": {{ "metal": {{ "kind": "silver", "roughness": 0.1 }} }},
    "flint": {{ "glass": {{ "kind": "flint" }} }}{extra},
    "white": {{ "light": {{ "light": {{ "color": {{ "blackbody": 6500 }}, "nits": 3000 }} }} }},
    "warm": {{ "light": {{ "light": {{ "color": {{ "blackbody": 3000 }}, "nits": 3000 }} }} }},
    "cold": {{ "light": {{ "light": {{ "color": {{ "blackbody": 12000 }}, "nits": 3000 }}, "two_sided": true }} }}
  }},
  "objects": [
    {{ "name": "slab", "shape": {{ "box": {{ "size": [0.5, 0.36, 0.02] }} }}, "material": "looked at", "place": [{{ "move_to": [0, 0, -0.01] }}] }},
    {{ "name": "mirror ball", "shape": {{ "sphere": {{ "center": [0.105, 0.035, 0.046], "radius": 0.042 }} }}, "material": "mirror" }},
    {{ "name": "satin ball", "shape": {{ "sphere": {{ "center": [0.0, 0.06, 0.046], "radius": 0.042 }} }}, "material": "satin" }},
    {{ "name": "flint ball", "shape": {{ "sphere": {{ "center": [-0.1, 0.03, 0.046], "radius": 0.042 }} }}, "material": "flint" }}{more},
    {{ "name": "quad lamp", "shape": {{ "quad": {{ "corner": [-0.28, 0.0, 0.3], "u": [0, 0.16, 0], "v": [0.15, 0, 0.05] }} }}, "material": "white" }},
    {{ "name": "round lamp", "shape": {{ "sphere": {{ "center": [0.22, -0.02, 0.24], "radius": 0.06 }} }}, "material": "warm" }},
    {{ "name": "disk lamp", "shape": {{ "disk": {{ "center": [0.02, 0.24, 0.2], "normal": [0, -1, -0.4], "radius": 0.08 }} }}, "material": "cold" }},
    {{ "name": "mesh lamp", "shape": {{ "mesh": {{ "positions": [[-0.04, -0.2, 0.33], [0.12, -0.2, 0.33], [0.04, -0.04, 0.36]], "triangles": [[0, 2, 1]] }} }}, "material": "white" }}
  ]
}}"#
    )
}

/// Light that starts, ends or passes inside glass, where radiance is counted
/// differently and a renderer has to remember which side it is on.
pub const INSIDE: [&str; 3] = ["lamps in glass", "things in glass", "eye in glass"];

fn inside(name: &str) -> String {
    let film = format!(
        r#""film": {{ "width": {WIDTH}, "height": {HEIGHT}, "samples": 1024, "adaptive": false, "denoise": false }}"#
    );
    let materials = r#""materials": {
    "floor": { "matte": { "color": 0.5 } }, "white": { "matte": { "color": 0.8 } },
    "flint": { "glass": { "kind": "flint" } }, "crown": { "glass": { "kind": "crown" } },
    "satin": { "metal": { "kind": "silver", "roughness": 0.12 } }, "mirror": { "metal": { "kind": "silver" } },
    "lamp": { "light": { "light": { "color": { "blackbody": 5000 }, "nits": 4000 } } },
    "sheet": { "light": { "light": { "color": { "blackbody": 8000 }, "nits": 4000 }, "two_sided": true } }
  }"#;
    let sky = |h: f64, z: f64| {
        format!(
            r#""sky": {{ "gradient": {{ "horizon": {{ "nits": {h} }}, "zenith": {{ "nits": {z} }}, "below": {{ "nits": {h} }} }} }}"#
        )
    };
    let eye = |from: &str, at: &str, mm: f64| {
        format!(
            r#""camera": {{ "focal_mm": {mm}, "f_number": 11, "views": [{{ "eye": {from}, "target": {at} }}] }}"#
        )
    };
    let ball = |name: &str, c: &str, r: f64, m: &str| {
        format!(
            r#"{{ "name": "{name}", "shape": {{ "sphere": {{ "center": {c}, "radius": {r} }} }}, "material": "{m}" }}"#
        )
    };
    let floor = r#"{ "name": "floor", "shape": { "plane": {} }, "material": "floor" }"#.to_string();
    let quad = |name: &str, c: &str, u: &str, v: &str, m: &str| {
        format!(
            r#"{{ "name": "{name}", "shape": {{ "quad": {{ "corner": {c}, "u": {u}, "v": {v} }} }}, "material": "{m}" }}"#
        )
    };
    let block = |name: &str, size: &str, at: &str, m: &str| {
        format!(
            r#"{{ "name": "{name}", "shape": {{ "box": {{ "size": {size} }} }}, "material": "{m}", "place": [{{ "move_to": {at} }}] }}"#
        )
    };
    // A glass shell 4 mm thick: down the outside, up the inside, around air.
    let half = |r: f64, up: bool| {
        (0..=24).map(move |i| {
            let a = std::f64::consts::PI * (if up { 24 - i } else { i }) as f64 / 24.0;
            format!("[{:.6}, {:.6}]", (r * a.sin()).max(0.0), r * a.cos())
        })
    };
    let wall = half(0.036, false).chain(half(0.04, true)).collect::<Vec<_>>().join(", ");
    let bulb = format!(
        r#"{{ "name": "bulb", "shape": {{ "lathe": {{ "profile": [{wall}], "closed": true, "smooth": false, "around": 96 }} }}, "material": "crown", "place": [{{ "move_to": [0.13, -0.04, 0.041] }}] }}"#
    );
    let (sky, eye, objects) = match name {
        // A ball in a ball, a sheet in a block, and a bulb: glass with air inside.
        "lamps in glass" => (
            sky(20.0, 10.0),
            eye("[0.02, -0.62, 0.36]", "[0, 0, 0.03]", 52.0),
            vec![
                floor,
                ball("flint around a lamp", "[-0.11, 0.02, 0.061]", 0.06, "flint"),
                ball("lamp in flint", "[-0.11, 0.02, 0.061]", 0.03, "lamp"),
                block("crown block", "[0.1, 0.1, 0.09]", "[0.03, 0.05, 0.046]", "crown"),
                quad(
                    "sheet in crown",
                    "[0.005, 0.03, 0.03]",
                    "[0.05, 0, 0]",
                    "[0, 0.02, 0.045]",
                    "sheet",
                ),
                ball("mirror in crown", "[0.05, 0.02, 0.05]", 0.014, "mirror"),
                bulb,
                ball("lamp in the bulb", "[0.13, -0.04, 0.041]", 0.02, "lamp"),
                ball("mirror ball", "[-0.02, -0.08, 0.026]", 0.025, "mirror"),
                ball("satin ball", "[0.06, -0.11, 0.023]", 0.022, "satin"),
            ],
        ),
        "things in glass" => (
            sky(200.0, 60.0),
            eye("[0.02, -0.62, 0.36]", "[0, 0, 0.03]", 52.0),
            vec![
                floor,
                ball("flint around white", "[-0.1, 0.02, 0.056]", 0.055, "flint"),
                ball("white in flint", "[-0.1, 0.02, 0.056]", 0.03, "white"),
                block("crown block", "[0.1, 0.08, 0.09]", "[0.02, 0.05, 0.046]", "crown"),
                ball("satin in crown", "[0.02, 0.05, 0.046]", 0.03, "satin"),
                ball("crown around mirror", "[0.13, -0.02, 0.046]", 0.045, "crown"),
                ball("mirror in crown", "[0.13, -0.02, 0.046]", 0.02, "mirror"),
                quad("quad lamp", "[-0.28, 0.0, 0.3]", "[0, 0.16, 0]", "[0.15, 0, 0.05]", "lamp"),
                ball("round lamp", "[0.22, -0.02, 0.24]", 0.06, "lamp"),
            ],
        ),
        // Looking out of a glass block that the camera sits in.
        _ => (
            sky(300.0, 80.0),
            eye("[0, -0.3, 0.1]", "[0, 0.1, 0.06]", 30.0),
            vec![
                floor,
                block("block around the eye", "[0.4, 0.3, 0.16]", "[0, -0.25, 0.1]", "crown"),
                ball("white in the block", "[-0.05, -0.14, 0.09]", 0.015, "white"),
                ball("lamp in the block", "[0.07, -0.13, 0.13]", 0.015, "lamp"),
                ball("mirror ball", "[0.07, 0.06, 0.05]", 0.045, "mirror"),
                ball("satin ball", "[-0.06, 0.08, 0.05]", 0.045, "satin"),
                quad("quad lamp", "[-0.2, 0.1, 0.3]", "[0, 0.16, 0]", "[0.3, 0, 0.0]", "lamp"),
            ],
        ),
    };
    format!("{{ {film}, {eye}, {sky}, {materials}, \"objects\": [\n{}\n] }}", objects.join(",\n"))
}

/// Every scene here: its name, the file its answer is in, and its text. Where
/// `all` is false, without what the 32-bit engine lacks.
pub fn scenes(all: bool) -> Vec<(&'static str, String, String)> {
    let file =
        |n: &str, all: bool| format!("{}{}", n.replace(' ', "-"), if all { "" } else { "-32" });
    SURFACES
        .iter()
        .filter(|s| all || s.2)
        .map(|s| (s.0, file(s.0, all), scene(s.1, all)))
        .chain(INSIDE.iter().map(|n| (*n, file(n, true), inside(n))))
        .collect()
}

/// What the path met first, then second if that was another thing, whether more
/// followed, and what lit it. `NONE` stands for the sky.
pub type Key = (u16, u16, bool, u16);
pub const NONE: u16 = u16::MAX;

pub fn name(s: &Stage, k: Key) -> String {
    let of = |i: u16| {
        if i == NONE {
            "sky".to_string()
        } else {
            s.scene.objects[i as usize].name.clone()
        }
    };
    let mut out = format!("{} < ", of(k.3));
    if k.2 {
        out += "... < ";
    }
    if k.1 != NONE {
        out += &(of(k.1) + " < ");
    }
    if k.0 == NONE {
        out + "camera"
    } else {
        out + &of(k.0) + " < camera"
    }
}

/// XYZ of every block, and Y of every block by route.
pub struct Run {
    pub blocks: Vec<[f64; 3]>,
    pub routes: BTreeMap<Key, Vec<f64>>,
}

pub fn plain(s: &Stage, samples: u32, seed: u64) -> Run {
    let (world, camera, bounces) = (s.world(0), s.camera(0), s.scene.film.bounces);
    let (w, h) = (s.scene.film.width as usize, s.scene.film.height as usize);
    let done = par::map(w * h, |i| {
        let mut routes: BTreeMap<Key, f64> = BTreeMap::new();
        let mut xyz = [0.0; 3];
        for k in 0..samples {
            // Not the renderer's numbers: another key, and independent samples.
            let mut rng = Rng::new(seed ^ 0x9E37_79B9_7F4A, 77, i as u64, k);
            let mut l = Wavelengths::sample(rng.f64());
            let film =
                [((i % w) as f64 + rng.f64()) / w as f64, ((i / w) as f64 + rng.f64()) / h as f64];
            let Some((mut ray, weight)) = camera.ray(film, &l, &mut rng) else { continue };
            let (mut beta, mut alone) = (Spectrum::ONE * weight, false);
            let (mut key, mut last): (Key, u16) = ((NONE, NONE, false, NONE), NONE);
            for depth in 0u32.. {
                let mut add = |to: u16, light: Spectrum| {
                    let c = l.to_xyz(light);
                    (0..3).for_each(|a| xyz[a] += c[a]);
                    if c[1] != 0.0 {
                        *routes.entry((key.0, key.1, key.2, to)).or_default() += c[1];
                    }
                };
                let Some((hit, object)) = world.hit(&ray) else {
                    add(NONE, beta * world.environment.radiance(&ray, &l));
                    break;
                };
                let (m, object, wo) =
                    (&*world.objects[object as usize].material, object as u16, -ray.dir);
                if wo.dot(hit.ng) < 0.0 {
                    beta = beta * m.interior(hit.t, &l);
                }
                if m.emits() {
                    add(object, beta * m.emitted(&hit, wo, &l));
                }
                if depth >= bounces {
                    break;
                }
                let Some(sc) = m.sample(&hit, wo, &l, &mut rng) else { break };
                if object != last {
                    if key.0 == NONE {
                        key.0 = object
                    } else if key.1 == NONE {
                        key.1 = object
                    } else {
                        key.2 = true
                    }
                    last = object;
                }
                beta = beta * sc.weight;
                if sc.dispersive && !alone {
                    beta = beta.hero_only();
                    l = l.hero_only();
                    alone = true;
                }
                if beta.max() <= 0.0 {
                    break;
                }
                if depth >= 5 {
                    let live = (2.0 * beta.max()).min(0.95);
                    if rng.f64() >= live {
                        break;
                    }
                    beta = beta * (1.0 / live);
                }
                ray = trace::world::leave(&hit, sc.dir, ray.time);
            }
        }
        (xyz.map(|v| v / samples as f64), routes)
    });
    let n = w / 4;
    let mut run = Run { blocks: vec![[0.0; 3]; n * (h / 4)], routes: BTreeMap::new() };
    for (i, (xyz, routes)) in done.into_iter().enumerate() {
        let b = i / w / 4 * n + i % w / 4;
        if i / w / 4 >= h / 4 {
            continue;
        }
        (0..3).for_each(|a| run.blocks[b][a] += xyz[a] / 16.0);
        for (k, v) in routes {
            run.routes.entry(k).or_insert_with(|| vec![0.0; n * (h / 4)])[b] +=
                v / samples as f64 / 16.0;
        }
    }
    run
}

pub fn stage(text: &str) -> Stage {
    Stage::read(text, Path::new("."))
        .unwrap_or_else(|p| panic!("{:?}", p.iter().map(|p| p.to_string()).collect::<Vec<_>>()))
}

/// Inside glass, light finds the small things that show it by lamp paths alone,
/// and few of the usual 16 a pixel land there: a run without any looks sure of
/// too little light. More of them make the blocks' noise tell the truth. Where the
/// eye is in the glass all thrown light is seen through it, so `gather` would blur
/// more than these blocks forgive; the `size` checks measure that blur.
pub fn enough(file: &str, s: &mut trace::Settings) {
    if file.contains("-in-glass") {
        s.samples = 256;
        s.light_paths = 512.0;
    }
    if file.contains("eye-in-glass") {
        s.gather = false;
    }
}

/// A scene that doesn't say how many paths start at its lamps finds that out by itself.
/// A check that says so gets the number it asks for.
pub fn changed(s: &mut trace::Settings, change: impl Fn(&mut trace::Settings)) {
    let guess = s.light_paths;
    change(s);
    s.weigh &= s.light_paths == guess;
}

/// The renderer's blocks, one entry per seed.
pub fn rendered(
    s: &Stage,
    samples: u32,
    first: u64,
    reps: u32,
    change: impl Fn(&mut trace::Settings),
) -> Vec<Vec<[f64; 3]>> {
    // As `render` does: with many lamps, which can be seen from where is learned first.
    let (mut world, camera) = (s.world(0), s.camera(0));
    world.learn(&camera);
    (0..reps)
        .map(|k| {
            let mut set =
                trace::Settings { filter: 0.5, seed: first + k as u64, samples, ..s.settings(0) };
            changed(&mut set, &change);
            blocks(&trace::render(&world, &camera, &set).frame, [1.0; 3])
        })
        .collect()
}

/// A stored answer: runs of `plain`, and each route's mean light by block.
pub struct Stored {
    pub runs: Vec<Vec<[f64; 3]>>,
    pub routes: Vec<(String, Vec<f64>)>,
}

/// `runs` are what a renderer is held against. `more` only says which light is
/// whose: runs of their own, so that their noise cannot lean on the verdict.
pub fn write(s: &Stage, runs: &[Run], more: &[Run]) -> String {
    let mut out = format!("{}\n", runs.len());
    for r in runs {
        for b in &r.blocks {
            out += &format!("{:.5e} {:.5e} {:.5e}\n", b[0], b[1], b[2]);
        }
    }
    let runs = more;
    let mut keys: Vec<Key> = runs.iter().flat_map(|r| r.routes.keys().copied()).collect();
    keys.sort();
    keys.dedup();
    let total: Vec<f64> = (0..runs[0].blocks.len())
        .map(|b| runs.iter().map(|r| r.blocks[b][1]).sum::<f64>() / runs.len() as f64)
        .collect();
    for k in keys {
        let mean: Vec<f64> = (0..total.len())
            .map(|b| {
                runs.iter().filter_map(|r| r.routes.get(&k)).map(|v| v[b]).sum::<f64>()
                    / runs.len() as f64
            })
            .collect();
        // Less than a thousandth of every block's light is no use to anyone.
        if mean.iter().zip(&total).all(|(m, t)| m / t < 1e-3) {
            continue;
        }
        out += &format!(
            "{}|{}\n",
            name(s, k),
            mean.iter()
                .map(|v| if *v == 0.0 { "0".into() } else { format!("{v:.3e}") })
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    out
}

pub fn read(text: &str) -> Stored {
    let mut lines = text.lines();
    let n: usize = lines.next().unwrap().parse().unwrap();
    let mut rows = vec![];
    let mut routes = vec![];
    for l in lines {
        let floats = |l: &str| l.split(' ').map(|x| x.parse::<f64>().unwrap()).collect::<Vec<_>>();
        match l.split_once('|') {
            Some((k, v)) => routes.push((k.to_string(), floats(v))),
            None => {
                let v = floats(l);
                rows.push([v[0], v[1], v[2]])
            }
        }
    }
    Stored { runs: rows.chunks(rows.len() / n).map(|c| c.to_vec()).collect(), routes }
}

pub fn verdicts(
    subject: &str,
    what: &str,
    ours: &[Vec<[f64; 3]>],
    theirs: &[Vec<[f64; 3]>],
) -> Vec<Check> {
    (0..3)
        .map(|c| {
            compare(subject, &format!("{what}, {}", ["X", "Y", "Z"][c]), ours, theirs, WIDTH / 4, c)
        })
        .collect()
}

/// How well each route's own light shows up in a renderer's picture.
pub struct Found {
    pub route: String,
    /** largest share it has in any block */
    pub share: f64,
    /** its light in the picture, 1 when right */
    pub amount: f64,
    pub error: f64,
    /** degrees of freedom behind the error */
    pub nu: f64,
    pub p: f64,
}

/// Looks for every route by its pattern over the picture. The blocks are
/// weighed by the route's light over their noise, which sees a lost route long
/// before a test of the whole picture does.
pub fn find(ours: &[Vec<[f64; 3]>], stored: &Stored) -> Vec<Found> {
    let acc = |runs: &[Vec<[f64; 3]>], f: &dyn Fn(&Vec<[f64; 3]>) -> f64| {
        let mut a = Acc::default();
        runs.iter().for_each(|r| a.push(f(r)));
        a
    };
    let n = stored.runs[0].len();
    let (total, noise): (Vec<f64>, Vec<f64>) = (0..n)
        .map(|b| {
            let (t, o) = (acc(&stored.runs, &|r| r[b][1]), acc(ours, &|r| r[b][1]));
            (t.mean, t.sem().powi(2) + o.sem().powi(2) + (1e-4 * t.mean).powi(2))
        })
        .unzip();
    stored
        .routes
        .iter()
        .map(|(k, light)| {
            let w: Vec<f64> = light.iter().zip(&noise).map(|(l, v)| l / v).collect();
            let whole: f64 = light.iter().zip(&w).map(|(l, w)| l * w).sum();
            let seen =
                |r: &Vec<[f64; 3]>| r.iter().zip(&w).map(|(b, w)| b[1] * w).sum::<f64>() / whole;
            let (a, b) = (acc(ours, &seen), acc(&stored.runs, &seen));
            let (va, vb) = (a.sem().powi(2), b.sem().powi(2));
            let nu = (va + vb).powi(2) / (va * va / (a.n - 1.0) + vb * vb / (b.n - 1.0));
            // What f32 and the stored digits round away.
            let floor = 1e-5 * total.iter().zip(&w).map(|(t, w)| t * w).sum::<f64>() / whole;
            let error = (va + vb + floor * floor).sqrt();
            Found {
                route: k.clone(),
                share: light.iter().zip(&total).map(|(v, t)| v / t).fold(0.0, f64::max),
                amount: 1.0 + a.mean - b.mean,
                error,
                nu,
                p: t_p((a.mean - b.mean) / error, nu),
            }
        })
        .collect()
}

impl Found {
    /// Would its loss have been seen in nearly every run? Even with noise two
    /// sigmas against it, among all the routes of a scene, at the level of a full
    /// run. Few runs make a wide t, so this asks for more than so many sigmas;
    /// `tests/notices.rs` takes the routes away one by one to see that it holds.
    pub fn guarded(&self) -> bool {
        t_p((1.0 / self.error - 2.0).max(0.0), self.nu) * 100.0 < 5e-7
    }
}

/// The answer stored in a file that `scenes` names.
pub fn stored(file: &str) -> Option<Stored> {
    macro_rules! files { ($($f:literal)*) => { [$(($f, include_str!(concat!("../refs/routes/", $f, ".txt")))),*] } }
    const FILES: [(&str, &str); 23] = files!["matte" "matte-32" "polished-gold" "polished-gold-32" "satin-copper" "satin-copper-32" "brushed-titanium" "brushed-titanium-32"
        "polished-flint" "polished-flint-32" "green-crown-glass" "green-crown-glass-32" "satin-glass" "frosted-glass" "clear-coat-on-paint" "clear-coat-on-paint-32"
        "satin-coat-on-paint" "satin-coat-on-paint-32" "clear-coat-on-satin-silver" "satin-coat-on-polished-silver" "lamps-in-glass" "things-in-glass" "eye-in-glass"];
    FILES.iter().find(|f| f.0 == file).map(|f| read(f.1))
}

/// Three checks on the whole picture and one on its routes.
pub fn check(subject: &str, what: &str, ours: &[Vec<[f64; 3]>], stored: &Stored) -> Vec<Check> {
    let mut out = verdicts(subject, what, ours, &stored.runs);
    let found = find(ours, stored);
    let guarded: Vec<&Found> = found.iter().filter(|f| f.guarded()).collect();
    let worst = guarded.iter().min_by(|a, b| a.p.total_cmp(&b.p)).expect("some route is bright");
    let big = found.iter().filter(|f| !f.guarded()).map(|f| f.share).fold(0.0, f64::max);
    out.push(Check::p(subject, format!("{what}, route by route"), (worst.p * guarded.len() as f64).min(1.0),
        format!("{} routes, none lost; furthest off is {} at {:.3} ± {:.3} of its light; routes too faint to judge bring at most {:.1}% of any spot", guarded.len(), worst.route, worst.amount, worst.error, big * 100.0)));
    out
}
