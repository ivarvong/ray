//! Shapes by distance: the surface that comes out is the one that was meant.

use shader::{
    sculpt::{sculpt, Most, Solid},
    Shader,
};
use spectra::Vec3;
use std::collections::HashMap;

const MOST: Most = Most { triangles: 4_000_000, operations: 200_000_000_000 };
fn made(name: &str, detail: Option<f64>) -> Result<Solid, String> {
    let s = Shader::read(
        &std::fs::read(format!("{}/{name}.wasm", env!("CARGO_MANIFEST_DIR"))).unwrap(),
    )
    .unwrap();
    sculpt(&s, &s.row(&[]).unwrap(), detail, MOST)
}
/// Volume and area; closed if every edge is met once each way.
fn measure(s: &Solid) -> (f64, f64, bool) {
    let (mut volume, mut area) = (0.0, 0.0);
    // Points that share a place, as at an edge, are one.
    let mut at: HashMap<[u64; 3], u32> = HashMap::new();
    let one: Vec<u32> = s
        .positions
        .iter()
        .map(|p| {
            let n = at.len() as u32;
            *at.entry(p.to_array().map(f64::to_bits)).or_insert(n)
        })
        .collect();
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    for t in &s.triangles {
        let [a, b, c] = t.map(|i| s.positions[i as usize]);
        volume += a.dot(b.cross(c)) / 6.0;
        area += (b - a).cross(c - a).length() / 2.0;
        for k in 0..3 {
            let (i, j) = (one[t[k] as usize], one[t[(k + 1) % 3] as usize]);
            if i < j {
                *edges.entry((i, j)).or_default() += 1
            } else {
                *edges.entry((j, i)).or_default() -= 1
            }
        }
    }
    (volume, area, edges.values().all(|e| *e == 0))
}

#[test]
fn a_ball_is_a_ball() {
    let s = made("tests/shapes/ball", Some(0.05 / 64.0)).unwrap();
    let (volume, area, closed) = measure(&s);
    let r = 0.05f64;
    let off =
        s.positions.iter().map(|p| (p.length() - r).abs()).fold(0.0, f64::max) / s.made.detail;
    let bent = s
        .positions
        .iter()
        .zip(&s.normals)
        .map(|(p, n)| p.normalized().cross(*n).length())
        .fold(0.0, f64::max);
    println!("{} triangles, {} places, {:.1e} operations, volume {:.5}, area {:.5}, {off:.4} cells off, normals {bent:.4} off", s.triangles.len(), s.made.asks, s.made.operations as f64, volume / (4.0 / 3.0 * std::f64::consts::PI * r.powi(3)), area / (4.0 * std::f64::consts::PI * r * r));
    assert!(closed && off < 0.01 && bent < 0.01);
    assert!(
        (volume / (4.0 / 3.0 * std::f64::consts::PI * r.powi(3)) - 1.0).abs() < 1e-3
            && (area / (4.0 * std::f64::consts::PI * r * r) - 1.0).abs() < 1e-3
    );
}

/// Its edges and corners are sharp though no cell of the grid lines up with
/// them, and its faces are flat and shaded so up to the edge.
#[test]
fn a_block_has_sharp_edges() {
    let s = made("tests/shapes/block", Some(0.0013)).unwrap();
    let (volume, area, closed) = measure(&s);
    println!(
        "{} triangles, volume {:.6}, area {:.6}",
        s.triangles.len(),
        volume / 0.001,
        area / 0.06
    );
    assert!(closed && (volume / 0.001 - 1.0).abs() < 1e-4 && (area / 0.06 - 1.0).abs() < 1e-4);
    for t in &s.triangles {
        let [a, b, c] = t.map(|i| s.positions[i as usize]);
        let flat = (b - a).cross(c - a);
        if flat.length() < 1e-9 {
            continue;
        }
        for i in t {
            assert!(
                s.normals[*i as usize].dot(flat.normalized()) > 0.999,
                "{:?} {:?}",
                s.positions[*i as usize],
                s.normals[*i as usize]
            );
        }
    }
    let corner =
        s.positions.iter().map(|p| (*p - Vec3::from([0.05; 3])).length()).fold(1.0, f64::min);
    assert!(corner < 1e-5, "{corner}");
}

#[test]
fn what_is_wrong_is_named() {
    for (name, says) in [
        ("vague", "`reach` has to give"),
        ("nothing", "no surface within"),
        ("jump", "it jumps"),
        ("trap", "nothing comes out"),
        ("nan", "is no number"),
        ("endless", "ran out of their"),
    ] {
        let t = std::time::Instant::now();
        let e = made(&format!("tests/shapes/{name}"), None)
            .err()
            .unwrap_or_else(|| panic!("{name} was made"));
        println!("{name}, {:.0} ms: {e}", t.elapsed().as_secs_f64() * 1e3);
        assert!(e.contains(says), "{name}: {e}");
    }
    // These come out right, or cut, with a word about it.
    let steep = made("tests/shapes/steep", None).unwrap();
    assert!(
        measure(&steep).2 && steep.made.notes[0].contains("3.0 times as fast"),
        "{:?}",
        steep.made
    );
    let wide = made("tests/shapes/wide", None).unwrap();
    assert!(measure(&wide).2 && wide.made.notes[0].contains("is cut off"), "{:?}", wide.made);
    assert!(made("tests/shapes/ball", Some(1e-9)).unwrap_err().contains("the finest is"));
    assert!(made("tests/shapes/ball", Some(1e-5))
        .unwrap_err()
        .contains("A larger `detail` takes fewer"));
    assert!(made("tests/shapes/ball", Some(0.1)).unwrap_err().contains("at least 4"));
}

#[test]
fn examples_come_out_closed() {
    for name in ["gyroid", "bulb"] {
        let t = std::time::Instant::now();
        let s = made(&format!("shaders/{name}"), None).unwrap();
        let (volume, area, closed) = measure(&s);
        println!(
            "{name}, {:.2} s: {} triangles, {volume:.3e} m³, {area:.3e} m², {:?}",
            t.elapsed().as_secs_f64(),
            s.triangles.len(),
            s.made
        );
        assert!(closed);
    }
}

/// What a stranger may send: a small file cannot take long, or much room.
#[test]
fn greedy_shapes_are_stopped() {
    let hosted = Most { triangles: 400_000, operations: 4_000_000_000 };
    for (name, detail) in [
        ("tests/shapes/hazy", None),
        ("tests/shapes/hazy", Some(2e-6)),
        ("tests/shapes/ball", Some(2e-6)),
        ("tests/shapes/endless", None),
        ("shaders/bulb", None),
        ("shaders/gyroid", Some(1e-4)),
    ] {
        let s = Shader::read_with(
            &std::fs::read(format!("{}/{name}.wasm", env!("CARGO_MANIFEST_DIR"))).unwrap(),
            256,
        )
        .unwrap();
        let t = std::time::Instant::now();
        let e = sculpt(&s, &s.row(&[]).unwrap(), detail, hosted)
            .err()
            .unwrap_or_else(|| panic!("{name} was made"));
        let took = t.elapsed().as_secs_f64();
        println!("{name} {detail:?}, {:.0} ms: {e}", took * 1e3);
        assert!(took < 30.0, "{name} took {took} s");
    }
}
