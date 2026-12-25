//! Pictures from the kernel, a slice of samples at a time, so that no single
//! run holds a GPU long enough for the system to stop it.

use crate::device::{Compiled, Device};
use crate::near::Near;
use crate::scene::Flat;
use crate::shade::{
    arg, cam, film, kernel_with, land_kernel_with, landed, light::splat, light_kernel_with, task,
    Needs,
};
use kernel::Program;
use spectra::{Frame, Guides};
use trace::{exact::Histogram, near::Plan, render::Budget};

pub struct Shot {
    pub frame: Frame,
    pub guides: Guides,
    pub rays: u64,
    /** from the camera */
    pub paths: u64,
    pub broken: u64,
    /** samples in which a shader lost light, and which it was, by its number in `Flat::shaders` */
    pub lost: Vec<u64>,
    /** seconds the device worked */
    pub seconds: f64,
}

pub struct Renderer {
    k: Box<dyn Compiled>,
    program: Program,
    light: Option<Light>,
    land: Option<Land>,
    /** as `Shot::lost`, so far */
    lost: Vec<u64>,
    args: Vec<u32>,
    camera: Vec<u32>,
    width: u32,
    height: u32,
}
/// Samples of a pixel that are added up in 32 bits.
const PIECE: u32 = 16;
/// A pixel part way through: its film in 64 bits, and samples taken.
#[derive(Clone, Copy, Default)]
struct Sum {
    of: [f64; film::STRIDE as usize],
    taken: u32,
}
impl Sum {
    /// As `trace::Pixel::scouted`: brightness, and the mean variance of the
    /// three channels' means over the rays that a sample takes.
    fn scouted(&self) -> [f32; 2] {
        let (s, n) = (&self.of, self.of[film::KEPT as usize]);
        if n < 2.0 {
            return [0.0, f32::INFINITY];
        }
        let squares = (s[3] + s[film::COLOR2 as usize]) / n
            - s[..3].iter().map(|v| (v / n).powi(2)).sum::<f64>();
        let cost = (s[film::RAYS as usize] / self.taken as f64).max(1.0);
        [(s[1] / n) as f32, (squares / (n - 1.0) / 3.0 / cost).max(0.0) as f32]
    }
}
/// The kernel that follows light from the lamps.
struct Light {
    k: Box<dyn Compiled>,
    program: Program,
    /** paths for each camera path */
    rate: f32,
}
/// The one that follows it to where it lands.
struct Land {
    k: Box<dyn Compiled>,
    program: Program,
}

fn fill(k: &mut dyn Compiled, p: &Program, flat: &Flat) -> Result<(), String> {
    for (i, b) in p.buffers.iter().enumerate() {
        if let Some(w) = flat.buffers.get(b.name.as_str()) {
            k.load(i, w)?;
        }
    }
    Ok(())
}
fn at(p: &Program, name: &str) -> usize {
    p.buffer(name).expect("the kernel names its buffers")
}

impl Renderer {
    pub fn new(d: &dyn Device, flat: &Flat) -> Result<Renderer, String> {
        let program = kernel_with(Needs { gather: flat.gathers, ..flat.needs }, &flat.shaders);
        let k = d.compile(&program)?;
        Self::with(program, k, flat)
    }
    pub fn with(
        program: Program,
        mut k: Box<dyn Compiled>,
        flat: &Flat,
    ) -> Result<Renderer, String> {
        fill(&mut *k, &program, flat)?;
        Ok(Renderer {
            k,
            program,
            light: None,
            land: None,
            lost: vec![0; flat.shaders.len()],
            args: flat.buffers["args"].clone(),
            camera: flat.buffers["camera"].clone(),
            width: flat.width,
            height: flat.height,
        })
    }
    /// Adds light paths, `rate` for each camera path, if the scene has
    /// anything polished for them. Says whether it does.
    pub fn follow_light(&mut self, d: &dyn Device, flat: &Flat, rate: f32) -> Result<bool, String> {
        if rate <= 0.0
            || !flat.follows
            || self.args[arg::CASTERS as usize] == 0
            || self.args[arg::LIGHTS as usize] == 0
        {
            return Ok(false);
        }
        let program = light_kernel_with(flat.needs, &flat.shaders);
        let mut k = d.compile(&program)?;
        fill(&mut *k, &program, flat)?;
        k.load(at(&program, "camera"), &self.camera)?;
        self.args[arg::RATE as usize] = rate.to_bits();
        self.light = Some(Light { k, program, rate });
        if self.program.buffer("near").is_some() {
            let program = land_kernel_with(Needs { gather: true, ..flat.needs }, &flat.shaders);
            let mut k = d.compile(&program)?;
            fill(&mut *k, &program, flat)?;
            self.land = Some(Land { k, program });
        }
        Ok(true)
    }

    /// How light is kept where it lands, if it is: as `trace` does.
    fn plan(&self, samples: u32) -> Option<Plan> {
        let rate = self.land.is_some().then(|| self.light.as_ref().map(|l| l.rate))??;
        Some(Plan::of(&trace::Settings {
            width: self.width as usize,
            height: self.height as usize,
            samples,
            light_paths: rate as f64 * samples as f64,
            ..trace::Settings::default()
        }))
    }
    /// Follows light of one of the rounds until it lands and lays it out for the
    /// paths of that round. Returns rays and seconds.
    fn land(
        &mut self,
        seed: u32,
        round: u32,
        plan: &Plan,
        samples: u32,
    ) -> Result<(u64, f64), String> {
        let (l, rate) = (
            self.land.as_mut().ok_or("no light is kept")?,
            self.light.as_ref().map_or(0.0, |l| l.rate as f64),
        );
        let reach = (plan.reach * crate::scene::pixel(&self.camera, self.width)) as f32;
        let going = Near::going(plan, rate, samples);
        for (k, v) in
            [(arg::SEED, seed), (arg::REACH, reach.to_bits()), (arg::GOING, going.to_bits())]
        {
            self.args[k as usize] = v;
        }
        let (args, out) = (at(&l.program, "args"), at(&l.program, "landed"));
        let (mut kept, mut rays, mut seconds) = (vec![], 0, 0.0);
        const RUN: u64 = 1 << 19;
        for from in (0..plan.paths).step_by(RUN as usize) {
            let n = RUN.min(plan.paths - from) as u32;
            self.args[arg::PATH as usize] = (round as u64 * plan.paths + from) as u32;
            l.k.load(args, &self.args)?;
            l.k.load(out, &vec![0; (n * landed::STRIDE) as usize])?;
            seconds += l.k.run(n)?;
            let start = std::time::Instant::now();
            for r in l.k.read(out).chunks_exact(landed::STRIDE as usize) {
                rays += r[landed::RAYS as usize] as u64;
                if r[landed::OBJECT as usize] != 0 {
                    kept.extend_from_slice(r);
                }
            }
            seconds += start.elapsed().as_secs_f64();
        }
        let start = std::time::Instant::now();
        let near = Near::new(&kept, plan.paths, reach);
        for (k, v) in near.args {
            self.args[k as usize] = v;
        }
        for (name, words) in
            [("near", &near.near), ("close", &near.close), ("starts", &near.starts)]
        {
            self.k.load(at(&self.program, name), words)?;
        }
        Ok((rays, seconds + start.elapsed().as_secs_f64()))
    }

    /// Half width of the pixel filter; 0.5 is a box.
    pub fn filter(&mut self, half: f32) -> Result<(), String> {
        self.camera[cam::FILTER as usize] = half.to_bits();
        if let Some(l) = &mut self.light {
            l.k.load(at(&l.program, "camera"), &self.camera)?;
        }
        self.k.load(at(&self.program, "camera"), &self.camera)
    }

    /// Runs tasks: a pixel, its first sample and how many. Returns the raw words
    /// of the film, `film::STRIDE` for each.
    pub fn work(
        &mut self,
        seed: u32,
        tasks: &[[u32; task::STRIDE as usize]],
    ) -> Result<(Vec<u32>, f64), String> {
        self.args[arg::SEED as usize] = seed;
        let (args, list, out) =
            (at(&self.program, "args"), at(&self.program, "tasks"), at(&self.program, "film"));
        self.k.load(args, &self.args)?;
        self.k.load(list, tasks.as_flattened())?;
        self.k.load(out, &vec![0; tasks.len() * film::STRIDE as usize])?;
        let seconds = self.k.run(tasks.len() as u32)?;
        Ok((self.k.read(out), seconds))
    }
    /// The same samples of every pixel.
    pub fn slice(
        &mut self,
        seed: u32,
        first: u32,
        samples: u32,
    ) -> Result<(Vec<u32>, f64), String> {
        let tasks: Vec<_> = (0..self.width * self.height).map(|i| [i, first, samples]).collect();
        self.work(seed, &tasks)
    }

    /// Light paths `from`..`from + n` as raw records.
    pub fn sparks(&mut self, seed: u32, from: u32, n: u32) -> Result<(Vec<u32>, f64), String> {
        let l = self.light.as_mut().ok_or("no light paths were asked for")?;
        for (k, v) in [(arg::SEED, seed), (arg::PATH, from)] {
            self.args[k as usize] = v;
        }
        let (args, out) = (at(&l.program, "args"), at(&l.program, "splats"));
        l.k.load(args, &self.args)?;
        l.k.load(out, &vec![0; (n * splat::STRIDE) as usize])?;
        let seconds = l.k.run(n)?;
        Ok((l.k.read(out), seconds))
    }

    /// Adds what light paths bring to the picture. Returns rays and seconds.
    fn add_light(
        &mut self,
        seed: u32,
        samples: u32,
        frame: &mut Frame,
    ) -> Result<(u64, f64), String> {
        let Some(rate) = self.light.as_ref().map(|l| l.rate) else { return Ok((0, 0.0)) };
        let (w, h, half) = (
            self.width as usize,
            self.height as usize,
            f32::from_bits(self.camera[cam::FILTER as usize]),
        );
        let paths = ((w * h) as f64 * samples as f64 * rate as f64).ceil() as u32;
        let mut sum = vec![[0f64; 4]; w * h];
        let (mut rays, mut seconds) = (0, 0.0);
        const RUN: u32 = 1 << 20;
        for from in (0..paths).step_by(RUN as usize) {
            let (words, t) = self.sparks(seed, from, RUN.min(paths - from))?;
            let start = std::time::Instant::now();
            for r in words.chunks_exact(splat::STRIDE as usize) {
                let v = |k: u32| f32::from_bits(r[k as usize]);
                rays += v(splat::RAYS) as u64;
                let c =
                    [v(splat::VALUE), v(splat::VALUE + 1), v(splat::VALUE + 2)].map(|c| c as f64);
                if !(c[0] + c[1] + c[2] > 0.0) {
                    continue;
                }
                spread(v(splat::X), w, half, |i, a| {
                    spread(v(splat::Y), h, half, |j, b| {
                        let (p, k) = (&mut sum[j * w + i], (a * b) as f64);
                        for (p, c) in p.iter_mut().zip(c) {
                            *p += c * k;
                        }
                        p[3] += (c[1] * k).powi(2);
                    })
                });
            }
            seconds += t + start.elapsed().as_secs_f64();
        }
        let k = (w * h) as f64 / paths as f64;
        for (i, p) in sum.iter().enumerate() {
            for (f, p) in frame.xyz[i].iter_mut().zip(p) {
                *f += (p * k) as f32;
            }
            // Rare independent arrivals: their squares add up to the variance.
            frame.variance_y[i] += (p[3] * k * k) as f32;
        }
        Ok((rays, seconds))
    }

    /// Takes every pixel from where it is to its goal, in pieces of `PIECE`
    /// samples that always start at the same places, so that 32-bit sums round
    /// the same way however fast the machine is. Only how many pieces go into
    /// one run is up to the clock.
    fn advance(
        &mut self,
        seed: u32,
        film: &mut [Sum],
        goal: impl Fn(usize) -> u32,
    ) -> Result<f64, String> {
        let (mut most, mut seconds) = (1 << 14, 0.0);
        let (mut from, mut tasks) = (0, vec![]);
        loop {
            tasks.clear();
            while tasks.len() < most && from < film.len() {
                let (taken, end) = (film[from].taken, goal(from));
                if taken < end {
                    tasks.push([from as u32, taken, (PIECE - taken % PIECE).min(end - taken)]);
                }
                from += 1;
            }
            if tasks.is_empty() {
                if film.iter().enumerate().all(|(i, s)| s.taken >= goal(i)) {
                    return Ok(seconds);
                }
                from = 0;
                continue;
            }
            let (words, t) = self.work(seed, &tasks)?;
            for ([i, _, n], w) in tasks.iter().zip(words.chunks_exact(film::STRIDE as usize)) {
                let s = &mut film[*i as usize];
                for (s, w) in s.of.iter_mut().zip(w) {
                    *s += f32::from_bits(*w) as f64;
                }
                s.taken += n;
                if let Some(l) = self
                    .lost
                    .get_mut((f32::from_bits(w[film::WHO as usize]) as usize).wrapping_sub(1))
                {
                    *l += f32::from_bits(w[film::LOST as usize]) as u64;
                }
            }
            seconds += t;
            // About a third of a second at a time.
            most = ((tasks.len() as f64 * 0.3 / t.max(1e-6)) as usize)
                .clamp(1 << 10, (most * 4).min(1 << 20));
        }
    }

    /// The same number of samples everywhere.
    pub fn render(&mut self, seed: u32, samples: u32) -> Result<Shot, String> {
        self.shoot(seed, samples, false)
    }
    /// `samples` a pixel on average, more of them where the noise shows: a
    /// quarter to look, the rest by `share`.
    pub fn adapt(&mut self, seed: u32, samples: u32) -> Result<Shot, String> {
        self.shoot(seed, samples, samples >= 2 * PIECE)
    }

    fn shoot(&mut self, seed: u32, samples: u32, adaptive: bool) -> Result<Shot, String> {
        let (w, h) = (self.width as usize, self.height as usize);
        let mut sum = vec![Sum::default(); w * h];
        self.lost.fill(0);
        let scout = if adaptive { (samples / 4).next_multiple_of(PIECE) } else { samples };
        let plan = self.plan(samples);
        let rounds = plan.map_or(1, |p| p.rounds);
        // The rounds that are the first look's alone, as in `trace::Settings::looks`.
        let looks = if adaptive && rounds > 1 { (rounds / 4).max(1) } else { 0 };
        let part = |n: u32, k: u32, of: u32| (n as u64 * k as u64 / of as u64) as u32;
        let (mut landing, mut seconds, mut extra) = (0, 0.0, vec![]);
        for round in 0..rounds {
            // Only one round's landed light is ever kept.
            if let Some(plan) = &plan {
                let (rays, t) = self.land(seed, round, plan, samples)?;
                landing += rays;
                seconds += t;
            }
            if !adaptive {
                seconds += self.advance(seed, &mut sum, |_| part(samples, round + 1, rounds))?;
                continue;
            }
            if round < looks.max(1) {
                seconds +=
                    self.advance(seed, &mut sum, |_| part(scout, round + 1, looks.max(1)))?;
            }
            if round + 1 == looks.max(1) {
                let start = std::time::Instant::now();
                let seen: Vec<[f32; 2]> = sum.iter().map(Sum::scouted).collect();
                extra = share(&seen, w, h, scout, samples - scout);
                seconds += start.elapsed().as_secs_f64();
            }
            if round >= looks {
                seconds += self.advance(seed, &mut sum, |i| {
                    scout + part(extra[i], round + 1 - looks, rounds - looks)
                })?;
            }
        }
        let taken: u64 = sum.iter().map(|s| s.taken as u64).sum();
        let sum: Vec<[f64; film::STRIDE as usize]> = sum.into_iter().map(|s| s.of).collect();
        let mean = |s: &[f64; film::STRIDE as usize], at: u32, by: f64| -> [f32; 3] {
            std::array::from_fn(|k| (s[at as usize + k] / by) as f32)
        };
        let kept = |s: &[f64; film::STRIDE as usize]| s[film::KEPT as usize].max(1.0);
        let mut frame = Frame {
            width: self.width as usize,
            height: self.height as usize,
            samples,
            xyz: sum.iter().map(|s| mean(s, 0, kept(s))).collect(),
            variance_y: sum
                .iter()
                .map(|s| {
                    let n = kept(s);
                    if n < 2.0 {
                        return f32::INFINITY;
                    }
                    (((s[3] / n - (s[1] / n).powi(2)) / (n - 1.0)).max(0.0)) as f32
                })
                .collect(),
        };
        let (more, longer) = self.add_light(seed, samples, &mut frame)?;
        Ok(Shot {
            frame,
            guides: Guides {
                rare: vec![],
                albedo: sum.iter().map(|s| mean(s, film::ALBEDO, kept(s))).collect(),
                normal: sum
                    .iter()
                    .map(|s| {
                        let v = mean(s, film::NORMAL, 1.0);
                        let l = v.iter().map(|c| c * c).sum::<f32>().sqrt();
                        v.map(|c| if l > 0.0 { c / l } else { 0.0 })
                    })
                    .collect(),
                depth: sum
                    .iter()
                    .map(|s| (s[film::DEPTH as usize] / s[film::SURFACES as usize].max(1.0)) as f32)
                    .collect(),
            },
            rays: sum.iter().map(|s| s[film::RAYS as usize] as u64).sum::<u64>() + more + landing,
            broken: taken - sum.iter().map(|s| s[film::KEPT as usize] as u64).sum::<u64>(),
            paths: taken,
            lost: self.lost.clone(),
            seconds: seconds + longer,
        })
    }
}

/// Splits `mean` more samples a pixel by what a first look of `scout` showed.
/// For the least noise in the whole picture in a given time, a pixel should get
/// samples by its noise (not its variance) over the root of what a sample
/// costs (Neyman 1934). `trace::render::Budget` works that out from pixels a
/// little way off alone: were a pixel's own luck to set its share, be it by its
/// noise or by its cost, pictures would come out too dark.
/// Totals are whole pieces, as those are spread best.
fn share(seen: &[[f32; 2]], w: usize, h: usize, scout: u32, mean: u32) -> Vec<u32> {
    let mut brightness = Histogram::default();
    seen.iter().for_each(|p| brightness.add(p[0]));
    let budget = Budget::new(mean, &brightness);
    let wants = spectra::host::map(w * h, |i| {
        budget.need(i % w, i / w, |x, y| (x < w && y < h).then(|| seen[y * w + x]))
    });
    let mut spread = Histogram::default();
    wants.iter().for_each(|&n| spread.add(n));
    let more = |want: f64, scale: f64| {
        let all = scout as f64 + (want * scale).min(16.0 * mean as f64);
        ((all / PIECE as f64).round() as u32 * PIECE).max(scout) - scout
    };
    let bands: Vec<(f64, u64)> = spread.bands().collect();
    let spent = |scale: f64| {
        bands.iter().map(|(want, k)| more(*want, scale) as f64 * *k as f64).sum::<f64>()
            / (w * h) as f64
    };
    let (mut lo, mut hi) = (0.0f64, 1e-6);
    while spent(hi) < mean as f64 && hi < 1e30 {
        hi *= 2.0;
    }
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if spent(mid) < mean as f64 {
            lo = mid
        } else {
            hi = mid
        }
    }
    wants.iter().map(|&n| more(n as f64, hi)).collect()
}

/// Pixels whose filter covers `x`, with their weights.
fn spread(x: f32, size: usize, half: f32, mut f: impl FnMut(usize, f32)) {
    if half <= 0.5 {
        if x >= 0.0 && x < size as f32 {
            f(x as usize, 1.0);
        }
        return;
    }
    let (a, b) =
        ((x - half - 0.5).ceil().max(0.0), (x + half - 0.5).floor().min(size as f32 - 1.0));
    if a > b {
        return;
    }
    for i in a as usize..=b as usize {
        let w = (1.0 - (x - i as f32 - 0.5).abs() / half).max(0.0) / half;
        if w > 0.0 {
            f(i, w);
        }
    }
}
