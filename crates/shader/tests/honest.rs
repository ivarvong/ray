//! The check for honest light finds what is wrong and leaves alone what is right.

use shader::{honest, params::Value, Shader};

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn found(name: &str, with: &[(&str, f64)]) -> honest::Found {
    let s = Shader::read(&file(name)).unwrap();
    let with: Vec<(String, Value)> =
        with.iter().map(|(n, v)| (n.to_string(), Value::Number(*v))).collect();
    honest::check(&s, &s.row(&with).unwrap())
}

#[test]
fn each_mistake_is_found_and_named() {
    for (name, says) in [
        ("bright", "times the light it gets"),
        ("tinge", "times the light it gets"),
        ("cosine", "times the light it gets"),
        ("oneway", "light one way is not light the other way"),
        ("nan", "gives NaN for value(0)"),
        ("negative", "never below zero"),
        ("endless", "ran out of turns"),
        ("trap", "light is lost in"),
        ("mixed", "when the other three wavelengths change"),
        ("density", "`sample` and `density` disagree"),
        ("slip", "`sample` and `density` disagree"),
        ("hole", "`sample` never finds it"),
    ] {
        let f = found(&format!("tests/wrong/{name}.wasm"), &[]);
        println!("{name}: {}", f.faults.join(" | "));
        assert!(f.faults.first().is_some_and(|m| m.contains(says)), "{name}: {f:#?}");
    }
}

#[test]
fn what_is_right_passes() {
    for r in [0.01, 0.02, 0.05, 0.1, 0.3, 0.6, 1.0] {
        let f = found("tests/wrong/none.wasm", &[("roughness", r)]);
        println!(
            "roughness {r}: gives back {:.3}, noise {:.2}, {} evals",
            f.returns, f.noise, f.evals
        );
        assert!(f.faults.is_empty() && f.returns <= 1.02, "{r}: {f:#?}");
    }
    for (thickness, roughness, film) in
        [(0.0, 0.02, 2.4), (90.0, 0.15, 2.4), (300.0, 0.05, 1.33), (2000.0, 0.8, 3.0)]
    {
        let f = found(
            "shaders/tempered.wasm",
            &[("thickness", thickness), ("roughness", roughness), ("film", film)],
        );
        assert!(f.faults.is_empty(), "{thickness} {roughness} {film}: {f:#?}");
    }
}

#[test]
fn a_panic_is_refused_with_the_way_out() {
    let e = Shader::read(&file("tests/wrong/panic.wasm")).unwrap_err().to_string();
    assert!(e.contains("Rust panic"), "{e}");
}

#[test]
fn skies_and_lamps_are_tried_as_well() {
    for (name, says) in [
        ("units", "comes in the right units"),
        ("nan", "gives NaN for shine("),
        ("negative", "never below zero"),
        ("mixed", "when the other three wavelengths change"),
        ("endless", "ran out of turns"),
        ("trap", "no light comes out of `sky`"),
        ("aimless", "`aim` comes to nothing"),
        ("none", "with a radius of 0"),
        ("lamp-nan", "`glow` gives NaN"),
    ] {
        let t = std::time::Instant::now();
        let f = found(&format!("tests/skies/{name}.wasm"), &[]);
        println!("{name}, {:.0} ms: {}", t.elapsed().as_secs_f64() * 1e3, f.faults.join(" | "));
        assert!(f.faults.first().is_some_and(|m| m.contains(says)), "{name}: {f:#?}");
    }
    // A lamp that is right, and skies that are; what only makes noise is a note.
    let lamp = found("tests/skies/lamp.wasm", &[]);
    assert!(
        lamp.faults.is_empty() && (lamp.nits.unwrap()[0] / 1500.0 - 1.0).abs() < 0.01,
        "{lamp:#?}"
    );
    for (name, note) in [
        ("right", ""),
        ("many", ""),
        ("small", "larger than the `radius`"),
        ("plain", ""),
        ("blind", ""),
    ] {
        let f = found(&format!("tests/skies/{name}.wasm"), &[]);
        println!(
            "{name}: noise {:.3}, plain {:.1}, {:.4e} nits, {:?}",
            f.noise,
            f.plain,
            f.nits.unwrap()[0],
            f.notes
        );
        assert!(
            f.faults.is_empty() && (note.is_empty() || f.notes.iter().any(|n| n.contains(note))),
            "{name}: {f:#?}"
        );
    }
    // Half of 1000 nits, and a sun of 1e9 that is 2.39e-4 sr wide.
    let want = 500.0
        + 1e9 * 2.0 * std::f64::consts::PI * (0.008_727f64.powi(2) / 2.0)
            / (4.0 * std::f64::consts::PI);
    let got = found("tests/skies/right.wasm", &[]).nits.unwrap()[0];
    assert!((got / want - 1.0).abs() < 0.03, "{got} is not {want}");
}

#[test]
fn patterns_are_tried_as_well() {
    for (name, says) in [
        ("nan", "`color` gives NaN"),
        ("mixed", "when the other three wavelengths change"),
        ("trap", "nothing comes out"),
        ("endless", "ran out of turns"),
    ] {
        let t = std::time::Instant::now();
        let f = found(&format!("tests/patterns/{name}.wasm"), &[]);
        println!("{name}, {:.0} ms: {}", t.elapsed().as_secs_f64() * 1e3, f.faults.join(" | "));
        assert!(f.faults.first().is_some_and(|m| m.contains(says)), "{name}: {f:#?}");
    }
    // More than 1 is cut, so it makes no light and is only a note.
    for (name, note) in [("right", false), ("number", false), ("over", true)] {
        let f = found(&format!("tests/patterns/{name}.wasm"), &[]);
        assert!(f.faults.is_empty() && f.notes.is_empty() != note, "{name}: {f:#?}");
    }
    assert!(found("shaders/wood.wasm", &[]).notes.is_empty());
}

#[test]
fn a_file_is_one_kind_of_thing() {
    for (exports, says) in [
        (&["sky", "eval"][..], "more than one of"),
        (&["sky", "color"], "more than one of"),
        (&["aim"], "`aim` belongs to a sky"),
        (&["glow", "sample"], "belong to a material with an `eval`"),
        (&["glow", "aim"], "`aim` belongs"),
        (&["sky"], ""),
        (&["glow"], ""),
        (&["glow", "eval"], ""),
    ] {
        // One function that does nothing, under each name.
        let mut f = b"\0asm\x01\0\0\0\x01\x04\x01\x60\0\0\x03\x02\x01\0".to_vec();
        let body: Vec<u8> = exports
            .iter()
            .flat_map(|e| [&[e.len() as u8][..], e.as_bytes(), &[0, 0]].concat())
            .collect();
        f.extend(
            [&[7, body.len() as u8 + 1, exports.len() as u8][..], &body, &[10, 4, 1, 2, 0, 0x0B]]
                .concat(),
        );
        match Shader::read(&f) {
            Ok(_) => assert!(says.is_empty(), "{exports:?} was read"),
            Err(e) => assert!(!says.is_empty() && e.to_string().contains(says), "{exports:?}: {e}"),
        }
    }
}

/// Ours to find out, not the author's to say; at 0.25 as for built-in metals.
#[test]
fn what_bunches_light_is_found_out() {
    let sharp = |name: &str, with: &[(&str, f64)]| {
        let s = Shader::read(&file(name)).unwrap();
        let with: Vec<(String, Value)> =
            with.iter().map(|(n, v)| (n.to_string(), Value::Number(*v))).collect();
        let row = s.row(&with).unwrap();
        shader::material::Ready::new(std::sync::Arc::new(s), row).unwrap().focuses()
    };
    for (r, want) in [
        (0.02, true),
        (0.1, true),
        (0.2, true),
        (0.23, true),
        (0.28, false),
        (0.4, false),
        (1.0, false),
    ] {
        for name in ["shaders/tempered.wasm", "shaders/metal.wasm"] {
            assert_eq!(sharp(name, &[("roughness", r)]), want, "{name} at {r}");
        }
    }
    for name in
        ["shaders/matte.wasm", "shaders/stone.wasm", "shaders/lava.wasm", "tests/skies/lamp.wasm"]
    {
        assert!(!sharp(name, &[]), "{name}");
    }
}
