//! The snow of the front page picture. That scene sets four of the snow's settings back to
//! what they were when it was made, and its picture has to come out the same for good.

use render::{limits::Limits, stage::Stage};
use spectra::host::Handed;

fn text(snow: &str) -> String {
    format!(
        r#"{{ "film": {{ "width": 48, "height": 27, "samples": 8, "bounces": 12, "light_paths": 0 }},
        "camera": {{ "focal_mm": 42, "f_number": 11, "views": [{{ "eye": [3, -29, 2.6], "target": [1, 0, 0.6], "focus": [0, 0, 1] }}] }},
        "sky": {{ "even": {{ "nits": 40 }} }},
        "materials": {{ "snow": {{ "snow": {{ {snow} }} }}, "bulb": {{ "light": {{ "light": {{ "color": {{ "blackbody": 2700 }}, "nits": 900000 }} }} }}, "sun": {{ "light": {{ "light": {{ "color": {{ "blackbody": 5778 }}, "nits": 160000000 }} }} }} }},
        "objects": [
            {{ "name": "ground", "shape": {{ "quad": {{ "corner": [-300, -40, 0], "u": [600, 0, 0], "v": [0, 400, 0] }} }}, "material": "snow" }},
            {{ "name": "heap", "shape": {{ "sphere": {{ "center": [1, -6, -0.4], "radius": 2 }} }}, "material": "snow" }},
            {{ "name": "bulb", "shape": {{ "sphere": {{ "center": [-3, -10, 0.6], "radius": 0.03 }} }}, "material": "bulb" }},
            {{ "name": "sun", "shape": {{ "sphere": {{ "center": [-3000, 800, 500], "radius": 14.7 }} }}, "material": "sun" }} ] }}"#
    )
}
/// All bits of the picture in one number (FNV-1a).
fn sum(snow: &str) -> u64 {
    let stage = Stage::read_within(&text(snow), Handed::default(), &Limits::OPEN)
        .unwrap_or_else(|p| panic!("{p:#?}"));
    let f = trace::render(&stage.world(0), &stage.camera(0), &stage.settings(0)).frame;
    f.xyz
        .iter()
        .flatten()
        .flat_map(|v| v.to_bits().to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

#[test]
fn the_front_page_keeps_its_snow() {
    // Both numbers come from the build whose snow that picture was made with, which had none of the four.
    let as_then = r#""crumbs": 0, "clumps": 0, "pellets": 1, "flash_color": 1.0"#;
    assert_eq!(
        [sum(as_then), sum(&format!(r#""crystals": 0.2, {as_then}"#))],
        [0xc9ad_8bd8_a08d_fbc4, 0x6e33_71b5_94eb_96b1]
    );
    // And the view would notice: snow as it is now looks another way.
    assert_ne!(sum(""), 0xc9ad_8bd8_a08d_fbc4);
}
