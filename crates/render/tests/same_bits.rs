//! The same picture on every machine: nine small ones, against fingerprints kept here. They
//! were made on x86-64 with AVX-512, and hold for AVX2, for ARM, for Apple silicon and for any number of threads.
//! A change that means to change pictures changes them: copy the lines that the test prints.

use ::render::{limits::Limits, output, stage::Stage};
use look::image::{png, Depth};
use std::path::Path;

/// Scene, what is changed in it, and the prints of the light itself and of the finished PNG.
const PRINTS: [(&str, &str, u64, u64); 9] = [
    ("first", "", 0xc4dc1b45106834d1, 0xe1b0b0c387165c53),
    ("first", "reference", 0x12ef2f941d19f0d9, 0x11dd0400e1dd8cdb),
    ("first", "real lens", 0x5823b1536fcec48b, 0xaeb8a22472357955),
    ("gimbal", "", 0xa1eb90d01c15defa, 0x7e7409a48d6b6e4b),
    ("titanium", "", 0x37992baed747902d, 0x90b1d6cfc48c4b33),
    ("night", "", 0xb3ac73c68a05b06c, 0xf5e45d0ace75382f),
    ("core", "", 0x7fe595fe8a109cfd, 0xa82a5c33b18fbd5e),
    ("library", "", 0xc2b19a9c7a5f5d3f, 0x86fb78df86c7ab90),
    ("smudge", "", 0xa7ce94d2829f405d, 0xce5e3d4735530d68),
];

fn print(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes.fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

#[test]
fn same_bits_on_every_machine() {
    let scenes = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scenes"));
    let mut wrong = 0;
    for (name, change, light, picture) in PRINTS {
        let mut text = std::fs::read_to_string(scenes.join(format!("{name}.json"))).unwrap();
        if change == "real lens" {
            text = text.replacen("\"focal_mm\"", "\"lens\": \"double gauss\", \"focal_mm\"", 1);
        }
        let mut stage = Stage::read_within(&text, scenes, &Limits::OPEN)
            .unwrap_or_else(|p| panic!("{name}: {}", p[0]));
        let film = &mut stage.scene.film;
        (film.width, film.height, film.samples) = (96, 54, 8);
        let mut settings = stage.settings(0);
        if change == "reference" {
            (settings.tracer, settings.gather, settings.spread, settings.adaptive) =
                (None, false, false, false);
        }
        let image = trace::render(&stage.world(0), &stage.camera(0), &settings);
        let shot = output::Shot { frame: image.frame, guides: image.guides };
        let raw = print(shot.frame.xyz.iter().flatten().flat_map(|v| v.to_bits().to_le_bytes()));
        let done = print(
            png(&stage.grade().develop(&output::finish(&stage, &[&shot], 0, 0)), Depth::Eight)
                .into_iter(),
        );
        println!(
            "    ({name:?}, {change:?}, {raw:#018x}, {done:#018x}),{}",
            if (raw, done) == (light, picture) { "" } else { " // not as before" }
        );
        wrong += ((raw, done) != (light, picture)) as u32;
    }
    assert!(wrong == 0, "{wrong} of {} pictures are not the ones kept here; if you did not mean to change pictures, please open an issue with the lines above and your machine", PRINTS.len());
}
