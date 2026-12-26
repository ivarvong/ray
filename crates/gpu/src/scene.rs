//! From a checked scene to the words the kernel reads. All geometry is moved so
//! that the eye is the origin, in 64 bits, and only then rounded to 32. Where
//! things move, that is how they stand in the middle of the exposure.

use crate::shade::{
    arg, branch, cam, caster, facet, lamp, mat, prim, what, Needs, BRANCH, CURVE, NONE,
};
use crate::tree;
use look::paint::Lay;
use matter::{light, per_nm, Tables};
use moving::Course;
use render::{geometry, motion, scene as s, stage::Stage};
use shader::Shader;
use spectra::*;
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::path::Path;
use std::sync::Arc;
use trace::{glow, MeshData, Pose};

mod lens;
pub mod matter;
mod moving;
mod paint;

/// Buffers by name, and the picture they make.
#[derive(Clone)]
pub struct Flat {
    pub buffers: BTreeMap<&'static str, Vec<u32>>,
    pub width: u32,
    pub height: u32,
    pub primitives: usize,
    /** without any of these the picture would be wrong */
    pub needs: Needs,
    /** the lens can be run backwards, for light paths */
    pub follows: bool,
    /** light is to be kept where it lands (`shade::near`); without that the picture is as bright, only noisier */
    pub gathers: bool,
    /** files the scene brings, in the order of `what` */
    pub shaders: Vec<Arc<Shader>>,
}

struct Thing {
    /** the object it is part of */
    object: usize,
    /** who moves it, or `NONE` */
    mover: u32,
    kind: u32,
    data: [Vec3; 3],
    normals: Option<[Vec3; 3]>,
    /** across and down a picture */
    uvs: Option<[[f64; 2]; 3]>,
    material: u32,
    bounds: Option<Aabb>,
}

fn words(v: Vec3) -> [u32; 3] {
    v.to_array().map(|c| (c as f32).to_bits())
}

/// Says in which polished balls to search for lamps in a frame, and what each search is worth,
/// see `shade::glint`: `worth`, `all` or `never`. A function and not a word, so that a program
/// that never searches doesn't carry the rule, which needs all of `trace` (760 kB of Wasm).
pub type Search = fn(&Stage, u32) -> Balls;
/// By the number of their object: how often a search there finds anything. `trace` knows both.
pub type Balls = BTreeMap<usize, f64>;

/// `base` is where the scene's own files are found.
pub fn flatten(stage: &Stage, frame: u32, base: &Path) -> Result<Flat, String> {
    flatten_for(stage, frame, base, worth)
}
pub fn flatten_for(stage: &Stage, frame: u32, base: &Path, search: Search) -> Result<Flat, String> {
    let scene = &stage.scene;
    let shutter = stage.shutter(frame);
    let mut tables = Tables::default();
    for c in 0..3 {
        tables.add(per_nm(|nm| cie::xyz(nm)[c] / cie::Y_INTEGRAL));
    }

    let middle = 0.5 * (shutter.0 + shutter.1);
    let (view, focus) = motion::view(&scene.camera.views, scene.camera.ease, middle);
    let (iris, lens, needs) = lens::lens(&stage.camera(frame), Needs::default())?;
    let camera = camera(scene, view, focus, iris);
    let eye = view.translate;
    // The camera comes first, whether it moves or not.
    let filmed =
        Course::of(shutter, eye, |t| motion::view(&scene.camera.views, scene.camera.ease, t).0)?;
    let mut movers = vec![filmed];

    let mut heaven = vec![];
    let sky = match &scene.sky {
        s::Sky::Even(l) => {
            let c = tables.add(light(l));
            [c, c, c]
        }
        s::Sky::Gradient(g) => [
            tables.add(light(&g.horizon)),
            tables.add(light(&g.zenith)),
            tables.add(light(&g.below)),
        ],
        s::Sky::Shader(_) => [0; 3],
    };
    let mut sky = sky;

    let (mut knobs, mut shaders, mut patterns) = (vec![], vec![], vec![]);
    let mut materials = matter::rows(stage, &mut tables, &mut knobs, &mut shaders, &mut patterns)?;
    // Where each shader's numbers start, in the order of `stage.shaders`.
    let at_knobs: Vec<u32> = scene
        .materials
        .keys()
        .zip(materials.chunks_exact(mat::STRIDE as usize))
        .filter(|(k, _)| stage.shaders.contains_key(*k))
        .map(|(_, m)| m[mat::FIRST as usize])
        .collect();
    let colouring = patterns.len() as u32;
    shaders.extend(patterns);
    if let Some(h) = &stage.heaven(frame) {
        // Last, after the materials' and the patterns'.
        sky[0] = knobs.len() as u32;
        knobs.extend(&h.ready.row);
        shaders.push(h.ready.shader.clone());
        heaven = h.map.words.clone();
    }
    let mut lens: Vec<u32> = lens.iter().map(|&v| (v as f32).to_bits()).collect();
    let mut follows = true;
    if let Some(l) = stage.lens(frame) {
        lens = lens::shaded(&l, knobs.len() as u32);
        knobs.extend(&l.ready.row);
        shaders.push(l.ready.shader.clone());
        follows = l.returns;
    }
    let names: Vec<&String> = scene.materials.keys().collect();
    let mut things: Vec<Thing> = vec![];
    let mut pictures = paint::Pictures::default();
    // Of the blur in `look::paint::Eye`.
    let sees = {
        let e = stage.eye(frame);
        e.pixel * (2.0 / e.samples.sqrt()).min(1.0)
    };
    for (object, o) in scene.objects.iter().enumerate() {
        let course = Course::of(shutter, eye, |t| motion::pose(&o.place, o.ease, t))
            .map_err(|e| format!("{:?}: {e}", o.name))?;
        let mover = if course.still {
            NONE
        } else {
            movers.push(course);
            movers.len() as u32 - 1
        };
        let material = names
            .iter()
            .position(|n| **n == o.material)
            .ok_or("a checked scene names its materials")? as u32;
        let pose = motion::pose(&o.place, o.ease, middle);
        let wears = |k: u32| materials[(material * mat::STRIDE + k) as usize];
        let asks = if wears(mat::KIND) >= mat::SHADER {
            Some(mat::SECOND)
        } else if matches!(wears(mat::KIND), mat::MATTE | mat::PLASTIC) && wears(mat::PATTERN) != 0
        {
            Some(mat::HOME)
        } else {
            None
        };
        let rub = (matches!(wears(mat::KIND), mat::METAL | mat::PLASTIC) && wears(mat::RUB) != 0)
            .then_some(mat::RUB_HOME);
        let material = asks
            .into_iter()
            .chain(rub)
            .try_fold(material, |material, word| {
                at_home(&mut materials, &mut tables, material, word, pose, eye)
            })
            .map_err(|e| format!("{:?}: {e}", o.name))?;
        let painting = stage.painting(object);
        let mapped = matches!(painting, Some((_, Lay::Uv { .. }, _)));
        let material = match painting {
            Some(p) => {
                let mut row =
                    materials[(material * mat::STRIDE) as usize..][..mat::STRIDE as usize].to_vec();
                row[mat::PICTURE as usize] = pictures.row(p, &o.shape, pose, eye, sees);
                materials.extend(row);
                materials.len() as u32 / mat::STRIDE - 1
            }
            None => material,
        };
        place(
            &o.shape,
            (stage.solids[object].as_ref().map(|s| &*s.mesh), mapped),
            pose,
            eye,
            (object, material, mover),
            base,
            &mut things,
        )
        .map_err(|e| format!("{:?}: {e}", o.name))?;
    }
    // Taken out one by one: there are few, and all the rest can stay where it is.
    let (mut endless, mut bounded): (Vec<Thing>, Vec<Thing>) = (vec![], things);
    while let Some(i) = bounded.iter().position(|t| t.bounds.is_none()) {
        endless.push(bounded.remove(i));
    }
    let (nodes, root, order, branches) = grow(&bounded, endless.len() as u32, &movers);
    let ordered: Vec<&Thing> =
        endless.iter().chain(order.iter().map(|&i| &bounded[i as usize])).collect();
    let tables = tables.0;
    let kinds =
        materials.chunks_exact(mat::STRIDE as usize).map(matter::kind).collect::<Vec<u32>>();
    let mut needs = Needs {
        motion: movers.len() > 1 || !movers[0].still,
        patterns: colouring,
        rubs: !stage.rubs.is_empty(),
        shader_sky: stage.heaven.is_some(),
        sky_seen: scene.sky_seen != 1.0,
        clock: shaders.iter().any(|s| s.tells_time()),
        sharp_shaders: materials
            .chunks_exact(mat::STRIDE as usize)
            .any(|m| m[mat::KIND as usize] >= mat::SHADER && m[mat::SPREADS as usize] != 0),
        frosted: kinds.contains(&what::FROSTED),
        lacquer: kinds.contains(&what::LACQUER),
        pictures: !pictures.words.is_empty(),
        ..needs
    };

    let (mut prims, mut normals, mut lamps): (Vec<u32>, Vec<u32>, Vec<u32>) =
        (vec![], vec![], vec![]);
    let area = |t: &Thing| {
        let [_, b, c] = t.data;
        match t.kind {
            prim::TRIANGLE => b.cross(c).length() / 2.0,
            prim::QUAD => b.cross(c).length(),
            prim::SPHERE => 4.0 * PI * b.x * b.x,
            prim::DISK => PI * c.x * c.x,
            _ => 0.0,
        }
    };
    let mut pull = 0.0;
    // A place on a part of a shader's lamp, and its light from there to somewhere.
    let look = |ready: &shader::material::Ready, rows: &[f64], t: &Thing, r: &mut Rng| {
        let ([x, y], [a, b]) = (r.pair(), r.pair());
        let [at, u, v] = t.data;
        let turn = |r: f64, z: f64, (s, t): (Vec3, Vec3), axis: Vec3| {
            let f = 2.0 * PI * y;
            s * (r * f.cos()) + t * (r * f.sin()) + axis * z
        };
        let (p, n) = match t.kind {
            prim::TRIANGLE => {
                let q = x.sqrt();
                (at + u * (1.0 - q) + v * (y * q), u.cross(v).normalized())
            }
            prim::QUAD => (at + u * x + v * y, u.cross(v).normalized()),
            prim::SPHERE => {
                let z = 1.0 - 2.0 * x;
                let up = vec3(0.0, 0.0, 1.0);
                let n = turn((1.0 - z * z).max(0.0).sqrt(), z, up.tangents(), up);
                (at + n * u.x, n)
            }
            _ => (at + turn(v.x * x.sqrt(), 0.0, u.tangents(), u), u),
        };
        let row = |k: usize| vec3(rows[k * 4], rows[k * 4 + 1], rows[k * 4 + 2]);
        let size = 1.0 / row(0).length();
        let place = [
            row(0).dot(p) + rows[3],
            row(1).dot(p) + rows[7],
            row(2).dot(p) + rows[11],
            row(0).dot(n) * size,
            row(1).dot(n) * size,
            row(2).dot(n) * size,
            0.0,
            0.0,
            0.0,
            middle,
        ]
        .map(|v| v as f32);
        let out =
            [(a.sqrt()) * (2.0 * PI * b).cos(), a.sqrt() * (2.0 * PI * b).sin(), (1.0 - a).sqrt()]
                .map(|v| v as f32);
        (p, ready.glow(place, out, &Wavelengths::sample(r.f64())).mean())
    };
    let shaded = |part: u32| {
        let m = &materials[(ordered[part as usize].material * mat::STRIDE) as usize..];
        let ready = stage
            .shaders
            .values()
            .zip(&at_knobs)
            .find(|(_, at)| **at == m[mat::FIRST as usize])
            .map(|r| r.0)?;
        Some((ready, &tables[m[mat::SECOND as usize] as usize..]))
    };
    let bright = |parts: &[u32]| {
        let m = &materials[(ordered[parts[0] as usize].material * mat::STRIDE) as usize..];
        let from = m[mat::FIRST as usize] as usize;
        if m[mat::KIND as usize] == mat::LIGHT {
            return tables[from..from + CURVE as usize].iter().sum::<f64>() / CURVE as f64;
        }
        // A shader's light is looked at all over the thing. Only noise depends on it.
        let Some((ready, rows)) = shaded(parts[0]) else { return 0.0 };
        const LOOKS: usize = 256;
        (0..LOOKS)
            .map(|i| {
                look(
                    ready,
                    rows,
                    ordered[parts[i * parts.len() / LOOKS] as usize],
                    &mut Rng::stratified(0x610, 0, 0, i as u32),
                )
                .1
            })
            .sum::<f64>()
            / LOOKS as f64
    };
    // How far each mover goes while the shutter is open, in pixels as seen from the eye.
    let pixel = pixel(&camera, scene.film.width);
    let mut moving: Vec<Aabb> = vec![Aabb::EMPTY; movers.len()];
    for t in &ordered {
        if let (true, Some(b)) = (t.mover != NONE, t.bounds) {
            let all = &mut moving[t.mover as usize];
            *all = all.union(b);
        }
    }
    let travels: Vec<f64> = movers
        .iter()
        .zip(&moving)
        .map(|(m, b)| m.travel(*b) / (pixel * vec3(0.0, 0.0, 0.0).max(b.min).min(b.max).length()))
        .collect();
    let (mut polished, mut glowing): (BTreeMap<usize, Vec<u32>>, BTreeMap<usize, Vec<u32>>) =
        (BTreeMap::new(), BTreeMap::new());
    for (i, t) in ordered.iter().enumerate() {
        let mut w = [0u32; prim::STRIDE as usize];
        w[prim::KIND as usize] = t.kind;
        let row = &materials[(t.material * mat::STRIDE) as usize..];
        let what = matter::kind(row);
        w[prim::MOVER as usize] = t.mover;
        w[prim::MATERIAL as usize] = t.material | what << prim::WHAT;
        for (k, v) in t.data.iter().flat_map(|&v| words(v)).enumerate() {
            w[prim::DATA as usize + k] = v;
        }
        w[prim::SMOOTH as usize] = t.normals.map_or(NONE, |n| {
            let at = normals.len() as u32;
            normals.extend(n.into_iter().flat_map(words));
            normals.extend(t.uvs.iter().flatten().flatten().map(|&c| (c as f32).to_bits()));
            at
        });
        if t.kind <= prim::QUAD {
            w[prim::SLACK as usize] =
                ((t.data[1].length().max(t.data[2].length()) * prim::LOOSE) as f32).to_bits();
        }
        let m = &materials[(t.material * mat::STRIDE) as usize..];
        let kind = m[mat::KIND as usize];
        let glows = kind == mat::LIGHT
            || kind >= mat::SHADER
                && shaders[(kind - mat::SHADER) as usize]
                    .stage(shader::door::Stage::Glow)
                    .is_some();
        w[prim::LAMP as usize] = NONE;
        w[prim::CASTER as usize] = NONE;
        // What isn't polished says whose it is, if light that lands there is kept.
        // It stays put when a surface moves under it. A little of that is lost in
        // the motion's own blur; more is left to camera paths.
        let slow = t.mover == NONE || travels[t.mover as usize] <= 8.0;
        if matter::polished(row) {
            if t.bounds.is_some() {
                polished.entry(t.object).or_default().push(i as u32);
            }
        } else if !glows && slow {
            w[prim::CASTER as usize] = t.object as u32;
        }
        if let (true, true, Some(bounds)) = (glows, area(t) > 0.0, t.bounds) {
            if t.kind == prim::TRIANGLE {
                glowing.entry(t.object).or_default().push(i as u32);
            } else {
                let bright = bright(&[i as u32]);
                w[prim::LAMP as usize] = lamps.len() as u32 / lamp::STRIDE;
                lamps.extend(lamp(i as u32, bounds, bright, area(t), [0, 0]));
                pull += lamp_share(bounds, bright);
            }
        }
        prims.extend(w);
    }
    let around = |parts: &[u32]| {
        parts.iter().filter_map(|&i| ordered[i as usize].bounds).fold(Aabb::EMPTY, Aabb::union)
    };
    let mut facets: Vec<u32> = vec![];
    // Where the facets of some triangles start, and how many there are.
    let mut facet_run = |parts: &[u32]| {
        let first = facets.len() as u32 / facet::STRIDE;
        let areas: Vec<f64> = parts.iter().map(|&i| area(ordered[i as usize])).collect();
        for (keep, i) in aliases(&areas).into_iter().zip(parts) {
            facets.extend([(keep.0 as f32).to_bits(), *i, parts[keep.1], 0]);
        }
        ([first, parts.len() as u32], areas.iter().sum::<f64>())
    };
    needs.mesh_lamps = !glowing.is_empty();
    for parts in glowing.values() {
        let (bounds, bright) = (around(parts), bright(parts));
        let (run, area) = facet_run(parts);
        for &i in parts {
            prims[(i * prim::STRIDE + prim::LAMP) as usize] = lamps.len() as u32 / lamp::STRIDE;
        }
        lamps.extend(lamp(parts[0], bounds, bright, area, run));
        pull += lamp_share(bounds, bright);
    }

    // Where those lamps are bright that a shader made uneven.
    let mut seen = glow::Looks::default();
    for l in lamps.chunks_exact_mut(lamp::STRIDE as usize) {
        let one = [l[lamp::PRIM as usize]];
        let parts = glowing
            .get(&ordered[one[0] as usize].object)
            .filter(|p| p.contains(&one[0]))
            .map_or(&one[..], |p| p);
        let looks = stage.looks(&scene.objects[ordered[one[0] as usize].object].material);
        let (true, Some((ready, rows))) = (looks > 0, shaded(one[0])) else { continue };
        let mut upto = 0.0;
        let areas: Vec<f64> = parts
            .iter()
            .map(|&i| {
                upto += area(ordered[i as usize]);
                upto
            })
            .collect();
        let looks: Vec<(Vec3, f64)> = (0..looks)
            .map(|i| {
                let part = areas
                    .partition_point(|a| *a < (i as f64 + 0.5) / looks as f64 * upto)
                    .min(parts.len() - 1);
                look(
                    ready,
                    rows,
                    ordered[parts[part] as usize],
                    &mut Rng::stratified(0x611, 0, 0, i),
                )
            })
            .collect();
        if let Some(s) = seen.add(around(parts).min, upto, &looks) {
            l[lamp::FINE as usize] = (s.fine as f32).to_bits();
            l[lamp::MIN as usize..][..3].copy_from_slice(&words(s.min));
            l[lamp::SALT as usize] = s.salt;
            needs.spots = true;
        }
    }
    let spots = seen.map().worth;

    // Things light paths are aimed at.
    let mut casters: Vec<u32> = vec![];
    // Only a scene with something polished and a lamp has anything to ask `trace`.
    let balls =
        if polished.is_empty() || lamps.is_empty() { Balls::new() } else { search(stage, frame) };
    needs.glints = !balls.is_empty();
    for (k, (object, parts)) in polished.iter().enumerate() {
        let bounds = around(parts);
        let half = (bounds.max - bounds.min) * 0.5;
        let (run, area) = facet_run(parts);
        casters.extend(words(bounds.center()));
        casters.extend([half.dot(half), area].map(|v| (v as f32).to_bits()));
        casters.extend([run[0], run[1], balls.get(object).map_or(0, |w| (*w as f32).to_bits())]);
        for &i in parts {
            prims[(i * prim::STRIDE + prim::CASTER) as usize] = k as u32;
        }
    }

    let gathers = follows
        && scene.film.gather
        && scene.film.from_lamps() > 0.0
        && !casters.is_empty()
        && !lamps.is_empty();
    let mut args = vec![0; arg::COUNT];
    for (k, v) in [
        (arg::WIDTH, scene.film.width),
        (arg::HEIGHT, scene.film.height),
        (arg::DEPTH, scene.film.bounces),
        (arg::ENDLESS, endless.len() as u32),
        (arg::LIGHTS, lamps.len() as u32 / lamp::STRIDE),
        (arg::ROOT, root),
        (arg::SKY, sky[0]),
        (arg::SKY + 1, sky[1]),
        (arg::SKY + 2, sky[2]),
        (arg::OPEN, (shutter.0 as f32).to_bits()),
        (arg::SPAN, ((shutter.1 - shutter.0) as f32).to_bits()),
        (arg::SKY_SEEN, (scene.sky_seen as f32).to_bits()),
        (arg::WORTH, tables.len() as u32),
        (arg::CASTERS, casters.len() as u32 / caster::STRIDE),
        (arg::PULL, (pull as f32).to_bits()),
    ] {
        args[k as usize] = v;
    }
    // Nothing is still something to a driver: buffers hold at least one word.
    let some = |mut v: Vec<u32>| {
        if v.is_empty() {
            v.push(0);
        }
        v
    };
    Ok(Flat {
        width: scene.film.width,
        height: scene.film.height,
        primitives: ordered.len(),
        needs,
        follows,
        gathers,
        shaders,
        buffers: [
            ("args", args),
            ("knobs", knobs),
            ("camera", camera),
            ("nodes", nodes),
            ("prims", prims),
            ("normals", normals),
            ("materials", materials),
            ("tables", tables.iter().map(|&v| v as f32).chain(spots).map(f32::to_bits).collect()),
            ("lights", lamps),
            ("casters", casters),
            ("facets", facets),
            ("heaven", heaven),
            ("movers", movers.iter().flat_map(Course::words).collect()),
            ("branches", branches),
            ("pictures", pictures.words),
            ("near", vec![0]),
            ("close", vec![0]),
            ("starts", vec![0]),
            ("lens", lens),
        ]
        .into_iter()
        .map(|(k, v)| (k, some(v)))
        .collect(),
    })
}

/// Where a search is worth its time: by the rule of `trace`, and where no light is kept where
/// it lands. Kept light does nearly all of the same work: with it, a search made gimbal 9%
/// slower and no cleaner, and scenes made of little else 5% better to 7% worse.
pub fn worth(stage: &Stage, frame: u32) -> Balls {
    let kept = stage.scene.film.gather && stage.scene.film.from_lamps() > 0.0;
    if kept {
        return Balls::new();
    }
    balls(stage, frame, |world| {
        trace::weigh::mirrors(world, &stage.camera(frame), &stage.settings(frame))
    })
}
/// Wherever it can, to test it.
pub fn all(stage: &Stage, frame: u32) -> Balls {
    balls(stage, frame, |_| None)
}
pub fn never(_: &Stage, _: u32) -> Balls {
    Balls::new()
}

/// The balls that `trace` searches; `fewer` may leave some of them out.
fn balls(
    stage: &Stage,
    frame: u32,
    fewer: impl Fn(&trace::World) -> Option<trace::World>,
) -> Balls {
    let is_ball = |o: usize| matches!(stage.scene.objects[o].shape, s::Shape::Sphere(_));
    if !(0..stage.scene.objects.len()).any(is_ball) {
        return Balls::new();
    }
    let world = stage.world(frame);
    if !world.has_glints() {
        return Balls::new();
    }
    fewer(&world)
        .as_ref()
        .unwrap_or(&world)
        .mirrors()
        .map(|(o, worth)| (o as usize, worth))
        .filter(|(o, _)| is_ball(*o))
        .collect()
}

/// How wide a pixel in the middle of the picture is, for each metre from the eye.
pub(crate) fn pixel(camera: &[u32], width: u32) -> f64 {
    let c = |k: u32| f32::from_bits(camera[k as usize]) as f64;
    let ray = |x: f64| vec3(x * c(cam::WIDTH) / width as f64, 0.0, c(cam::BACK)).normalized();
    (ray(1.0) - ray(0.0)).length()
}
/// How much a lamp counts when light paths pick where to start.
fn lamp_share(b: Aabb, bright: f64) -> f64 {
    let half = (b.max - b.min) * 0.5;
    bright * half.dot(half)
}
/// The words of one lamp; `run` is where its facets are, if it is made of triangles.
fn lamp(prim: u32, b: Aabb, bright: f64, area: f64, run: [u32; 2]) -> Vec<u32> {
    let half = (b.max - b.min) * 0.5;
    let mut l = vec![prim];
    l.extend(words(b.center()));
    l.extend([half.dot(half), bright, area].map(|v| (v as f32).to_bits()));
    l.extend(run);
    l.resize(lamp::STRIDE as usize, 0);
    l
}

/// The search tree: nodes, the top link, things in the order that leaves name
/// them, and branches. Things that move together have a tree of their own, laid
/// out as they stand mid-exposure, and are one leaf of the tree above it, whose
/// box holds them all the while.
fn grow(things: &[Thing], base: u32, movers: &[Course]) -> (Vec<u32>, u32, Vec<u32>, Vec<u32>) {
    let mut groups: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (i, t) in things.iter().enumerate() {
        groups.entry(t.mover).or_default().push(i as u32);
    }
    let still = groups.remove(&NONE).unwrap_or_default();
    let boxes =
        |of: &[u32]| of.iter().filter_map(|&i| things[i as usize].bounds).collect::<Vec<Aabb>>();
    let mut swept = boxes(&still);
    let (mut nodes, mut order, mut branches): (Vec<u32>, Vec<u32>, Vec<u32>) =
        (vec![], vec![], vec![]);
    for (mover, group) in &groups {
        let own = boxes(group);
        let t = tree::build(&own, base + (still.len() + order.len()) as u32, &[]);
        order.extend(t.order.iter().map(|&i| group[i as usize]));
        branches.extend([tree::graft(&mut nodes, &t), *mover]);
        swept.push(movers[*mover as usize].sweep(own.into_iter().fold(Aabb::EMPTY, Aabb::union)));
    }
    debug_assert_eq!(branches.len() as u32, groups.len() as u32 * branch::STRIDE);
    let links: Vec<u32> = (0..groups.len() as u32).map(|i| BRANCH | i).collect();
    let t = tree::build(&swept, base, &links);
    let root = tree::graft(&mut nodes, &t);
    order.splice(0..0, t.order.iter().map(|&i| still[i as usize]));
    (nodes, root, order, branches)
}

/// For picks by weight in one step: how often each stays, and who takes over.
fn aliases(weights: &[f64]) -> Vec<(f64, usize)> {
    let mean = weights.iter().sum::<f64>() / weights.len() as f64;
    let mut out: Vec<(f64, usize)> =
        weights.iter().enumerate().map(|(i, w)| (w / mean, i)).collect();
    let (mut small, mut large): (Vec<usize>, Vec<usize>) =
        (0..out.len()).partition(|&i| out[i].0 < 1.0);
    while let (Some(&s), Some(&l)) = (small.last(), large.last()) {
        small.pop();
        out[s].1 = l;
        out[l].0 -= 1.0 - out[s].0;
        if out[l].0 < 1.0 {
            large.pop();
            small.push(l);
        }
    }
    out
}

fn camera(scene: &s::Scene, view: Pose, focus: f64, iris: [f64; 5]) -> Vec<u32> {
    let c = &scene.camera;
    let (width, focal) = (c.sensor_mm * 1e-3, c.focal_mm * 1e-3);
    let axis = |x, y, z| view.rotate.rotate(vec3(x, y, z));
    let mut v: Vec<f64> = [axis(1.0, 0.0, 0.0), axis(0.0, 1.0, 0.0), axis(0.0, 0.0, -1.0)]
        .into_iter()
        .flat_map(Vec3::to_array)
        .collect();
    v.extend([
        width,
        width * scene.film.height as f64 / scene.film.width as f64,
        1.0 / (1.0 / focal - 1.0 / focus),
        focal / (2.0 * c.f_number),
        focus,
        focal,
        1.0,
        0.0,
        0.0,
        0.0,
    ]);
    v.extend(iris);
    assert_eq!(v.len(), cam::COUNT);
    v.into_iter().map(|v| (v as f32).to_bits()).collect()
}

/// The number of a material like `like` that knows the space of a shape at
/// `pose`, for shaders: `word` says where its rows are.
fn at_home(
    materials: &mut Vec<u32>,
    tables: &mut Tables,
    like: u32,
    word: u32,
    pose: Pose,
    eye: Vec3,
) -> Result<u32, String> {
    let k = pose.scale.abs();
    if (k.x - k.y).abs().max((k.x - k.z).abs()) > 1e-9 * k.x {
        return Err("a shape with a shader, stretched by different amounts".into());
    }
    let mut row = materials[(like * mat::STRIDE) as usize..][..mat::STRIDE as usize].to_vec();
    let mut to = vec![];
    for (axis, scale) in [
        (vec3(1.0, 0.0, 0.0), pose.scale.x),
        (vec3(0.0, 1.0, 0.0), pose.scale.y),
        (vec3(0.0, 0.0, 1.0), pose.scale.z),
    ] {
        let a = pose.rotate.rotate(axis) / scale;
        to.extend(a.to_array());
        to.push(a.dot(eye - pose.translate));
    }
    row[word as usize] = tables.add(to);
    materials.extend(row);
    Ok(materials.len() as u32 / mat::STRIDE - 1)
}

/// `solid` holds the triangles of a shape from a shader, and `mapped` says that a
/// picture goes by the uvs.
fn place(
    shape: &s::Shape,
    (solid, mapped): (Option<&MeshData>, bool),
    pose: Pose,
    eye: Vec3,
    (object, material, mover): (usize, u32, u32),
    base: &Path,
    out: &mut Vec<Thing>,
) -> Result<(), String> {
    let zero = vec3(0.0, 0.0, 0.0);
    let scaled = |v: Vec3| {
        pose.rotate.rotate(vec3(v.x * pose.scale.x, v.y * pose.scale.y, v.z * pose.scale.z))
    };
    let point = |p: Vec3| scaled(p) + pose.translate - eye;
    let normal = |n: Vec3| {
        pose.rotate
            .rotate(vec3(n.x / pose.scale.x, n.y / pose.scale.y, n.z / pose.scale.z))
            .normalized()
    };
    let even = || {
        let s = pose.scale.abs();
        if s.x == s.y && s.y == s.z {
            Ok(s.x)
        } else {
            Err("a round shape stretched by different amounts; the kernel keeps circles round"
                .to_string())
        }
    };
    let thing = |kind, data: [Vec3; 3], bounds| Thing {
        object,
        mover,
        kind,
        data,
        normals: None,
        uvs: None,
        material,
        bounds,
    };
    let mut mesh = |m: MeshData| {
        // Once and for all, as doubling its way up takes three times the room.
        out.reserve(m.triangles.len());
        let mirrored = pose.scale.x * pose.scale.y * pose.scale.z < 0.0;
        for t in &m.triangles {
            let t = if mirrored { [t[0], t[2], t[1]] } else { *t };
            let [a, b, c] = t.map(|i| point(m.positions[i as usize]));
            if (b - a).cross(c - a).length() == 0.0 {
                continue;
            }
            let normals = (!m.normals.is_empty()).then(|| t.map(|i| normal(m.normals[i as usize])));
            let uvs = (mapped && !m.uvs.is_empty()).then(|| {
                t.map(|i| {
                    let [u, v] = m.uvs[i as usize];
                    [u, 1.0 - v]
                })
            });
            // Uvs are found by way of the normals.
            let normals = normals.or(uvs.map(|_| [(b - a).cross(c - a).normalized(); 3]));
            out.push(Thing {
                object,
                mover,
                kind: prim::TRIANGLE,
                data: [a, b - a, c - a],
                normals,
                uvs,
                material,
                bounds: Some(tree::box_of(&[a, b, c])),
            });
        }
    };
    match shape {
        s::Shape::Sphere(x) => {
            let (c, r) = (point(x.center), x.radius * even()?);
            let half = vec3(r, r, r);
            out.push(thing(
                prim::SPHERE,
                [c, vec3(r, 0.0, 0.0), zero],
                Some(Aabb { min: c - half, max: c + half }),
            ));
        }
        s::Shape::Plane(x) => {
            let n = normal(x.normal);
            // The point of it nearest the eye keeps numbers small.
            let p = point(x.point);
            out.push(thing(prim::PLANE, [n * p.dot(n), n, zero], None));
        }
        s::Shape::Disk(x) => {
            let (c, n, r) = (point(x.center), normal(x.normal), x.radius * even()?);
            let e: Vec3 = n.to_array().map(|n| r * (1.0 - n * n).max(0.0).sqrt()).into();
            out.push(thing(
                prim::DISK,
                [c, n, vec3(r, 0.0, 0.0)],
                Some(Aabb { min: c - e, max: c + e }),
            ));
        }
        s::Shape::Quad(x) => {
            let (c, u, v) = (point(x.corner), scaled(x.u), scaled(x.v));
            out.push(thing(
                prim::QUAD,
                [c, u, v],
                Some(tree::box_of(&[c, c + u, c + v, c + u + v])),
            ));
        }
        s::Shape::Box(x) => mesh(geometry::bevelled_box(x.size, x.bevel)),
        s::Shape::Lathe(x) => {
            mesh(geometry::lathe(&x.profile, x.closed, x.smooth, x.around as usize))
        }
        s::Shape::Tube(x) => mesh(geometry::tube(&x.points, x.closed, x.radius, x.around as usize)),
        s::Shape::Mesh(x) => mesh(MeshData {
            positions: x.positions.clone(),
            triangles: x.triangles.clone(),
            normals: x.normals.clone(),
            uvs: x.uvs.clone(),
        }),
        s::Shape::Shader(_) => mesh(solid.ok_or("a checked scene has made its shapes")?.clone()),
        s::Shape::Ground(_) => {
            return Err("displaced ground, which the fast engine does not know yet".into())
        }
        s::Shape::Obj(file) => mesh(geometry::read_obj(
            &std::fs::read_to_string(base.join(file)).map_err(|e| e.to_string())?,
        )?),
    }
    Ok(())
}
