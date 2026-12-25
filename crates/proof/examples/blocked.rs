//! Where the engine's two test rays for a pixel's width are blocked by the lens itself.
use spectra::Camera;
fn main() {
    let text = proof::edge::VIEWS[0].1;
    for lens in ["double gauss", "ideal"] {
        for w in [96, 960, 1920, 3840] {
            let mut out = String::new();
            for f in ["2", "2.8", "4", "5.6", "8", "11", "16", "22"] {
                for focal in [40] {
                    let t = text
                        .replacen(
                            "\"camera\": {",
                            &format!("\"camera\": {{ \"lens\": \"{lens}\","),
                            1,
                        )
                        .replace("\"f_number\": 2000", &format!("\"f_number\": {f}"))
                        .replace("\"focal_mm\": 40", &format!("\"focal_mm\": {focal}"));
                    let Ok(s) = render::stage::Stage::read(&t, std::path::Path::new(".")) else {
                        out += &format!("  f/{f} -");
                        continue;
                    };
                    let c = s.camera(0);
                    let ok = |seed: u64| {
                        [1.0, 2.0].iter().all(|x| {
                            c.ray(
                                [0.5 + x / w as f64, 0.5],
                                &spectra::Wavelengths::sample(0.5),
                                &mut spectra::Rng::new(seed, 0, 0, 0),
                            )
                            .is_some()
                        })
                    };
                    let through = (0..1000).filter(|k| ok(*k)).count();
                    out += &format!(
                        "  f/{f} {} ({}%)",
                        if ok(0) { "ok" } else { "BLOCKED" },
                        through / 10
                    );
                }
            }
            println!("{lens} {w} wide:{out}");
        }
    }
}
