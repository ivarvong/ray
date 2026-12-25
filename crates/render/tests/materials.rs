//! Materials as files: found in the right order, refused with a reason, and the
//! same light as when they were compiled in.

use look::optics::{Index, Metal};
use render::{
    library::{ENDING, OURS},
    limits::Limits,
    pack, preview,
    scene::{Curve, Material},
    stage::Stage,
};
use spectra::{host::Handed, SpectralFn};
use std::path::{Path, PathBuf};

fn handed(files: &[(&str, &str)]) -> Handed {
    Handed::new(files.iter().map(|(n, t)| (n.to_string(), t.as_bytes().to_vec())))
}

/// A ball of `material`, which is what an object names, over the materials given.
fn ball(material: &str, materials: &str) -> String {
    format!(
        r#"{{
  "film": {{ "width": 32, "height": 24, "samples": 4, "denoise": false }},
  "camera": {{ "views": [{{ "eye": [0, -0.6, 0.1], "target": [0, 0, 0.05] }}] }},
  "sky": {{ "even": {{ "nits": 200 }} }},
  "materials": {{ {materials} }},
  "objects": [{{ "name": "ball", "shape": {{ "sphere": {{ "center": [0, 0, 0.05], "radius": 0.05 }} }}, "material": "{material}" }}]
}}"#
    )
}
fn file(material: &str) -> String {
    format!("{{\n  \"source\": {{ \"from\": \"a test\", \"how\": \"judged by eye\" }},\n  \"material\": {material}\n}}")
}
fn read(scene: &str, files: &[(&str, &str)], folders: &[&str]) -> Result<Stage, String> {
    let folders: Vec<String> = folders.iter().map(|f| f.to_string()).collect();
    Stage::read_from(scene, handed(files), &folders, &Limits::OPEN)
        .map_err(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
}
fn refused(material: &str) -> String {
    read(&ball("mine", ""), &[("mine.material.json", &file(material))], &[])
        .err()
        .unwrap_or_else(|| panic!("took {material}"))
}
fn grey(s: &Stage, name: &str) -> f64 {
    match &s.scene.materials[name] {
        Material::Matte(m) => match m.color {
            render::scene::Paint::Even(Curve::Flat(v)) => v,
            _ => panic!("not grey"),
        },
        m => panic!("{m:?}"),
    }
}

#[test]
fn the_library_is_its_folder() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("materials");
    let mut there: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".json"))
        .collect();
    there.sort();
    assert_eq!(there, OURS.iter().map(|o| format!("{}{ENDING}", o.0)).collect::<Vec<_>>());
    for (name, _) in OURS {
        let s = read(&preview::scene(name), &[], &[]).unwrap();
        assert!(s.used[*name].file.is_none() && !s.used[*name].source.from.is_empty(), "{name}");
    }
}

#[test]
fn files_hold_the_numbers_that_were_compiled_in() {
    let same = |a: f64, b: f64, what: &str| assert_eq!(a.to_bits(), b.to_bits(), "{what}: {a} {b}");
    for (name, was) in [
        ("gold", Metal::Gold),
        ("silver", Metal::Silver),
        ("copper", Metal::Copper),
        ("aluminium", Metal::Aluminium),
        ("chromium", Metal::Chromium),
        ("titanium", Metal::Titanium),
        ("iron", Metal::Iron),
        ("nickel", Metal::Nickel),
    ] {
        let s = read(&ball(name, ""), &[], &[]).unwrap();
        let Material::Metal(m) = &s.scene.materials[name] else { panic!("{name}") };
        let (Some(Curve::Points(n)), Some(Curve::Points(k)), was) = (&m.n, &m.k, was.constants())
        else {
            panic!("{name}")
        };
        for (ours, was) in [(n, was.n), (k, was.k)] {
            let t = look::optics::Table::new(ours.iter().map(|p| (p[0], p[1])));
            for nm in 360..=830 {
                same(SpectralFn::at(&t, nm as f64), was.at(nm as f64), name);
            }
        }
    }
    for (name, was) in [
        ("crown", Index::N_BK7),
        ("flint", Index::N_SF11),
        ("crystal", Index::F2),
        ("silica", Index::FUSED_SILICA),
        ("diamond", Index::DIAMOND),
    ] {
        let s = read(&ball(name, ""), &[], &[]).unwrap();
        let Material::Glass(g) = &s.scene.materials[name] else { panic!("{name}") };
        let ours = g.index.as_ref().unwrap().index().unwrap();
        for nm in 360..=830 {
            same(ours.at(nm as f64), was.at(nm as f64), name);
        }
    }
}

#[test]
fn the_nearest_file_wins() {
    let grey_file = |v: f64| file(&format!(r#"{{ "matte": {{ "color": {v} }} }}"#));
    let all = [
        ("gold.material.json", grey_file(0.1)),
        ("materials/gold.material.json", grey_file(0.2)),
        ("/a/gold.material.json", grey_file(0.3)),
        ("/b/gold.material.json", grey_file(0.4)),
    ];
    for first in 0..4 {
        let files: Vec<(&str, &str)> = all[first..].iter().map(|f| (f.0, f.1.as_str())).collect();
        let s = read(&ball("gold", ""), &files, &["/a/", "/b/"]).unwrap();
        assert_eq!(grey(&s, "gold"), [0.1, 0.2, 0.3, 0.4][first]);
        assert_eq!(s.used["gold"].file.as_deref(), Some(all[first].0));
    }
    // A scene's own comes before them all, and none is looked for.
    let s = read(
        &ball("gold", r#""gold": { "matte": { "color": 0.7 } }"#),
        &[(all[0].0, &all[0].1)],
        &[],
    )
    .unwrap();
    assert!(grey(&s, "gold") == 0.7 && s.used.is_empty());
}

#[test]
fn a_name_can_be_used_with_changes() {
    let of = |m: &str| {
        read(
            &ball("it", &format!("\"it\": {m}")),
            &[(
                "mine.material.json",
                &file(r#"{ "use": { "name": "gold", "with": { "roughness": 0.3 } } }"#),
            )],
            &[],
        )
        .map(|s| s.scene.materials["it"].clone())
    };
    let plain = of(r#"{ "metal": { "kind": "gold", "roughness": 0.15 } }"#).unwrap();
    assert_eq!(
        of(r#"{ "use": { "name": "gold", "with": { "roughness": 0.15 } } }"#).unwrap(),
        plain
    );
    assert_eq!(
        of(r#"{ "use": "mine" }"#).unwrap(),
        of(r#"{ "metal": { "kind": "gold", "roughness": 0.3 } }"#).unwrap()
    );
    assert_eq!(
        of(r#"{ "metal": { "kind": "mine", "roughness": 0.15 } }"#).unwrap(),
        plain,
        "a kind gives n and k, not a finish"
    );
    assert_eq!(
        of(r#"{ "plastic": { "kind": "petg", "color": 0.3 } }"#).unwrap(),
        of(r#"{ "use": { "name": "petg", "with": { "color": 0.3 } } }"#).unwrap()
    );
    let wrong = of(r#"{ "use": { "name": "gold", "with": { "roughnes": 0.15 } } }"#).unwrap_err();
    assert!(
        wrong.contains("materials.it.use.with")
            && wrong.contains("\"gold\" is metal")
            && wrong.contains("roughness"),
        "{wrong}"
    );
}

#[test]
fn what_would_make_light_is_refused_and_why() {
    let table = |v: f64| format!(r#"{{ "points": [[380, {v}], [780, {v}]] }}"#);
    for (material, says) in [
        (
            format!(r#"{{ "metal": {{ "n": {}, "k": {} }} }}"#, table(0.2), table(-3.0)),
            "drop the sign",
        ),
        (format!(r#"{{ "metal": {{ "n": {}, "k": 3 }} }}"#, table(0.0)), "more than 0"),
        (
            r#"{ "metal": { "n": { "points": [[0.38, 1], [0.78, 1]] }, "k": 3 } }"#.into(),
            "are these nanometres?",
        ),
        (r#"{ "metal": { "n": 0.2 } }"#.into(), "one of them is missing"),
        (r#"{ "metal": {} }"#.into(), "needs a kind"),
        (r#"{ "metal": { "n": { "rgb": [1, 0.5, 0.2] }, "k": 3 } }"#.into(), "not a colour"),
        (
            r#"{ "matte": { "color": { "points": [[400, 0.5], [600, 1.2], [700, 0.5]] } } }"#
                .into(),
            "reflects more than it receives",
        ),
        (r#"{ "glass": { "index": 0.7 } }"#.into(), "from 1 to 4"),
        (
            r#"{ "glass": { "index": { "sellmeier": { "b": [1, 1], "c": [0.01] } } } }"#.into(),
            "as many c",
        ),
        (
            r#"{ "glass": { "index": { "sellmeier": { "b": [1], "c": [0.25] } } } }"#.into(),
            "from 1 to 4",
        ),
        (r#"{ "glass": { "index": { "abbe": { "nd": 1.5, "vd": 0 } } } }"#.into(), "Abbe number"),
        (r#"{ "glass": { "index": 1.5, "absorption": -1 } }"#.into(), "more light than went in"),
        (r#"{ "glossy": { "color": 0.5, "roughness": 3 } }"#.into(), "roughness"),
        (r#"{ "use": "mine" }"#.into(), "made from itself"),
        (r#"{ "metal": { "kind": "crown" } }"#.into(), "is not a metal"),
        (r#"{ "metal": { "kind": "golf" } }"#.into(), "did you mean \"gold\"?"),
    ] {
        let e = refused(&material);
        assert!(
            e.contains(says)
                && e.contains("mine.material.json")
                && e.contains("objects[0].material"),
            "{material}\n{e}"
        );
        assert_eq!(e.lines().count(), 1, "{e}");
    }
    // The place in the file, for one that is inside it.
    let e = refused(r#"{ "glass": { "index": 0.7 } }"#);
    assert!(e.contains("line 3"), "{e}");
    let e = read(
        &ball("mine", ""),
        &[("mine.material.json", r#"{ "material": { "matte": { "color": 0.5 } } }"#)],
        &[],
    )
    .err()
    .unwrap();
    assert!(e.contains("source"), "{e}");
}

#[test]
fn a_new_metal_needs_no_code() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes");
    let s = Stage::read(&ball("brass", ""), &base).unwrap();
    assert!(
        s.used["brass"].file.as_deref() == Some("materials/brass.material.json")
            && s.used["brass"].source.from.contains("Querry")
    );
    // As yellow as brass is: red and green well back, blue half lost.
    let Material::Metal(m) = &s.scene.materials["brass"] else { panic!() };
    let at = |c: &Option<Curve>, nm: f64| {
        let Some(Curve::Points(p)) = c else { panic!() };
        SpectralFn::at(&look::optics::Table::new(p.iter().map(|p| (p[0], p[1]))), nm)
    };
    let back = |nm: f64| look::optics::fresnel_metal(1.0, at(&m.n, nm), at(&m.k, nm));
    assert!(
        back(620.0) > 0.86 && back(550.0) > 0.76 && back(440.0) < 0.45,
        "{} {} {}",
        back(620.0),
        back(550.0),
        back(440.0)
    );
}

fn picture(s: &Stage) -> Vec<u64> {
    let i = trace::render(&s.world(0), &s.camera(0), &s.settings(0));
    i.frame.xyz.iter().flatten().map(|v| f64::from(*v).to_bits()).collect()
}

#[test]
fn a_packed_scene_needs_nothing_from_where_it_was() {
    let root = std::env::temp_dir().join(format!("pack-{}", std::process::id()));
    let put = |p: &str, b: &[u8]| {
        let p = root.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b).unwrap();
    };
    let checks = {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../proof/scenes/patches.png");
        std::fs::read(at).unwrap()
    };
    put("film/shared/checks.png", &checks);
    put(
        "mine/tiles/tile.material.json",
        file(r#"{ "matte": { "color": { "image": "tile.png" } } }"#).as_bytes(),
    );
    put("mine/tiles/tile.png", &checks);
    let text = ball(
        "tiles/tile",
        r#""a": { "metal": { "kind": "gold" } }, "b": { "matte": { "color": { "image": "../shared/checks.png" } } }"#,
    );
    put("film/one/scene.json", text.as_bytes());
    let folders = [format!("{}/", root.join("mine").display())];
    let was =
        Stage::read_from(&text, root.join("film/one").as_path(), &folders, &Limits::OPEN).unwrap();
    let all = pack::pack(&text, "scene.json", &root.join("film/one"), &folders).unwrap();
    let names: Vec<PathBuf> = all.iter().map(|a| a.0.clone()).collect();
    for want in [
        "one/scene.json",
        "shared/checks.png",
        "one/materials/gold.material.json",
        "one/materials/tiles/tile.material.json",
        "one/materials/tiles/tile.png",
    ] {
        assert!(names.contains(&want.into()), "{want} is not in {names:?}");
    }
    for (p, b) in &all {
        put(&format!("there/{}", p.display()), b);
    }
    let there = Stage::read(&text, root.join("there/one").as_path()).unwrap();
    assert!(there.used.values().all(|u| u.file.is_some()));
    assert!(picture(&was) == picture(&there));
    std::fs::remove_dir_all(&root).unwrap();
}

/// What anyone may send must not cost more than a scene is allowed, by way of
/// materials either.
#[test]
fn files_keep_to_the_limits_of_the_scene() {
    let small = Limits { prepared: 25, texels: 1000, ..Limits::HOSTED };
    let read = |scene: &str, files: Vec<(String, Vec<u8>)>| {
        Stage::read_from(scene, Handed::new(files), &[], &small)
            .err()
            .map(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
            .unwrap_or_default()
    };
    let named = |n: usize, form: &dyn Fn(usize) -> String| {
        (0..n).map(|i| (format!("m{i}{ENDING}"), form(i).into_bytes())).collect::<Vec<_>>()
    };
    let many = |n: usize| {
        (0..n).map(|i| format!(r#""a{i}": {{ "use": "m{i}" }}"#)).collect::<Vec<_>>().join(", ")
    };
    let frosted =
        |i: usize| file(&format!(r#"{{ "glass": {{ "index": 1.{i}, "roughness": 0.2 }} }}"#));
    assert_eq!(read(&ball("a0", &many(2)), named(2, &frosted)), "");
    let e = read(&ball("a0", &many(9)), named(9, &frosted));
    assert!(e.contains("time to get ready"), "{e}");
    let chain = |i: usize| file(&format!(r#"{{ "use": "m{}" }}"#, i + 1));
    let e = read(&ball("m0", ""), named(100_000, &chain));
    assert!(e.contains("8 deep"), "{e}");
    let png =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../proof/scenes/patches.png"))
            .unwrap();
    let e = read(
        &ball("m0", ""),
        vec![
            (
                format!("m0{ENDING}"),
                file(r#"{ "matte": { "color": { "image": "p.png" } } }"#).into_bytes(),
            ),
            ("p.png".into(), png),
        ],
    );
    assert!(e.contains("room for 1000") && e.contains("p.png"), "{e}");
}

/// A shader is a material like another: it can be a file with a name, found and
/// packed as the rest are, with its Wasm beside it.
#[test]
fn a_shader_can_be_a_material_by_name() {
    let wasm =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../shader/shaders/matte.wasm"))
            .unwrap();
    let root = std::env::temp_dir().join(format!("shader-{}", std::process::id()));
    std::fs::create_dir_all(root.join("materials/dull")).unwrap();
    std::fs::write(
        root.join("materials/dull.material.json"),
        file(r#"{ "shader": { "file": "dull/matte.wasm" } }"#),
    )
    .unwrap();
    std::fs::write(root.join("materials/dull/matte.wasm"), wasm).unwrap();
    let scene = ball("dull", r#""own": { "use": "dull" }"#);
    let s = Stage::read(&scene, root.as_path()).unwrap();
    assert!(s.shaders.contains_key("dull") && s.shaders.contains_key("own"));
    let all = pack::pack(&scene, "scene.json", &root, &[]).unwrap();
    assert_eq!(
        all.iter().map(|a| a.0.display().to_string()).collect::<Vec<_>>(),
        ["scene.json", "materials/dull/matte.wasm", "materials/dull.material.json"]
    );
    assert!(picture(&s).iter().any(|&v| f64::from_bits(v) > 0.0));
    std::fs::remove_dir_all(&root).unwrap();
}
