//! Land in scenes: heights from files, and what is said of mistakes in them.

use render::{limits::Limits, scene, stage::Stage};
use spectra::{host::Handed, vec3, Ray};

fn file(n: usize, f: impl Fn(usize, usize) -> f32) -> Vec<u8> {
    (0..n * n).flat_map(|k| f(k % n, k / n).to_le_bytes()).collect()
}
fn text(ground: &str) -> String {
    format!(
        r#"{{ "film": {{ "width": 32, "height": 18, "samples": 4 }}, "camera": {{ "views": [{{ "eye": [0, -40, 12], "target": [0, 0, 5] }}] }}, "sky": {{ "even": {{ "nits": 100 }} }},
        "materials": {{ "m": {{ "matte": {{ "color": 0.5 }} }} }}, "objects": [{{ "name": "land", "shape": {{ "ground": {{ {ground} }} }}, "material": "m" }}] }}"#
    )
}
const MAPS: &str = r#""low": [-50, -50], "high": [50, 50], "rings": 64, "near": [0, -40, 12], "rough": { "size": 4, "height": 0.1 }, "craters": { "size": 6 },
    "maps": [{ "file": "wide.f32", "across": 33, "corner": [-64, -64], "step": 4 }, { "file": "fine.f32", "across": 41, "corner": [-10, -10], "step": 0.5, "rim": 2 }]"#;
fn files() -> Handed {
    Handed::new([
        ("wide.f32".into(), file(33, |x, y| x as f32 * 0.5 + (y % 2) as f32 * 0.1)),
        ("fine.f32".into(), file(41, |x, _| 13.5 + x as f32 * 0.0625)),
    ])
}
fn said(ground: &str, limits: &Limits) -> Vec<String> {
    Stage::read_within(&text(ground), files(), limits)
        .err()
        .map_or(vec![], |p| p.iter().map(|p| p.to_string()).collect())
}

#[test]
fn land_is_where_its_files_say() {
    let t = text(MAPS);
    let parsed = scene::parse(&t).unwrap();
    assert_eq!(scene::parse(&scene::write(&parsed)).unwrap(), parsed);
    let world = Stage::read(&t, files()).unwrap_or_else(|p| panic!("{p:#?}")).world(0);
    let down = |x: f64, y: f64| {
        world
            .hit(&Ray {
                origin: vec3(x, y, 100.0),
                dir: vec3(0.0, 0.0, -1.0),
                t_max: f64::INFINITY,
                time: 0.0,
            })
            .map(|h| h.0.p.z)
    };
    // Both maps rise by an eighth of a metre each metre; the finer one lies half a metre lower at x = 0 but for its edges.
    let near = |got: Option<f64>, want: f64| {
        assert!((got.unwrap() - want).abs() < 1.2, "{got:?}, want {want}")
    };
    near(down(-40.0, 20.0), 3.0);
    near(down(0.0, 0.0), 14.75);
    assert!(down(51.0, 0.0).is_none());
    // Without detail to the last digit that files have.
    let plain = r#""low": [-9, -9], "high": [9, 9], "maps": [{ "file": "fine.f32", "across": 41, "corner": [-10, -10], "step": 0.5 }]"#;
    let world = Stage::read(&text(plain), files()).unwrap_or_else(|p| panic!("{p:#?}")).world(0);
    let h = world
        .hit(&Ray {
            origin: vec3(3.0, 2.0, 100.0),
            dir: vec3(0.0, 0.0, -1.0),
            t_max: f64::INFINITY,
            time: 0.0,
        })
        .unwrap()
        .0;
    assert!(
        (h.p.z - (13.5 + 26.0 * 0.0625)).abs() < 1e-5 && (h.ng.x / h.ng.z + 0.125).abs() < 1e-4,
        "{h:?}"
    );
}

#[test]
fn mistakes_in_land_are_explained() {
    let open = |g: &str| said(g, &Limits::OPEN);
    let has = |p: Vec<String>, what: &str| {
        assert!(p.len() == 1 && p[0].contains(what), "want {what:?} in {p:#?}")
    };
    has(open(r#""low": [0, 0], "high": [1, 0]"#), "must be beyond low");
    has(
        open(&MAPS.replace("\"across\": 33", "\"across\": 34")),
        "not 4 or more rows of 34 heights",
    );
    has(
        open(&MAPS.replace("[50, 50]", "[70, 50]")),
        "the first map has to cover all of the ground",
    );
    has(open(&MAPS.replace("\"step\": 0.5", "\"step\": 5")), "from coarse to fine");
    has(open(&MAPS.replace("fine.f32", "none.f32")), "cannot read");
    has(open(&MAPS.replace("\"height\": 0.1", "\"height\": -1")), "must be more than 0");
    has(open(&format!("{MAPS}, \"radius\": -3")), "must be more than 0");
    has(
        said(
            &MAPS.replace("\"rings\": 64", "\"rings\": 4096"),
            &Limits { endless: true, ..Limits::HOSTED },
        ),
        "room for",
    );
    has(said(MAPS, &Limits::HOSTED), "any number of steps");
    let mut holes = file(33, |_, _| 0.0);
    holes[4 * 40..4 * 41].copy_from_slice(&f32::NAN.to_le_bytes());
    let p = Stage::read(&text(MAPS), Handed::new([("wide.f32".into(), holes)])).err().unwrap();
    assert!(p[0].message.contains("NaN at height 7 of row 1"), "{p:?}");
}
