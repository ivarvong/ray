//! Turns a checked scene into what the tracer needs for one frame.

use crate::data::{unknown, Problem};
use crate::json::{Json, Node, Spot};
use crate::library::{Found, Library};
use crate::limits::{short, Limits, MESSAGE, MISTAKES};
use crate::{geometry, motion, scene as s};
use look::camera::{Body, Iris, Optics, Shutter, Viewpoint};
use look::coat::{Base, Coated};
use look::color::{cmf, reflectance, Blackbody, K_M};
use look::film::Response;
use look::lens::{Elements, DOUBLE_GAUSS};
use look::material::{Conductor, Dielectric, Diffuse};
use look::optics::{ComplexIndex, Table};
use look::paint::{Eye, Lay, Own, Paint, Painted, Picture, Place, Under};
use look::relief::Lies;
use look::sensor::{Exposure, Grade, Hue};
use look::snow::{Drift, Flake, Snow, ICE};
use look::texture::{Edge, Texture};
use look::worn::{Rub, Stuff, Worn};
use shader::{
    lens::Asked,
    material::{Custom, Home, Ready},
    params::Value,
    sky::Sky as Heaven,
    Kind, Shader,
};
use spectra::{host::Files, *};
use std::collections::BTreeMap;
use std::sync::Arc;
use trace::basic::{Curve, Glow, Shine};
use trace::{
    glow, ground, medium, Disk, Instance, Mesh, MeshData, Object, Plane, Quad, Sphere, World,
};

/// Shapes and materials are built once and shared by every frame.
pub struct Stage {
    /// With everything it needs in it: no material is a name any more.
    pub scene: s::Scene,
    /// Its materials as they were written.
    pub written: BTreeMap<String, s::Material>,
    /// Those it uses by name, and where each came from.
    pub used: BTreeMap<String, Found>,
    shapes: Vec<Arc<dyn Shape>>,
    materials: BTreeMap<String, Finish>,
    /// for each object whose material is painted
    lays: Vec<Option<(Lay, [f64; 2])>>,
    sky: Arc<dyn Environment>,
    /// for each object, the triangles of a shape that a shader gives
    pub solids: Vec<Option<Carved>>,
    /// checked shaders, by the name of the material
    pub shaders: BTreeMap<String, Ready>,
    /// checked patterns that colour a material of ours, by its name
    pub dyes: BTreeMap<String, Ready>,
    /// and those that say how rough one is
    pub rubs: BTreeMap<String, Ready>,
    /// the sky, if a shader makes it, with what rays are aimed by
    pub heaven: Option<Arc<Heaven>>,
    /// the camera's lens, if a shader gives it, and as it was last asked for
    pub glass: Option<Ready>,
    lenses: std::sync::Mutex<Option<Arc<shader::lens::Lens>>>,
}

/// A shape that a shader gave, as triangles, and how it was found.
#[derive(Clone)]
pub struct Carved {
    pub mesh: Arc<MeshData>,
    pub ready: Ready,
    pub made: shader::sculpt::Made,
}

/// A material that is the same everywhere, or one that a picture colours, which
/// each object needs its own of, and each frame.
enum Finish {
    Even(Arc<dyn Material>),
    Painted {
        texture: Arc<Texture>,
        size: Option<f64>,
        under: Under,
    },
    /** by a pattern of somebody's */
    Dyed {
        ready: Ready,
        under: Under,
    },
    /** as rough as a pattern says; `over` has the colour of a coat's base, if that changes too */
    Worn {
        ready: Ready,
        body: Arc<Stuff>,
        over: Option<Box<Finish>>,
    },
}
impl Finish {
    /// The size of its picture, if it has one.
    fn pictured(&self) -> Option<Option<f64>> {
        match self {
            Finish::Painted { size, .. } => Some(*size),
            Finish::Worn { over: Some(o), .. } => o.pictured(),
            _ => None,
        }
    }
    /// Its colour, where that is not the same all over.
    fn paint(
        &self,
        lay: &Option<(Lay, [f64; 2])>,
        eye: Eye,
        own: &Option<Own>,
    ) -> Option<(Paint, &Under)> {
        match (self, lay) {
            (Finish::Painted { texture, under, .. }, Some((lay, uv_per_metre))) => Some((
                Paint {
                    pattern: Arc::new(Picture { texture: texture.clone(), lay: *lay }),
                    uv_per_metre: *uv_per_metre,
                    eye,
                    own: own.clone(),
                },
                under,
            )),
            (Finish::Dyed { ready, under }, _) => Some((
                Paint {
                    pattern: Arc::new(Dye(ready.clone())),
                    uv_per_metre: [0.0; 2],
                    eye: told(eye),
                    own: own.clone(),
                },
                under,
            )),
            _ => None,
        }
    }
}
/// As wide as a pixel is, however many samples: a shader is told the same by every engine.
fn told(eye: Eye) -> Eye {
    Eye { samples: 1.0, ..eye }
}

/// A pattern from a file as `look` asks for it.
struct Dye(Ready);
impl look::paint::Pattern for Dye {
    fn color(&self, at: &Place, l: &Wavelengths) -> Spectrum {
        self.0.color(at.p, at.n, at.width, at.time, l)
    }
    fn colors(&self, at: &[Place; 8], l: &[Wavelengths; 8], on: u32) -> [Spectrum; 8] {
        self.0.colors(&at.map(|a| told_of(&a)), l, on).unwrap_or([Spectrum::ZERO; 8])
    }
    fn key(&self) -> Option<*const ()> {
        Some(self.0.key())
    }
}
impl look::worn::Amount for Dye {
    fn amount(&self, at: &Place) -> f64 {
        self.0.number(at.p, at.n, at.width, at.time)
    }
    fn amounts(&self, at: &[Place; 8], on: u32) -> [f64; 8] {
        self.0.numbers(&at.map(|a| told_of(&a)), on).unwrap_or_default()
    }
    fn key(&self) -> Option<*const ()> {
        Some(self.0.key())
    }
}
/// How thick a fog is, by a pattern that gives a number. It may be up to 1 anywhere.
impl medium::Density for Dye {
    fn at(&self, p: Vec3, time: f64) -> f64 {
        let v = self.0.number(p, vec3(0.0, 0.0, 1.0), 0.0, time);
        if v > 0.0 {
            v.min(1.0)
        } else {
            0.0
        }
    }
    fn most(&self, _: &Ray) -> (f64, f64) {
        (1.0, f64::INFINITY)
    }
}
fn told_of(a: &Place) -> [f32; shader::door::PLACE] {
    shader::material::told(a.p, a.n, a.width, a.time)
}

/// A curve worked out once per nanometre: straight lines between are closer than
/// any of the measurements, and reading one costs the same whatever it was.
struct Baked(Vec<f64>);
impl Baked {
    fn new(f: &dyn SpectralFn) -> Baked {
        Baked(
            (0..=(LAMBDA_MAX - LAMBDA_MIN) as usize).map(|i| f.at(LAMBDA_MIN + i as f64)).collect(),
        )
    }
}
impl SpectralFn for Baked {
    fn at(&self, nm: f64) -> f64 {
        let x = (nm - LAMBDA_MIN).clamp(0.0, LAMBDA_MAX - LAMBDA_MIN);
        let i = (x as usize).min(self.0.len() - 2);
        let f = x - i as f64;
        self.0[i] * (1.0 - f) + self.0[i + 1] * f
    }
}

/// A curve scaled so that it has a given luminance.
struct Scaled {
    curve: Curve,
    gain: f64,
}
impl SpectralFn for Scaled {
    fn at(&self, nm: f64) -> f64 {
        self.curve.at(nm) * self.gain
    }
}

/// A sky that the camera sees brighter or darker than its light is.
struct Seen(Arc<dyn Environment>, f64);
impl Seen {
    fn of(sky: Arc<dyn Environment>, scene: &s::Scene) -> Arc<dyn Environment> {
        if scene.sky_seen == 1.0 {
            sky
        } else {
            Arc::new(Seen(sky, scene.sky_seen))
        }
    }
}
impl Environment for Seen {
    fn radiance(&self, ray: &Ray, l: &Wavelengths) -> Spectrum {
        self.0.radiance(ray, l)
    }
    fn radiances(&self, rays: &[Ray; 8], l: &[Wavelengths; 8], on: u32) -> [Spectrum; 8] {
        self.0.radiances(rays, l, on)
    }
    fn sample(&self, from: Vec3, time: f64, rng: &mut Rng) -> Option<(Vec3, f64)> {
        self.0.sample(from, time, rng)
    }
    fn pdf(&self, from: Vec3, dir: Vec3, time: f64) -> f64 {
        self.0.pdf(from, dir, time)
    }
    fn samples(&self) -> bool {
        self.0.samples()
    }
    fn seen(&self) -> f64 {
        self.1
    }
}

struct Gradient {
    horizon: Scaled,
    zenith: Scaled,
    below: Scaled,
}
impl Environment for Gradient {
    fn radiance(&self, ray: &Ray, l: &Wavelengths) -> Spectrum {
        let z = ray.dir.z;
        if z < 0.0 {
            return self.below.eval(l);
        }
        self.horizon.eval(l) * (1.0 - z) + self.zenith.eval(l) * z
    }
    fn sample(&self, _: Vec3, _: f64, _: &mut Rng) -> Option<(Vec3, f64)> {
        None
    }
    fn pdf(&self, _: Vec3, _: Vec3, _: f64) -> f64 {
        0.0
    }
    fn samples(&self) -> bool {
        false
    }
}

fn finite_positive(v: f64) -> bool {
    v > 0.0 && v.is_finite()
}

/// Makes a shader ready to run, from its file's name, itself and its numbers.
pub type Readying<'a> = &'a dyn Fn(&str, Arc<Shader>, Vec<u32>) -> Result<Ready, String>;

/// Collects problems, each at the field it is about.
struct Check<'a> {
    root: &'a Node,
    limits: &'a Limits,
    trusting: bool,
    /** how a shader is made ready to run */
    ready: Readying<'a>,
    /** triangles that may still be made */
    room: usize,
    /** and pixels of pictures */
    texels: usize,
    problems: Vec<Problem>,
    /** the camera's, from a shader */
    lens: Option<Ready>,
    /** by file name */
    files: BTreeMap<(String, u32), Option<Arc<Shader>>>,
    shaders: BTreeMap<String, Ready>,
    /** by what the scene says of it */
    solids: BTreeMap<String, Option<(Arc<dyn Shape>, Carved)>>,
    /** what coats of every roughness lose, by the bits of their index */
    coats: BTreeMap<u64, Arc<Vec<look::interface::Losses>>>,
    /** by file name */
    meshes: BTreeMap<String, Option<Arc<dyn Shape>>>,
    /** by file name */
    pictures: BTreeMap<String, Option<Arc<Texture>>>,
    /** leaves pictures for later */
    blind: bool,
}

/// Work to get a material ready, as `Limits::prepared` counts it.
fn work(m: &s::Material) -> usize {
    match m {
        s::Material::Glass(g) if g.roughness > 0.0 => 10,
        s::Material::Glossy(s::Glossy { roughness: s::Rough::Pattern(_), .. }) => 40,
        s::Material::Metal(s::Metal { roughness: s::Rough::Pattern(_), .. }) => 20,
        s::Material::Shader(_) | s::Material::Snow(_) => 10,
        s::Material::Matte(s::Matte { color: s::Paint::Pattern(_) })
        | s::Material::Glossy(s::Glossy { color: s::Paint::Pattern(_), .. }) => 10,
        s::Material::Glossy(_) | s::Material::Lacquered(_) | s::Material::Plastic(_) => 1,
        _ => 0,
    }
}

impl<'a> Check<'a> {
    fn new(root: &'a Node, limits: &'a Limits) -> Check<'a> {
        Check {
            root,
            limits,
            trusting: false,
            ready: &|_, s, row| Ready::new(s, row),
            room: limits.triangles,
            texels: limits.texels,
            problems: Vec::new(),
            lens: None,
            files: BTreeMap::new(),
            shaders: BTreeMap::new(),
            solids: BTreeMap::new(),
            coats: BTreeMap::new(),
            meshes: BTreeMap::new(),
            pictures: BTreeMap::new(),
            blind: false,
        }
    }

    /// Puts what it stands for in place of every name in the scene's materials,
    /// and adds those that objects name and the scene does not hold.
    fn names(&mut self, scene: &mut s::Scene, library: &mut Library) {
        let grey = s::Material::Matte(s::Matte { color: s::Paint::Even(s::Curve::Flat(0.5)) });
        for (name, m) in &mut scene.materials {
            *m = library.resolve(m).unwrap_or_else(|(at, why)| {
                self.say(&format!(".materials.{name}{at}"), why);
                grey.clone()
            });
        }
        for (i, o) in scene
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| !scene.materials.contains_key(&o.material))
            .collect::<Vec<_>>()
        {
            let at = format!(".objects[{i}].material");
            match library.find(&o.material) {
                Ok(Some(found)) => {
                    scene.materials.insert(o.material.clone(), found.material);
                    continue;
                }
                Ok(None) => {
                    let mut names: Vec<&str> = scene
                        .materials
                        .keys()
                        .map(String::as_str)
                        .chain(crate::library::OURS.iter().map(|o| o.0))
                        .collect();
                    names.sort();
                    names.dedup();
                    let node = Node { spot: locate(self.root, &at), value: Json::Null };
                    if self.problems.len() < MISTAKES {
                        self.problems.push(unknown(&node, &at, "material", &o.material, &names));
                    }
                }
                Err(why) => self.say(&at, why),
            }
        }
    }

    fn say(&mut self, path: &str, message: impl Into<String>) {
        // Finding the place takes a walk through the scene; nobody reads the thousandth.
        if self.problems.len() < MISTAKES {
            self.problems.push(Problem {
                path: short(path, 200),
                spot: locate(self.root, path),
                message: short(&message.into(), MESSAGE),
            });
        }
    }
    fn positive(&mut self, path: &str, v: f64) {
        if !finite_positive(v) {
            self.say(path, format!("must be more than 0, found {v}"));
        }
    }
    fn within(&mut self, path: &str, v: f64, lo: f64, hi: f64) {
        if !(lo..=hi).contains(&v) {
            self.say(path, format!("must be from {lo} to {hi}, found {v}"));
        }
    }
    /// Places and sizes, metres.
    fn reach(&mut self, path: &str, v: &[f64]) {
        if v.iter().any(|v| !(v.abs() <= self.limits.reach)) {
            self.say(path, format!("places and sizes go up to {:e} metres", self.limits.reach));
        }
    }
    fn count(&mut self, path: &str, what: &str, n: usize, most: usize) {
        if n > most {
            self.say(path, format!("has {n} {what}; the most is {most}"));
        }
    }
    /// Sets triangles aside before a mesh is made. False if there is no room.
    fn triangles(&mut self, path: &str, n: usize) -> bool {
        let Some(left) = self.room.checked_sub(n) else {
            self.say(path, format!("takes {n} triangles and there is room for {} more; all meshes together may have {}", self.room, self.limits.triangles));
            return false;
        };
        self.room = left;
        true
    }
    fn direction(&mut self, path: &str, v: Vec3) -> Vec3 {
        if finite_positive(v.length()) {
            return v.normalized();
        }
        self.say(path, "is a direction, so it cannot be all zeros");
        vec3(0.0, 0.0, 1.0)
    }
    fn times(&mut self, path: &str, times: &[f64]) {
        if let Some(i) = times.windows(2).position(|w| w[1] <= w[0]) {
            self.say(
                &format!("{path}[{}]", i + 1),
                format!(
                    "time {} is not later than {} before it; list keys in order",
                    times[i + 1],
                    times[i]
                ),
            );
        }
    }

    fn curve(&mut self, path: &str, c: &s::Curve) -> Curve {
        Arc::new(Baked::new(&*self.exact(path, c)))
    }

    /// The curve itself, before `Baked`.
    fn exact(&mut self, path: &str, c: &s::Curve) -> Curve {
        match c {
            s::Curve::Flat(v) => Arc::new(*v),
            s::Curve::Rgb(v) => {
                if v.iter().any(|c| !(0.0..=1.0).contains(c)) {
                    self.say(path, "rgb runs from 0 to 1 per channel; use nits for brightness");
                }
                Arc::new(reflectance(v.map(|c| c.clamp(0.0, 1.0))))
            }
            s::Curve::Points(p) => {
                if p.is_empty() || p.windows(2).any(|w| w[1][0] <= w[0][0]) {
                    self.say(path, "points need at least one entry and rising wavelengths");
                    return Arc::new(0.0);
                }
                Arc::new(Table::new(p.iter().map(|p| (p[0], p[1]))))
            }
            s::Curve::Blackbody(k) => {
                self.within(path, *k, 500.0, 100_000.0);
                Arc::new(Blackbody { kelvin: k.clamp(500.0, 100_000.0) })
            }
        }
    }

    fn light(&mut self, path: &str, l: &s::Light) -> Scaled {
        let curve = self.curve(&format!("{path}.color"), &l.color);
        self.within(&format!("{path}.nits"), l.nits, 0.0, 1e12);
        let luminance: f64 =
            (360..=830).map(|nm| curve.at(nm as f64) * cmf(nm as f64)[1]).sum::<f64>() * K_M;
        if !(luminance > 0.0) {
            self.say(&format!("{path}.color"), "has no visible light in it");
            return Scaled { curve, gain: 0.0 };
        }
        Scaled { gain: l.nits / luminance, curve }
    }

    fn sky(&mut self, sky: &s::Sky) -> Arc<dyn Environment> {
        match sky {
            s::Sky::Even(l) => {
                Arc::new(trace::basic::EvenSky(Arc::new(self.light(".sky.even", l))))
            }
            s::Sky::Gradient(g) => Arc::new(Gradient {
                horizon: self.light(".sky.gradient.horizon", &g.horizon),
                zenith: self.light(".sky.gradient.zenith", &g.zenith),
                below: self.light(".sky.gradient.below", &g.below),
            }),
            // Its place is taken once it is read; see `read_with`.
            s::Sky::Shader(_) => Arc::new(trace::basic::EvenSky(Arc::new(0.0))),
        }
    }

    fn reflectance(&mut self, path: &str, c: &s::Curve) -> Curve {
        let color = self.curve(path, c);
        if let Some(nm) = (360..=830).find(|&nm| !(0.0..=1.0).contains(&color.at(nm as f64))) {
            self.say(path, format!("reflects more than it receives or less than nothing: {:.4} at {nm} nm; keep it from 0 to 1", color.at(nm as f64)));
        }
        color
    }

    fn coat(&mut self, path: &str, index: f64) {
        self.within(&format!("{path}.index"), index, 1.01, 3.0);
    }

    /// The pattern that says how rough a surface is, if one does.
    fn rough(&mut self, path: &str, r: &s::Rough, files: &dyn Files) -> Option<Ready> {
        let x = match r {
            s::Rough::Even(v) => {
                self.within(path, *v, 0.0, 1.0);
                return None;
            }
            s::Rough::Pattern(_) if self.blind => return None,
            s::Rough::Pattern(x) => &x.shader,
        };
        let ready = self.shader(path, Kind::Pattern, x, files)?;
        if ready.shader.stage(shader::door::Stage::Number).is_none() {
            self.say(
                &format!("{path}.shader.file"),
                format!("{} gives a colour and no number: it exports no `number`", x.file),
            );
            return None;
        }
        Some(ready)
    }

    /// A surface whose colour lies `under` a coat or is all there is. `even`
    /// makes it for one colour all over.
    fn colored(
        &mut self,
        path: &str,
        p: &s::Paint,
        files: &dyn Files,
        under: impl FnOnce() -> Under,
        even: impl FnOnce(Curve) -> Arc<dyn Material>,
    ) -> Finish {
        match p {
            s::Paint::Even(c) => Finish::Even(even(self.reflectance(path, c))),
            s::Paint::Image(i) => {
                if let Some(size) = i.size {
                    self.positive(&format!("{path}.size"), size);
                }
                match self.picture(&format!("{path}.image"), &i.image, files) {
                    Some(texture) => Finish::Painted { texture, size: i.size, under: under() },
                    None => Finish::Even(even(Arc::new(0.5))),
                }
            }
            // One in a file of its own is read with the scene that uses it.
            s::Paint::Pattern(_) if self.blind => Finish::Even(even(Arc::new(0.5))),
            s::Paint::Pattern(x) => match self.shader(path, Kind::Pattern, &x.shader, files) {
                Some(ready) if ready.shader.stage(shader::door::Stage::Color).is_none() => {
                    self.say(
                        &format!("{path}.shader.file"),
                        format!(
                            "{} gives a number and no colour: it exports no `color`",
                            x.shader.file
                        ),
                    );
                    Finish::Even(even(Arc::new(0.5)))
                }
                Some(ready) => Finish::Dyed { ready, under: under() },
                None => Finish::Even(even(Arc::new(0.5))),
            },
        }
    }

    /// Materials that name the same file share one picture.
    fn picture(&mut self, path: &str, file: &str, files: &dyn Files) -> Option<Arc<Texture>> {
        if self.blind {
            return None;
        }
        if let Some(seen) = self.pictures.get(file) {
            return seen.clone();
        }
        let read = files.read(file).map_err(|e| format!("cannot read {e}")).and_then(|b| {
            look::raster::read_png_within(&b, self.texels)
                .map_err(|e| format!("cannot use {file}: {e}"))
        });
        let made = read
            .map(|r| {
                self.texels -= r.width * r.height;
                Arc::new(Texture::new(r))
            })
            .map_err(|m| self.say(path, m))
            .ok();
        self.pictures.insert(file.into(), made.clone());
        made
    }

    /// Where a picture goes on a shape.
    fn lay(
        &mut self,
        path: &str,
        shape: &s::Shape,
        made: &dyn Shape,
        size: Option<f64>,
        material: &str,
    ) -> Option<(Lay, [f64; 2])> {
        let Some(size) = size else {
            let wrapped = [Edge::Repeat, Edge::Hold];
            let once = |per_metre, edges| Some((Lay::Uv { edges, down: false }, per_metre));
            let mapped =
                made.as_any().and_then(|m| m.downcast_ref::<Mesh>()).and_then(Mesh::uv_per_metre);
            let kind = match shape {
                s::Shape::Quad(q) => {
                    return once([1.0 / q.u.length(), 1.0 / q.v.length()], [Edge::Hold; 2])
                }
                s::Shape::Sphere(b) => {
                    return Some((
                        Lay::Uv { edges: wrapped, down: true },
                        [
                            0.5 / (std::f64::consts::PI * b.radius),
                            1.0 / (std::f64::consts::PI * b.radius),
                        ],
                    ))
                }
                s::Shape::Lathe(x) => {
                    return once(mapped?, if x.closed { [Edge::Repeat; 2] } else { wrapped })
                }
                s::Shape::Tube(x) => {
                    return once(mapped?, if x.closed { [Edge::Repeat; 2] } else { wrapped })
                }
                s::Shape::Mesh(_) => match mapped {
                    Some(m) => return once(m, [Edge::Repeat; 2]),
                    None => "this mesh came without uvs",
                },
                s::Shape::Obj(_) => match mapped {
                    Some(m) => return once(m, [Edge::Repeat; 2]),
                    None => "this obj came without uvs",
                },
                s::Shape::Plane(_) => "a plane has no end",
                s::Shape::Disk(_) => "a disk has no corners",
                s::Shape::Box(_) => "a box has six sides",
                s::Shape::Shader(_) => "a shape from a shader has no uvs",
                s::Shape::Ground(x) => {
                    return once(
                        [1.0 / (x.high[0] - x.low[0]), 1.0 / (x.high[1] - x.low[1])],
                        [Edge::Hold; 2],
                    )
                }
            };
            self.say(&format!("{path}.material"), format!("{kind}, so the picture on {material:?} cannot cover it once; give the image a size, the metres across one tile"));
            return None;
        };
        let flat = |from: Vec3, normal: Vec3| {
            let (right, up) = normal.tangents();
            Lay::Flat { from, corner: false, right, up, size }
        };
        // Pictures of a true size do not ask for uvs.
        let lay = match shape {
            s::Shape::Plane(x) => flat(x.point, x.normal.normalized()),
            s::Shape::Disk(x) => flat(x.center, x.normal.normalized()),
            s::Shape::Quad(x) => {
                let right = x.u.normalized();
                Lay::Flat {
                    from: x.corner,
                    corner: true,
                    right,
                    up: x.u.cross(x.v).normalized().cross(right),
                    size,
                }
            }
            _ => Lay::Around { size },
        };
        Some((lay, [0.0; 2]))
    }

    /// A metal's measured numbers, checked: with n above 0 and k not below, no
    /// angle gives back more light than it gets.
    fn constants(&mut self, path: &str, m: &s::Metal) -> ComplexIndex {
        let (Some(n), Some(k)) = (&m.n, &m.k) else {
            unreachable!("{path}: names are resolved first")
        };
        let mut one = |name: &str, c: &s::Curve| {
            let path = format!("{path}.{name}");
            if let s::Curve::Points(p) = c {
                self.covers(&path, p);
            }
            if matches!(c, s::Curve::Rgb(_) | s::Curve::Blackbody(_)) {
                self.say(&path, "is a measured number, not a colour; give points by wavelength");
            }
            let f = self.exact(&path, c);
            let good = |v: f64| v.is_finite() && if name == "n" { v > 0.0 } else { v >= 0.0 };
            if let Some(nm) = (360..=830).find(|&nm| !good(f.at(nm as f64))) {
                let why = if name == "n" {
                    "must be more than 0"
                } else {
                    "less than 0 would give back more light than it gets; some tables write n - ik, so drop the sign"
                };
                self.say(&path, format!("is {} at {nm} nm; {why}", f.at(nm as f64)));
            }
            f
        };
        ComplexIndex { n: one("n", n), k: one("k", k) }
    }

    /// Past its ends a table goes on level, which must not be most of what is seen.
    fn covers(&mut self, path: &str, points: &[[f64; 2]]) {
        let (Some(a), Some(b)) = (points.first(), points.last()) else { return };
        if a[0] > 400.0 || b[0] < 700.0 {
            self.say(
                path,
                format!(
                    "runs from {} to {} nm, but eyes see 400 to 700; are these nanometres?",
                    a[0], b[0]
                ),
            );
        }
    }

    /// Reads a shader once, whatever number of materials use it.
    fn shader(
        &mut self,
        path: &str,
        kind: Kind,
        x: &s::Shader,
        files: &dyn Files,
    ) -> Option<Ready> {
        let path = format!("{path}.shader");
        let [usual, most] = self.limits.turns;
        let turns = x.turns.unwrap_or(usual);
        self.within(&format!("{path}.turns"), turns as f64, 1.0, most as f64);
        let turns = turns.clamp(1, most);
        let key = (x.file.clone(), turns);
        if !self.files.contains_key(&key) {
            let read = files.read(&x.file).map_err(|e| format!("cannot read {e}")).and_then(|b| {
                Shader::read_with(&b, turns).map_err(|e| format!("{} was refused: {e}", x.file))
            });
            let read = read.map(Arc::new).map_err(|m| self.say(&format!("{path}.file"), m)).ok();
            self.files.insert(key.clone(), read);
        }
        let Some(Some(shader)) = self.files.get(&key).cloned() else { return None };
        let is = |k: Kind| match k {
            Kind::Material => "a material",
            Kind::Pattern => "a pattern, a colour or a number for one of our materials",
            Kind::Sky => "a sky",
            Kind::Shape => "a shape",
            Kind::Lens => "a lens",
        };
        if shader.kind != kind {
            self.say(
                &format!("{path}.file"),
                format!("{} is {}; what is wanted here is {}", x.file, is(shader.kind), is(kind)),
            );
            return None;
        }
        if shader.price() > self.limits.operations {
            self.say(&path, format!("may cost a ray {} operations, if its loops take all of their {turns} turns; the most is {}. Set fewer `turns`, or do less in a turn", shader.price(), self.limits.operations));
            return None;
        }
        let with = x
            .with
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    match v {
                        s::Given::Curve(s::Curve::Flat(v)) => Value::Number(*v),
                        s::Given::Curve(c) => {
                            let c = self.curve(&format!("{path}.with.{k}"), c);
                            Value::Curve(
                                (0..shader::params::CURVE)
                                    .map(|i| c.at(LAMBDA_MIN + i as f64))
                                    .collect(),
                            )
                        }
                        s::Given::List(l) => Value::Table(l.clone()),
                        s::Given::Light(l) => {
                            let l = self.light(&format!("{path}.with.{k}"), l);
                            Value::Light(
                                (0..shader::params::CURVE)
                                    .map(|i| l.at(LAMBDA_MIN + i as f64))
                                    .collect(),
                            )
                        }
                    },
                )
            })
            .collect::<Vec<_>>();
        let row = shader.row(&with).map_err(|m| self.say(&format!("{path}.with"), m)).ok()?;
        let r = (self.ready)(&x.file, shader, row)
            .map_err(|m| self.say(&format!("{path}.file"), m))
            .ok()?;
        if !self.trusting {
            for m in shader::honest::faults(&r.shader, &r.row) {
                self.say(&path, m);
            }
            if !self.problems.is_empty() {
                return None;
            }
        }
        Some(r)
    }

    fn material(&mut self, path: &str, m: &s::Material, files: &dyn Files) -> Finish {
        let even: Arc<dyn Material> = match m {
            // What one wears depends on where its shape is; see `Stage::world`.
            s::Material::Shader(_) => Arc::new(Diffuse { reflectance: Arc::new(0.0) }),
            s::Material::Glass(g) => {
                let path = format!("{path}.glass");
                self.within(&format!("{path}.roughness"), g.roughness, 0.0, 1.0);
                let of = g
                    .index
                    .as_ref()
                    .unwrap_or_else(|| unreachable!("{path}: names are resolved first"));
                let at = format!("{path}.index");
                let index = match of.index() {
                    Ok(i) => i,
                    Err(e) => {
                        self.say(&at, e);
                        return Finish::Even(Arc::new(Diffuse::new(0.5)));
                    }
                };
                if let s::Dispersion::Points(p) = of {
                    self.covers(&at, p);
                }
                if let Some(nm) =
                    (360..=830).find(|&nm| !(1.0..=4.0).contains(&index.at(nm as f64)))
                {
                    self.say(
                        &at,
                        format!(
                            "the index is {:.4} at {nm} nm; a clear solid's is from 1 to 4",
                            index.at(nm as f64)
                        ),
                    );
                    return Finish::Even(Arc::new(Diffuse::new(0.5)));
                }
                let glass = Dielectric::rough(index, g.roughness);
                match &g.absorption {
                    None => Arc::new(glass),
                    Some(c) => {
                        let c = self.curve(&format!("{path}.absorption"), c);
                        if let Some(nm) = (360..=830).find(|&nm| !(c.at(nm as f64) >= 0.0)) {
                            self.say(&format!("{path}.absorption"), format!("is {:.4} at {nm} nm; less than 0 would give back more light than went in", c.at(nm as f64)));
                        }
                        Arc::new(glass.absorbing(Shared(c)))
                    }
                }
            }
            s::Material::Metal(m) => {
                let rough = self.rough(&format!("{path}.metal.roughness"), &m.roughness, files);
                let of = self.constants(&format!("{path}.metal"), m);
                let index = ComplexIndex {
                    n: Arc::new(Baked::new(&*of.n)),
                    k: Arc::new(Baked::new(&*of.k)),
                };
                if let Some(ready) = rough {
                    return Finish::Worn { ready, body: Arc::new(Stuff::metal(index)), over: None };
                }
                Arc::new(Conductor::from_index(index, m.roughness.even()))
            }
            s::Material::Matte(m) => {
                return self.colored(
                    &format!("{path}.matte.color"),
                    &m.color,
                    files,
                    || Under::Matte,
                    |c| Arc::new(Diffuse { reflectance: c }),
                )
            }
            s::Material::Glossy(g) => {
                let path = format!("{path}.glossy");
                self.coat(&path, g.index);
                if let Some(ready) = self.rough(&format!("{path}.roughness"), &g.roughness, files) {
                    if !(1.01..=3.0).contains(&g.index) {
                        return Finish::Even(Arc::new(Diffuse::new(0.5)));
                    }
                    let mut even: Option<Curve> = None;
                    let over = self.colored(
                        &format!("{path}.color"),
                        &g.color,
                        files,
                        || Under::Matte,
                        |c| {
                            even = Some(c);
                            Arc::new(Diffuse::new(0.5))
                        },
                    );
                    let losses = self
                        .coats
                        .entry(g.index.to_bits())
                        .or_insert_with(|| look::worn::coats(g.index))
                        .clone();
                    let base = Base::Matte(Diffuse { reflectance: even.unwrap_or(Arc::new(0.5)) });
                    return Finish::Worn {
                        ready,
                        body: Arc::new(Stuff::Coat { index: g.index, losses, base }),
                        over: if let Finish::Even(_) = over { None } else { Some(Box::new(over)) },
                    };
                }
                let coat = |c| Arc::new(Coated::matte(g.index, g.roughness.even(), Shared(c)));
                return self.colored(
                    &format!("{path}.color"),
                    &g.color,
                    files,
                    || Under::Coat(coat(Arc::new(0.5))),
                    |c| coat(c),
                );
            }
            s::Material::Lacquered(x) => {
                let path = format!("{path}.lacquered");
                self.coat(&path, x.index);
                self.within(&format!("{path}.roughness"), x.roughness, 0.0, 1.0);
                match &x.metal.roughness { s::Rough::Even(v) => self.within(&format!("{path}.metal.roughness"), *v, 0.0, 1.0), s::Rough::Pattern(_) => self.say(&format!("{path}.metal.roughness"), "under a coat a metal is as rough all over; a pattern works on bare metal, and on a glossy coat") }
                let of = self.constants(&format!("{path}.metal"), &x.metal);
                Arc::new(Coated::over(x.index, x.roughness, of, x.metal.roughness.even()))
            }
            s::Material::Plastic(_) | s::Material::Use(_) => {
                unreachable!("{path}: names are resolved first")
            }
            s::Material::Snow(x) => {
                let path = format!("{path}.snow");
                self.within(&format!("{path}.density"), x.density, 1.0, ICE);
                self.within(&format!("{path}.surface"), x.surface, 1.0, 300.0);
                self.within(&format!("{path}.soot"), x.soot, 0.0, 1e-3);
                self.within(&format!("{path}.crystals"), x.crystals, 0.0, 1.0);
                self.within(&format!("{path}.grain_mm"), x.grain_mm, 0.0, 5.0);
                self.within(&format!("{path}.uneven"), x.uneven, 0.0, 2.0);
                for (name, v) in
                    [("crumbs", x.crumbs), ("clumps", x.clumps), ("pellets", x.pellets)]
                {
                    self.within(&format!("{path}.{name}"), v, 0.0, 4.0);
                }
                self.within(&format!("{path}.flash_color"), x.flash_color, 0.0, 4.0);
                self.within(&format!("{path}.crystal_mm"), x.crystal_mm, 0.02, 50.0);
                let snow = Snow { density: x.density, surface: x.surface, soot: x.soot };
                let snow = Drift::new(snow)
                    .sparkling(x.crystals, x.crystal_mm * 1e-3)
                    .grained(x.grain_mm * 1e-3, x.uneven)
                    .strewn(Lies { crumbs: x.crumbs, clumps: x.clumps, lumps: x.pellets })
                    .parting(x.flash_color);
                Arc::new(snow)
            }
            s::Material::Flake(x) => {
                self.within(&format!("{path}.flake.roughness"), x.roughness, 0.005, 1.0);
                Arc::new(Flake { gloss: x.roughness })
            }
            s::Material::Fog(x) => match self.fog(&format!("{path}.fog"), x, files) {
                Some(m) => Arc::new(medium::Loose(m)),
                None => Arc::new(Diffuse::new(0.5)),
            },
            s::Material::Light(l) => {
                let glow = Glow {
                    radiance: Arc::new(self.light(&format!("{path}.light.light"), &l.light)),
                    two_sided: l.two_sided,
                };
                if l.aimed {
                    Arc::new(glow)
                } else {
                    Arc::new(Shine(glow))
                }
            }
        };
        Finish::Even(even)
    }

    /// Whether what may take any number of steps for one ray is let in here.
    fn endless(&mut self, path: &str, what: &str) -> bool {
        if !self.limits.endless {
            self.say(path, format!("{what} can take any number of steps for one ray, so this renderer doesn't take it; one on your own machine does"));
        }
        self.limits.endless
    }

    fn fog(&mut self, path: &str, x: &s::Fog, files: &dyn Files) -> Option<Arc<dyn Medium>> {
        if !self.endless(path, "fog") {
            return None;
        }
        let before = self.problems.len();
        let mut per = |field: &str, c: &s::Curve| {
            let (path, c) = (format!("{path}.{field}"), self.curve(&format!("{path}.{field}"), c));
            if let Some(nm) = (360..=830).find(|&nm| !(0.0..=1e9).contains(&c.at(nm as f64))) {
                self.say(
                    &path,
                    format!(
                        "is {:e} per metre at {nm} nm; it must be from 0 to 1e9",
                        c.at(nm as f64)
                    ),
                );
            }
            Arc::new(Baked::new(&*c)) as Curve
        };
        let (scatter, absorb) = (per("scatter", &x.scatter), per("absorb", &x.absorb));
        self.within(&format!("{path}.lean"), x.lean, -0.99, 0.99);
        let glow =
            x.glow.as_ref().map(|l| Arc::new(self.light(&format!("{path}.glow"), l)) as Curve);
        if glow.is_some()
            && x.density.is_some()
            && (360..=830).any(|nm| scatter.at(nm as f64) + absorb.at(nm as f64) <= 0.0)
        {
            self.say(&format!("{path}.glow"), "with a density, what glows has to turn or absorb a little light at every wavelength, or no ray ever stops in it");
        }
        let even: Arc<dyn Medium> = Arc::new(medium::Haze { scatter, absorb, glow, lean: x.lean });
        let density: Option<Arc<dyn medium::Density>> = match &x.density {
            None => None,
            Some(s::Density::Shader(p)) => {
                if self.blind {
                    return None;
                }
                let r = self.shader(&format!("{path}.density"), Kind::Pattern, p, files)?;
                if r.shader.stage(shader::door::Stage::Number).is_none() {
                    self.say(
                        &format!("{path}.density.shader.file"),
                        format!("{} gives a colour and no number: it exports no `number`", p.file),
                    );
                    return None;
                }
                Some(Arc::new(Dye(r)))
            }
            Some(s::Density::Grid(g)) => {
                let path = format!("{path}.density.grid");
                self.reach(&path, &[g.low.to_array(), g.high.to_array()].concat());
                // In bytes, which on a 32-bit machine run out sooner.
                let long = g
                    .size
                    .iter()
                    .try_fold(4usize, |n, k| n.checked_mul(*k as usize))
                    .filter(|n| g.size.iter().all(|k| *k >= 2) && (*n as u64) < 1 << 35);
                let Some(long) = long else {
                    self.say(
                        &format!("{path}.size"),
                        "needs at least 2 along each side, and no more in all than fit a file",
                    );
                    return None;
                };
                let bytes = match files.read(&g.file) {
                    Ok(b) => b,
                    Err(e) => {
                        self.say(&format!("{path}.file"), format!("cannot read {e}"));
                        return None;
                    }
                };
                if bytes.len() != long {
                    self.say(
                        &format!("{path}.file"),
                        format!(
                            "{} has {} bytes; {} by {} by {} numbers of 4 bytes are {}",
                            g.file,
                            bytes.len(),
                            g.size[0],
                            g.size[1],
                            g.size[2],
                            long
                        ),
                    );
                    return None;
                }
                if !self.texels(&format!("{path}.file"), long / 4, "in it") {
                    return None;
                }
                let values: Vec<f32> = bytes
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .collect();
                if let Some(i) = values.iter().position(|v| !(0.0..=1e9).contains(v)) {
                    self.say(
                        &format!("{path}.file"),
                        format!(
                            "{} is {} at number {i}, counted from 0; densities are 0 or more",
                            g.file, values[i]
                        ),
                    );
                    return None;
                }
                let made = medium::Grid::new(g.low, g.high, g.size.map(|n| n as usize), values);
                if made.is_none() {
                    self.say(&format!("{path}.high"), "must be beyond low, in x, y and z");
                }
                made.map(|m| Arc::new(m) as Arc<dyn medium::Density>)
            }
        };
        (self.problems.len() == before).then(|| match density {
            Some(density) => Arc::new(medium::Drift { of: even, density }),
            None => even,
        })
    }

    fn shape(&mut self, path: &str, shape: &s::Shape, files: &dyn Files) -> Option<Arc<dyn Shape>> {
        let before = self.problems.len();
        let mesh = |c: &mut Self, path: &str, m: MeshData| {
            if m.positions
                .iter()
                .any(|p| !(p.x.abs().max(p.y.abs()).max(p.z.abs()) <= c.limits.reach))
            {
                c.say(path, format!("has a corner beyond {:e} metres", c.limits.reach));
                None
            } else {
                match Mesh::new(m) {
                    Ok(m) => Some(Arc::new(m) as Arc<dyn Shape>),
                    Err(e) => {
                        c.say(path, e.to_string());
                        None
                    }
                }
            }
        };
        let made: Option<Arc<dyn Shape>> = match shape {
            s::Shape::Sphere(x) => {
                self.positive(&format!("{path}.sphere.radius"), x.radius);
                self.reach(
                    &format!("{path}.sphere"),
                    &[x.center.x, x.center.y, x.center.z, x.radius],
                );
                Some(Arc::new(Sphere { center: x.center, radius: x.radius }))
            }
            s::Shape::Plane(x) => {
                let normal = self.direction(&format!("{path}.plane.normal"), x.normal);
                self.reach(&format!("{path}.plane"), &x.point.to_array());
                Some(Arc::new(Plane { point: x.point, normal }))
            }
            s::Shape::Disk(x) => {
                self.positive(&format!("{path}.disk.radius"), x.radius);
                self.reach(
                    &format!("{path}.disk"),
                    &[x.center.x, x.center.y, x.center.z, x.radius],
                );
                let normal = self.direction(&format!("{path}.disk.normal"), x.normal);
                Some(Arc::new(Disk { center: x.center, normal, radius: x.radius }))
            }
            s::Shape::Quad(x) => {
                self.reach(
                    &format!("{path}.quad"),
                    &[x.corner, x.u, x.v].map(|v| v.to_array()).concat(),
                );
                let q = Quad::new(x.corner, x.u, x.v);
                if q.is_none() {
                    self.say(
                        &format!("{path}.quad"),
                        "u and v must be edges in different directions, neither of them zero",
                    );
                }
                q.map(|q| Arc::new(q) as Arc<dyn Shape>)
            }
            s::Shape::Box(x) => {
                let path = format!("{path}.box");
                for v in x.size.to_array() {
                    self.positive(&format!("{path}.size"), v);
                }
                let most = x.size.to_array().into_iter().fold(f64::INFINITY, f64::min) * 0.5;
                self.within(&format!("{path}.bevel"), x.bevel, 0.0, most);
                if self.problems.len() > before
                    || !self.triangles(&path, if x.bevel > 0.0 { 7500 } else { 12 })
                {
                    return None;
                }
                mesh(self, &path, geometry::bevelled_box(x.size, x.bevel))
            }
            s::Shape::Lathe(x) => {
                let path = format!("{path}.lathe");
                let least = if x.closed { 3 } else { 2 };
                if x.profile.len() < least {
                    self.say(&format!("{path}.profile"), format!("needs at least {least} points"));
                }
                if let Some(i) = x.profile.iter().position(|p| p[0] < 0.0) {
                    self.say(
                        &format!("{path}.profile[{i}]"),
                        "the distance from the axis cannot be negative",
                    );
                }
                if let Some(i) = x.profile.windows(2).position(|w| w[0] == w[1]) {
                    self.say(&format!("{path}.profile[{}]", i + 1), "repeats the point before it");
                }
                self.within(&format!("{path}.around"), x.around as f64, 3.0, 16_384.0);
                if self.problems.len() > before
                    || !self.triangles(
                        &path,
                        geometry::lathe_size(
                            x.profile.len(),
                            x.closed,
                            x.smooth,
                            x.around as usize,
                        ),
                    )
                {
                    return None;
                }
                mesh(
                    self,
                    &path,
                    geometry::lathe(&x.profile, x.closed, x.smooth, x.around as usize),
                )
            }
            s::Shape::Tube(x) => {
                let path = format!("{path}.tube");
                let least = if x.closed { 3 } else { 2 };
                if x.points.len() < least {
                    self.say(&format!("{path}.points"), format!("needs at least {least} points"));
                }
                if let Some(i) = x.points.windows(2).position(|w| w[0] == w[1]) {
                    self.say(&format!("{path}.points[{}]", i + 1), "repeats the point before it");
                }
                self.positive(&format!("{path}.radius"), x.radius);
                self.within(&format!("{path}.around"), x.around as f64, 3.0, 16_384.0);
                if self.problems.len() > before
                    || !self.triangles(
                        &path,
                        geometry::tube_size(x.points.len(), x.closed, x.around as usize),
                    )
                {
                    return None;
                }
                mesh(self, &path, geometry::tube(&x.points, x.closed, x.radius, x.around as usize))
            }
            s::Shape::Mesh(x) if !self.triangles(&format!("{path}.mesh"), x.triangles.len()) => {
                None
            }
            s::Shape::Mesh(x) => mesh(
                self,
                &format!("{path}.mesh"),
                MeshData {
                    positions: x.positions.clone(),
                    triangles: x.triangles.clone(),
                    normals: x.normals.clone(),
                    uvs: x.uvs.clone(),
                },
            ),
            s::Shape::Ground(x) => {
                let key = format!("{x:?}");
                if let Some(seen) = self.meshes.get(&key) {
                    return seen.clone();
                }
                let made = self.ground(&format!("{path}.ground"), x, files);
                self.meshes.insert(key, made.clone());
                made
            }
            s::Shape::Shader(x) => {
                let key = format!("{x:?}");
                if let Some(seen) = self.solids.get(&key) {
                    return seen.clone().map(|s| s.0);
                }
                let read = s::Shader { file: x.file.clone(), turns: x.turns, with: x.with.clone() };
                let made = self.shader(path, Kind::Shape, &read, files).and_then(|r| {
                    let most = shader::sculpt::Most {
                        triangles: self.room,
                        operations: self.limits.sculpting,
                    };
                    r.sculpt(x.detail, most)
                        .map_err(|m| self.say(&format!("{path}.shader"), m))
                        .ok()
                        .map(|m| (r, m))
                });
                let made = made
                    .filter(|m| self.triangles(&format!("{path}.shader"), m.1.triangles.len()))
                    .and_then(|(ready, m)| {
                        let data = MeshData {
                            positions: m.positions,
                            normals: m.normals,
                            uvs: vec![],
                            triangles: m.triangles,
                        };
                        mesh(self, &format!("{path}.shader"), data.clone())
                            .map(|s| (s, Carved { mesh: Arc::new(data), ready, made: m.made }))
                    });
                self.solids.insert(key, made.clone());
                made.map(|m| m.0)
            }
            s::Shape::Obj(file) => {
                // Objects that name the same file share one mesh.
                if let Some(seen) = self.meshes.get(file) {
                    return seen.clone();
                }
                let path = format!("{path}.obj");
                let read = files
                    .read(file)
                    .map_err(|e| format!("cannot read {e}"))
                    .and_then(|b| {
                        String::from_utf8(b).map_err(|e| format!("{file} is not text: {e}"))
                    })
                    .and_then(|t| geometry::read_obj_within(&t, self.room));
                let made = match read {
                    Ok(m) => {
                        if self.triangles(&path, m.triangles.len()) {
                            mesh(self, &path, m)
                        } else {
                            None
                        }
                    }
                    Err(e) => {
                        self.say(&path, e);
                        None
                    }
                };
                self.meshes.insert(file.clone(), made.clone());
                made
            }
        };
        made.filter(|_| self.problems.len() == before)
    }

    fn ground(&mut self, path: &str, x: &s::Ground, files: &dyn Files) -> Option<Arc<dyn Shape>> {
        if !self.endless(path, "ground") {
            return None;
        }
        let before = self.problems.len();
        self.reach(
            path,
            &[&x.low[..], &x.high, &x.near.to_array(), &[x.radius.unwrap_or(0.0)]].concat(),
        );
        if !(x.low[0] < x.high[0] && x.low[1] < x.high[1]) {
            self.say(&format!("{path}.high"), "must be beyond low, both in x and in y");
        }
        if let Some(r) = x.radius {
            self.positive(&format!("{path}.radius"), r);
        }
        self.positive(&format!("{path}.least"), x.least);
        self.within(&format!("{path}.fades"), x.fades, 0.0, 1.0);
        self.within(&format!("{path}.rings"), x.rings as f64, 0.0, 16_384.0);
        self.count(&format!("{path}.maps"), "maps", x.maps.len(), ground::MAPS);
        if let Some(r) = &x.rough {
            self.positive(&format!("{path}.rough.size"), r.size);
            self.positive(&format!("{path}.rough.height"), r.height);
            self.reach(&format!("{path}.rough"), &[r.size, r.height]);
            if !(r.keeps > 0.0 && r.keeps <= 1.0) {
                self.say(
                    &format!("{path}.rough.keeps"),
                    format!("must be more than 0 and at most 1, found {}", r.keeps),
                );
            }
        }
        if let Some(c) = &x.craters {
            self.positive(&format!("{path}.craters.size"), c.size);
            self.reach(&format!("{path}.craters"), &[c.size]);
            if !(c.crowded > 0.0 && c.crowded <= 1.0) {
                self.say(
                    &format!("{path}.craters.crowded"),
                    format!("must be more than 0 and at most 1, found {}", c.crowded),
                );
            }
        }
        if self.problems.len() > before {
            return None;
        }
        let mut maps: Vec<ground::Map> = Vec::new();
        for (i, m) in x.maps.iter().enumerate() {
            let path = format!("{path}.maps[{i}]");
            let made = self.heights(&path, m, files)?;
            let [a, b] = made.area();
            let out = |lo: [f64; 2], hi: [f64; 2]| {
                (0..2).any(|k| lo[k] < a[k] - 1e-6 * m.step || hi[k] > b[k] + 1e-6 * m.step)
            };
            if i == 0 && out(x.low, x.high) {
                self.say(&path, format!("goes from {a:?} to {b:?}; the first map has to cover all of the ground, from {:?} to {:?}", x.low, x.high));
                return None;
            }
            if i > 0 && m.step >= x.maps[i - 1].step {
                self.say(
                    &format!("{path}.step"),
                    "is no finer than the map before it; list maps from coarse to fine",
                );
                return None;
            }
            maps.push(match m.rim {
                Some(r) => {
                    self.positive(&format!("{path}.rim"), r);
                    made.rim(r)
                }
                None => made,
            });
        }
        let (up, at) = trace::relief::over(x.near, x.radius);
        let detail =
            |up: f64| ground::Detail { least: x.least, near: [at[0], at[1], up], fades: x.fades };
        let rough = x.rough.as_ref().map(|r| ground::Rough {
            size: r.size,
            height: r.height,
            keeps: r.keeps,
        });
        let craters =
            x.craters.as_ref().map(|c| ground::Craters { size: c.size, crowded: c.crowded });
        // How far above ground `near` is, by the maps.
        let above = up
            - maps
                .iter()
                .rev()
                .find(|m| {
                    let [a, b] = m.area();
                    (0..2).all(|k| at[k] >= a[k] && at[k] <= b[k])
                })
                .map_or(0.0, |m| ground::Height::at(m, at[0], at[1])[0]);
        let Some(mut made) =
            ground::Ground::new(maps, rough, craters, detail(above), x.seed as u64)
        else {
            self.say(path, "has numbers that no ground can be made of");
            return None;
        };
        if x.rings > 0 {
            let far = (0..2)
                .map(|k| (x.low[k] - at[k]).abs().max((x.high[k] - at[k]).abs()))
                .fold(0.0, f64::max);
            let (n, rings) = made.rings(x.rings as usize, far);
            if !self.texels(
                &format!("{path}.rings"),
                n.saturating_mul(n).saturating_mul(rings),
                "in rings",
            ) {
                return None;
            }
            made = made.with_rings(n, far);
        }
        let shape = trace::Relief::new(Arc::new(made), x.low, x.high, x.radius);
        if shape.is_none() {
            self.say(
                path,
                "is lower than the middle of its ball somewhere, or its heights are no numbers",
            );
        }
        shape.map(|s| Arc::new(s) as Arc<dyn Shape>)
    }

    fn heights(&mut self, path: &str, m: &s::HeightMap, files: &dyn Files) -> Option<ground::Map> {
        let before = self.problems.len();
        self.positive(&format!("{path}.step"), m.step);
        self.reach(path, &[&m.corner[..], &[m.step * m.across as f64]].concat());
        self.within(&format!("{path}.across"), m.across as f64, 4.0, 1e6);
        if self.problems.len() > before {
            return None;
        }
        let bytes = match files.read(&m.file) {
            Ok(b) => b,
            Err(e) => {
                self.say(&format!("{path}.file"), format!("cannot read {e}"));
                return None;
            }
        };
        let across = m.across as usize;
        let rows = bytes.len() / 4 / across;
        if rows < 4 || rows * across * 4 != bytes.len() {
            self.say(&format!("{path}.file"), format!("{} has {} bytes, which is not 4 or more rows of {across} heights of 4 bytes each", m.file, bytes.len()));
            return None;
        }
        if !self.texels(&format!("{path}.file"), rows * across, "in it") {
            return None;
        }
        let heights: Vec<f32> =
            bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        if let Some(i) = heights.iter().position(|h| !(h.abs() as f64 <= self.limits.reach)) {
            self.say(&format!("{path}.file"), format!("{} is {} at height {} of row {}, counted from 0; places with no height have to be filled in", m.file, heights[i], i % across, i / across));
            return None;
        }
        ground::Map::new(m.corner, m.step, across, rows, heights)
    }
    /// Sets room aside for heights, which take about as much as pixels do.
    fn texels(&mut self, path: &str, n: usize, which: &str) -> bool {
        let Some(left) = self.texels.checked_sub(n) else {
            self.say(path, format!("there are {n} heights {which} and room for {} more; all maps, rings and pictures together may have {}", self.texels, self.limits.texels));
            return false;
        };
        self.texels = left;
        true
    }

    /// Between its views a moving camera can come nearer to what it keeps sharp
    /// than at any of them.
    fn focus(&mut self, scene: &s::Scene) {
        let (c, clock) = (&scene.camera, &scene.clock);
        if !self.problems.is_empty() || c.views.len() < 2 {
            return;
        }
        let step = clock.frames.div_ceil(10_000).max(1);
        let sharp = |frame: u32| {
            let s = Shutter::angle(frame, clock.fps, clock.shutter_degrees);
            motion::view(&c.views, c.ease, s.open + 0.5 * s.duration).1
        };
        let Some((near, frame)) = (0..clock.frames)
            .step_by(step as usize)
            .map(|f| (sharp(f), f))
            .min_by(|a, b| a.0.total_cmp(&b.0))
        else {
            return;
        };
        let why = if near <= c.focal_mm * 1e-3 {
            Err("too near to focus".to_string())
        } else {
            optics(c, near, 0.03).map(drop)
        };
        if let Err(why) = why {
            self.say(".camera.views", format!("at frame {frame} the camera would have to focus at {near:.3} m: {why}; add a view there, or keep further away"));
        }
    }

    fn camera(&mut self, c: &s::Camera, files: &dyn Files) {
        if let s::Lens::Shader(o) = &c.lens {
            self.lens = self.shader(".camera.lens", Kind::Lens, &o.shader, files);
        }
        self.positive(".camera.focal_mm", c.focal_mm);
        self.positive(".camera.sensor_mm", c.sensor_mm);
        self.positive(".camera.f_number", c.f_number);
        self.within(".camera.glare", c.glare, 0.0, 1.0);
        if matches!(c.blades, 1 | 2) {
            self.say(".camera.blades", "an iris has at least 3 blades, or 0 for a circle");
        }
        if c.views.is_empty() {
            self.say(".camera.views", "needs at least one view");
        }
        self.times(".camera.views", &c.views.iter().map(|v| v.time).collect::<Vec<_>>());
        self.count(".camera.views", "views", c.views.len(), self.limits.keys);
        for (i, v) in c.views.iter().enumerate() {
            if self.problems.len() >= MISTAKES {
                return;
            }
            let path = format!(".camera.views[{i}]");
            self.reach(
                &path,
                &[v.eye, v.target, v.focus.unwrap_or(v.target)].map(|v| v.to_array()).concat(),
            );
            let ahead = v.target - v.eye;
            if !finite_positive(ahead.length()) {
                self.say(&path, "eye and target are the same point");
            } else if v.up.cross(ahead).length() < 1e-9 * v.up.length() * ahead.length()
                || !finite_positive(v.up.length())
            {
                self.say(&path, "looks straight along up; choose another up, such as [0, 1, 0]");
            }
            let sharp = (v.focus.unwrap_or(v.target) - v.eye).dot(ahead) / ahead.length();
            if sharp <= c.focal_mm * 1e-3 {
                self.say(
                    &format!("{path}.focus"),
                    "is behind the camera or closer than the lens can focus",
                );
            } else if self.problems.is_empty() && c.lens == s::Lens::DoubleGauss {
                if let Err(why) = optics(c, sharp, 0.03) {
                    self.say(".camera", format!("this double gauss cannot reach f/{} focused at {sharp:.3} m: {why}; stop down or move back", c.f_number));
                }
            }
        }
    }
}

fn iris(c: &s::Camera) -> Iris {
    if c.blades < 3 {
        Iris::ROUND
    } else {
        Iris::new(c.blades, 0.3, 0.2)
    }
}

fn optics(c: &s::Camera, focus: f64, reach: f64) -> Result<Optics, String> {
    let iris = iris(c);
    let focal = c.focal_mm * 1e-3;
    Ok(match c.lens {
        s::Lens::Ideal | s::Lens::Shader(_) => {
            Optics::Thin { focal, f_stop: c.f_number, focus, iris }
        }
        s::Lens::DoubleGauss => {
            // This lens takes its focus from the film; ours is from its front
            // glass, where the eye is. See where it lands, and correct.
            let make = |from_film: f64| {
                Elements::new(&DOUBLE_GAUSS, focal, c.f_number, from_film, iris, reach)
            };
            let mut from_film = focus + focal;
            for _ in 0..4 {
                from_film += focus - sharp_at(make(from_film)?);
            }
            let lens = make(from_film)?;
            Optics::Elements(Arc::new(if c.fringes { lens.chromatic() } else { lens }))
        }
    })
}

/// How far in front of the lens rays from the middle of the film cross the
/// axis, on average over the opening.
fn sharp_at(lens: Elements) -> f64 {
    let view = Viewpoint {
        eye: vec3(0.0, 0.0, 0.0),
        right: vec3(1.0, 0.0, 0.0),
        up: vec3(0.0, 1.0, 0.0),
        forward: vec3(0.0, 0.0, 1.0),
    };
    let body = Body {
        rig: look::camera::tripod(view),
        width: 0.036,
        height: 0.024,
        shutter: Shutter::FROZEN,
        optics: Optics::Elements(Arc::new(lens)),
    };
    let (cross, slope) = (0..256)
        .filter_map(|k| {
            body.ray([0.5, 0.5], &Wavelengths::sample(0.5), &mut Rng::stratified(0, 0, 0, k))
        })
        .fold((0.0, 0.0), |(c, s), (ray, _)| {
            // Slopes of the ray against z; least squares for where they vanish.
            let (sx, sy) = (ray.dir.x / ray.dir.z, ray.dir.y / ray.dir.z);
            (
                c - ray.origin.x * sx - ray.origin.y * sy + ray.origin.z * (sx * sx + sy * sy),
                s + sx * sx + sy * sy,
            )
        });
    cross / slope
}

/// A shader's lens as `look` takes one.
struct Bent(Arc<shader::lens::Lens>);
impl look::camera::Lens for Bent {
    fn ray(&self, film: [f64; 2], uv: [f64; 2], l: &Wavelengths) -> Option<(Vec3, Vec3, f64)> {
        self.0
            .ray(film.map(|v| v as f32), under(uv), l.0.map(|v| v as f32))
            .filter(|r| r.weight > 0.0)
            .map(|r| (r.from, r.dir, r.weight))
    }
    fn rays(
        &self,
        film: &[[f64; 2]; 8],
        uv: &[[f64; 2]; 8],
        l: &[Wavelengths; 8],
        on: u32,
    ) -> [Option<(Vec3, Vec3, f64)>; 8] {
        self.0
            .rays(
                &film.map(|f| f.map(|v| v as f32)),
                &uv.map(under),
                &l.map(|l| l.0.map(|v| v as f32)),
                on,
            )
            .map(|r| r.filter(|r| r.weight > 0.0).map(|r| (r.from, r.dir, r.weight)))
    }
    fn connect(&self, q: Vec3, uv: [f64; 2], l: &Wavelengths) -> Option<([f64; 2], Vec3, f64)> {
        self.0.connect(q, under(uv), l.0.map(|v| v as f32)).map(|s| (s.film, s.from, s.weight))
    }
    fn connects(&self) -> bool {
        self.0.returns
    }
    fn disperses(&self) -> bool {
        self.0.parts
    }
    fn focal_length(&self) -> f64 {
        self.0.asked.focal
    }
}
/// Rounded down, so that it never becomes 1.
fn under(uv: [f64; 2]) -> [f32; 2] {
    uv.map(|u| ((u * 16_777_216.0).floor() / 16_777_216.0) as f32)
}

/// Files up to a size.
struct Capped<'a> {
    files: &'a dyn Files,
    most: usize,
}
impl Files for Capped<'_> {
    fn read(&self, name: &str) -> std::io::Result<Vec<u8>> {
        let bytes = self.files.read(name)?;
        if bytes.len() > self.most {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "{}: has {} bytes; the most is {}",
                    short(name, 60),
                    bytes.len(),
                    self.most
                ),
            ));
        }
        Ok(bytes)
    }
}

/// Lets a shared curve go where an owned one is wanted.
struct Shared(Curve);
impl SpectralFn for Shared {
    fn at(&self, nm: f64) -> f64 {
        self.0.at(nm)
    }
}

/// Where in the text a path such as `.objects[2].shape` starts; the closest
/// parent when the field was left out.
fn locate(root: &Node, path: &str) -> Spot {
    let mut node = root;
    for step in path.replace('[', ".[").split('.').filter(|s| !s.is_empty()) {
        let next = match (&node.value, step.strip_prefix('[').and_then(|s| s.strip_suffix(']'))) {
            (Json::List(l), Some(i)) => i.parse::<usize>().ok().and_then(|i| l.get(i)),
            (Json::Object(o), None) => o.iter().find(|f| f.0 == step).map(|f| &f.1),
            _ => None,
        };
        let Some(next) = next else { break };
        node = next;
    }
    node.spot
}

impl Stage {
    /// Reads and checks a scene; files it names come from `files`, such as a folder.
    pub fn read(text: &str, files: impl Files) -> Result<Stage, Vec<Problem>> {
        Stage::read_within(text, files, &Limits::OPEN)
    }
    /// Without trying whether shaders' light is honest, for callers that do so themselves.
    pub fn read_trusting(text: &str, files: impl Files) -> Result<Stage, Vec<Problem>> {
        Stage::read_all(text, files, &[], &Limits::OPEN, true, None)
    }

    /// As `read`, for a scene that may ask for no more than `limits`.
    pub fn read_within(
        text: &str,
        files: impl Files,
        limits: &Limits,
    ) -> Result<Stage, Vec<Problem>> {
        Stage::read_all(text, files, &[], limits, false, None)
    }

    /// As `read_within`. `trusting` leaves out the trial of whether shaders' light
    /// is honest, which takes half a second, and nothing else: every other check
    /// is made. Only for code that has tried this very scene, with these very
    /// files, by reading it once without; never on a stranger's word.
    pub fn read_with(
        text: &str,
        files: impl Files,
        limits: &Limits,
        trusting: bool,
    ) -> Result<Stage, Vec<Problem>> {
        Stage::read_all(text, files, &[], limits, trusting, None)
    }

    /// As `read_with`, with every shader made ready by `ready`, so that its stages may
    /// run elsewhere: a shape's and a sky's already run while this reads.
    pub fn read_placing(
        text: &str,
        files: impl Files,
        limits: &Limits,
        trusting: bool,
        ready: Readying,
    ) -> Result<Stage, Vec<Problem>> {
        Stage::read_all(text, files, &[], limits, trusting, Some(ready))
    }

    /// `folders` hold more materials, for names that the scene's own folder has
    /// no file for. Each ends in `/`.
    pub fn read_from(
        text: &str,
        files: impl Files,
        folders: &[String],
        limits: &Limits,
    ) -> Result<Stage, Vec<Problem>> {
        Stage::read_all(text, files, folders, limits, false, None)
    }

    fn read_all(
        text: &str,
        files: impl Files,
        folders: &[String],
        limits: &Limits,
        trusting: bool,
        ready: Option<Readying>,
    ) -> Result<Stage, Vec<Problem>> {
        let files: &dyn Files = &Capped { files: &files, most: limits.file };
        let root = s::tree_within(text, limits)?;
        let mut scene = s::read(&root)?;
        let mut c = Check { trusting, ..Check::new(&root, limits) };
        if let Some(r) = ready {
            c.ready = r;
        }
        let film = &scene.film;
        for (field, v, most) in [
            (".film.samples", film.samples as f64, limits.samples as f64),
            (".film.bounces", film.bounces as f64, limits.bounces as f64),
            (".film.light_paths", film.from_lamps(), limits.light_paths),
            (".clock.frames", scene.clock.frames as f64, limits.frames as f64),
        ] {
            if v > most {
                c.say(field, format!("goes up to {most}, found {v:?}"));
            }
        }
        if film.width as u64 * film.height as u64 > limits.pixels {
            c.say(
                ".film.width",
                format!(
                    "{} by {} is {} pixels; the most is {}",
                    film.width,
                    film.height,
                    film.width as u64 * film.height as u64,
                    limits.pixels
                ),
            );
        }
        c.count(".objects", "objects", scene.objects.len(), limits.objects);
        c.count(".materials", "materials", scene.materials.len(), limits.materials);
        for (path, n) in scene
            .materials
            .keys()
            .map(|k| (".materials", k))
            .chain(scene.objects.iter().map(|o| (".objects", &o.name)))
        {
            c.count(path, "characters in a name", n.len(), limits.name);
        }
        if !c.problems.is_empty() {
            return Err(c.problems);
        }
        let written = scene.materials.clone();
        // A file is checked on its own, so that a mistake is shown where it is.
        let spent = std::cell::Cell::new(0);
        let check = |file: &Node, m: &s::Material| {
            let mut c = Check { blind: true, ..Check::new(file, limits) };
            spent.set(spent.get() + work(m));
            if spent.get() > limits.prepared {
                c.say(".material", "there are more rough and coated materials in this scene than there is time to get ready");
            } else {
                c.material(".material", m, files);
            }
            c.problems
        };
        let mut library = Library::new(files, folders, limits, &check);
        c.names(&mut scene, &mut library);
        let (used, named) = (library.used(), c.problems.len());
        c.count(".materials", "materials", scene.materials.len(), limits.materials);
        // Coats whose roughness a pattern says share what they get ready, one for each index.
        let mut known = std::collections::BTreeSet::new();
        let mut first = |m: &s::Material| match m {
            s::Material::Glossy(g @ s::Glossy { roughness: s::Rough::Pattern(_), .. }) => {
                known.insert(g.index.to_bits())
            }
            _ => true,
        };
        let prepared =
            scene.materials.values().map(|m| if first(m) { work(m) } else { 10 }).sum::<usize>()
                + if let s::Sky::Shader(_) = scene.sky { 10 } else { 0 }
                + if let s::Lens::Shader(_) = scene.camera.lens { 10 } else { 0 }
                + if scene.camera.lens == s::Lens::DoubleGauss {
                    5 * scene.camera.views.len()
                } else {
                    0
                };
        if prepared > limits.prepared {
            c.say(".materials", format!("rough glass, coats and views through a real lens take work to get ready; these come to {prepared} and the most is {}", limits.prepared));
        }
        // Past these there is no point in building anything.
        if c.problems.len() > named {
            return Err(c.problems);
        }
        for (name, v) in [("width", scene.film.width), ("height", scene.film.height)] {
            c.within(&format!(".film.{name}"), v as f64, 1.0, 32_768.0);
        }
        c.within(".film.samples", scene.film.samples as f64, 1.0, 1e9);
        c.within(".clock.fps", scene.clock.fps, 1e-3, 1e6);
        c.within(".clock.shutter_degrees", scene.clock.shutter_degrees, 0.0, 360.0);
        c.positive(".exposure.iso", scene.exposure.iso);
        if !(scene.film.from_lamps() >= 0.0) {
            c.say(".film.light_paths", "must be 0 or more");
        }
        c.within(".exposure.white_kelvin", scene.exposure.white_kelvin, 1000.0, 40_000.0);
        c.camera(&scene.camera, files);
        c.focus(&scene);
        let mut sky = c.sky(&scene.sky);
        let mut heaven = None;
        if let s::Sky::Shader(x) = &scene.sky {
            if let Some(r) = c.shader(".sky", Kind::Sky, x, files) {
                match Heaven::new(r, 0.0) {
                    Ok(h) => {
                        let h = Arc::new(h);
                        heaven = Some(h.clone());
                        sky = h;
                    }
                    Err(m) => c.say(".sky.shader", m),
                }
            }
        }
        c.within(".sky_seen", scene.sky_seen, 0.0, 1e6);
        sky = Seen::of(sky, &scene);
        let materials: BTreeMap<String, Finish> = scene
            .materials
            .iter()
            .map(|(k, m)| (k.clone(), c.material(&format!(".materials.{k}"), m, files)))
            .collect();
        for (k, m) in &scene.materials {
            if let s::Material::Shader(x) = m {
                if let Some(r) = c.shader(&format!(".materials.{k}"), Kind::Material, x, files) {
                    c.shaders.insert(k.clone(), r);
                }
            }
        }
        let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
        let (mut shapes, mut lays) = (Vec::new(), Vec::new());
        for (i, o) in scene.objects.iter().enumerate() {
            if c.problems.len() >= MISTAKES {
                break;
            }
            let path = format!(".objects[{i}]");
            c.count(&format!("{path}.place"), "places", o.place.len(), limits.keys);
            if let Some(j) = seen.insert(&o.name, i) {
                c.say(
                    &format!("{path}.name"),
                    format!("objects[{j}] is already called {:?}; give each its own name", o.name),
                );
            }
            c.times(&format!("{path}.place"), &o.place.iter().map(|k| k.time).collect::<Vec<_>>());
            for (k, p) in o.place.iter().enumerate() {
                c.reach(
                    &format!("{path}.place[{k}]"),
                    &[p.scale.to_array(), p.move_to.to_array()].concat(),
                );
                if p.scale.to_array().iter().any(|v| !finite_positive(v.abs())) {
                    c.say(&format!("{path}.place[{k}].scale"), "cannot be 0 on any axis");
                }
                for (t, turn) in p.turns.iter().enumerate() {
                    c.direction(&format!("{path}.place[{k}].turns[{t}].axis"), turn.axis);
                }
            }
            let made = c.shape(&format!("{path}.shape"), &o.shape, files);
            lays.push(match (&made, materials.get(&o.material)) {
                (Some(made), Some(m)) if m.pictured().is_some() => {
                    c.lay(&path, &o.shape, &**made, m.pictured().flatten(), &o.material)
                }
                _ => None,
            });
            if let (
                s::Shape::Quad(_) | s::Shape::Disk(_) | s::Shape::Ground(_),
                Some(s::Material::Fog(_)),
            ) = (&o.shape, scene.materials.get(&o.material))
            {
                c.say(&format!("{path}.material"), "is a fog, which needs a closed shape to fill, such as a box or a sphere, or a plane to lie under");
            }
            shapes.extend(made);
        }
        let solids = scene
            .objects
            .iter()
            .map(|o| {
                if let s::Shape::Shader(x) = &o.shape {
                    c.solids.get(&format!("{x:?}")).cloned().flatten().map(|m| m.1)
                } else {
                    None
                }
            })
            .collect();
        if c.problems.is_empty() {
            Ok(Stage {
                scene,
                written,
                used,
                shapes,
                solids,
                dyes: materials
                    .iter()
                    .filter_map(|(k, m)| {
                        let m = if let Finish::Worn { over: Some(o), .. } = m { o } else { m };
                        if let Finish::Dyed { ready, .. } = m {
                            Some((k.clone(), ready.clone()))
                        } else {
                            None
                        }
                    })
                    .collect(),
                rubs: materials
                    .iter()
                    .filter_map(|(k, m)| {
                        if let Finish::Worn { ready, .. } = m {
                            Some((k.clone(), ready.clone()))
                        } else {
                            None
                        }
                    })
                    .collect(),
                materials,
                lays,
                sky,
                shaders: c.shaders,
                heaven,
                glass: c.lens,
                lenses: Default::default(),
            })
        } else {
            Err(c.problems)
        }
    }

    /// Puts another material in the place of a named one. False if there is none.
    pub fn paint(&mut self, name: &str, material: Arc<dyn Material>) -> bool {
        // A shader would come first; see `world`.
        self.shaders.remove(name);
        self.dyes.remove(name);
        self.rubs.remove(name);
        self.materials.get_mut(name).map(|m| *m = Finish::Even(material)).is_some()
    }

    pub fn shutter(&self, frame: u32) -> (f64, f64) {
        let c = &self.scene.clock;
        let open = frame as f64 / c.fps;
        (open, open + c.shutter_degrees / 360.0 / c.fps)
    }

    /// Everything as it is while the shutter is open for `frame`.
    pub fn world(&self, frame: u32) -> World {
        let shutter = self.shutter(frame);
        let eye = self.eye(frame);
        let who = std::cell::OnceCell::new();
        let objects = self
            .scene
            .objects
            .iter()
            .zip(&self.shapes)
            .zip(&self.lays)
            .map(|((o, shape), lay)| {
                let mut own: Option<Own> = None;
                let shape = if o.place.is_empty() {
                    shape.clone()
                } else {
                    let keys =
                        moments(shutter).map(|t| (t, motion::pose(&o.place, o.ease, t))).collect();
                    // Checked scales and rising times leave nothing to refuse.
                    match Instance::moving(shape.clone(), keys, shutter) {
                        Ok(i) => {
                            if lay.is_some()
                                || self.dyes.contains_key(&o.material)
                                || self.rubs.contains_key(&o.material)
                            {
                                let i = i.clone();
                                own = Some(Arc::new(move |p, t| i.own(p, t)));
                            }
                            Arc::new(i)
                        }
                        Err(e) => unreachable!("{}: {e}", o.name),
                    }
                };
                let material = match (&self.materials[&o.material], lay) {
                    _ if self.shaders.contains_key(&o.material) => Arc::new(Custom {
                        ready: self.shaders[&o.material].clone(),
                        home: self.home(o, frame),
                    })
                        as Arc<dyn Material>,
                    (Finish::Even(m), _) => {
                        match m.as_any().and_then(|m| m.downcast_ref::<Drift>()) {
                            Some(snow) => {
                                Arc::new(snow.seen(who.get_or_init(|| self.who(frame)).clone()))
                            }
                            None => m.clone(),
                        }
                    }
                    (Finish::Worn { ready, body, over }, lay) => {
                        let paint =
                            over.as_ref().and_then(|o| o.paint(lay, eye, &own)).map(|p| p.0);
                        let focuses = matches!(**body, Stuff::Metal { .. })
                            && ready.middle() <= look::worn::FOCUSES;
                        Arc::new(Worn {
                            rub: Rub { amount: Arc::new(Dye(ready.clone())), eye: told(eye), own },
                            body: body.clone(),
                            paint,
                            focuses,
                        })
                    }
                    (m, lay) => {
                        let (paint, under) = m.paint(lay, eye, &own).unwrap_or_else(|| {
                            unreachable!("{}: checked when it was read", o.name)
                        });
                        Arc::new(Painted { paint, under: under.clone() })
                    }
                };
                Object { shape, material }
            })
            .collect();
        let sky = match self.heaven(frame) {
            Some(h) if h.ready.shader.tells_time() => Seen::of(h, &self.scene),
            _ => self.sky.clone(),
        };
        let mut world = World::new(objects, sky);
        // A lamp from a shader may glow from a few cracks alone.
        world.map_lamps(0.5 * (shutter.0 + shutter.1), |i| {
            self.looks(&self.scene.objects[i as usize].material)
        });
        world
    }
    /// How often to look at a lamp of this material for where it is bright: as
    /// often as lamps share out, or not at all if a slow shader takes too long.
    pub fn looks(&self, material: &str) -> u32 {
        let glows = |m: &str| {
            self.shaders.get(m).filter(|r| r.shader.stage(shader::door::Stage::Glow).is_some())
        };
        let Some(ready) = glows(material) else { return 0 };
        let lamps =
            self.scene.objects.iter().filter(|o| glows(&o.material).is_some()).count().max(1)
                as u64;
        let most = (glow::LOOKS as u64).min(600_000_000 / ready.shader.price().max(1)) / lamps;
        if most < glow::FEWEST as u64 {
            0
        } else {
            most as u32
        }
    }
    /// What a material is made of whose roughness a pattern says.
    pub fn worn(&self, name: &str) -> Option<&Stuff> {
        match self.materials.get(name)? {
            Finish::Worn { body, .. } => Some(body),
            _ => None,
        }
    }
    /// The shader's sky, aimed at as it is in the middle of a frame.
    pub fn heaven(&self, frame: u32) -> Option<Arc<Heaven>> {
        let h = self.heaven.as_ref()?;
        if !h.ready.shader.tells_time() {
            return Some(h.clone());
        }
        let (open, shut) = self.shutter(frame);
        Some(Arc::new(
            Heaven::new(h.ready.clone(), 0.5 * (open + shut)).expect("it was one before"),
        ))
    }

    /// The picture on an object, how it lies, and how fast the shape's uvs change
    /// per metre; `None` for one that is the same all over.
    pub fn painting(&self, object: usize) -> Option<(&Arc<Texture>, Lay, [f64; 2])> {
        let (lay, per_metre) = self.lays[object]?;
        match self.materials.get(&self.scene.objects[object].material) {
            Some(Finish::Painted { texture, .. }) => Some((texture, lay, per_metre)),
            _ => None,
        }
    }

    /// How finely textures are seen in this frame.
    pub fn eye(&self, frame: u32) -> Eye {
        let (c, (open, shut)) = (&self.scene.camera, self.shutter(frame));
        let at = motion::view(&c.views, c.ease, 0.5 * (open + shut)).0.translate;
        Eye {
            at,
            pixel: c.sensor_mm / c.focal_mm / self.scene.film.width as f64,
            samples: self.scene.film.samples as f64,
        }
    }
    /// The same for snow, whose crystals flash straight at the camera.
    fn who(&self, frame: u32) -> look::sparkle::Eye {
        let c = &self.scene.camera;
        look::sparkle::Eye {
            rig: self.camera(frame).rig,
            lens: c.focal_mm * 1e-3 / c.f_number,
            pixel: self.eye(frame).pixel,
        }
    }
    /// What to tell people when shaders lost light: how often, and which. `lost`
    /// gives a count for a material's shader, out of `rays` that met something.
    pub fn lost(&self, lost: impl Fn(&Ready) -> u64) -> Vec<String> {
        let mut said = std::collections::BTreeSet::new();
        let sky = self.heaven.iter().map(|h| {
            let file = match &self.scene.sky {
                s::Sky::Shader(x) => x.file.as_str(),
                _ => "the sky",
            };
            (file, &h.ready)
        });
        let file = |name: &'_ String| match &self.scene.materials[name] {
            s::Material::Shader(x)
            | s::Material::Matte(s::Matte { color: s::Paint::Pattern(s::Pattern { shader: x }) })
            | s::Material::Glossy(s::Glossy {
                color: s::Paint::Pattern(s::Pattern { shader: x }),
                ..
            }) => x.file.as_str(),
            _ => "a shader",
        };
        let lens = self.glass.iter().map(|r| {
            (
                match &self.scene.camera.lens {
                    s::Lens::Shader(o) => o.shader.file.as_str(),
                    _ => "the lens",
                },
                r,
            )
        });
        let rubs = self.rubs.iter().map(|(name, r)| {
            (
                match &self.scene.materials[name] {
                    s::Material::Metal(s::Metal { roughness: s::Rough::Pattern(x), .. })
                    | s::Material::Glossy(s::Glossy { roughness: s::Rough::Pattern(x), .. }) => {
                        x.shader.file.as_str()
                    }
                    _ => "a shader",
                },
                r,
            )
        });
        self.shaders.iter().chain(&self.dyes).map(|(name, r)| (file(name), r)).chain(rubs).chain(sky).chain(lens).filter(|(_, r)| said.insert((r.shader.hash, r.shader.turns))).filter_map(|(file, r)| {
            (lost(r) > 0).then(|| format!("{file} lost light {} times: its loops ran out of their {} turns, or it met what would stop a program; those places are too dark", lost(r), r.shader.turns))
        }).collect()
    }
    /// Where an object is in the middle of the exposure, for its shader.
    fn home(&self, o: &s::Object, frame: u32) -> Home {
        let ((open, shut), c, f) = (self.shutter(frame), &self.scene.camera, &self.scene.film);
        let middle = 0.5 * (open + shut);
        let (pose, (view, focus)) =
            (motion::pose(&o.place, o.ease, middle), motion::view(&c.views, c.ease, middle));
        let (axis, k) = (|x, y, z| pose.rotate.rotate(vec3(x, y, z)), pose.scale);
        let back = 1.0 / (1.0 / (c.focal_mm * 1e-3) - 1.0 / focus);
        Home {
            axes: [axis(1.0, 0.0, 0.0) / k.x, axis(0.0, 1.0, 0.0) / k.y, axis(0.0, 0.0, 1.0) / k.z],
            origin: pose.translate,
            scale: k.x.abs(),
            eye: view.translate,
            pixel: c.sensor_mm * 1e-3 / (back * f.width as f64),
        }
    }

    pub fn camera(&self, frame: u32) -> Body {
        let c = &self.scene.camera;
        let clock = &self.scene.clock;
        let shutter = Shutter::angle(frame, clock.fps, clock.shutter_degrees);
        let aspect = self.scene.film.width as f64 / self.scene.film.height as f64;
        let (width, height) = (c.sensor_mm * 1e-3, c.sensor_mm * 1e-3 / aspect);
        let focus = motion::view(&c.views, c.ease, shutter.open + 0.5 * shutter.duration).1;
        let (views, ease) = (c.views.clone(), c.ease);
        let look = move |t: f64| {
            let p = motion::view(&views, ease, t).0;
            let axis = |v| p.rotate.rotate(v);
            Viewpoint {
                eye: p.translate,
                right: axis(vec3(1.0, 0.0, 0.0)),
                up: axis(vec3(0.0, 1.0, 0.0)),
                forward: axis(vec3(0.0, 0.0, -1.0)),
            }
        };
        // A camera that stays put need not be worked out for every ray.
        let rig: look::camera::Rig = if c.views.len() == 1 || shutter.duration == 0.0 {
            look::camera::tripod(look(shutter.open))
        } else {
            let marks: Vec<(f64, Viewpoint)> =
                moments(self.shutter(frame)).map(|t| (t, look(t))).collect();
            Arc::new(move |t| between(&marks, t))
        };
        if let Some(ready) = &self.glass {
            let asked = Asked {
                width,
                height,
                focal: c.focal_mm * 1e-3,
                radius: c.focal_mm * 1e-3 / (2.0 * c.f_number),
                focus,
            };
            return Body {
                rig,
                width,
                height,
                shutter,
                optics: Optics::Other(Arc::new(Bent(self.bent(ready, asked)))),
            };
        }
        // Every frame of a scene was checked. One past its end, or between the
        // frames tried of a very long one, goes on with an ideal lens.
        let glass = optics(c, focus, 0.5 * width.hypot(height)).unwrap_or(Optics::Thin {
            focal: c.focal_mm * 1e-3,
            f_stop: c.f_number,
            focus,
            iris: iris(c),
        });
        Body { rig, width, height, shutter, optics: glass }
    }

    /// The shader's lens, if it has one, as `camera` has it in this frame.
    pub fn lens(&self, frame: u32) -> Option<Arc<shader::lens::Lens>> {
        self.glass.as_ref()?;
        self.camera(frame);
        self.lenses.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|l| l.clone())
    }
    /// Trying a lens out takes a while, and most cameras stay as they are.
    fn bent(&self, ready: &Ready, asked: Asked) -> Arc<shader::lens::Lens> {
        let mut last = self.lenses.lock().unwrap_or_else(|e| e.into_inner());
        match &*last {
            Some(l) if l.asked == asked => l.clone(),
            _ => {
                let l = Arc::new(shader::lens::Lens::new(ready.clone(), asked));
                *last = Some(l.clone());
                l
            }
        }
    }

    /// The shutter time that sets brightness; a frozen clock counts as 180 degrees.
    fn exposed(&self) -> f64 {
        let c = &self.scene.clock;
        (if c.shutter_degrees > 0.0 { c.shutter_degrees } else { 180.0 }) / 360.0 / c.fps
    }

    pub fn exposure(&self) -> Exposure {
        let e = &self.scene.exposure;
        Exposure {
            iso: e.iso,
            shutter: self.exposed(),
            f_stop: self.scene.camera.f_number,
            stops: e.stops,
        }
    }

    pub fn grade(&self) -> Grade {
        let mut grade = Grade::new(self.exposure());
        grade.hue = match self.scene.exposure.hue {
            s::Hue::Kept => Hue::Kept,
            s::Hue::Bent => Hue::Bent,
        };
        let kelvin = self.scene.exposure.white_kelvin;
        // Exactly D65 when left alone, since 6504 K on the Planck curve is a little pinker.
        if kelvin != 6504.0 {
            let [x, y, z] = look::color::integrate(&Blackbody { kelvin });
            grade.white = [x / (x + y + z), y / (x + y + z)];
        }
        grade
    }

    pub fn settings(&self, frame: u32) -> trace::Settings {
        let f = &self.scene.film;
        trace::Settings {
            width: f.width as usize,
            height: f.height as usize,
            samples: f.samples,
            seed: f.seed as u64,
            max_depth: f.bounces,
            frame,
            light_paths: f.from_lamps(),
            weigh: f.light_paths.is_none(),
            spread: f.adaptive && f.spread,
            gather: f.gather,
            adaptive: f.adaptive,
            sensor: match f.sensor {
                s::Sensor::Eye => Arc::new(CieXyz),
                s::Sensor::Canon5dMarkIv => Arc::new(Response::canon_5d_mark_iv().clone()),
            },
            tracer: Some(Arc::new(stream::Stream::default())),
            ..trace::Settings::default()
        }
    }
}

/// Straight lines between viewpoints a few milliseconds apart.
fn between(marks: &[(f64, Viewpoint)], t: f64) -> Viewpoint {
    let i = marks.partition_point(|m| m.0 <= t).clamp(1, marks.len() - 1);
    let ((t0, a), (t1, b)) = (marks[i - 1], marks[i]);
    let f = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
    let mix = |x: Vec3, y: Vec3| x * (1.0 - f) + y * f;
    let forward = mix(a.forward, b.forward).normalized();
    let right = forward.cross(mix(a.up, b.up)).normalized();
    Viewpoint { eye: mix(a.eye, b.eye), right, up: right.cross(forward), forward }
}

/// Instants that follow a curved path through one shutter opening closely.
fn moments((open, shut): (f64, f64)) -> impl Iterator<Item = f64> {
    let n = if shut > open { 8 } else { 0 };
    (0..=n).map(move |i| if n == 0 { open } else { open + (shut - open) * i as f64 / n as f64 })
}
