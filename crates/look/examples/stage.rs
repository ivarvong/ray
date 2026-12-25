//! Every material on the same small studio set.
//!   cargo run --release -p look --example stage -- out/look [samples]
use look::color::{reflectance, Blackbody};
use look::image::{write_master, write_png, Depth};
use look::material::{Conductor, Dielectric, Diffuse};
use look::optics::{Index, Metal, Table};
use look::sensor::{Exposure, Grade};
use spectra::*;
use std::sync::Arc;
use trace::basic::{EvenSky, Glow, Pinhole};
use trace::{render, Object, Plane, Quad, Settings, Sphere, World};

/// A blackbody's colour at a chosen luminance, cd/m².
struct Lamp {
    colour: Blackbody,
    scale: f64,
}
impl Lamp {
    fn new(kelvin: f64, nits: f64) -> Arc<Self> {
        let colour = Blackbody { kelvin };
        Arc::new(Self { colour, scale: nits / look::color::integrate(&colour)[1] })
    }
}
impl SpectralFn for Lamp {
    fn at(&self, nm: f64) -> f64 {
        self.colour.at(nm) * self.scale
    }
}

/// Dark and light squares, 4 cm.
struct Checker(Diffuse, Diffuse);
impl Checker {
    fn at(&self, h: &Hit) -> &Diffuse {
        if ((h.p.x / 0.04).floor() + (h.p.y / 0.04).floor()) as i64 % 2 == 0 {
            &self.0
        } else {
            &self.1
        }
    }
}
impl Material for Checker {
    fn sample(&self, h: &Hit, wo: Vec3, l: &Wavelengths, r: &mut Rng) -> Option<Scatter> {
        self.at(h).sample(h, wo, l, r)
    }
    fn eval(&self, h: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        self.at(h).eval(h, wo, wi, l)
    }
}

/// A rectangular softbox centred at `c`, facing `at`.
fn softbox(c: Vec3, at: Vec3, w: f64, h: f64, lamp: Arc<Lamp>) -> Object {
    let n = (at - c).normalized();
    let s = vec3(-n.y, n.x, 0.0).normalized() * w;
    let t = n.cross(s.normalized()) * h;
    Object {
        shape: Arc::new(Quad::new(c - s * 0.5 - t * 0.5, s, t).expect("softbox")),
        material: Arc::new(Glow { radiance: lamp, two_sided: false }),
    }
}

fn studio(balls: Vec<(Vec3, Arc<dyn Material>)>) -> World {
    let up = vec3(0.0, 0.0, 1.0);
    let at = vec3(0.0, 0.0, 0.05);
    let mut o = vec![
        Object {
            shape: Arc::new(Plane { point: vec3(0.0, 0.0, 0.0), normal: up }),
            material: Arc::new(Checker(Diffuse::new(0.03), Diffuse::new(0.35))),
        },
        softbox(vec3(-0.7, -0.5, 0.9), at, 0.7, 0.7, Lamp::new(6500.0, 6000.0)),
        softbox(vec3(0.9, 0.35, 0.4), at, 0.14, 0.7, Lamp::new(4000.0, 12000.0)),
        softbox(vec3(0.0, 1.3, 0.8), at, 1.8, 0.2, Lamp::new(7500.0, 5000.0)),
    ];
    o.extend(balls.into_iter().map(|(center, material)| Object {
        shape: Arc::new(Sphere { center, radius: 0.05 }) as Arc<dyn Shape>,
        material,
    }));
    World::new(o, Arc::new(EvenSky(Lamp::new(6500.0, 60.0))))
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or("out/look".into());
    let samples = args.next().and_then(|s| s.parse().ok()).unwrap_or(256);
    std::fs::create_dir_all(&out)?;
    let bottle = Table::new([
        (360.0, 60.0),
        (480.0, 45.0),
        (530.0, 6.0),
        (580.0, 12.0),
        (640.0, 45.0),
        (830.0, 30.0),
    ]);
    let set: Vec<(&str, Arc<dyn Material>)> = vec![
        ("glass-clear", Arc::new(Dielectric::polished(Index::N_BK7))),
        ("glass-flint", Arc::new(Dielectric::polished(Index::N_SF11))),
        ("glass-frosted", Arc::new(Dielectric::rough(Index::N_BK7, 0.2))),
        ("glass-green", Arc::new(Dielectric::polished(Index::N_BK7).absorbing(bottle))),
        ("gold-polished", Arc::new(Conductor::new(Metal::Gold, 0.0))),
        ("copper-satin", Arc::new(Conductor::new(Metal::Copper, 0.15))),
        ("aluminium-blasted", Arc::new(Conductor::new(Metal::Aluminium, 0.35))),
        ("matte-red", Arc::new(Diffuse::new(reflectance([0.6, 0.06, 0.04])))),
    ];
    let grade = Grade::new(Exposure::new(100.0, 1.0 / 60.0, 5.6));
    let up = vec3(0.0, 0.0, 1.0);
    for (name, m) in &set {
        let world = studio(vec![(vec3(0.0, 0.0, 0.05), m.clone())]);
        let camera = Pinhole::look_at(vec3(0.0, -0.45, 0.14), vec3(0.0, 0.0, 0.045), up, 20.0, 1.0);
        let image = render(
            &world,
            &camera,
            &Settings { width: 360, height: 360, samples, ..Settings::default() },
        );
        write_png(&grade.develop(&image.frame), Depth::Eight, format!("{out}/{name}.png"))?;
    }
    let row = set
        .into_iter()
        .enumerate()
        .map(|(i, (_, m))| {
            (
                vec3(
                    -0.18 + 0.12 * (i % 4) as f64 + if i < 4 { 0.0 } else { 0.06 },
                    if i < 4 { -0.04 } else { 0.10 },
                    0.05,
                ),
                m,
            )
        })
        .collect();
    let camera =
        Pinhole::look_at(vec3(0.0, -0.95, 0.27), vec3(0.02, 0.03, 0.05), up, 19.0, 16.0 / 9.0);
    let image = render(
        &studio(row),
        &camera,
        &Settings { width: 1280, height: 720, samples, ..Settings::default() },
    );
    eprintln!("{:.1} s, {} broken", image.stats.seconds, image.stats.broken);
    write_master(&image.frame, format!("{out}/materials.exr"))?;
    write_png(&grade.develop(&image.frame), Depth::Eight, format!("{out}/materials.png"))
}
