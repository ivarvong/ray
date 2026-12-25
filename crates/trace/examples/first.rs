//! cargo run --release -p trace --example first -- out.ppm [width] [samples]
use spectra::*;
use std::sync::Arc;
use trace::basic::*;
use trace::*;

struct Bump {
    base: f64,
    gain: f64,
    mid: f64,
    width: f64,
}
impl SpectralFn for Bump {
    fn at(&self, nm: f64) -> f64 {
        self.base + self.gain / (1.0 + ((nm - self.mid) / self.width).powi(2))
    }
}
struct Cauchy(f64, f64);
impl SpectralFn for Cauchy {
    fn at(&self, nm: f64) -> f64 {
        self.0 + self.1 / (nm * nm)
    }
}

fn main() {
    let arg: Vec<String> = std::env::args().skip(1).collect();
    let path = arg.first().map_or("first.ppm", |s| s);
    let width = arg.get(1).and_then(|s| s.parse().ok()).unwrap_or(960);
    let samples = arg.get(2).and_then(|s| s.parse().ok()).unwrap_or(256);
    let up = vec3(0.0, 0.0, 1.0);
    let put = |shape: Arc<dyn Shape>, material: Arc<dyn Material>| Object { shape, material };
    let red: Curve = Arc::new(Bump { base: 0.03, gain: 0.75, mid: 690.0, width: 60.0 });
    let ball = |x, y, r| Arc::new(Sphere { center: vec3(x, y, r), radius: r });
    let lamp = Quad::new(vec3(-2.6, 0.2, 3.2), vec3(0.0, 1.2, 0.0), vec3(1.2, 0.0, 0.4))
        .expect("lamp edges");
    let world = World::new(
        vec![
            put(
                Arc::new(Plane { point: vec3(0.0, 0.0, 0.0), normal: up }),
                Arc::new(Matte(Arc::new(0.7))),
            ),
            put(
                ball(-0.75, 0.0, 0.7),
                Arc::new(ClearGlass { ior: Arc::new(Cauchy(1.62, 14_000.0)) }),
            ),
            put(ball(0.85, 0.35, 0.7), Arc::new(Matte(red))),
            put(
                ball(0.25, -0.9, 0.28),
                Arc::new(Matte(Arc::new(Bump { base: 0.05, gain: 0.6, mid: 470.0, width: 40.0 }))),
            ),
            put(Arc::new(lamp), Arc::new(Glow { radiance: Arc::new(18.0), two_sided: false })),
        ],
        Arc::new(EvenSky(Arc::new(0.12))),
    );
    let height = width * 9 / 16;
    let camera = Pinhole::look_at(
        vec3(0.3, -5.2, 1.9),
        vec3(0.05, 0.0, 0.55),
        up,
        28.0,
        width as f64 / height as f64,
    );
    let image =
        render(&world, &camera, &Settings { width, height, samples, ..Settings::default() });
    let s = image.stats;
    eprintln!(
        "{:.1} s, {:.2} million rays/s, {} broken",
        s.seconds,
        s.rays as f64 / s.seconds / 1e6,
        s.broken
    );
    let mut out = format!("P6 {width} {height} 255\n").into_bytes();
    for [x, y, z] in image.frame.xyz {
        // Equal-energy white to sRGB, scaled per row so that white is white.
        let rgb = [
            3.2406 * x - 1.5372 * y - 0.4986 * z,
            -0.9689 * x + 1.8758 * y + 0.0415 * z,
            0.0557 * x - 0.2040 * y + 1.0570 * z,
        ];
        let white = [1.2048, 0.9484, 0.9087];
        for (c, w) in rgb.into_iter().zip(white) {
            let v = (c / w * 0.8).max(0.0);
            let v = v / (1.0 + v * v * 0.25).sqrt();
            let e = if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
            out.push((e.min(1.0) * 255.0 + 0.5) as u8);
        }
    }
    std::fs::write(path, out).expect("write image");
}
