//! Light that a lamp sends through glass or off metal onto a surface the camera
//! sees. Camera paths find it only by luck, so it is traced from the lamp and
//! joined to the lens. On matte surfaces camera paths leave out exactly these
//! routes; on glossy ones each side brings the share `split` gives it. Either
//! way the two add up without bias.

use crate::{
    exact::Exact,
    render::{Crop, Settings},
    split::{share, Split},
    watch::{self, Watch},
    work,
    world::{leave, LightPath, World},
};
use spectra::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Light that one path brought to the film: where, in pixels from the top left
/// of the picture, and how much.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrival {
    pub at: [f32; 2],
    pub value: [f32; 3],
}

/// Paths are numbered, and traced this many at a time.
pub const BATCH: u64 = 4096;

/// How many batches the whole picture takes.
pub fn batches(s: &Settings) -> u64 {
    paths(s).div_ceil(BATCH)
}
fn paths(s: &Settings) -> u64 {
    ((s.width * s.height) as f64 * s.light_paths).ceil() as u64
}

/// Side in pixels of the square that one page of `Light` covers.
pub const SIDE: usize = 16;
/// Row by row: three channels, then the square of the second.
pub type Page = [[Exact; 4]; SIDE * SIDE];

/// What light paths left on the pixels of a crop: squares by column and row,
/// only those that light reached. Parts add up to the same bits however the
/// paths were shared out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Light {
    pub pages: BTreeMap<(u32, u32), Box<Page>>,
    pub rays: u64,
}

impl Light {
    /// Spreads an arrival over the pixels of `crop` whose filter covers it.
    pub fn add(&mut self, a: &Arrival, s: &Settings, crop: Crop) {
        let (xs, ys) = (
            covered(a.at[0], s.filter, crop.x0, crop.x1),
            covered(a.at[1], s.filter, crop.y0, crop.y1),
        );
        for (y, ky) in ys {
            for (x, kx) in xs.clone() {
                let (x, y, w) = (x - crop.x0, y - crop.y0, kx * ky);
                let p = &mut self.page(((x / SIDE) as u32, (y / SIDE) as u32))
                    [y % SIDE * SIDE + x % SIDE];
                let [r, g, b] = a.value.map(|v| v as f64 * w);
                for (sum, v) in p.iter_mut().zip([r, g, b, g * g]) {
                    *sum += v.into();
                }
            }
        }
    }
    fn page(&mut self, at: (u32, u32)) -> &mut Page {
        self.pages.entry(at).or_insert_with(|| Box::new([[Exact::default(); 4]; SIDE * SIDE]))
    }
    pub fn add_page(&mut self, at: (u32, u32), page: &Page) {
        for (a, b) in self.page(at).iter_mut().flatten().zip(page.iter().flatten()) {
            *a += *b;
        }
    }
    pub fn merge(&mut self, o: &Light) {
        for (i, page) in &o.pages {
            self.add_page(*i, page);
        }
        self.rays += o.rays;
    }
    /// Adds what is here to `frame`, which shows the same crop.
    pub fn add_to(&self, frame: &mut Frame, s: &Settings) {
        for (at, page) in &self.pages {
            shine(*at, &finished(page, scale(s)), frame);
        }
    }
    /// As `finish`, where each arrival already is what it stands for.
    pub fn each(self) -> Finished {
        Finished(
            self.pages.into_iter().map(|(at, page)| (at, Box::new(finished(&page, 1.0)))).collect(),
        )
    }
    /// The finished light, in a quarter of the room, once nothing more is to come.
    pub fn finish(self, s: &Settings) -> Finished {
        Finished(
            self.pages
                .into_iter()
                .map(|(at, page)| (at, Box::new(finished(&page, scale(s)))))
                .collect(),
        )
    }
}

type Few = [([f32; 3], f32); SIDE * SIDE];
/// `Light` that nothing will be added to.
pub struct Finished(Vec<((u32, u32), Box<Few>)>);
impl Finished {
    pub fn add_to(&self, frame: &mut Frame) {
        for (at, page) in &self.0 {
            shine(*at, page, frame);
        }
    }
}

fn finished(page: &Page, k: f64) -> Few {
    std::array::from_fn(|i| arrived(&page[i], k))
}
fn shine((a, b): (u32, u32), page: &Few, frame: &mut Frame) {
    for (i, (xyz, v)) in page.iter().enumerate() {
        let (x, y) = (a as usize * SIDE + i % SIDE, b as usize * SIDE + i / SIDE);
        if x >= frame.width || y >= frame.height {
            continue;
        }
        for j in 0..3 {
            frame.xyz[y * frame.width + x][j] += xyz[j];
        }
        frame.variance_y[y * frame.width + x] += v;
    }
}

/// What one path stands for.
pub fn scale(s: &Settings) -> f64 {
    (s.width * s.height) as f64 / paths(s) as f64
}

/// A pixel's caustics and their variance. Arrivals are rare and independent,
/// so their squares add up to it.
pub fn arrived(sum: &[Exact; 4], k: f64) -> ([f32; 3], f32) {
    ([0, 1, 2].map(|j| (sum[j].value() * k) as f32), (sum[3].value() * k * k) as f32)
}

/// Traces one of the `batches(s)` batches. Appends what arrives on `crop` to
/// `out` and returns the rays it took.
pub fn arrivals(
    world: &World,
    split: Split,
    s: &Settings,
    crop: Crop,
    batch: u64,
    out: &mut Vec<Arrival>,
) -> u64 {
    members(s, batch).map(|k| path(world, split, s, crop, k, out)).sum()
}

/// Follows one of the `batches(s)`, as `arrivals` does.
pub type Follow<'a> = dyn Fn(u64, &mut Vec<Arrival>) -> u64 + Sync + 'a;

/// Traces every batch.
pub fn trace(world: &World, split: Split, s: &Settings, crop: Crop, watch: &dyn Watch) -> Light {
    gather(s, crop, watch, &|batch, out| arrivals(world, split, s, crop, batch, out))
}

/// Has every batch followed and adds up what they bring.
pub fn gather(s: &Settings, crop: Crop, watch: &dyn Watch, follow: &Follow) -> Light {
    let (light, next, end) = (Mutex::new(Light::default()), AtomicU64::new(0), batches(s));
    watch.pass("light paths", end as usize);
    work::each(work::workers(s.threads), || loop {
        let batch = next.fetch_add(1, Ordering::Relaxed);
        if batch >= end {
            return;
        }
        watch.begin(batch as usize);
        let mut out = Vec::new();
        let rays = follow(batch, &mut out);
        watch.end(watch::did(rays, BATCH.min(paths(s) - batch * BATCH)));
        let mut light = light.lock().unwrap_or_else(|e| e.into_inner());
        out.iter().for_each(|a| light.add(a, s, crop));
        light.rays += rays;
    });
    watch.pass_done();
    light.into_inner().unwrap_or_else(|e| e.into_inner())
}

/// The numbers of the paths in a batch.
pub fn members(s: &Settings, batch: u64) -> std::ops::Range<u64> {
    batch * BATCH..((batch + 1) * BATCH).min(paths(s))
}

/// The random numbers of path `k`: one long pattern over the whole picture,
/// away from every pixel's key.
pub fn numbers(s: &Settings, k: u64) -> Rng {
    let make = if s.stratified { Rng::stratified } else { Rng::new };
    make(s.seed ^ 0xCA05_71C5, s.frame, u64::MAX - (k >> 32), k as u32)
}

fn path(
    world: &World,
    split: Split,
    s: &Settings,
    crop: Crop,
    k: u64,
    out: &mut Vec<Arrival>,
) -> u64 {
    let mut rng = numbers(s, k);
    let l = Wavelengths::sample(rng.f64());
    let (open, shut) = split.camera.shutter();
    let time = open + (shut - open) * rng.f64();
    let Some(LightPath { ray, power, lamp, caster, distance }) =
        world.start_light(time, &l, &mut rng)
    else {
        return 0;
    };
    let mut w = Walk {
        ray,
        beta: power,
        l,
        collapsed: split.camera.disperses(),
        lamp,
        caster,
        start: None,
    };
    if w.collapsed {
        w.beta = w.beta.hero_only();
        w.l = l.hero_only();
    }
    let mut rays = 0;
    // A camera path of max_depth bounces has max_depth + 1 surfaces, the lamp last.
    for depth in 0..s.max_depth {
        rays += 1;
        let Some((hit, object)) = world.hit(&w.ray) else { return rays };
        if depth == 0 && (object != caster || (hit.t - distance).abs() > 1e-6 * distance) {
            return rays;
        }
        let on =
            w.bounce(world, split, s, crop, (hit, object), depth, &mut rng, &mut |a, shadow| {
                rays += 1;
                if !world.occluded(&shadow) {
                    out.push(a);
                }
            });
        if !on {
            return rays;
        }
    }
    rays
}

/// A light path on its way.
pub struct Walk {
    pub ray: Ray,
    pub beta: Spectrum,
    pub l: Wavelengths,
    /** one wavelength only */
    pub collapsed: bool,
    pub lamp: (u32, Vec3, Vec3),
    pub caster: u32,
    /// `Split::sent` of the way it set out, once it has bounced.
    pub start: Option<f64>,
}

impl Walk {
    /// What happens on the surface that the ray met. `send` gets what goes to
    /// the lens, if the ray that comes with it is clear. False if the path ends.
    #[allow(clippy::too_many_arguments)]
    pub fn bounce(
        &mut self,
        world: &World,
        split: Split,
        s: &Settings,
        crop: Crop,
        (hit, object): (Hit, u32),
        depth: u32,
        rng: &mut Rng,
        send: &mut dyn FnMut(Arrival, Ray),
    ) -> bool {
        let material = &*world.objects[object as usize].material;
        let (wo, time) = (-self.ray.dir, self.ray.time);
        if wo.dot(hit.ng) < 0.0 {
            self.beta = self.beta * material.interior(hit.t, &self.l);
        }
        let focuses = material.focuses();
        if !material.is_delta() && (!focuses || depth > 0) {
            let l = &self.l;
            let seen = |to_camera: Vec3| {
                if focuses {
                    split.seen(&hit, material, to_camera, wo, time, l)
                } else {
                    Some(0.0)
                }
            };
            let part = |to_camera: Vec3| match (seen(to_camera), self.start) {
                (Some(seen), Some(sent)) if seen > 0.0 => share(sent, seen),
                (Some(_), _) => 1.0,
                (None, _) => 0.0,
            };
            if let Some((sent, at, shadow)) =
                connect(split.camera, &hit, material, wo, time, l, s, crop, rng)
            {
                let w = part(shadow.dir);
                let value = s
                    .sensor
                    .expose(l, self.beta * sent * loosen(material, &hit, wo, shadow.dir, l) * w);
                // `World::glint` has no need of this.
                let w = if focuses
                    && depth == 1
                    && w > 0.0
                    && world.glint_pdf(
                        hit.p,
                        object,
                        (self.caster, self.ray.origin),
                        self.lamp,
                        time,
                    ) > 0.0
                {
                    0.0
                } else {
                    w
                };
                if w > 0.0 && value.iter().all(|v| v.is_finite()) {
                    send(Arrival { at, value: value.map(|v| v as f32) }, shadow);
                }
            }
        }
        if !focuses {
            return false;
        }
        let Some(mut next) = material.sample(&hit, wo, &self.l, rng) else { return false };
        next.weight = next.weight * loosen(material, &hit, wo, next.dir, &self.l);
        if depth == 0 {
            self.start = Some(split.sent(
                world,
                self.lamp,
                (self.caster, &hit),
                next.dir,
                next.pdf.is_none(),
                time,
                &self.l,
            ));
        }
        self.beta = self.beta * next.weight;
        if next.dispersive && !self.collapsed {
            self.beta = self.beta.hero_only();
            self.l = self.l.hero_only();
            self.collapsed = true;
        }
        if self.beta.max() <= 0.0 {
            return false;
        }
        if depth >= 4 {
            // Glass can only lose light, so what the last bounce kept is a fair guide.
            let live = next.weight.max().min(0.95);
            if rng.f64() >= live {
                return false;
            }
            self.beta = self.beta * (1.0 / live);
        }
        self.ray = leave(&hit, next.dir, time);
        true
    }
}

/// Takes `Material::squeeze` back out where light goes from one side to the other.
fn loosen(material: &dyn Material, hit: &Hit, wo: Vec3, next: Vec3, l: &Wavelengths) -> Spectrum {
    let (from, to) = (wo.dot(hit.ng), next.dot(hit.ng));
    if from * to >= 0.0 {
        return Spectrum::ONE;
    }
    let k = material.squeeze(l);
    if from < 0.0 {
        k.map(|k| 1.0 / k)
    } else {
        k
    }
}

/// What the surface at `hit` sends into the lens: per unit of arriving power,
/// where it lands, and the ray that must be clear.
#[allow(clippy::too_many_arguments)]
fn connect(
    camera: &dyn Camera,
    hit: &Hit,
    material: &dyn Material,
    wo: Vec3,
    time: f64,
    l: &Wavelengths,
    s: &Settings,
    crop: Crop,
    rng: &mut Rng,
) -> Option<(Spectrum, [f32; 2], Ray)> {
    let c = camera.connect(hit.p, time, l, rng)?;
    let to = c.lens - hit.p;
    let d2 = to.dot(to);
    let dir = to / d2.sqrt();
    let (f, _) = material.eval(hit, wo, dir, l);
    if f == Spectrum::ZERO {
        return None;
    }
    // Shading normals act on light and on view differently.
    let tilt = (wo.dot(hit.ns) * dir.dot(hit.ng)).abs() / (wo.dot(hit.ng) * dir.dot(hit.ns)).abs();
    let at = [(c.film[0] * s.width as f64) as f32, (c.film[1] * s.height as f64) as f32];
    if !lands(at, s, crop) {
        return None;
    }
    Some((f * (tilt * c.weight / d2), at, Ray { t_max: d2.sqrt(), ..leave(hit, dir, time) }))
}

/// Whether any pixel of `crop` sees what arrives at `at`.
pub fn lands(at: [f32; 2], s: &Settings, crop: Crop) -> bool {
    covered(at[0], s.filter, crop.x0, crop.x1).next().is_some()
        && covered(at[1], s.filter, crop.y0, crop.y1).next().is_some()
}

/// Pixels from `lo` until `hi` along one axis whose filter, `half` wide each
/// way, covers `c`, with their weights.
fn covered(c: f32, half: f64, lo: usize, hi: usize) -> impl Iterator<Item = (usize, f64)> + Clone {
    let (c, lo, hi) = (c as f64, lo as f64, hi as f64);
    let flat = half <= 0.5;
    let (a, b) = if flat {
        (c.floor(), c.floor())
    } else {
        ((c - half - 0.5).ceil(), (c + half - 0.5).floor())
    };
    (a.max(lo) as usize..(b.min(hi - 1.0) + 1.0).max(0.0) as usize).map(move |i| {
        (i, if flat { 1.0 } else { (1.0 - (c - i as f64 - 0.5).abs() / half).max(0.0) / half })
    })
}
