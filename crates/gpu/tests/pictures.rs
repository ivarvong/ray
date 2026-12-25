//! Pictures on surfaces, every way they can lie: the same light as `trace`, and
//! the same bits on every device.

use gpu::{
    agree,
    device::{Device, Reference},
    picture::Renderer,
    scene::flatten,
    standin::{StandIn, Way},
    vulkan::Vulkan,
    wasm::{Fused, Wasm},
};
use kernel::Tiny;
use std::path::PathBuf;

/// A folder with two pictures of harsh detail: one of 8 bits and an odd size,
/// one whose colours only 16 bits hold.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gpu-pictures-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let picture =
        |w: usize, h: usize, f: &dyn Fn(usize, usize) -> [f32; 3]| look::sensor::Picture {
            width: w,
            height: h,
            rgb: (0..w * h).map(|i| f(i % w, i / w)).collect(),
        };
    let tiles = picture(37, 50, &|x, y| {
        match (x * 4 / 37 + y * 6 / 50) % 4 {
            0 => [200, 30, 30],
            1 => [30, 160, 40],
            2 => [20 + x as u8, 50, 180],
            _ => [255, 255, 250 - y as u8],
        }
        .map(|c: u8| c as f32 / 255.0)
    });
    let fade = picture(64, 32, &|x, y| {
        [
            x as f32 / 63.0,
            0.5 + 0.3 * (y as f32 * 0.7).sin(),
            if (x / 4 + y / 4) % 2 == 0 { 0.013 } else { 0.8123 },
        ]
    });
    std::fs::write(dir.join("tiles.png"), look::image::png(&tiles, look::image::Depth::Eight))
        .unwrap();
    std::fs::write(dir.join("fade.png"), look::image::png(&fade, look::image::Depth::Sixteen))
        .unwrap();
    for name in ["air.wasm", "lava.wasm", "wood.wasm"] {
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../scenes/shaders/").to_string() + name,
            dir.join(name),
        )
        .unwrap();
    }
    dir
}
/// The same with a ball of lava, a disk of wood under our own varnish and a sky,
/// all from shaders.
fn with_shaders() -> String {
    let swap = |t: String, a: &str, b: &str| {
        assert_eq!(t.matches(a).count(), 1, "{a}");
        t.replace(a, b)
    };
    let t = swap(
        ALL.into(),
        r#"{ "even": { "nits": 500 } }"#,
        r#"{ "shader": { "file": "air.wasm", "with": { "height": 3, "towards": 40 } } }"#,
    );
    let t = swap(
        t,
        r#""plain": { "matte": { "color": 0.4 } }"#,
        r#""plain": { "shader": { "file": "lava.wasm", "with": { "size": 0.1 } } }, "wood": { "glossy": { "color": { "shader": { "file": "wood.wasm", "with": { "ring": 0.05 } } }, "roughness": 0.1 } }"#,
    );
    swap(t, r#""radius": 0.3 } }, "material": "floor""#, r#""radius": 0.3 } }, "material": "wood""#)
}
/// Every lay on some shape, matte and coated, turned, stretched, mirrored and moving.
const ALL: &str = r#"{ "camera": { "focal_mm": 40, "f_number": 16, "views": [{ "eye": [0, -5, 2.4], "target": [0, 0, 0.45] }] }, "sky": { "even": { "nits": 500 } }, "clock": { "fps": 24, "shutter_degrees": 180 },
  "materials": {
    "floor": { "matte": { "color": { "image": "tiles.png", "size": 0.7 } } }, "wall": { "matte": { "color": { "image": "fade.png" } } }, "globe": { "glossy": { "color": { "image": "tiles.png" }, "roughness": 0.2 } },
    "block": { "matte": { "color": { "image": "fade.png", "size": 0.5 } } }, "vase": { "glossy": { "color": { "image": "fade.png" }, "roughness": 0 } }, "plain": { "matte": { "color": 0.4 } },
    "glass": { "glass": { "kind": "silica" } }, "lamp": { "light": { "light": { "nits": 20000 } } } },
  "objects": [
    { "name": "floor", "shape": { "plane": {} }, "material": "floor" },
    { "name": "wall", "shape": { "quad": { "corner": [-1.6, 1, 0], "u": [1.5, 0.4, 0], "v": [0.1, 0, 1.2] } }, "material": "wall" },
    { "name": "globe", "shape": { "sphere": { "radius": 0.4 } }, "material": "globe", "place": [{ "scale": [1.2, 1.2, 1.2], "turns": [{ "axis": [1, 0.3, 0], "degrees": 25 }], "move_to": [0.2, 0.3, 0.5] }] },
    { "name": "block", "shape": { "box": { "size": [0.6, 0.6, 0.6], "bevel": 0.1 } }, "material": "block", "ease": "linear", "place": [{ "time": 0, "scale": [1, 1.5, 0.7], "move_to": [1.25, 0.2, 0.25] }, { "time": 0.5, "scale": [1, 1.5, 0.7], "turns": [{ "axis": [0, 0, 1], "degrees": 90 }], "move_to": [1.6, 0.2, 0.25] }] },
    { "name": "vase", "shape": { "lathe": { "profile": [[0.25, 0], [0.35, 0.3], [0.15, 0.6], [0.25, 0.8]] } }, "material": "vase", "place": [{ "scale": [-1, 1, 1], "move_to": [-0.85, -0.6, 0.01] }] },
    { "name": "tent", "shape": { "mesh": { "positions": [[0,0,0],[0.7,0,0],[0.7,0.5,0.5],[0,0.5,0.5]], "triangles": [[0,1,2],[0,2,3]], "uvs": [[0,0],[1.7,0],[1.7,1.2],[0,1.2]] } }, "material": "wall", "place": [{ "move_to": [0.4, -1.2, 0] }] },
    { "name": "disk", "shape": { "disk": { "center": [-0.1, -1.3, 0.05], "normal": [0, -0.6, 1], "radius": 0.3 } }, "material": "floor" },
    { "name": "bare", "shape": { "sphere": { "center": [-1.5, -0.5, 0.2], "radius": 0.2 } }, "material": "plain" },
    { "name": "ball", "shape": { "sphere": { "center": [0.3, -0.9, 0.7], "radius": 0.15 } }, "material": "glass" },
    { "name": "lamp", "shape": { "quad": { "corner": [-1, -1, 3], "u": [0, 1, 0], "v": [1, 0, 0] } }, "material": "lamp" } ] }"#;

#[test]
fn pictures_match_bit_for_bit() {
    same_bits("bits", ALL);
}
#[test]
fn pictures_and_shaders_match_bit_for_bit() {
    same_bits("shaders", &with_shaders());
}
fn same_bits(name: &str, text: &str) {
    let base = folder(name);
    let flat = flatten(&agree::stage(text, &base, Some((48, 27))).unwrap(), 0, &base).unwrap();
    assert!(flat.needs.pictures && flat.gathers);
    let shot = |d: &dyn Device| {
        let mut r = Renderer::new(d, &flat).unwrap();
        r.follow_light(d, &flat, 1.0).unwrap();
        let s = r.render(3, 16).unwrap();
        (
            s.frame
                .xyz
                .iter()
                .chain(&s.guides.albedo)
                .flatten()
                .map(|v| v.to_bits())
                .collect::<Vec<u32>>(),
            s.rays,
        )
    };
    let want = shot(&Reference(Tiny::Keep));
    let (shot, want) = (&shot, &want);
    // The first two must be there; the rest where they open.
    let open: [&(dyn Fn() -> Result<Box<dyn Device>, String> + Sync); 6] = [
        &|| Ok(Box::new(StandIn::open(Way::Metal)?)),
        &|| Ok(Box::new(StandIn::open(Way::Simd(4))?)),
        &|| Ok(Box::new(StandIn::open(Way::Simd(8))?)),
        &|| Ok(Box::new(StandIn::open(Way::Simd(16))?)),
        &|| Ok(Box::new(Vulkan::open()?)),
        &|| Ok(Box::new(Wasm::open(Fused::Relaxed)?)),
    ];
    std::thread::scope(|s| {
        for (i, open) in open.into_iter().enumerate() {
            s.spawn(move || match open() {
                Ok(d) => {
                    assert!(shot(&*d) == *want, "{}", d.name());
                    println!("{}: the same", d.name());
                }
                Err(e) => assert!(i > 1, "{e}"),
            });
        }
    });
    std::fs::remove_dir_all(base).unwrap();
}

/// Blocks of 4 x 4 pixels, small beside the tiles near by, so a picture that is
/// shifted, turned over or too soft shows.
#[test]
fn pictures_look_as_in_the_64_bit_renderer() {
    let base = folder("light");
    let s = agree::stage(ALL, &base, Some((128, 72))).unwrap();
    let theirs = agree::reference(&s, 256, 8);
    for light in [0.0, 0.5] {
        let ours =
            agree::kernel(&StandIn::open(Way::Simd(8)).unwrap(), &s, &base, 512, 8, light).unwrap();
        for c in agree::verdicts("pictures", &ours, &theirs, 128) {
            println!("{light} {}: {}", c.name, c.note);
            if let proof::report::Verdict::P(p) = c.verdict {
                assert!(p > 1e-4, "{} p={p:.1e}: {}", c.name, c.note);
            }
        }
    }
    std::fs::remove_dir_all(base).unwrap();
}
