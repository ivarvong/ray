//! Scenes as text: they round-trip, and mistakes are explained where they are.

use render::{explain, scene, stage::Stage};
use std::path::Path;

const FIRST: &str = include_str!("../../../scenes/first.json");

fn problems(text: &str) -> Vec<String> {
    match Stage::read(text, Path::new(".")) {
        Ok(_) => vec![],
        Err(p) => p.iter().map(|p| p.to_string()).collect(),
    }
}

#[test]
fn text_round_trips() {
    let a = scene::parse(FIRST).unwrap();
    let text = scene::write(&a);
    let b = scene::parse(&text).unwrap();
    assert_eq!(a, b);
    assert_eq!(scene::write(&b), text);
    assert!(problems(FIRST).is_empty());
}

#[test]
fn every_mistake_is_reported_at_once_with_its_place_and_a_fix() {
    let bad = FIRST
        .replace("\"radius\": 0.022", "\"radius\": \"small\"")
        .replace("\"f_number\": 4", "\"f_numbr\": 4")
        .replace("\"target\": [0, 0, 0.055]", "\"target\": [0, 0]");
    let p = problems(&bad);
    assert_eq!(p.len(), 3, "{p:#?}");
    assert!(
        p.iter().any(
            |p| p.contains("camera: there is no field \"f_numbr\"; did you mean \"f_number\"?")
        ),
        "{p:#?}"
    );
    assert!(
        p.iter().any(|p| p.contains("camera.views[0].target: expected 3 entries, found 2")),
        "{p:#?}"
    );
    let line = 1 + bad.lines().position(|l| l.contains("small")).unwrap();
    assert!(
        p.iter().any(|p| p.starts_with(&format!("line {line}, "))
            && p.contains("objects[3].shape.sphere.radius: expected a number, found text")),
        "{p:#?}"
    );
}

#[test]
fn a_scene_that_reads_but_makes_no_sense_is_refused() {
    let bad = FIRST
        .replace("\"radius\": 0.022", "\"radius\": -1")
        .replace("\"material\": \"gold\"", "\"material\": \"golf\"")
        .replace("\"name\": \"blue ball\"", "\"name\": \"floor\"")
        .replace("\"u\": [0, 0.16, 0]", "\"u\": [0.16, 0, 0.05]")
        .replace("\"color\": 0.6", "\"color\": 1.6");
    let p = problems(&bad);
    assert_eq!(p.len(), 5, "{p:#?}");
    for want in [
        "must be more than 0, found -1",
        "did you mean \"gold\"?",
        "is already called \"floor\"",
        "edges in different directions",
        "keep it from 0 to 1",
    ] {
        assert!(p.iter().any(|p| p.contains(want) && p.starts_with("line ")), "{want}: {p:#?}");
    }
}

#[test]
fn broken_text_points_at_the_character() {
    for (text, want) in [
        ("{ \"objects\": [1, 2,] }", "line 1, column 20: scene: a comma before ']'"),
        ("{\n  \"note\": hello\n}", "line 2, column 11: scene: \"hello\" needs double quotes"),
        ("{ \"note\": \"a\", \"note\": \"b\" }", "appears twice"),
        ("[]", "expected an object with"),
        ("", "expected a value, found the end"),
    ] {
        let p = problems(text);
        assert!(p.len() == 1 && p[0].contains(want), "{text}: {p:?}");
    }
}

#[test]
fn the_manual_names_every_field_of_the_example() {
    let manual = scene::manual();
    for word in ["focal_mm", "blackbody", "bevel", "nits", "\"flint\"", "shutter_degrees", "Lathe"]
    {
        assert!(manual.contains(word), "{word}");
    }
}

#[test]
fn explanation_uses_the_scenes_names() {
    let stage = Stage::read(FIRST, Path::new(".")).unwrap();
    let s = trace::Settings { samples: 32, ..stage.settings(0) };
    let text = explain::explain(&stage, &s, 700, 200).pretty();
    assert!(
        text.contains("\"object\": \"gold ball\"") && text.contains("off gold ball, then softbox"),
        "{text}"
    );
}

#[test]
fn raw_frames_survive_the_disk_and_damage_is_noticed() {
    use render::output::Shot;
    let stage = Stage::read(FIRST, Path::new(".")).unwrap();
    let s = trace::Settings { width: 31, height: 17, samples: 4, ..stage.settings(0) };
    let image = trace::render(&stage.world(0), &stage.camera(0), &s);
    let shot = Shot { frame: image.frame, guides: image.guides };
    let path = std::env::temp_dir().join(format!("render-test-{}.frame", std::process::id()));
    shot.save(&path).unwrap();
    let back = Shot::load(&path).unwrap();
    assert_eq!((back.frame.width, back.frame.height, back.frame.samples), (31, 17, 4));
    assert_eq!((back.frame.xyz, back.frame.variance_y), (shot.frame.xyz, shot.frame.variance_y));
    assert_eq!(
        (back.guides.albedo, back.guides.normal, back.guides.depth),
        (shot.guides.albedo, shot.guides.normal, shot.guides.depth)
    );
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() - 4]).unwrap();
    assert!(Shot::load(&path).is_err());
    std::fs::remove_file(&path).unwrap();
}

/// The camera the scene describes puts its target in the middle of the frame,
/// for both lenses, and `connect` sends that point back there.
#[test]
fn the_target_lands_in_the_middle() {
    use spectra::{Camera, Rng, Wavelengths};
    for lens in ["ideal", "double gauss"] {
        let text = FIRST
            .replace("\"focus\": [-0.05, -0.05, 0.07]", "\"focus\": [0, 0, 0.055]")
            .replace("\"f_number\": 4", &format!("\"f_number\": 4, \"lens\": {lens:?}"));
        let stage = Stage::read(&text, Path::new(".")).unwrap_or_else(|p| panic!("{lens}: {p:?}"));
        let camera = stage.camera(0);
        let target = stage.scene.camera.views[0].target;
        let l = Wavelengths::sample(0.5);
        for k in 0..64 {
            let mut rng = Rng::stratified(1, 0, 0, k);
            let Some((ray, _)) = camera.ray([0.5, 0.5], &l, &mut rng) else { continue };
            let miss = (target - ray.origin).cross(ray.dir).length();
            // Real glass blurs a little; the ideal lens does not.
            assert!(miss < if lens == "ideal" { 1e-12 } else { 1e-4 }, "{lens}: {miss}");
            if let Some(c) = camera.connect(target, 0.0, &l, &mut rng) {
                let near = if lens == "ideal" { 1e-9 } else { 1e-3 };
                assert!(
                    (c.film[0] - 0.5).abs() < near && (c.film[1] - 0.5).abs() < near,
                    "{lens}: {:?}",
                    c.film
                );
            }
        }
    }
}

#[test]
fn every_example_scene_is_sound() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes");
    let mut seen = 0;
    for file in std::fs::read_dir(&folder)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
    {
        let text = std::fs::read_to_string(&file).unwrap();
        if let Err(p) = Stage::read(&text, &folder) {
            panic!("{}: {p:#?}", file.display());
        }
        assert_eq!(
            scene::write(&scene::parse(&text).unwrap()),
            text,
            "{} is not tidy; run render format",
            file.display()
        );
        seen += 1;
    }
    assert!(seen >= 3);
}

/// A scene handed over in memory, whose files can each be read only once, may
/// still use one mesh for several objects.
#[test]
fn objects_share_a_mesh_file() {
    let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n";
    let files = spectra::host::Handed::new([("part.obj".to_string(), obj.as_bytes().to_vec())]);
    let text = r#"{ "camera": { "views": [{ "eye": [0, -5, 0], "target": [0, 0, 0] }] }, "sky": { "even": { "nits": 1 } }, "materials": { "m": { "matte": { "color": 0.5 } } },
        "objects": [{ "name": "a", "shape": { "obj": "part.obj" }, "material": "m" }, { "name": "b", "shape": { "obj": "part.obj" }, "material": "m", "place": [{ "move_to": [2, 0, 0] }] }] }"#;
    let stage = Stage::read(text, files).unwrap_or_else(|p| panic!("{p:?}"));
    assert_eq!(stage.world(0).objects.len(), 2);
}

/// Limits are for scenes from strangers; your own may be as large as you like.
#[test]
fn limits_bind_only_where_they_are_asked_for() {
    use render::{limits::Limits, stage::Stage};
    let big = r#"{ "film": { "width": 16384, "height": 8192, "samples": 20000 }, "camera": { "views": [{ "eye": [0, -1, 1], "target": [0, 0, 0] }] },
        "materials": { "m": { "matte": { "color": 0.5 } } }, "objects": [{ "name": "a", "shape": { "lathe": { "profile": [[0, 0], [1, 1], [0, 2]], "around": 16384 } }, "material": "m" }] }"#;
    let files = spectra::host::Handed::default;
    assert!(Stage::read(big, files()).is_ok());
    let said: Vec<String> = Stage::read_within(big, files(), &Limits::HOSTED)
        .err()
        .unwrap()
        .iter()
        .map(|p| p.path.clone())
        .collect();
    assert_eq!(said, [".film.samples", ".film.width"]);
    // A file of any size on a machine of our own, 32 bits or 64.
    assert!(Limits::OPEN.file > 1 << 31);
}

/// These were caught as panics, which Wasm cannot do: an author read nothing.
#[test]
fn a_lens_says_why_it_cannot() {
    let gauss = FIRST.replace("\"f_number\": 4", "\"f_number\": 4, \"lens\": \"double gauss\"");
    assert!(problems(&gauss).is_empty());
    let p = problems(&gauss.replace("\"f_number\": 4", "\"f_number\": 1.1"));
    assert!(p.len() == 1 && p[0].contains("f/1.1 is wider than this lens opens"), "{p:?}");
    let p = problems(
        &gauss.replace("\"focus\": [-0.05, -0.05, 0.07]", "\"focus\": [0.02, -0.5, 0.18]"),
    );
    assert!(p.len() == 1 && p[0].contains("too near to focus"), "{p:?}");
    // Far enough at both views, and past the subject by a hair in between.
    let i = gauss.find("\"views\"").unwrap();
    let j = i + gauss[i..].find("}]").unwrap() + 2;
    let pass = |lens: &str| {
        format!("{}\"views\": [{{ \"time\": 0, \"eye\": [-1, -0.1, 0.1], \"target\": [0, 0.5, 0.1], \"focus\": [0, 0, 0.1] }}, {{ \"time\": 1, \"eye\": [1, -0.1, 0.1], \"target\": [0, 0.5, 0.1], \"focus\": [0, 0, 0.1] }}]{}", &gauss[..i], &gauss[j..]).replace("double gauss", lens).replace("\"materials\"", "\"clock\": { \"frames\": 24 }, \"materials\"")
    };
    let p = problems(&pass("double gauss"));
    assert!(
        p.len() == 1 && p[0].contains("too near to focus") && p[0].contains("at frame 1"),
        "{p:?}"
    );
}
