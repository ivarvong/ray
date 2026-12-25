//! `cargo run --release -p proof`: every check, numbers, and exit code 1 on failure.
//! `-- NAME ...` runs only those subjects: reference, spectra, trace, look, trace+look, stream, stream+look, render, render-reference, routes, routes-reference, size, lean, glints, lamps, lens, luck, glass. Only if named: exact, cleaned.
use proof::{material::Spec, refs::*, report::*, *};
use spectra::*;

fn main() {
    const NAMES: [&str; 20] = [
        "reference",
        "spectra",
        "trace",
        "look",
        "trace+look",
        "stream",
        "stream+look",
        "render",
        "render-reference",
        "routes",
        "routes-reference",
        "size",
        "lean",
        "glints",
        "lamps",
        "lens",
        "luck",
        "glass",
        "exact",
        "cleaned",
    ];
    let start = std::time::Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |k: &str| args.iter().skip_while(|a| *a != k).nth(1);
    if let Some(a) = args
        .iter()
        .find(|a| a.starts_with('-') && !["--json", "--dump-scenes"].contains(&a.as_str()))
    {
        let help = ["--help", "-h"].contains(&a.as_str());
        eprintln!("{}proof [SUBJECT ...] [--json FILE]\nAll subjects together take about an hour on 4 cores: {}", if help { String::new() } else { format!("there is no option {a:?}\n") }, NAMES.join(", "));
        std::process::exit(if help { 0 } else { 2 });
    }
    if let Some(p) = arg("--dump-scenes") {
        for (n, s, _) in image::mitsuba() {
            std::fs::write(format!("{p}/{n}.json"), s.json(40)).unwrap();
        }
        return;
    }
    let only: Vec<&String> = args.iter().take_while(|a| !a.starts_with("--")).collect();
    if let Some(n) = only.iter().find(|n| !NAMES.contains(&n.as_str())) {
        eprintln!("there is no subject {n:?}; there are {}", NAMES.join(", "));
        std::process::exit(2);
    }
    // Everything is told at the end, about an hour on. Until then, say what is under way.
    let on = |n: &str| {
        let yes = only.is_empty() || only.iter().any(|o| *o == n);
        if yes {
            eprintln!("{:>5.0?} {n} ...", start.elapsed());
        }
        yes
    };
    let mut c = vec![];
    if on("spectra") {
        c.extend(contract::check());
    }
    let g = Cauchy(1.5, 0.02);
    if on("reference") {
        let (glass, half) = (Glass(g), Lambert(0.5));
        c.extend(material::check(&Spec {
            name: "ref lambert",
            mat: &half,
            albedo: Some(0.5),
            glass: None,
            polished: false,
            reciprocal: true,
            stand_in: false,
        }));
        c.extend(material::check(&Spec {
            name: "ref glass",
            mat: &glass,
            albedo: Some(1.0),
            glass: Some(&g),
            polished: true,
            reciprocal: false,
            stand_in: false,
        }));
        c.extend(env::check("ref sky", &Sky(1.0), vec3(0.2, 0.9, 0.1), vec3(0.0, 0.0, 0.0)));
        c.extend(image::check(&Oracle(Bug::None)));
    }
    #[cfg(feature = "trace")]
    if on("trace") {
        use std::sync::Arc;
        let (matte, glass) =
            (trace::basic::Matte(Arc::new(0.5)), trace::basic::ClearGlass { ior: Arc::new(g) });
        c.extend(material::check(&Spec {
            name: "trace matte",
            mat: &matte,
            albedo: Some(0.5),
            glass: None,
            polished: false,
            reciprocal: true,
            stand_in: false,
        }));
        c.extend(material::check(&Spec {
            name: "trace glass",
            mat: &glass,
            albedo: Some(1.0),
            glass: Some(&g),
            polished: true,
            reciprocal: false,
            stand_in: false,
        }));
        c.extend(image::check(&adapters::Traced { look: false, stratified: true, batches: false }));
        c.extend(image::check_variance(&adapters::Traced {
            look: false,
            stratified: false,
            batches: false,
        }));
    }
    #[cfg(feature = "look")]
    if on("look") {
        c.extend(look_materials());
    }
    #[cfg(all(feature = "trace", feature = "look"))]
    if on("trace+look") {
        c.extend(image::check(&adapters::Traced { look: true, stratified: true, batches: false }));
    }

    #[cfg(feature = "render")]
    if on("stream") {
        c.extend(image::check(&adapters::Traced { look: false, stratified: true, batches: true }));
        c.extend(image::check_variance(&adapters::Traced {
            look: false,
            stratified: false,
            batches: true,
        }));
    }
    #[cfg(all(feature = "render", feature = "look"))]
    if on("stream+look") {
        c.extend(image::check(&adapters::Traced { look: true, stratified: true, batches: true }));
    }

    #[cfg(feature = "render")]
    if on("render") {
        c.extend(scene_checks("default engine", false));
    }
    #[cfg(feature = "render")]
    if only.iter().any(|o| *o == "exact") {
        for (engine, alone) in [("default engine", false), ("reference engine", true)] {
            c.extend(
                pipeline::exact_checks(engine, 2e-5, |s, samples, reps| {
                    Ok(routes::rendered(s, samples, 1, reps, |s| {
                        if alone {
                            s.tracer = None
                        }
                    }))
                })
                .0,
            );
        }
    }
    #[cfg(feature = "render")]
    if on("render-reference") {
        c.extend(scene_checks("reference engine", true));
    }
    #[cfg(feature = "render")]
    for (subject, engine, alone) in
        [("routes", "default engine", false), ("routes-reference", "reference engine", true)]
    {
        if !on(subject) {
            continue;
        }
        for (name, file, text) in routes::scenes(true) {
            let ours = routes::rendered(&routes::stage(&text), 512, 7000, 24, |s| {
                routes::enough(&file, s);
                if alone {
                    s.tracer = None
                }
            });
            c.extend(routes::check(
                engine,
                name,
                &ours,
                &routes::stored(&file).expect("a stored answer"),
            ));
        }
    }
    #[cfg(feature = "render")]
    if on("size") {
        c.extend(edge::check("default engine", &[0, 1], &|_| ()));
    }
    #[cfg(feature = "render")]
    if on("lean") {
        c.extend(lean::check("default engine", |_| ()));
    }
    #[cfg(feature = "render")]
    if on("glints") {
        c.extend(glints::check("default engine", |_| ()));
    }
    #[cfg(feature = "render")]
    if on("lens") {
        c.extend(lens::check("default engine", |_| ()));
        c.extend(custom::check("default engine", |_| ()));
        c.extend(custom::check_new("default engine", |_| ()));
        c.extend(custom::check_matte("default engine"));
    }
    #[cfg(feature = "render")]
    if on("luck") {
        c.extend(luck::check("default engine", 48, |_| ()));
    }
    #[cfg(feature = "render")]
    if only.iter().any(|o| *o == "cleaned") {
        c.extend(cleaned::check("noise removal", 64, 6));
    }
    #[cfg(feature = "render")]
    if on("lamps") {
        c.extend(lamps::check("default engine", |_| ()));
    }
    #[cfg(feature = "render")]
    if on("glass") {
        c.extend(glass::check("default engine", |_| ()));
    }

    let l = level(&c);
    for x in &c {
        println!(
            "{} {:<14} {:<44} {:<24} {}",
            if x.pass(l) { "ok  " } else { "FAIL" },
            x.subject,
            x.name,
            x.number(),
            x.note
        );
    }
    let bad = c.iter().filter(|x| !x.pass(l)).count();
    println!("\n{} of {} pass in {:.0?}. Chance that correct code fails anywhere: {RUN_FALSE_ALARM:.0e}.", c.len() - bad, c.len(), start.elapsed());
    if let Some(p) = arg("--json") {
        std::fs::write(p, json(&c)).unwrap();
    }
    std::process::exit((bad > 0) as i32);
}

/// `alone`: one path at a time in 64 bits, as `render --reference` does.
#[cfg(feature = "render")]
fn scene_checks(engine: &str, alone: bool) -> Vec<Check> {
    let with = |change: fn(&mut trace::Settings)| {
        move |s: &mut trace::Settings| {
            if alone {
                s.tracer = None
            }
            change(s)
        }
    };
    let mut c = vec![pipeline::nits(engine, with(|_| ()))];
    let (known, refused) = pipeline::exact_checks(engine, 2e-5, |s, samples, reps| {
        Ok(routes::rendered(s, samples, 1, reps, with(|_| ())))
    });
    assert!(refused.is_empty());
    c.extend(known);
    c.extend(pipeline::check(
        engine,
        "table scene matches Mitsuba 3",
        pipeline::TABLE,
        pipeline::TABLE_REF,
        1,
        8,
        with(|s| s.samples = 2048),
    ));
    c.extend(pipeline::check(
        engine,
        "cut gem matches Mitsuba 3",
        pipeline::GEM,
        pipeline::GEM_REF,
        1,
        8,
        with(|s| s.samples = 2048),
    ));
    c.extend(pipeline::check(
        engine,
        "pictures on shapes match Mitsuba 3",
        pipeline::PICTURES,
        pipeline::PICTURES_REF,
        1,
        8,
        with(|s| s.samples = 2048),
    ));
    c.extend(pipeline::check(
        engine,
        "table scene with adaptive samples",
        pipeline::TABLE,
        pipeline::TABLE_REF,
        100,
        16,
        with(|s| {
            s.samples = 256;
            s.adaptive = true
        }),
    ));
    c.extend(pipeline::both_ways(
        engine,
        "coats and satin, lamp paths on and off",
        pipeline::GLOSS,
        [2048, 512],
        12,
        with(|_| ()),
    ));
    c
}

#[cfg(feature = "look")]
fn look_materials() -> Vec<Check> {
    use look::{coat, material::*, optics::*};
    use std::sync::Arc;
    // A perfect mirror metal must return every photon at any roughness.
    let ideal =
        |alpha| Conductor::from_index(ComplexIndex { n: Arc::new(1.0), k: Arc::new(1e9) }, alpha);
    let mut c = vec![];
    let metal = |name: &str, m: &dyn Material, albedo| {
        material::check(&Spec {
            name,
            mat: m,
            albedo,
            glass: None,
            polished: false,
            reciprocal: true,
            stand_in: false,
        })
    };
    c.extend(metal("look matte", &Diffuse::new(0.5), Some(0.5)));
    for a in [0.1, 0.3, 0.7] {
        c.extend(metal(&format!("ideal metal {a}"), &ideal(a), Some(1.0)));
        c.extend(metal(&format!("gold {a}"), &Conductor::new(Metal::Gold, a), None));
    }
    for (n, i) in [("SF11", Index::N_SF11), ("BK7", Index::N_BK7)] {
        c.extend(material::check(&Spec {
            name: &format!("{n} polished"),
            mat: &Dielectric::polished(i.clone()),
            albedo: Some(1.0),
            glass: Some(&i),
            polished: true,
            reciprocal: false,
            stand_in: false,
        }));
    }
    for a in [0.1, 0.4] {
        // Perfect white under lacquer returns everything; its eval is a seeded
        // estimate, so reciprocity holds only on average and is not asked here.
        c.extend(material::check(&Spec {
            name: &format!("coat {a} on white"),
            mat: &coat::Coated::matte(1.5, a, 1.0),
            albedo: Some(1.0),
            glass: None,
            polished: false,
            reciprocal: false,
            stand_in: true,
        }));
        c.extend(material::check(&Spec {
            name: &format!("coat {a} on gold"),
            mat: &coat::Coated::metal(1.5, a, Metal::Gold, 0.3),
            albedo: None,
            glass: None,
            polished: false,
            reciprocal: false,
            stand_in: true,
        }));
        c.extend(material::check(&Spec {
            name: &format!("BK7 rough {a}"),
            mat: &Dielectric::rough(Index::N_BK7, a),
            albedo: Some(1.0),
            glass: Some(&Index::N_BK7),
            polished: false,
            reciprocal: true,
            stand_in: false,
        }));
    }
    c
}
