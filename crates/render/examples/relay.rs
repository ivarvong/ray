//! One picture by many machines. Each takes the whole frame over and over, with
//! luck of its own, and keeps the sum in a small file; then all sums are added.
//!
//! relay trace SCENE SUM SEED WIDTHxHEIGHT SAMPLES [PASSES]
//! relay join SCENE OUT.png [--raw] [--guides FRAME] [--grain SHARE] SUM...
//!
//! `--grain` keeps that share of the noise, and with it of what noise removal
//! would take for noise: 0 as a rule, up to 1.
use look::image::{write_png, Depth};
use render::{limits::Limits, output, stage::Stage};
use spectra::{Frame, Guides};
use std::path::Path;
use trace::Settings;

type Fault = Box<dyn std::error::Error>;
const MAGIC: &[u8; 8] = b"RELAY01\n";

/// Light in 16 bits: 1,000 steps to each doubling, so within 0.04%.
pub fn pack(v: f32) -> u16 {
    if v <= 0.0 {
        0
    } else {
        (((v.log2() as f64) + 32.0) * 1000.0).round().clamp(1.0, 65535.0) as u16
    }
}
pub fn unpack(v: u16) -> f32 {
    if v == 0 {
        0.0
    } else {
        (v as f64 / 1000.0 - 32.0).exp2() as f32
    }
}

/// Sums weighted by samples; `var` with their squares.
pub struct Sum {
    width: usize,
    height: usize,
    samples: f64,
    xyz: Vec<[f64; 3]>,
    var: Vec<f64>,
}
impl Sum {
    pub fn new(width: usize, height: usize) -> Sum {
        let n = width * height;
        Sum { width, height, samples: 0.0, xyz: vec![[0.0; 3]; n], var: vec![0.0; n] }
    }
    pub fn add(&mut self, f: &Frame) {
        let k = f.samples as f64;
        self.samples += k;
        for (s, v) in self.xyz.iter_mut().zip(&f.xyz) {
            (0..3).for_each(|c| s[c] += k * v[c] as f64);
        }
        for (s, v) in self.var.iter_mut().zip(&f.variance_y) {
            *s += k * k * *v as f64;
        }
    }
    pub fn frame(&self) -> Frame {
        let k = self.samples;
        Frame {
            width: self.width,
            height: self.height,
            xyz: self.xyz.iter().map(|v| v.map(|v| (v / k) as f32)).collect(),
            variance_y: self.var.iter().map(|v| (v / k / k) as f32).collect(),
            samples: k as u32,
        }
    }
}

pub fn save(f: &Frame, to: &Path) -> std::io::Result<()> {
    let mut b = MAGIC.to_vec();
    [f.width as u32, f.height as u32, f.samples].iter().for_each(|v| b.extend(v.to_le_bytes()));
    f.xyz.iter().flatten().chain(&f.variance_y).for_each(|v| b.extend(pack(*v).to_le_bytes()));
    let part = to.with_extension("part");
    std::fs::write(&part, b)?;
    std::fs::rename(part, to)
}
pub fn load(from: &Path) -> Result<Frame, Fault> {
    let b = std::fs::read(from)?;
    let bad = || format!("{} is not a sum, or not whole", from.display());
    if b.len() < 20 || &b[..8] != MAGIC {
        return Err(bad().into());
    }
    let head: Vec<u32> =
        b[8..20].chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let (width, height) = (head[0] as usize, head[1] as usize);
    if b.len() != 20 + 8 * width * height {
        return Err(bad().into());
    }
    let v: Vec<f32> =
        b[20..].chunks_exact(2).map(|c| unpack(u16::from_le_bytes([c[0], c[1]]))).collect();
    let (xyz, var) = v.split_at(3 * width * height);
    let xyz = xyz.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
    Ok(Frame { width, height, xyz, variance_y: var.to_vec(), samples: head[2] })
}

/// Adds sums, but where one or two of them hold many times the light of all the
/// others, that was one lucky path, and they are left out there.
pub fn steady(all: &[Frame], sum: &mut Sum) -> usize {
    let whole: f64 = all.iter().map(|f| f.samples as f64).sum();
    sum.samples = whole;
    let mut odd = 0;
    let mut order: Vec<usize> = (0..all.len()).collect();
    for at in 0..sum.xyz.len() {
        let bright = |k: usize| all[k].xyz[at].iter().sum::<f32>() as f64;
        order.sort_by(|a, b| bright(*a).total_cmp(&bright(*b)));
        let mut keep = order.len();
        for _ in 0..2 {
            let rest = &order[..keep - 1];
            let n: f64 = rest.iter().map(|k| all[*k].samples as f64).sum();
            let mean = rest.iter().map(|k| all[*k].samples as f64 * bright(*k)).sum::<f64>() / n;
            let next = bright(order[keep - 2]);
            let (top, share) = (bright(order[keep - 1]), all[order[keep - 1]].samples as f64);
            // More than its share of samples could bring by chance if light came evenly.
            if top > 12.0 * mean * (whole / share / all.len() as f64).max(1.0) && top > 2.5 * next {
                keep -= 1;
            } else {
                break;
            }
        }
        odd += (keep < order.len()) as usize;
        let kept: f64 = order[..keep].iter().map(|k| all[*k].samples as f64).sum();
        for k in &order[..keep] {
            let (f, n) = (&all[*k], all[*k].samples as f64);
            (0..3).for_each(|c| sum.xyz[at][c] += n * f.xyz[at][c] as f64 * whole / kept);
            sum.var[at] += n * n * f.variance_y[at] as f64 * (whole / kept).powi(2);
        }
    }
    odd
}

fn stage(scene: &str) -> Result<Stage, Fault> {
    let base = Path::new(scene).parent().unwrap_or(Path::new("."));
    let read = Stage::read_from(&std::fs::read_to_string(scene)?, base, &[], &Limits::OPEN);
    Ok(read.map_err(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))?)
}

fn trace_on(a: &[String]) -> Result<(), Fault> {
    let [scene, out, seed, size, samples, rest @ ..] = a else {
        return Err("trace SCENE SUM SEED WIDTHxHEIGHT SAMPLES [PASSES]".into());
    };
    let (w, h) = size.split_once('x').ok_or("a size is WIDTHxHEIGHT")?;
    let (width, height, seed, samples): (usize, usize, u64, u32) =
        (w.parse()?, h.parse()?, seed.parse()?, samples.parse()?);
    let passes: u64 = rest.first().map_or(Ok(u64::MAX), |p| p.parse())?;
    let (stage, out) = (stage(scene)?, Path::new(out));
    let mut world = stage.world(0);
    let camera = stage.camera(0);
    world.learn(&camera);
    let mut sum = Sum::new(width, height);
    // Samples that go where noise was seen would lean the same way in every pass.
    for pass in 0..passes {
        let s = Settings {
            width,
            height,
            samples,
            seed: seed << 24 | pass,
            adaptive: false,
            spread: false,
            ..stage.settings(0)
        };
        let image = trace::render(&world, &camera, &s);
        sum.add(&image.frame);
        save(&sum.frame(), out)?;
        if pass == 0 {
            let _ = output::Shot { frame: image.frame, guides: image.guides }
                .save(&out.with_extension("guides"));
        }
        eprintln!(
            "seed {seed}, pass {}: {} samples, this pass {:.0} s",
            pass + 1,
            sum.samples,
            image.stats.seconds
        );
    }
    Ok(())
}

fn join(mut a: Vec<String>) -> Result<(), Fault> {
    let raw = a.iter().position(|a| a == "--raw").map(|i| a.remove(i)).is_some();
    let grain: f32 = match a.iter().position(|a| a == "--grain") {
        Some(i) if i + 1 < a.len() => {
            a.remove(i);
            a.remove(i).parse()?
        }
        _ => 0.0,
    };
    let guides = match a.iter().position(|a| a == "--guides") {
        Some(i) if i + 1 < a.len() => {
            a.remove(i);
            output::Shot::load(Path::new(&a.remove(i)))?.guides
        }
        _ => Guides::default(),
    };
    let [scene, out, sums @ ..] = &a[..] else {
        return Err("join SCENE OUT.png [--raw] [--guides FRAME] SUM...".into());
    };
    let mut stage = stage(scene)?;
    if raw || guides.depth.is_empty() {
        stage.scene.film.denoise = false;
    }
    let mut all: Vec<Frame> = vec![];
    for f in sums {
        let f = match load(Path::new(f)) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("left out: {e}");
                continue;
            }
        };
        if all.first().is_some_and(|t| (t.width, t.height) != (f.width, f.height)) {
            return Err("the sums are not of one size".into());
        }
        all.push(f);
    }
    let first = all.first().ok_or("needs at least one sum")?;
    let mut sum = Sum::new(first.width, first.height);
    if raw || all.len() < 5 {
        all.iter().for_each(|f| sum.add(f));
    } else {
        eprintln!("{} places had light that one sum alone found", steady(&all, &mut sum));
    }
    let frame = sum.frame();
    let n = frame.samples;
    let shot = output::Shot { frame, guides: Guides { rare: vec![], ..guides } };
    let mut clean = output::finish(&stage, &[&shot], 0, 0);
    if grain > 0.0 && stage.scene.film.denoise {
        stage.scene.film.denoise = false;
        let noisy = output::finish(&stage, &[&shot], 0, 0);
        for (c, n) in clean.xyz.iter_mut().flatten().zip(noisy.xyz.iter().flatten()) {
            *c += grain * (n - *c);
        }
    }
    let picture = stage.grade().develop(&clean);
    if out.ends_with(".f32") {
        std::fs::write(
            out,
            picture.rgb.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>(),
        )?;
    } else {
        write_png(&picture, Depth::Eight, out)?;
    }
    eprintln!("{n} samples in {out}");
    Ok(())
}

fn main() -> Result<(), Fault> {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("trace") => trace_on(&a[1..]),
        Some("join") => {
            a.remove(0);
            join(a)
        }
        _ => Err("relay trace ... or relay join ...".into()),
    }
}
