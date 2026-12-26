//! A check that cannot fail proves nothing. A test here plants one bug and asks
//! the checks to catch it at the level a real run uses. Two plant none, and ask
//! that correct code raises no alarm.
use proof::{
    image,
    material::{self, Spec},
    refs::*,
    report::*,
};
use spectra::*;

const LEVEL: f64 = RUN_FALSE_ALARM / 200.0;
fn caught(c: &[Check]) -> Vec<String> {
    c.iter().filter(|c| !c.pass(LEVEL)).map(|c| c.name.clone()).collect()
}
fn image_catches(b: Bug, expect: &str) {
    let got = caught(&image::check(&Oracle(b)));
    assert!(got.iter().any(|n| n.contains(expect)), "{b:?} caught only by {got:?}");
}

#[test]
fn one_percent_energy_loss() {
    image_catches(Bug::Loses(0.01), "white furnace")
}
#[test]
fn too_few_bounces() {
    image_catches(Bug::StopsAt(8), "10 bounces")
}
#[test]
fn time_ignored() {
    image_catches(Bug::FrozenTime, "motion blur")
}
#[test]
fn roulette_not_paid_back() {
    image_catches(Bug::RouletteUnpaid, "closed furnace")
}
#[test]
fn variance_misreported() {
    image_catches(Bug::VarianceOff(0.7), "reported variance")
}
#[test]
fn samples_repeated() {
    image_catches(Bug::RepeatsSamples, "error falls")
}

/// Lambert with a planted fault.
enum Bad {
    PdfOff,
    NoCosine,
    Gain,
    Skewed,
}
struct Broken(Bad);
impl Material for Broken {
    fn sample(&self, h: &Hit, wo: Vec3, l: &Wavelengths, r: &mut Rng) -> Option<Scatter> {
        let mut s = Lambert(1.0).sample(h, wo, l, r)?;
        match self.0 {
            Bad::PdfOff => s.pdf = s.pdf.map(|p| p * 1.001),
            Bad::NoCosine => {
                s.dir = proof::geom::Onb::new(h.ns).world(proof::geom::hemisphere(r.pair()));
                let (f, p) = self.eval(h, wo, s.dir, l);
                s.pdf = Some(p);
                s.weight = f * (1.0 / p);
            }
            Bad::Gain => s.weight = s.weight * 1.0001,
            Bad::Skewed => {
                if r.f64() < 0.02 {
                    s.dir = h.ns;
                    let (f, p) = self.eval(h, wo, s.dir, l);
                    s.pdf = Some(p);
                    s.weight = f * (1.0 / p);
                }
            }
        }
        Some(s)
    }
    fn eval(&self, h: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        Lambert(1.0).eval(h, wo, wi, l)
    }
}
fn material_catches(m: &dyn Material, expect: &str) {
    let got = caught(&material::check(&Spec {
        name: "broken",
        mat: m,
        albedo: None,
        glass: None,
        polished: false,
        reciprocal: true,
        stand_in: false,
    }));
    assert!(got.iter().any(|n| n.contains(expect)), "caught only by {got:?}");
}
#[test]
fn pdf_off_by_a_thousandth() {
    material_catches(&Broken(Bad::PdfOff), "agrees with eval")
}
#[test]
fn wrong_distribution() {
    material_catches(&Broken(Bad::NoCosine), "follow pdf")
}
#[test]
fn slight_energy_gain() {
    material_catches(&Broken(Bad::Gain), "no energy gain")
}
#[test]
fn two_percent_of_samples_misplaced() {
    material_catches(&Broken(Bad::Skewed), "follow pdf")
}

/// A stand-in density hides this from the other checks: samples weighed as if
/// the surface were a tenth darker near the horizon than eval says.
struct Lopsided;
impl Material for Lopsided {
    fn sample(&self, h: &Hit, wo: Vec3, l: &Wavelengths, r: &mut Rng) -> Option<Scatter> {
        Lambert(1.0).sample(h, wo, l, r).map(|s| Scatter {
            weight: s.weight * if s.dir.dot(h.ns) < 0.3 { 0.9 } else { 1.0 },
            ..s
        })
    }
    fn eval(&self, h: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        Lambert(1.0).eval(h, wo, wi, l)
    }
}
#[test]
fn sample_and_eval_disagree_near_the_horizon() {
    let got = caught(&material::check(&Spec {
        name: "broken",
        mat: &Lopsided,
        albedo: None,
        glass: None,
        polished: false,
        reciprocal: false,
        stand_in: true,
    }));
    assert!(got.iter().any(|n| n.contains("carry the light")), "{got:?}");
}

/// Glass that takes its bend from the wrong end of the spectrum.
struct WrongColour;
impl Material for WrongColour {
    fn sample(&self, h: &Hit, wo: Vec3, l: &Wavelengths, r: &mut Rng) -> Option<Scatter> {
        Glass(Cauchy(1.5, 0.02)).sample(h, wo, &Wavelengths([l.0[0] + 1.0; N_LAMBDA]), r)
    }
    fn eval(&self, _: &Hit, _: Vec3, _: Vec3, _: &Wavelengths) -> (Spectrum, f64) {
        (Spectrum::ZERO, 0.0)
    }
}
#[test]
fn refraction_one_nanometre_off() {
    let g = Cauchy(1.5, 0.02);
    let got = caught(&material::check(&Spec {
        name: "broken",
        mat: &WrongColour,
        albedo: Some(1.0),
        glass: Some(&g),
        polished: true,
        reciprocal: false,
        stand_in: false,
    }));
    assert!(got.iter().any(|n| n.contains("Snell")), "{got:?}");
}

/// Comparison of two correct renderers over many seeds: small p-values must
/// not come up more often than they say, or the stated false alarm rate is fiction.
#[test]
fn comparison_raises_no_false_alarms() {
    let scene = image::busy();
    let trials = 60;
    let ps: Vec<f64> = (0..trials)
        .map(|t| {
            let run = |seed: u64| {
                (0..8)
                    .map(|k| {
                        let f = Oracle(Bug::None).render(&scene, 24, 48, seed * 1000 + k);
                        (0..36)
                            .map(|b| {
                                [
                                    0.0,
                                    (0..16)
                                        .map(|k| {
                                            f.xyz[(b / 6 * 4 + k / 4) * 24 + b % 6 * 4 + k % 4][1]
                                                as f64
                                        })
                                        .sum(),
                                    0.0,
                                ]
                            })
                            .collect()
                    })
                    .collect::<Vec<Vec<[f64; 3]>>>()
            };
            match image::compare("oracle", "", &run(10 + 2 * t), &run(11 + 2 * t), 6, 1).verdict {
                Verdict::P(p) => p,
                _ => unreachable!(),
            }
        })
        .collect();
    // Two looks are joined by a bound, so p runs high: safe, never low.
    let (under, low) =
        (ps.iter().filter(|p| **p < 0.2).count() as f64, ps.iter().copied().fold(1.0, f64::min));
    println!("{under} of {trials} under 0.2, smallest {low:.2e}");
    assert!(under <= 0.2 * trials as f64 + 4.0 * (0.16 * trials as f64).sqrt() && low > 1e-5);
}

fn mitsuba_catches(b: Bug) {
    let c: Vec<_> = image::mitsuba()
        .iter()
        .flat_map(|(n, s, t)| image::against_file(&Oracle(b), t, n, s, 2048, 3000))
        .collect();
    println!("{b:?} seen by {:?}", caught(&c));
    assert!(
        !caught(&c).is_empty(),
        "{b:?}: {:?}",
        c.iter().map(|c| c.note.clone()).collect::<Vec<_>>()
    );
}
#[test]
fn mitsuba_sees_one_percent_lost_per_bounce() {
    mitsuba_catches(Bug::Loses(0.01))
}
#[test]
fn mitsuba_sees_missing_dispersion() {
    mitsuba_catches(Bug::KeepsAllWavelengths)
}
#[test]
fn mitsuba_sees_a_frozen_ball() {
    mitsuba_catches(Bug::FrozenTime)
}
#[test]
fn mitsuba_sees_a_path_cut_at_five() {
    mitsuba_catches(Bug::StopsAt(5))
}

fn scene_file_catches(from: &str, to: &str) {
    changed(proof::pipeline::TABLE, proof::pipeline::TABLE_REF, from, to)
}
fn pictures_catch(from: &str, to: &str) {
    changed(proof::pipeline::PICTURES, proof::pipeline::PICTURES_REF, from, to)
}
#[test]
fn tiles_one_percent_too_large() {
    pictures_catch("\"size\": 0.4", "\"size\": 0.404")
}
#[test]
fn a_block_turned_by_two_degrees() {
    pictures_catch("\"degrees\": 30", "\"degrees\": 32")
}
#[test]
fn a_card_left_grey() {
    pictures_catch(
        "\"card\": { \"glossy\": { \"color\": { \"image\": \"patches.png\" } } }",
        "\"card\": { \"glossy\": { \"color\": 0.3 } }",
    )
}
fn changed(scene: &str, reference: &str, from: &str, to: &str) {
    assert!(scene.contains(from), "{from}");
    let c = proof::pipeline::check("", "", &scene.replace(from, to), reference, 1, 8, |s| {
        s.samples = 1024
    });
    assert!(
        !caught(&c).is_empty(),
        "{to}: {:?}",
        c.iter().map(|c| c.note.clone()).collect::<Vec<_>>()
    );
}
#[test]
fn aperture_a_tenth_of_a_stop_off() {
    scene_file_catches("\"f_number\": 2.8", "\"f_number\": 2.9")
}
#[test]
fn lamp_one_percent_too_bright() {
    scene_file_catches("9000", "9090")
}
#[test]
fn flint_swapped_for_crystal() {
    scene_file_catches("flint", "crystal")
}
#[test]
fn gold_swapped_for_copper() {
    scene_file_catches("\"kind\": \"gold\"", "\"kind\": \"copper\"")
}
#[test]
fn focus_two_centimetres_off() {
    scene_file_catches("[-0.05, -0.05, 0.07]", "[-0.05, -0.03, 0.07]")
}

/// Light by route, blur at full
/// size, lone pixels.
use proof::{edge, finish, routes};

/// The engine's own picture with one route's light changed: lost or
/// too strong.
fn route_noticed(file: &str, factor: f64) {
    let (name, file, text) = routes::scenes(true).into_iter().find(|s| s.1 == file).unwrap();
    let ours = routes::rendered(&routes::stage(&text), 512, 7000, 24, |s| routes::enough(&file, s));
    let stored = routes::stored(&file).unwrap();
    assert!(
        caught(&routes::check("", name, &ours, &stored)).is_empty(),
        "{name} fails before anything is planted"
    );
    let guarded: Vec<String> =
        routes::find(&ours, &stored).into_iter().filter(|f| f.guarded()).map(|f| f.route).collect();
    let mut missed = vec![];
    for (route, light) in stored.routes.iter().filter(|r| guarded.contains(&r.0)) {
        let bad: Vec<Vec<[f64; 3]>> = ours
            .iter()
            .map(|r| r.iter().zip(light).map(|(b, l)| b.map(|v| v + (factor - 1.0) * l)).collect())
            .collect();
        if caught(&routes::check("", name, &bad, &stored)).is_empty() {
            missed.push(route.clone());
        }
    }
    let faint = routes::find(&ours, &stored)
        .into_iter()
        .filter(|f| !f.guarded())
        .map(|f| f.share)
        .fold(0.0, f64::max);
    println!("{name}: those not guarded bring at most {:.1}% of any spot", faint * 100.0);
    println!("{name}: {} routes changed one at a time, missed {missed:?}", guarded.len());
    assert!(guarded.len() > 10 && missed.is_empty(), "{missed:?}");
}
#[test]
fn any_guarded_route_lost_on_a_clear_coat() {
    route_noticed("clear-coat-on-paint", 0.0)
}
#[test]
fn any_guarded_route_lost_on_flint() {
    route_noticed("polished-flint", 0.0)
}
#[test]
fn any_guarded_route_doubled_in_glass() {
    route_noticed("lamps-in-glass", 2.0)
}

/// A sixteenth of the lamp paths makes the engine look four pixels far, as it
/// did at 4K when they were capped.
#[test]
fn thrown_light_blurred_at_full_size() {
    let c = edge::check("", &[1], &|s| s.light_paths = 1.0);
    assert!(!caught(&c).is_empty(), "{}", c[0].note);
}

fn picture(change: impl Fn(&mut Vec<[f32; 3]>)) -> finish::Picture {
    // A soft ramp with one hard edge, as clean pictures have.
    let mut rgb: Vec<[f32; 3]> = (0..64 * 48)
        .map(|i| {
            let v = 0.2 + (i % 64) as f32 * 0.004 + if i / 64 > 30 { 0.4 } else { 0.0 };
            [v, v * 0.9, v * 0.8]
        })
        .collect();
    change(&mut rgb);
    finish::Picture { width: 64, height: 48, rgb }
}
#[test]
fn lone_pixels_in_a_finished_picture() {
    assert!(finish::spots(&picture(|_| ()), 0).is_empty(), "a clean picture raises an alarm");
    for (what, c, by) in [("violet", 2, 0.15), ("bright", 1, 0.5), ("dark", 0, -0.15)] {
        let s = finish::spots(&picture(|p| p[20 * 64 + 40][c] += by), 0);
        assert!(s.len() == 1 && (s[0].x, s[0].y, s[0].size) == (40, 20, 1), "{what}: {s:?}");
    }
}
#[test]
fn values_that_are_not_light() {
    let b = finish::broken(&picture(|p| {
        p[5][0] = f32::NAN;
        p[6][1] = f32::INFINITY;
        p[7][2] = -0.01;
    }));
    assert!(b.not_numbers == 2 && b.negative == 1);
}

/// Faults that choosing among many lamps can have, each in one lamp of 96, far too dim to
/// see in a picture.
fn dimmest() -> u32 {
    let w = proof::routes::stage(&proof::lamps::scene(&proof::lamps::ROOMS[0], None)).world(0);
    w.lights()
        .iter()
        .min_by(|a, b| (a.brightness * a.radius2).total_cmp(&(b.brightness * b.radius2)))
        .unwrap()
        .object
}
fn picks(change: impl Fn(f64) -> f64) -> Vec<Check> {
    let dim = dimmest();
    proof::lamps::picks_by(
        "",
        &proof::lamps::ROOMS[0],
        &|w, o, p, d, t| {
            let v = w.light_pdf(o, p, d, t);
            if o == dim {
                change(v)
            } else {
                v
            }
        },
        &|_, pdf| pdf,
    )
}
#[test]
fn a_dim_lamp_that_is_never_picked() {
    assert!(!caught(&picks(|_| 0.0)).is_empty());
}
#[test]
fn a_dim_lamp_picked_more_often_than_said() {
    assert!(!caught(&picks(|v| v * 0.98)).is_empty());
}
/// Every sample and `light_pdf` agree on how likely a lamp is, and both are wrong: only counting shows it.
/// It comes up in 1.6 of 10,000 picks where it does most, so a short count would not reach it.
#[test]
fn a_dim_lamp_that_comes_up_twice_as_often_as_all_say() {
    let half = |o: u32, v: f64| if o == 36 { 0.5 * v } else { v };
    let c = proof::lamps::picks_by(
        "",
        &proof::lamps::ROOMS[0],
        &|w, o, p, d, t| half(o, w.light_pdf(o, p, d, t)),
        &half,
    );
    let bad = caught(&c);
    assert!(bad.len() == 1 && bad[0].contains("as often as they say"), "{}", c[3].note);
}
#[test]
fn lamps_picked_as_they_say() {
    assert!(caught(&picks(|v| v)).is_empty());
}

/// A shader's lens whose picture is brighter than ours by the light it lets in at this
/// distance, 12%, and otherwise the same.
#[test]
fn a_custom_lens_that_lets_in_too_much() {
    use proof::{
        lens::*,
        routes::{rendered, verdicts},
    };
    let shoot = |lens: &str, first| {
        rendered(&scene(lens, r#""focal_mm": 50, "f_number": 2.8"#), 64, first, 16, |s| {
            s.gather = false;
            s.light_paths = 0.0
        })
    };
    let c = verdicts(
        "",
        "",
        &shoot(r#"{ "shader": { "file": "tilt.wasm", "with": { "lean": 0 } } }"#, 1),
        &shoot("\"ideal\"", 100),
    );
    assert!(!caught(&c).is_empty(), "{}", c[1].note);
}
