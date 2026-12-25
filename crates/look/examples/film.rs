//! Everything in this crate on one set: a still through a real lens and a clip
//! with a moving camera, a rolling ball, motion blur, noise removal and grain.
//!   cargo run --release -p look --example film -- still out/look 1600 256
//!   cargo run --release -p look --example film -- clip  out/look 854 32 60
use look::camera::{tripod, Body, Iris, Optics, Rig, Shutter, Viewpoint};
use look::clip::{Clip, Codec};
use look::coat::Coated;
use look::color::{integrate, reflectance, Blackbody};
use look::denoise::{self, denoise, Shot};
use look::film::{Grain, Response};
use look::image::{write_master, write_png, Depth};
use look::lens::{Elements, DOUBLE_GAUSS};
use look::material::{Conductor, Dielectric};
use look::optics::{Index, Metal};
use look::sensor::{Display, Exposure, Grade};
use spectra::*;
use std::path::Path;
use std::sync::Arc;
use trace::basic::{EvenSky, Glow};
use trace::{render, Image, Instance, Object, Plane, Pose, Quad, Quat, Settings, Sphere, World};

const FPS: u32 = 24;
const SECONDS: f64 = 2.5;

/// A blackbody's colour at a chosen luminance, cd/m².
struct Lamp {
    colour: Blackbody,
    scale: f64,
}
impl Lamp {
    fn new(kelvin: f64, nits: f64) -> Arc<Self> {
        let colour = Blackbody { kelvin };
        Arc::new(Self { colour, scale: nits / integrate(&colour)[1] })
    }
}
impl SpectralFn for Lamp {
    fn at(&self, nm: f64) -> f64 {
        self.colour.at(nm) * self.scale
    }
}

fn softbox(c: Vec3, at: Vec3, w: f64, h: f64, lamp: Arc<Lamp>) -> Object {
    let n = (at - c).normalized();
    let s = vec3(-n.y, n.x, 0.0).normalized() * w;
    let t = n.cross(s.normalized()) * h;
    Object {
        shape: Arc::new(Quad::new(c - s * 0.5 - t * 0.5, s, t).expect("softbox")),
        material: Arc::new(Glow { radiance: lamp, two_sided: false }),
    }
}

/// The materials outlive every frame; only what moves is rebuilt.
struct Set {
    table: Arc<dyn Material>,
    balls: Vec<(Vec3, f64, Arc<dyn Material>)>,
    roller: Arc<dyn Material>,
    lights: Vec<Vec3>,
}

impl Set {
    fn new() -> Self {
        let ball = |x: f64, y: f64, r: f64, m: Arc<dyn Material>| (vec3(x, y, r), r, m);
        let lights = (0..14)
            .map(|i| {
                let mut r = Rng::new(12, 0, i, 0);
                vec3(
                    -0.9 + 1.9 * (i as f64 + r.f64()) / 14.0,
                    1.3 + 0.9 * r.f64(),
                    0.03 + 0.22 * r.f64(),
                )
            })
            .collect();
        Self {
            table: Arc::new(Coated::matte(1.5, 0.4, reflectance([0.045, 0.03, 0.024]))),
            balls: vec![
                ball(-0.085, 0.0, 0.05, Arc::new(Dielectric::polished(Index::N_SF11))),
                ball(0.035, 0.055, 0.05, Arc::new(Coated::metal(1.5, 0.0, Metal::Copper, 0.18))),
                ball(0.15, 0.0, 0.05, Arc::new(Dielectric::rough(Index::N_BK7, 0.12))),
                ball(
                    0.045,
                    -0.075,
                    0.022,
                    Arc::new(Coated::matte(1.5, 0.0, reflectance([0.75, 0.05, 0.03]))),
                ),
                ball(-0.02, -0.095, 0.014, Arc::new(Conductor::new(Metal::Silver, 0.0))),
            ],
            roller: Arc::new(Conductor::new(Metal::Gold, 0.08)),
            lights,
        }
    }

    /// The gold ball rolls left to right behind the glass.
    fn world(&self, shutter: (f64, f64)) -> World {
        let up = vec3(0.0, 0.0, 1.0);
        let at = vec3(0.03, 0.0, 0.04);
        let r = 0.028;
        let roll = |t: f64| {
            let x = -0.26 + 0.17 * t;
            (
                t,
                Pose {
                    translate: vec3(x, 0.10, r),
                    rotate: Quat::turn(vec3(0.0, 1.0, 0.0), (x / r).to_degrees()),
                    ..Pose::IDENTITY
                },
            )
        };
        let keys = (0..=(SECONDS * 24.0) as u32 + 2).map(|i| roll(f64::from(i) / 24.0)).collect();
        let ball = Arc::new(Sphere { center: vec3(0.0, 0.0, 0.0), radius: r });
        let mut o = vec![
            Object {
                shape: Arc::new(Plane { point: vec3(0.0, 0.0, 0.0), normal: up }),
                material: self.table.clone(),
            },
            Object {
                shape: Arc::new(Instance::moving(ball, keys, shutter).expect("keys")),
                material: self.roller.clone(),
            },
            softbox(vec3(-0.55, 0.35, 0.75), at, 0.35, 0.35, Lamp::new(5600.0, 9000.0)),
            softbox(vec3(0.75, 0.15, 0.35), at, 0.08, 0.5, Lamp::new(3400.0, 9000.0)),
        ];
        o.extend(self.balls.iter().map(|(center, radius, m)| Object {
            shape: Arc::new(Sphere { center: *center, radius: *radius }),
            material: m.clone(),
        }));
        o.extend(self.lights.iter().map(|&center| Object {
            shape: Arc::new(Sphere { center, radius: 0.008 }),
            material: Arc::new(Glow { radiance: Lamp::new(2700.0, 14000.0), two_sided: false }),
        }));
        World::new(o, Arc::new(EvenSky(Lamp::new(9000.0, 6.0))))
    }
}

fn view(t: f64) -> Viewpoint {
    // A slow arc that eases in and out.
    let s = (t / SECONDS).clamp(0.0, 1.0);
    let a = -0.24 + 0.42 * (s * s * (3.0 - 2.0 * s));
    Viewpoint::look_at(
        vec3(0.62 * a.sin() + 0.03, -0.62 * a.cos(), 0.125),
        vec3(0.03, 0.02, 0.052),
        vec3(0.0, 0.0, 1.0),
    )
}

fn grade(display: Display) -> Grade {
    Grade { white: [0.3380, 0.3480], display, ..Grade::new(exposure()) }
}
fn exposure() -> Exposure {
    Exposure::new(400.0, 1.0 / 48.0, 2.8)
}

fn still(out: &str, width: usize, samples: u32) -> std::io::Result<()> {
    let (set, height) = (Set::new(), width * 9 / 16 / 2 * 2);
    let shutter = Shutter { open: 1.9, duration: 1.0 / 48.0, ramp: 0.1 };
    let v = view(1.9);
    // Measured from the film; the front glass is where `Viewpoint` stands.
    let lens =
        Elements::new(&DOUBLE_GAUSS, 0.05, 2.8, 0.66, Iris::new(9, 0.3, 0.0), 0.0207).unwrap();
    let camera = Body::full_frame(tripod(v), 16.0 / 9.0, shutter, Optics::Elements(Arc::new(lens)));
    let image = render(
        &set.world(camera.shutter()),
        &camera,
        &Settings {
            width,
            height,
            samples,
            seed: 5,
            light_paths: f64::from(samples) * 0.5,
            ..Settings::default()
        },
    );
    eprintln!("{:.0} s, {} broken", image.stats.seconds, image.stats.broken);
    let clean = denoise(
        &[Shot { frame: &image.frame, guides: Some(&image.guides) }],
        0,
        &denoise::Settings::default(),
    );
    let g = grade(Display::Srgb);
    write_master(&image.frame, format!("{out}/film-still.exr"))?;
    write_png(&g.develop(&image.frame), Depth::Sixteen, format!("{out}/film-still-raw.png"))?;
    write_png(&g.develop(&clean), Depth::Sixteen, format!("{out}/film-still.png"))
}

fn clip(out: &str, width: usize, samples: u32, frames: u32) -> std::io::Result<()> {
    let (set, height) = (Set::new(), width * 9 / 16 / 2 * 2);
    let rig: Rig = Arc::new(view);
    let path = |name: &str| format!("{out}/{name}");
    let (mov, mp4, raw) = (path("film.mov"), path("film.mp4"), path("film-raw.mp4"));
    let mut finished = Clip::create(
        width,
        height,
        FPS,
        &[(Codec::ProRes, Path::new(&mov)), (Codec::H264, Path::new(&mp4))],
    )?;
    let mut untouched = Clip::create(width, height, FPS, &[(Codec::H264, Path::new(&raw))])?;
    let g = grade(Display::Rec709);
    // Two frames either side are enough to stop flicker, so hold five.
    let mut held: std::collections::VecDeque<(u32, Image)> = Default::default();
    let mut done = 0;
    for f in 0..frames {
        let shutter = Shutter::angle(f, f64::from(FPS), 180.0);
        let optics =
            Optics::Thin { focal: 0.05, f_stop: 2.8, focus: 0.59, iris: Iris::new(9, 0.3, 0.0) };
        let camera = Body::full_frame(rig.clone(), 16.0 / 9.0, shutter, optics);
        let image = render(
            &set.world(camera.shutter()),
            &camera,
            &Settings {
                width,
                height,
                samples,
                seed: 5,
                frame: f,
                light_paths: 16.0,
                ..Settings::default()
            },
        );
        eprintln!("frame {f}: {:.1} s, {} broken", image.stats.seconds, image.stats.broken);
        untouched.push(&g.develop(&image.frame))?;
        held.push_back((f, image));
        while done < frames && (done + 2 <= f || f + 1 == frames) {
            let shots: Vec<Shot> = held
                .iter()
                .filter(|(k, _)| k.abs_diff(done) <= 2)
                .map(|(_, i)| Shot { frame: &i.frame, guides: Some(&i.guides) })
                .collect();
            let at = held
                .iter()
                .filter(|(k, _)| k.abs_diff(done) <= 2)
                .position(|(k, _)| *k == done)
                .expect("held");
            let clean = denoise(&shots, at, &denoise::Settings::default());
            let film = Grain::FULL_FRAME.expose(
                &clean,
                Response::canon_5d_mark_iv(),
                &exposure(),
                7,
                done,
            );
            finished.push(&g.develop(&film))?;
            done += 1;
            while held.front().is_some_and(|(k, _)| k + 2 < done) {
                held.pop_front();
            }
        }
    }
    finished.finish()?;
    untouched.finish()
}

fn main() -> std::io::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize, d: usize| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let out = a.get(1).map_or("out/look", |s| s);
    std::fs::create_dir_all(out)?;
    match a.first().map(String::as_str) {
        Some("still") => still(out, n(2, 1600), n(3, 512) as u32),
        Some("clip") => clip(out, n(2, 960), n(3, 48) as u32, n(4, 72) as u32),
        _ => {
            eprintln!("say `still` or `clip`");
            Ok(())
        }
    }
}
