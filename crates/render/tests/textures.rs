//! Pictures on surfaces: where they land, how clean they stay, and that light
//! found from either end agrees about them.

use look::paint::{Eye, Lay, Paint, Painted, Picture, Under};
use look::raster::{Codes, Raster};
use look::texture::Texture;
use render::stage::Stage;
use spectra::{host::Handed, *};
use std::sync::Arc;
use trace::{basic::EvenSky, Object, Plane, Settings, World};

fn picture(width: usize, height: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Raster {
    Raster {
        width,
        height,
        codes: Codes::Eight(
            (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .map(|(x, y)| f(x, y))
                .collect(),
        ),
    }
}
/// As a file, by our own writer.
fn png(r: &Raster) -> Vec<u8> {
    let Codes::Eight(c) = &r.codes else { panic!("eight bits") };
    look::image::png(
        &look::sensor::Picture {
            width: r.width,
            height: r.height,
            rgb: c.iter().map(|c| c.map(|c| c as f32 / 255.0)).collect(),
        },
        look::image::Depth::Sixteen,
    )
}
/// Red, green, blue and grey quarters, from the top left.
fn quarters() -> Raster {
    picture(64, 64, |x, y| {
        [[200, 30, 30], [30, 160, 40], [30, 50, 180], [150, 150, 150]][x / 32 + 2 * (y / 32)]
    })
}

fn stage(materials: &str, objects: &str, files: &[(&str, Vec<u8>)]) -> Result<Stage, Vec<String>> {
    let text = format!(
        r#"{{ "camera": {{ "views": [{{ "eye": [0, -4, 1], "target": [0, 0, 0] }}] }}, "sky": {{ "even": {{ "nits": 1000 }} }}, "materials": {{ {materials} }}, "objects": [{objects}] }}"#
    );
    Stage::read(&text, Handed::new(files.iter().map(|f| (f.0.to_string(), f.1.clone()))))
        .map_err(|p| p.iter().map(|p| p.to_string()).collect())
}

/// Which quarter a ray from `from` straight at `at` sees: the strongest colour.
fn seen(world: &World, from: Vec3, at: Vec3, time: f64) -> char {
    let ray = Ray { origin: from, dir: (at - from).normalized(), t_max: f64::INFINITY, time };
    let (hit, object) = world.hit(&ray).expect("something there");
    let [b, g, r] = [450.0, 535.0, 650.0].map(|nm| {
        world.objects[object as usize]
            .material
            .eval(&hit, -ray.dir, hit.ns, &Wavelengths([nm; N_LAMBDA]))
            .0
             .0[0]
    });
    if r > 2.0 * g && r > 2.0 * b {
        'r'
    } else if g > 1.5 * r && g > 1.5 * b {
        'g'
    } else if b > 1.5 * r && b > 1.5 * g {
        'b'
    } else {
        'w'
    }
}

#[test]
fn a_picture_is_upright_and_not_mirrored_on_every_shape() {
    let shapes = [
        // Where to look from for each, and where its picture's middle is. Right and up as seen from there.
        (
            r#"{ "quad": { "corner": [-0.5, 0, 0], "u": [1, 0, 0], "v": [0, 0, 1] } }"#,
            "",
            vec3(0.0, -9.0, 0.5),
            vec3(0.0, 0.0, 0.5),
            vec3(0.2, 0.0, 0.0),
            vec3(0.0, 0.0, 0.2),
        ),
        (
            r#"{ "quad": { "corner": [-0.5, 0, 0], "u": [1, 0, 0], "v": [0, 0, 1] } }"#,
            r#", "size": 1"#,
            vec3(0.0, -9.0, 0.5),
            vec3(0.0, 0.0, 0.5),
            vec3(0.2, 0.0, 0.0),
            vec3(0.0, 0.0, 0.2),
        ),
        (
            r#"{ "plane": {} }"#,
            r#", "size": 1"#,
            vec3(0.0, 0.0, 9.0),
            vec3(0.0, 0.0, 0.0),
            vec3(0.2, 0.0, 0.0),
            vec3(0.0, 0.2, 0.0),
        ),
        (
            r#"{ "disk": { "center": [3, 0, 0], "radius": 1 } }"#,
            r#", "size": 1"#,
            vec3(3.0, 0.0, 9.0),
            vec3(3.0, 0.0, 0.0),
            vec3(0.2, 0.0, 0.0),
            vec3(0.0, 0.2, 0.0),
        ),
        (
            r#"{ "sphere": { "radius": 1 } }"#,
            "",
            vec3(9.0, 0.0, 0.0),
            vec3(1.0, 0.0, 0.0),
            vec3(0.0, 0.3, 0.0),
            vec3(0.0, 0.0, 0.3),
        ),
        (
            r#"{ "lathe": { "profile": [[1, 0], [1, 2]], "smooth": false } }"#,
            "",
            vec3(-9.0, 0.0, 1.0),
            vec3(-1.0, 0.0, 1.0),
            vec3(0.0, -0.3, 0.0),
            vec3(0.0, 0.0, 0.3),
        ),
        (
            r#"{ "box": { "size": [1, 1, 1], "bevel": 0.02 } }"#,
            r#", "size": 1"#,
            vec3(0.0, -9.0, 0.0),
            vec3(0.0, -0.5, 0.0),
            vec3(0.2, 0.0, 0.0),
            vec3(0.0, 0.0, 0.2),
        ),
        (
            r#"{ "box": { "size": [1, 1, 1], "bevel": 0.02 } }"#,
            r#", "size": 1"#,
            vec3(9.0, 0.0, 0.0),
            vec3(0.5, 0.0, 0.0),
            vec3(0.0, 0.2, 0.0),
            vec3(0.0, 0.0, 0.2),
        ),
        (
            r#"{ "box": { "size": [1, 1, 1], "bevel": 0.02 } }"#,
            r#", "size": 1"#,
            vec3(0.0, 9.0, 0.0),
            vec3(0.0, 0.5, 0.0),
            vec3(-0.2, 0.0, 0.0),
            vec3(0.0, 0.0, 0.2),
        ),
        (
            r#"{ "box": { "size": [1, 1, 1], "bevel": 0.02 } }"#,
            r#", "size": 1"#,
            vec3(0.0, 0.0, 9.0),
            vec3(0.0, 0.0, 0.5),
            vec3(0.2, 0.0, 0.0),
            vec3(0.0, 0.2, 0.0),
        ),
        (
            r#"{ "mesh": { "positions": [[0,0,0],[1,0,0],[1,0,1],[0,0,1]], "triangles": [[0,1,2],[0,2,3]], "uvs": [[0,0],[1,0],[1,1],[0,1]] } }"#,
            "",
            vec3(0.5, -9.0, 0.5),
            vec3(0.5, 0.0, 0.5),
            vec3(0.2, 0.0, 0.0),
            vec3(0.0, 0.0, 0.2),
        ),
    ];
    // A globe's middle faces +x; the lathe's seam too, so its middle faces -x.
    for (shape, size, from, middle, right, up) in shapes {
        let s = stage(
            &format!(r#""m": {{ "matte": {{ "color": {{ "image": "q.png"{size} }} }} }}"#),
            &format!(r#"{{ "name": "it", "shape": {shape}, "material": "m" }}"#),
            &[("q.png", png(&quarters()))],
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        let w = s.world(0);
        let got: String = [up - right, up + right, -up - right, right - up]
            .map(|d| seen(&w, from, middle + d, 0.0))
            .iter()
            .collect();
        assert_eq!(got, "rgbw", "{shape} {size}");
    }
}

#[test]
fn a_picture_goes_where_its_object_goes() {
    // A turn of 90 degrees about z and a doubling, both while it slides.
    let place = r#""ease": "linear", "place": [{ "time": 0, "scale": [2, 2, 2] }, { "time": 0.1, "scale": [2, 2, 2], "turns": [{ "axis": [0, 0, 1], "degrees": 90 }], "move_to": [3, 0, 0] }]"#;
    for shape in [r#"{ "box": { "size": [1, 1, 1] } }"#, r#"{ "sphere": { "radius": 0.5 } }"#] {
        let mut s = stage(
            r#""m": { "glossy": { "color": { "image": "q.png", "size": 1 } } }"#,
            &format!(r#"{{ "name": "it", "shape": {shape}, "material": "m", {place} }}"#),
            &[("q.png", png(&quarters()))],
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        s.scene.clock.fps = 5.0;
        let w = s.world(0);
        for t in [0.0, 0.02, 0.05, 0.1] {
            let f = t / 0.1;
            let (sin, cos) = (90f64.to_radians() * f).sin_cos();
            // From straight above, a corner of each quarter near the top's middle.
            let got: String = [(-0.3, 0.3), (0.3, 0.3), (-0.3, -0.3), (0.3, -0.3)]
                .map(|(x, y)| {
                    let p = vec3(3.0 * f + x * cos - y * sin, x * sin + y * cos, 0.0);
                    seen(&w, p + vec3(0.0, 0.0, 9.0), p, t)
                })
                .iter()
                .collect();
            assert_eq!(got, "rgbw", "{shape} at {t} s");
        }
    }
}

struct Look {
    eye: Vec3,
    shift: f64,
    width: f64,
}
impl Camera for Look {
    /// Along a floor, down to the horizon.
    fn ray(&self, film: [f64; 2], _: &Wavelengths, _: &mut Rng) -> Option<(Ray, f64)> {
        let dir = vec3((film[0] - 0.5) * self.width, 1.0, -(0.02 + film[1] * 0.5 * self.width))
            .normalized();
        Some((
            Ray {
                origin: self.eye + vec3(self.shift, 0.0, 0.0),
                dir,
                t_max: f64::INFINITY,
                time: 0.0,
            },
            1.0,
        ))
    }
}

/// A floor of fine, harsh detail that runs off to the horizon, seen by a camera
/// that slides along. Wrong texels show as error, and as flicker from frame to frame.
#[test]
fn detail_stays_clean_far_away_and_in_motion() {
    let mut r = Rng::new(5, 0, 0, 0);
    let dots: Vec<u8> = (0..256 * 256).map(|_| if r.f64() < 0.5 { 25 } else { 235 }).collect();
    let texture = Arc::new(Texture::new(picture(256, 256, |x, y| [dots[y * 256 + x]; 3])));
    let (w, h, samples) = (96, 48, 32);
    let take = |sharp: bool, samples: u32, frame: u32| {
        let camera = Look { eye: vec3(0.0, 0.0, 1.0), shift: 0.013 * frame as f64, width: 0.8 };
        let eye = if sharp {
            Eye::SHARP
        } else {
            Eye { at: camera.eye, pixel: 0.8 / w as f64, samples: samples as f64 }
        };
        let lay = Lay::Flat {
            from: vec3(0.0, 0.0, 0.0),
            corner: false,
            right: vec3(1.0, 0.0, 0.0),
            up: vec3(0.0, 1.0, 0.0),
            size: 1.0,
        };
        let floor = Object {
            shape: Arc::new(Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) }),
            material: Arc::new(Painted {
                paint: Paint {
                    pattern: Arc::new(Picture { texture: texture.clone(), lay }),
                    uv_per_metre: [0.0; 2],
                    eye,
                    own: None,
                },
                under: Under::Matte,
            }),
        };
        let world = World::new(vec![floor], Arc::new(EvenSky(Arc::new(1.0))));
        // One bounce: under an even sky the picture is then the floor's colour.
        let s = Settings {
            width: w,
            height: h,
            samples,
            frame,
            max_depth: 1,
            adaptive: false,
            light_paths: 0.0,
            ..Settings::default()
        };
        trace::render(&world, &camera, &s)
            .frame
            .xyz
            .iter()
            .map(|c| c[1] as f64)
            .collect::<Vec<f64>>()
    };
    let rms = |a: &[f64], b: &[f64]| {
        (a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f64>() / a.len() as f64).sqrt()
    };
    let mean = |a: &[f64]| a.iter().sum::<f64>() / a.len() as f64;
    let less = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a - b).collect::<Vec<f64>>();
    let truth = [0, 1].map(|f| take(true, 4096, f));
    let error = |sharp| {
        let got = [0, 1].map(|f| take(sharp, samples, f));
        (
            rms(&got[0], &truth[0]),
            rms(&less(&got[0], &truth[0]), &less(&got[1], &truth[1])),
            mean(&got[0]) / mean(&truth[0]) - 1.0,
        )
    };
    let (sharp, ours) = (error(true), error(false));
    println!("error, flicker, brightness: every texel {sharp:.5?}, ours {ours:.5?}");
    assert!(ours.0 < 0.3 * sharp.0 && ours.1 < 0.3 * sharp.1 && ours.2.abs() < 2e-3);
}

/// Glass and metal throw light on patterned things, some matte and some coated,
/// and show them. Camera paths alone, with no copies and no gathering, against
/// everything a render uses.
#[test]
fn light_from_either_end_sees_the_same_picture() {
    let grid =
        picture(
            64,
            64,
            |x, y| if (x / 8 + y / 8) % 2 == 0 { [230, 200, 60] } else { [30, 60, 160] },
        );
    let s = |crowd: &str| {
        stage(&format!(r#""floor": {{ "matte": {{ "color": {{ "image": "g.png", "size": 0.8 }} }} }}, "tile": {{ "glossy": {{ "color": {{ "image": "g.png", "size": 0.5 }}, "roughness": 0.2 }} }},
        "glass": {{ "glass": {{ "kind": "silica" }} }}, "gold": {{ "metal": {{ "kind": "gold", "roughness": 0.1 }} }}, "lamp": {{ "light": {{ "light": {{ "nits": 40000 }} }} }}"#),
        &format!(r#"{{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }}, {{ "name": "tile", "shape": {{ "box": {{ "size": [0.8, 0.8, 0.2], "bevel": 0.02 }} }}, "material": "tile", "place": [{{ "move_to": [0.8, 0, 0.1] }}] }}, {crowd}
        {{ "name": "lamp", "shape": {{ "quad": {{ "corner": [-1, -1, 3], "u": [0, 2, 0], "v": [2, 0, 0] }} }}, "material": "lamp" }}"#), &[("g.png", png(&grid))]).unwrap_or_else(|e| panic!("{e:?}"))
    };
    let mut s = s(
        r#"{ "name": "ball", "shape": { "sphere": { "center": [-0.6, 0, 0.45], "radius": 0.4 } }, "material": "glass" }, { "name": "ring", "shape": { "tube": { "points": [[1, 0, 0.5], [0.5, 0.4, 0.5], [0.2, 0, 0.5], [0.5, -0.4, 0.5]], "radius": 0.06, "closed": true } }, "material": "gold" },"#,
    );
    s.scene.film = render::scene::Film {
        width: 48,
        height: 32,
        samples: 4096,
        adaptive: false,
        denoise: false,
        ..Default::default()
    };
    let render = |s: &Stage, light: bool, seed| {
        let set = Settings {
            light_paths: if light { 16.0 } else { 0.0 },
            gather: false,
            seed,
            ..s.settings(0)
        };
        trace::render(&s.world(0), &s.camera(0), &set).frame
    };
    let both: Vec<[Frame; 2]> =
        (0..4).map(|k| [render(&s, true, k), render(&s, false, 100 + k)]).collect();
    let mut worst: f64 = 0.0;
    for c in 0..3 {
        // Eight by eight blocks: caustics are too noisy pixel by pixel from the camera alone.
        for by in 0..4 {
            for bx in 0..6 {
                let sum = |f: &Frame| {
                    (0..64)
                        .map(|i| f.xyz[(by * 8 + i / 8) * 48 + bx * 8 + i % 8][c] as f64)
                        .sum::<f64>()
                };
                let of = |k: usize| {
                    let v: Vec<f64> = both.iter().map(|b| sum(&b[k])).collect();
                    let m = v.iter().sum::<f64>() / 4.0;
                    (m, v.iter().map(|v| (v - m).powi(2)).sum::<f64>() / 12.0)
                };
                let ((x, vx), (y, vy)) = (of(0), of(1));
                // Four pictures each give the spread only roughly, so a floor of 0.3 percent.
                let off = (x - y) / (vx + vy + (0.003 * y).powi(2)).sqrt();
                if off.abs() > worst.abs() {
                    worst = off;
                }
                assert!(off.abs() < 5.0 && (x / y - 1.0).abs() < 0.05, "block {bx},{by}, channel {c}: {x} with light paths, {y} without, {off:.1} standard errors");
            }
        }
    }
    println!("worst block is {worst:.1} standard errors off");
}

#[test]
fn a_picture_that_cannot_be_used_is_named() {
    let quad = r#"{ "name": "it", "shape": { "quad": { "corner": [0,0,0], "u": [1,0,0], "v": [0,1,0] } }, "material": "m" }"#;
    let matte = |image: &str| format!(r#""m": {{ "matte": {{ "color": {image} }} }}"#);
    let say = |material: &str, object: &str, file: Vec<u8>| {
        stage(material, object, &[("wood.png", file)])
            .err()
            .unwrap_or_else(|| panic!("{material} passed"))
            .join("; ")
    };
    let good = png(&quarters());
    let named = matte(r#"{ "image": "wood.png" }"#);
    let mut broken = good.clone();
    let at = broken.len() / 2;
    broken[at] ^= 8;
    for (material, object, file, wants) in [
        (
            matte(r#"{ "image": "oak.png" }"#),
            quad,
            vec![],
            vec!["line 1", "materials.m.matte.color.image", "cannot read oak.png"],
        ),
        (named.clone(), quad, vec![0xFF, 0xD8, 0xFF], vec!["cannot use wood.png", "JPEG"]),
        (named.clone(), quad, vec![], vec!["cannot use wood.png", "empty"]),
        (named.clone(), quad, broken, vec!["cannot use wood.png", "damaged"]),
        (
            named.clone(),
            quad,
            good[..good.len() - 20].to_vec(),
            vec!["cannot use wood.png", "damaged"],
        ),
        (
            named.clone(),
            r#"{ "name": "it", "shape": { "box": { "size": [1,1,1] } }, "material": "m" }"#,
            good.clone(),
            vec!["objects[0].material", "a box has six sides", "size"],
        ),
        (
            matte(r#"{ "image": "wood.png", "size": 0 }"#),
            quad,
            good.clone(),
            vec!["color.size", "more than 0"],
        ),
        (
            matte(r#"{ "image": "wood.png", "sise": 1 }"#),
            quad,
            good.clone(),
            vec!["sise", "did you mean \"size\"?"],
        ),
        (matte(r#"{ "size": 1 }"#), quad, good.clone(), vec!["\"image\" is missing"]),
        (
            r#""m": { "light": { "light": { "color": { "image": "wood.png" }, "nits": 5 } } }"#
                .into(),
            quad,
            good.clone(),
            vec!["light.light.color", "image"],
        ),
    ] {
        let said = say(&material, object, file);
        assert!(wants.iter().all(|w| said.contains(w)), "{material}: {said}");
    }
}

/// A picture of one colour is that colour, lit and seen alike, and white paper
/// in a white room is still not brighter than the room.
#[test]
fn a_plain_picture_is_a_plain_colour() {
    let objects = r#"{ "name": "a", "shape": { "sphere": { "radius": 1 } }, "material": "m" }, { "name": "b", "shape": { "box": { "size": [6, 1, 1] } }, "material": "n", "place": [{ "move_to": [0, 1.5, 0] }] }"#;
    // Against the bare sky through the same lens, which darkens the corners a little.
    let empty = r#"{ "name": "a", "shape": { "sphere": { "center": [0, -90, 0], "radius": 1 } }, "material": "m" }"#;
    let mean = |a: &str, b: &str, code: u8, objects: &str| {
        let mut s = stage(
            &format!(
                r#""m": {{ "matte": {{ "color": {a} }} }}, "n": {{ "glossy": {{ "color": {b} }} }}"#
            ),
            objects,
            &[("p.png", png(&picture(3, 5, |_, _| [code; 3])))],
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        s.scene.film = render::scene::Film {
            width: 40,
            height: 24,
            samples: 256,
            adaptive: false,
            bounces: 200,
            denoise: false,
            ..Default::default()
        };
        let f = trace::render(&s.world(0), &s.camera(0), &s.settings(0)).frame;
        f.xyz.iter().map(|c| c[1] as f64).collect::<Vec<f64>>()
    };
    let image = r#"{ "image": "p.png", "size": 0.3 }"#;
    let linear = look::color::from_srgb(188.0 / 255.0);
    let rgb = format!(r#"{{ "rgb": [{linear}, {linear}, {linear}] }}"#);
    let total = |f: Vec<f64>| f.iter().sum::<f64>();
    let (a, b) = (total(mean(image, image, 188, objects)), total(mean(&rgb, &rgb, 0, objects)));
    assert!((a / b - 1.0).abs() < 1e-3, "{a} from a picture, {b} from rgb");
    let (white, sky) = (mean(image, image, 255, objects), mean(image, image, 255, empty));
    let white = (
        white.iter().sum::<f64>() / sky.iter().sum::<f64>(),
        white.iter().zip(&sky).map(|(a, b)| a / b).fold(0.0, f64::max),
    );
    println!("white in a white room: mean {:.4}, brightest pixel {:.4}", white.0, white.1);
    assert!(white.0 < 1.0005 && white.0 > 0.98 && white.1 < 1.05);
}
