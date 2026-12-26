//! Many lamps of very different brightness beside polished things. An engine must choose
//! which lamp to follow, and how it chooses may change only the noise. Light adds up, so
//! the answer is the sum of pictures with one lamp lit in each, where there is nothing to
//! choose. The others stand there unlit and black, so they still throw their shadows.
#![cfg(feature = "render")]
use crate::{
    par,
    report::Check,
    routes::{rendered, stage, verdicts},
    stats::z_p,
};
use spectra::{Hit, Rng, Shape, Vec3, Wavelengths};
use trace::{Settings, World};

/// `lit`: only that lamp, or all.
pub fn scene(of: &Room, lit: Option<usize>) -> String {
    build(of, lit).0
}
/// Light of each lamp, as large as its size and brightness make it.
fn powers(of: &Room) -> Vec<f64> {
    build(of, None).1
}

fn build(of: &Room, lit: Option<usize>) -> (String, Vec<f64>) {
    let mut powers = vec![];
    let mut rng = Rng::new(of.seed, 0, 0, 0);
    let mut r = |a: f64, b: f64| a + (b - a) * rng.f64();
    let (mut materials, mut objects) = (String::new(), String::new());
    for i in 0..of.lamps {
        // Five decades of brightness, a fifth of the lamps close to the floor. None is so small
        // that a mirror shows it to one sample in thousands: such light looks missing in most runs.
        let light = 10f64.powf(r(-2.5, 2.5));
        let size = 10f64.powf(r(-1.8, -1.2));
        let (turn, far) = (r(0.0, std::f64::consts::TAU), 10f64.powf(r(-0.95, 0.0)));
        let high = if i % 5 == 0 { size * r(1.05, 1.5) } else { size * 1.1 + far * r(0.1, 1.2) };
        let c = [far * turn.cos(), far * turn.sin(), high];
        let n = [r(-1.0, 1.0), r(-1.0, 1.0), r(-1.0, 0.3)];
        powers.push(light);
        let nits = 0.05 * light / (size * size);
        let shape = |c: [f64; 3]| match i % 4 {
            0 | 1 => format!(r#"{{ "sphere": {{ "center": {c:?}, "radius": {size} }} }}"#),
            2 => {
                format!(r#"{{ "disk": {{ "center": {c:?}, "normal": {n:?}, "radius": {size} }} }}"#)
            }
            _ => format!(
                r#"{{ "quad": {{ "corner": {c:?}, "u": [{}, {}, 0], "v": [0, {}, {}] }} }}"#,
                size,
                size * n[0],
                size * n[1],
                size
            ),
        };
        // Some cross the picture while the shutter is open.
        let (shape, place) = if of.moving && i % 4 == 1 {
            let to = [c[0] + r(-0.3, 0.3), c[1] + r(-0.3, 0.3), c[2] + r(0.0, 0.1)];
            (
                shape([0.0; 3]),
                format!(
                    r#", "place": [{{ "move_to": {c:?} }}, {{ "time": 1, "move_to": {to:?} }}]"#
                ),
            )
        } else {
            (shape(c), String::new())
        };
        materials += &if lit.is_none_or(|l| l == i) {
            format!(
                r#""lamp{i}": {{ "light": {{ "light": {{ "color": {{ "blackbody": {} }}, "nits": {nits} }}, "two_sided": {} }} }}, "#,
                r(2200.0, 9000.0).round(),
                i % 8 == 3
            )
        } else {
            r(0.0, 1.0);
            format!(r#""lamp{i}": {{ "matte": {{ "color": 0.0 }} }}, "#)
        };
        objects += &format!(
            r#", {{ "name": "lamp{i}", "shape": {shape}, "material": "lamp{i}"{place} }}"#
        );
    }
    (
        format!(
            r#"{{
  "film": {{ "width": 48, "height": 28, "samples": 256, "adaptive": false, "denoise": false }},
  "camera": {{ "focal_mm": 45, "f_number": 11, "views": [{{ "eye": [0.03, -0.62, 0.3], "target": [0, 0, 0.03] }}] }},
  "clock": {{ "fps": 1, "shutter_degrees": 360 }},
  "materials": {{ {materials} "floor": {}, "silver": {{ "metal": {{ "kind": "silver" }} }}, "gold": {{ "metal": {{ "kind": "gold", "roughness": 0.06 }} }}, "glass": {{ "glass": {{ "kind": "crown" }} }} }},
  "objects": [
    {{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }},
    {{ "name": "silver", "shape": {{ "sphere": {{ "center": [-0.09, 0.0, 0.05], "radius": 0.05 }} }}, "material": "silver" }},
    {{ "name": "gold", "shape": {{ "sphere": {{ "center": [0.03, 0.05, 0.05], "radius": 0.05 }} }}, "material": "gold" }},
    {{ "name": "glass", "shape": {{ "sphere": {{ "center": [0.12, -0.05, 0.04], "radius": 0.04 }} }}, "material": "glass" }}{objects} ] }}"#,
            of.floor
        ),
        powers,
    )
}

pub struct Room {
    pub what: &'static str,
    pub lamps: usize,
    pub floor: &'static str,
    pub moving: bool,
    pub seed: u64,
}
pub const ROOMS: [Room; 3] = [
    Room {
        what: "satin floor",
        lamps: 96,
        floor: r#"{ "metal": { "kind": "silver", "roughness": 0.12 } }"#,
        moving: false,
        seed: 11,
    },
    Room {
        what: "glossy floor, moving lamps",
        lamps: 96,
        floor: r#"{ "glossy": { "color": 0.3, "roughness": 0.1 } }"#,
        moving: true,
        seed: 12,
    },
    Room {
        what: "matte floor, few lamps",
        lamps: 7,
        floor: r#"{ "matte": { "color": 0.6 } }"#,
        moving: false,
        seed: 13,
    },
];

pub type Runs = Vec<Vec<[f64; 3]>>;
/// `runs` pictures of each lamp alone. Bright lamps get more samples, as most of the
/// noise is theirs: `samples` for each lamp on average.
pub fn singles(of: &Room, samples: u32, runs: u32, light: f64) -> Vec<Runs> {
    let power = powers(of);
    let all: f64 = power.iter().map(|p| p.sqrt()).sum();
    (0..of.lamps)
        .map(|i| {
            let samples =
                ((samples as f64 * of.lamps as f64 * power[i].sqrt() / all) as u32).max(16);
            rendered(&stage(&scene(of, Some(i))), samples, 1_000_000 + 1000 * i as u64, runs, |s| {
                s.gather = false;
                s.light_paths = light
            })
        })
        .collect()
}
/// Run by run, the sum of `share` of each lamp's picture.
pub fn sum(singles: &[Runs], share: impl Fn(usize) -> f64) -> Runs {
    let mut to = vec![vec![[0.0; 3]; singles[0][0].len()]; singles[0].len()];
    for (i, one) in singles.iter().enumerate() {
        for (a, b) in to.iter_mut().flatten().zip(one.iter().flatten()) {
            for c in 0..3 {
                a[c] += share(i) * b[c];
            }
        }
    }
    to
}
pub fn answer(of: &Room, samples: u32, runs: u32, light: f64) -> Runs {
    sum(&singles(of, samples, runs, light), |_| 1.0)
}

/// How `trace` picks a lamp, with no picture and hardly any noise, so that the dimmest
/// lamp counts as much as the brightest. From points among the things in the room and on both sides of each lamp:
/// the chances of all lamps add up to no more than one, no lamp that can be seen has none, a sample's
/// density is what `light_pdf` says, and lamps come up as often as their chance.
/// The default engine has its own copy of this choice, which the pictures below check.
pub fn picks(subject: &str, of: &Room) -> Vec<Check> {
    picks_by(subject, of, &|w, o, p, d, t| w.light_pdf(o, p, d, t), &|_, pdf| pdf)
}

pub type Density<'a> = &'a dyn Fn(&World, u32, Vec3, Vec3, f64) -> f64;
/// `density` stands in for `light_pdf`, and `said` changes the density that a lamp's samples
/// come with, to plant faults.
pub fn picks_by(
    subject: &str,
    of: &Room,
    density: Density,
    said: &dyn Fn(u32, f64) -> f64,
) -> Vec<Check> {
    let s = stage(&scene(of, None));
    let world = s.world(0);
    let shape = |o: u32| -> &dyn Shape { &*world.objects[o as usize].shape };
    let (mut total, mut none, mut apart, mut often) =
        (f64::NEG_INFINITY, 0, 0.0f64, (0.0f64, 0u32));
    let mut rng = Rng::new(77, 0, 0, 0);
    const DRAWS: u32 = 20_000;
    let mut beside = Vec3::default();
    // Where each lamp comes up most, for those that come up too rarely to be counted on the way.
    let mut best: Vec<(u32, f64, Hit)> = vec![];
    for k in 0..48 + 2 * world.lights().len() {
        let time = rng.f64();
        // Close to the floor, or anywhere above it.
        let mut r = |a: f64, b: f64| a + (b - a) * rng.f64();
        let p = Vec3 {
            x: r(-0.3, 0.3),
            y: r(-0.3, 0.3),
            z: if k % 2 == 0 { 0.0 } else { r(0.0, 0.4) },
        };
        // Then right beside each lamp in turn, on either side: elsewhere the dimmest never come up.
        let p = match k.checked_sub(48).map(|i| &world.lights()[i / 2]) {
            Some(l) => {
                beside = if k % 2 == 0 {
                    Vec3 { x: r(-1.0, 1.0), y: r(-1.0, 1.0), z: r(-1.0, 1.0) }.normalized()
                        * (l.radius2.sqrt() * 1.1)
                } else {
                    -beside
                };
                l.center + beside
            }
            None => p,
        };
        let of_here = k.checked_sub(48).map(|i| world.lights()[i / 2].object);
        let up = Vec3 { x: 0.0, y: 0.0, z: 1.0 };
        let at = Hit { t: 1.0, p, ng: up, ns: up, uv: [0.0; 2], time };
        // Each lamp's chance, from a direction towards it.
        let chance: Vec<(u32, f64)> = world
            .lights()
            .iter()
            .map(|l| {
                // Only a way that meets the lamp's lit side tells anything.
                let got = (0..64).find_map(|_| {
                    let (d, pdf) = shape(l.object).sample(p, time, &mut rng)?;
                    (pdf > 0.0).then(|| density(&world, l.object, p, d, time) / pdf)
                });
                (l.object, got.unwrap_or(f64::NAN))
            })
            .collect();
        let seen: Vec<_> = chance.iter().filter(|c| c.1.is_finite()).collect();
        // A lamp seen from its own edge has no way to it; then the sum says nothing.
        if seen.len() == chance.len() {
            total = total.max(chance.iter().map(|c| c.1).sum::<f64>() - 1.0);
        }
        let mut count = vec![0u32; world.objects.len()];
        for i in 0..DRAWS {
            let l = Wavelengths::sample((i as f64 + 0.5) / DRAWS as f64);
            if let Some((g, _)) = world.sample_light(&at, time, &l, &mut rng) {
                count[g.object as usize] += 1;
                let want = density(&world, g.object, p, g.dir, time);
                apart = apart.max((said(g.object, g.pdf) / want - 1.0).abs());
            }
        }
        for &&(o, c) in &seen {
            // Lit from here if some sample of its shape finds light.
            let lit = (0..64)
                .filter(|i| {
                    let Some((d, _)) = shape(o).sample(p, time, &mut rng) else { return false };
                    let ray = trace::world::leave(&at, d, time);
                    shape(o).hit(&ray).is_some_and(|h| {
                        world.objects[o as usize].material.emitted(
                            &h,
                            -d,
                            &Wavelengths::sample((*i as f64 + 0.5) / 64.0),
                        ) != spectra::Spectrum::ZERO
                    })
                })
                .count();
            if lit == 0 {
                continue;
            }
            if !(c > 0.0) {
                none += 1;
                continue;
            }
            // The lamp right here must come up, however rarely it's picked, or nothing above looked at its samples.
            if of_here == Some(o) && count[o as usize] == 0 {
                let most = (40.0 * 64.0 / (c * lit as f64)).min(2e7) as u64;
                let got = (0..most).find_map(|i| {
                    let l = Wavelengths::sample((i % DRAWS as u64) as f64 / DRAWS as f64);
                    world
                        .sample_light(&at, time, &l, &mut rng)
                        .map(|g| g.0)
                        .filter(|g| g.object == o)
                });
                match got {
                    Some(g) => {
                        apart = apart
                            .max((said(o, g.pdf) / density(&world, o, p, g.dir, time) - 1.0).abs())
                    }
                    None => none += 1,
                }
            }
            if lit == 64 {
                match best.iter_mut().find(|b| b.0 == o) {
                    Some(b) if b.1 >= c => {}
                    Some(b) => *b = (o, c, at.clone()),
                    None => best.push((o, c, at.clone())),
                }
            }
            // Those that always show light must come up as often as they say.
            let (n, want) = (DRAWS as f64, DRAWS as f64 * c);
            if lit == 64 && want > 25.0 && c < 0.999 {
                let z = (count[o as usize] as f64 - want) / (n * c * (1.0 - c)).sqrt();
                often.1 += 1;
                if z.abs() > often.0 {
                    often.0 = z.abs();
                }
            }
        }
    }
    let mut counted = 0u32;
    for (o, c, at) in &best {
        // Up to a million draws, until 200 should have come up.
        const PART: usize = 10_000;
        let parts = if DRAWS as f64 * c > 25.0 {
            0
        } else {
            (200.0 / c / PART as f64).ceil().min(100.0) as usize
        };
        let n = (parts * PART) as f64;
        if n * c <= 25.0 {
            counted += (parts == 0) as u32;
            continue;
        }
        let got: u32 = par::map(parts, |k| {
            let mut rng = Rng::new(78, *o, k as u64, 0);
            (0..PART)
                .filter(|i| {
                    world
                        .sample_light(
                            at,
                            at.time,
                            &Wavelengths::sample((*i as f64 + 0.5) / PART as f64),
                            &mut rng,
                        )
                        .is_some_and(|g| g.0.object == *o)
                })
                .count() as u32
        })
        .iter()
        .sum();
        let z = (got as f64 - n * c) / (n * c * (1.0 - c)).sqrt();
        (often.0, often.1, counted) = (often.0.max(z.abs()), often.1 + 1, counted + 1);
    }
    let lamps = of.lamps;
    let of = format!("{} lamps, {}", of.lamps, of.what);
    vec![
        Check::err(
            subject,
            format!("chances of {of}, add up to one at most"),
            total.max(0.0),
            1e-6,
            format!(
                "over one by {total:.1e} at worst, from {} points",
                48 + 2 * world.lights().len()
            ),
        ),
        Check::err(
            subject,
            format!("chances of {of}, none left out"),
            none as f64,
            0.5,
            format!("{none} lamps in sight that are never picked"),
        ),
        Check::err(
            subject,
            format!("chances of {of}, as the samples have it"),
            apart,
            1e-6,
            format!("a sample's density is off by up to {apart:.1e}"),
        ),
        Check::p(
            subject,
            format!("chances of {of}, as often as they say"),
            (z_p(often.0) * often.1 as f64).min(1.0),
            format!(
                "{:.1} standard errors at worst in {} counts, of {counted} of {lamps} lamps",
                often.0, often.1
            ),
        ),
    ]
}

/// Forty lamps over as many and more polished balls. Paths from the lamps aim at one of
/// the balls, and that choice must not show either: camera paths alone need none of it.
/// The lamps are large, so that camera paths find what the balls throw often enough.
///
/// `chance`: every other lamp is left to be found by chance (`aimed` is false).
pub fn beads(chance: bool) -> String {
    let mut rng = Rng::new(21, 0, 0, 0);
    let mut r = |a: f64, b: f64| a + (b - a) * rng.f64();
    let (mut objects, mut materials) = (String::new(), String::new());
    for i in 0..48 {
        // On a grid, shaken a little, so that none touches another.
        let (x, y, size) = (
            (i % 8) as f64 * 0.055 - 0.19 + r(-0.006, 0.006),
            (i / 8) as f64 * 0.06 - 0.17 + r(-0.006, 0.006),
            r(0.009, 0.02),
        );
        objects += &format!(
            r#", {{ "name": "bead{i}", "shape": {{ "sphere": {{ "center": [{x}, {y}, {}], "radius": {size} }} }}, "material": "{}" }}"#,
            size * r(1.02, 1.6),
            ["silver", "glass", "gold"][i % 3]
        );
    }
    for i in 0..40 {
        let (turn, up, far) = (r(0.0, std::f64::consts::TAU), r(0.25, 1.0), r(0.6, 1.1));
        let flat = (1.0f64 - up * up).sqrt() * far;
        materials += &format!(
            r#""lamp{i}": {{ "light": {{ "light": {{ "color": {{ "blackbody": {} }}, "nits": {} }}{} }} }}, "#,
            r(2500.0, 8000.0).round(),
            10f64.powf(r(1.5, 3.0)),
            if chance && i % 2 == 0 { r#", "aimed": false"# } else { "" }
        );
        objects += &format!(
            r#", {{ "name": "lamp{i}", "shape": {{ "sphere": {{ "center": [{}, {}, {}], "radius": {} }} }}, "material": "lamp{i}" }}"#,
            flat * turn.cos(),
            flat * turn.sin(),
            up * far,
            r(0.05, 0.09)
        );
    }
    format!(
        r#"{{
  "film": {{ "width": 48, "height": 28, "samples": 256, "adaptive": false, "denoise": false }},
  "camera": {{ "focal_mm": 50, "f_number": 11, "views": [{{ "eye": [0.03, -0.5, 0.42], "target": [0, -0.02, 0] }}] }},
  "materials": {{ {materials} "floor": {{ "matte": {{ "color": 0.6 }} }}, "silver": {{ "metal": {{ "kind": "silver" }} }}, "gold": {{ "metal": {{ "kind": "gold" }} }}, "glass": {{ "glass": {{ "kind": "crown" }} }} }},
  "objects": [ {{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }}{objects} ] }}"#
    )
}
pub fn check_beads(subject: &str, runs: u32, change: impl Fn(&mut Settings)) -> Vec<Check> {
    let (s, chance) = (stage(&beads(false)), stage(&beads(true)));
    let shoot = |s, light: f64, first| {
        rendered(s, 512, first, runs, |s| {
            s.gather = false;
            s.light_paths = light;
            change(s)
        })
    };
    let plain = shoot(&s, 0.0, 42_000);
    let mut c = verdicts(
        subject,
        "48 polished balls under 40 lamps, lamp paths on and off",
        &shoot(&s, 64.0, 41_000),
        &plain,
    );
    c.extend(verdicts(
        subject,
        "48 polished balls under 40 lamps, half of them found by chance",
        &shoot(&chance, 64.0, 43_000),
        &plain,
    ));
    c
}

pub fn check(subject: &str, change: impl Fn(&mut Settings)) -> Vec<Check> {
    ROOMS
        .iter()
        .flat_map(|of| picks("reference engine", of))
        .chain(ROOMS.iter().flat_map(|of| {
            let all = stage(&scene(of, None));
            // With few lamps, light thrown by the glass is much of a spot's, and camera paths alone
            // find it too rarely to judge.
            let answer = answer(of, 6144 / of.lamps as u32, 16, 64.0);
            [("", 128.0), (", no lamp paths", 0.0)][..if of.lamps > 9 { 2 } else { 1 }]
                .iter()
                .flat_map(|(how, light)| {
                    verdicts(
                        subject,
                        &format!("{} lamps, {}{how}", of.lamps, of.what),
                        &rendered(&all, 1024, 9000, 16, |s| {
                            s.gather = false;
                            s.light_paths = *light;
                            change(s)
                        }),
                        &answer,
                    )
                })
                .collect::<Vec<_>>()
        }))
        .chain(check_beads(subject, 32, |s| change(s)))
        .collect()
}
