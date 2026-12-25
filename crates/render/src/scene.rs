//! The scene format: typed data with a text form. Metres, seconds, degrees,
//! nanometres and cd/m², z up. `render manual` prints every type from here.

use crate::{choice, record, words};
use spectra::{vec3, Vec3};
use std::collections::BTreeMap;

record! {
    /// Everything needed to render a picture or a clip.
    Scene {
        /// free text for people
        note: String = String::new(),
        film: Film = Film::default(),
        clock: Clock = Clock::default(),
        camera: Camera,
        exposure: Exposure = Exposure::default(),
        /// light from beyond all objects
        sky: Sky = Sky::Even(Light { color: Curve::Flat(1.0), nits: 0.0 }),
        /// how bright the camera sees the sky, for each unit of the light it casts:
        /// 0.1 for a tenth, 0 for black. No real sky does this. Only what is seen
        /// straight from the camera changes; the light on everything, mirrors and
        /// what shows through glass stay as they are
        sky_seen: f64 = 1.0,
        /// named here, used by objects
        materials: BTreeMap<String, Material>,
        objects: Vec<Object>,
    }
}

record! {
    /// Picture size and how long to work on it.
    Film {
        width: u32 = 960,
        height: u32 = 540,
        /// paths per pixel, on average
        samples: u32 = 128,
        /// more of them where it is noisy
        adaptive: bool = true,
        /// most bounces per path
        bounces: u32 = 16,
        seed: u32 = 0,
        /// paths per pixel started at the lamps, for caustics; without it a sixth
        /// of `samples` and at least 16, unless a quick look at the scene
        /// (`trace::weigh`) says that more or fewer leave less noise for the time
        light_paths: Option<f64> = None,
        /// where metal or glass shows a matte surface that metal or glass throws
        /// light on, trade most of the noise there for a blur: that light spreads
        /// by about a pixel, less as samples go up; false leaves nothing blurred
        gather: bool = true,
        /// with `adaptive`: where one path in a hundred meets a small lamp, over
        /// several polished surfaces, share what it found among pixels like its
        /// own
        spread: bool = true,
        /// clean up the remaining noise
        denoise: bool = true,
        /// hold back where a surface has fine relief, such as printed layers; for
        /// scenes that are sharp throughout
        keep_relief: bool = false,
        /// what turns light into colour
        sensor: Sensor = Sensor::Eye,
        /// the grain that counting photons leaves, at the exposure's ISO
        grain: bool = false,
    }
}
impl Film {
    /// Lamps seen by way of two polished surfaces come of light paths alone, so
    /// more samples only clean them if light paths grow along.
    pub fn from_lamps(&self) -> f64 {
        self.light_paths.unwrap_or((self.samples as f64 / 6.0).max(16.0))
    }
}
impl Default for Film {
    fn default() -> Self {
        Film {
            width: 960,
            height: 540,
            samples: 128,
            adaptive: true,
            bounces: 16,
            seed: 0,
            light_paths: None,
            gather: true,
            spread: true,
            denoise: true,
            keep_relief: false,
            sensor: Sensor::Eye,
            grain: false,
        }
    }
}

words! {
    Sensor {
        /// the CIE 1931 standard observer
        "eye" => Eye,
        /// measured response of a Canon EOS 5D Mark IV
        "canon 5d mark iv" => Canon5dMarkIv,
    }
}

record! {
    /// Frame n shows time n / fps.
    Clock {
        fps: f64 = 24.0,
        frames: u32 = 1,
        /// 180 keeps the shutter open for half of each frame
        shutter_degrees: f64 = 180.0,
    }
}
impl Default for Clock {
    fn default() -> Self {
        Clock { fps: 24.0, frames: 1, shutter_degrees: 180.0 }
    }
}

record! {
    Camera {
        /// focal length for a full-frame sensor of this width
        focal_mm: f64 = 50.0,
        sensor_mm: f64 = 36.0,
        /// smaller blurs more, and lets in more light
        f_number: f64 = 8.0,
        lens: Lens = Lens::Ideal,
        /// part colours at edges and in blur, as real glass does; only for
        /// `double gauss`, which hardly shows it, and it takes more samples
        fringes: bool = false,
        /// the share of all light that the lens scatters, so that lamps glow: a clean
        /// lens has about 0.01, a mist filter 0.1 and more. Added once noise is removed
        glare: f64 = 0.0,
        /// iris blades, at least 3; 0 is a perfect circle
        blades: u32 = 0,
        ease: Ease = Ease::Smooth,
        /// one for a fixed camera, more to move it
        views: Vec<View>,
    }
}

/// One of ours, or a shader's.
#[derive(Clone, Debug, PartialEq)]
pub enum Lens {
    Ideal,
    DoubleGauss,
    Shader(Optic),
}
words! {
    OurLens {
        "ideal" => Ideal,
        /// a 1950s design traced glass by glass, with its real flaws
        "double gauss" => DoubleGauss,
    }
}
record! {
    /// A lens that a small Wasm file gives, one that exports `ray`. It is told
    /// the focal length, opening and focus; blades are its own affair.
    Optic { shader: Shader }
}
impl crate::data::Data for Lens {
    fn read(n: &crate::json::Node, path: &str, p: &mut crate::data::Problems) -> Option<Self> {
        if let crate::json::Json::Object(_) = n.value {
            return Optic::read(n, path, p).map(Lens::Shader);
        }
        OurLens::read(n, path, p).map(|l| match l {
            OurLens::Ideal => Lens::Ideal,
            OurLens::DoubleGauss => Lens::DoubleGauss,
        })
    }
    fn write(&self) -> crate::json::Json {
        match self {
            Lens::Ideal => OurLens::Ideal.write(),
            Lens::DoubleGauss => OurLens::DoubleGauss.write(),
            Lens::Shader(o) => o.write(),
        }
    }
    fn describe(m: &mut crate::data::Manual) -> String {
        format!("{}|{}", OurLens::describe(m), Optic::describe(m))
    }
}

record! {
    /// Where the camera is and looks at a time.
    View {
        time: f64 = 0.0,
        eye: Vec3,
        target: Vec3,
        up: Vec3 = vec3(0.0, 0.0, 1.0),
        /// a point to keep sharp; the target if left out
        focus: Option<Vec3> = None,
    }
}

record! {
    /// How bright the picture comes out. The f-number and shutter come from the
    /// camera and the clock.
    Exposure {
        iso: f64 = 100.0,
        /// brighter by powers of two
        stops: f64 = 0.0,
        /// the light that should look white
        white_kelvin: f64 = 6504.0,
        /// what becomes of very pure light, as from a prism
        hue: Hue = Hue::Kept,
    }
}
impl Default for Exposure {
    fn default() -> Self {
        Exposure { iso: 100.0, stops: 0.0, white_kelvin: 6504.0, hue: Hue::Kept }
    }
}

words! {
    Hue {
        /// drifts to white as it gets brighter, in its own hue
        "kept" => Kept,
        /// each channel on its own: strong violet turns magenta
        "bent" => Bent,
    }
}

words! {
    /// How motion runs between keys.
    Ease {
        /// constant speed, corners at keys
        "linear" => Linear,
        /// one flowing curve through all keys
        "smooth" => Smooth,
        /// slows to a stop at every key
        "settle" => Settle,
    }
}

choice! {
    Sky {
        /// the same from everywhere
        "even" => Even(Light),
        /// blends from horizon to straight up; `below` is what comes from under
        "gradient" => Gradient(Gradient),
        /// anybody's own, from a Wasm file that exports `sky`
        "shader" => Shader(Shader),
    }
}

record! {
    Gradient { horizon: Light, zenith: Light, below: Light = Light { color: Curve::Flat(1.0), nits: 0.0 } }
}

record! {
    /// A colour of light scaled to a brightness.
    Light {
        color: Curve = Curve::Blackbody(6504.0),
        /// luminance, cd/m²; a softbox is about 5000, a bulb's frosted glass 50000
        nits: f64,
    }
}

record! {
    Object {
        /// used in explanations and errors
        name: String,
        shape: Shape,
        /// a name from `materials`, or else of a material from a file or the library
        material: String,
        ease: Ease = Ease::Smooth,
        /// where it is, over time; left out means as modelled
        place: Vec<Place> = Vec::new(),
    }
}

record! {
    /// Scale, then the turns in order, then move.
    Place {
        time: f64 = 0.0,
        scale: Vec3 = vec3(1.0, 1.0, 1.0),
        turns: Vec<Turn> = Vec::new(),
        move_to: Vec3 = vec3(0.0, 0.0, 0.0),
    }
}

record! {
    /// Right-handed. Keys with the same axes turn by the degrees given, so 720 is two turns.
    Turn { axis: Vec3, degrees: f64 }
}

choice! {
    Shape {
        "sphere" => Sphere(Sphere),
        /// infinite floor or wall
        "plane" => Plane(Plane),
        "disk" => Disk(Disk),
        /// flat four-sided sheet from a corner, facing u × v
        "quad" => Quad(Quad),
        /// centred on the origin
        "box" => Box(BoxShape),
        /// a profile spun about z: vases, lenses, rings
        "lathe" => Lathe(Lathe),
        /// a round bar along a smooth curve
        "tube" => Tube(Tube),
        "mesh" => Mesh(Mesh),
        /// a Wavefront .obj file, path relative to the scene
        "obj" => Obj(String),
        /// anybody's own, from a Wasm file that exports `distance`
        "shader" => Shader(Sculpted),
    }
}

record! {
    /// A shape that a small Wasm file gives, by how far places are from it. It
    /// becomes triangles once, before the first ray.
    Sculpted {
        /// beside the scene
        file: String,
        /// how many turns its loops may take together for one place, usually 4096
        turns: Option<u32> = None,
        /// its parameters by name, those that should not be as usual
        with: BTreeMap<String, Given> = BTreeMap::new(),
        /// metres across one cell of the grid its surface is found on: finer
        /// detail is lost. Half as much makes four times the triangles. Left
        /// out, a 256th of the shape
        detail: Option<f64> = None,
    }
}

record! { Sphere { center: Vec3 = vec3(0.0, 0.0, 0.0), radius: f64 } }
record! { Plane { point: Vec3 = vec3(0.0, 0.0, 0.0), normal: Vec3 = vec3(0.0, 0.0, 1.0) } }
record! { Disk { center: Vec3 = vec3(0.0, 0.0, 0.0), normal: Vec3 = vec3(0.0, 0.0, 1.0), radius: f64 } }
record! { Quad { corner: Vec3, u: Vec3, v: Vec3 } }
record! {
    BoxShape {
        size: Vec3,
        /// radius of the rounded edges
        bevel: f64 = 0.0,
    }
}
record! {
    Lathe {
        /// [distance from the axis, height]; glassware goes up the outside and down the inside
        profile: Vec<[f64; 2]>,
        /// joins the last point to the first, for rings and hollow walls
        closed: bool = false,
        /// a flowing curve through the points, or sharp corners at them
        smooth: bool = true,
        around: u32 = 512,
    }
}
record! { Tube { points: Vec<[f64; 3]>, radius: f64, closed: bool = false, around: u32 = 96 } }
record! {
    /// Triangles go counter-clockwise seen from outside.
    Mesh {
        positions: Vec<Vec3>,
        triangles: Vec<[u32; 3]>,
        normals: Vec<Vec3> = Vec::new(),
        uvs: Vec<[f64; 2]> = Vec::new(),
    }
}

choice! {
    Material {
        "glass" => Glass(Glass),
        "metal" => Metal(Metal),
        "matte" => Matte(Matte),
        /// colour under a clear coat: plastic, glazed ceramic, car paint
        "glossy" => Glossy(Glossy),
        /// metal under a clear coat
        "lacquered" => Lacquered(Lacquered),
        /// a glossy material by name, solid black unless told otherwise
        "plastic" => Plastic(Plastic),
        /// one from the library or a file, as it is or with changes
        "use" => Use(Use),
        /// glows by itself
        "light" => Light(Lamp),
        /// anybody's own, from a Wasm file; `shader check FILE` says what is in it
        "shader" => Shader(Shader),
    }
}

record! {
    /// A material, a lamp, a sky or a pattern that somebody wrote, as a small Wasm file.
    Shader {
        /// beside the scene
        file: String,
        /// how many turns its loops may take together for one ray, usually 4096; more is slower at worst
        turns: Option<u32> = None,
        /// its parameters by name, those that should not be as usual
        with: BTreeMap<String, Given> = BTreeMap::new(),
    }
}
/// What a shader's parameter gets: a number, a curve of wavelength, a list or a light.
#[derive(Clone, Debug, PartialEq)]
pub enum Given {
    Curve(Curve),
    List(Vec<f64>),
    Light(Light),
}
impl crate::data::Data for Given {
    fn read(n: &crate::json::Node, path: &str, p: &mut crate::data::Problems) -> Option<Self> {
        if let crate::json::Json::List(_) = n.value {
            return Vec::read(n, path, p).map(Given::List);
        }
        if let crate::json::Json::Object(o) = &n.value {
            if o.iter().any(|(k, _)| k == "nits") {
                return Light::read(n, path, p).map(Given::Light);
            }
        }
        Curve::read(n, path, p).map(Given::Curve)
    }
    fn write(&self) -> crate::json::Json {
        match self {
            Given::Curve(c) => c.write(),
            Given::List(l) => l.write(),
            Given::Light(l) => l.write(),
        }
    }
    fn describe(m: &mut crate::data::Manual) -> String {
        format!("{}|[number, ...]|{}", Curve::describe(m), Light::describe(m))
    }
}

record! {
    Glass {
        /// what it is made of: a glass from the library or a file, such as
        /// `crown`, `crystal`, `flint`, `silica` or `diamond`; `render materials`
        /// lists them. Takes its index and absorption, not its finish.
        /// Crown if neither this nor an index is given
        kind: Option<String> = None,
        /// in place of a kind: how much slower light is inside
        index: Option<Dispersion> = None,
        /// 0 is polished, 0.05 satin, 0.3 frosted
        roughness: f64 = 0.0,
        /// light lost per metre inside, by wavelength
        absorption: Option<Curve> = None,
    }
}
record! {
    Metal {
        /// what it is made of: a metal from the library or a file, such as `gold`,
        /// `silver` or `aluminium`; `render materials` lists them. Takes its n and
        /// k, not its finish
        kind: Option<String> = None,
        /// in place of a kind: its index of refraction, as tables have it
        n: Option<Curve> = None,
        /// and its extinction coefficient, with n
        k: Option<Curve> = None,
        /// 0 is a mirror, 0.15 satin, 0.35 brushed; or from a pattern
        roughness: Rough = Rough::Even(0.0),
    }
}
record! { Matte { color: Paint } }
record! {
    Plastic {
        /// a glossy material from the library or a file: `pla`, `petg`, `pa12`
        kind: String,
        /// of the light that comes back out of it, without the shine
        color: Option<Paint> = None,
    }
}
record! {
    Glossy {
        color: Paint,
        index: f64 = 1.5,
        /// of the coat; or from a pattern
        roughness: Rough = Rough::Even(0.0),
    }
}
record! {
    Lacquered {
        metal: Metal,
        index: f64 = 1.5,
        /// of the coat
        roughness: f64 = 0.0,
    }
}
record! {
    Lamp {
        light: Light,
        /// also glows from the back
        two_sided: bool = false,
        /// Surfaces look for its light. Say false for things that glow but light
        /// little, like sparks and strands by the hundred: faster, and the same
        /// light, with more noise where it does light something.
        aimed: bool = true,
    }
}

/// The colour of a surface: the same all over, from a picture, or worked out.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Even(Curve),
    Image(Image),
    Pattern(Pattern),
}

record! {
    /// A colour, or a roughness, that a small Wasm file works out for each place,
    /// from one that exports `color` or `number`.
    Pattern { shader: Shader }
}

record! {
    /// A picture on a surface.
    Image {
        /// a .png, path relative to the scene; its colours are read as sRGB, and
        /// each is the reflectance that `rgb` gives
        image: String,
        /// metres across one tile. The picture then repeats, at its true size
        /// wherever the shape has its own: flat on a plane, disk or quad, and on
        /// anything else straight on along x, y and z, blended where it slants.
        /// It turns, moves and is scaled with the object. Left out, the picture
        /// covers the shape once: a quad corner to corner, a sphere like a globe,
        /// a lathe or tube around and along, a mesh or obj by its uvs
        size: Option<f64> = None,
    }
}

impl crate::data::Data for Paint {
    fn read(n: &crate::json::Node, path: &str, p: &mut crate::data::Problems) -> Option<Self> {
        let named = |k: &str| matches!(&n.value, crate::json::Json::Object(o) if o.iter().any(|f| f.0 == k));
        if named("shader") {
            Pattern::read(n, path, p).map(Paint::Pattern)
        } else if named("image") || named("size") {
            Image::read(n, path, p).map(Paint::Image)
        } else {
            Curve::read(n, path, p).map(Paint::Even)
        }
    }
    fn write(&self) -> crate::json::Json {
        match self {
            Paint::Even(c) => c.write(),
            Paint::Image(i) => i.write(),
            Paint::Pattern(x) => x.write(),
        }
    }
    fn describe(m: &mut crate::data::Manual) -> String {
        format!("{}|{}|{}", Curve::describe(m), Image::describe(m), Pattern::describe(m))
    }
}

/// How rough a surface is: the same all over, or worked out for each place by a
/// small Wasm file that exports `number`.
#[derive(Clone, Debug, PartialEq)]
pub enum Rough {
    Even(f64),
    Pattern(Pattern),
}
impl Rough {
    /// The same all over; 0 for one that changes.
    pub fn even(&self) -> f64 {
        match self {
            Rough::Even(v) => *v,
            Rough::Pattern(_) => 0.0,
        }
    }
}
impl From<f64> for Rough {
    fn from(v: f64) -> Rough {
        Rough::Even(v)
    }
}
impl crate::data::Data for Rough {
    fn read(n: &crate::json::Node, path: &str, p: &mut crate::data::Problems) -> Option<Self> {
        if let crate::json::Json::Object(_) = &n.value {
            Pattern::read(n, path, p).map(Rough::Pattern)
        } else {
            f64::read(n, path, p).map(Rough::Even)
        }
    }
    fn write(&self) -> crate::json::Json {
        match self {
            Rough::Even(v) => v.write(),
            Rough::Pattern(x) => x.write(),
        }
    }
    fn describe(m: &mut crate::data::Manual) -> String {
        format!("{}|{}", f64::describe(m), Pattern::describe(m))
    }
}

/// A material by name. In a scene, `"material": "gold"` on an object does the same
/// if the scene has no `gold` of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    pub name: String,
    pub with: crate::json::Json,
}

impl crate::data::Data for Use {
    fn read(n: &crate::json::Node, path: &str, p: &mut crate::data::Problems) -> Option<Self> {
        if let crate::json::Json::Text(name) = &n.value {
            return Some(Use { name: name.clone(), with: crate::json::Json::Object(vec![]) });
        }
        UseForm::read(n, path, p).map(|u| Use { name: u.name, with: u.with.0 })
    }
    fn write(&self) -> crate::json::Json {
        if matches!(&self.with, crate::json::Json::Object(o) if o.is_empty()) {
            self.name.write()
        } else {
            UseForm { name: self.name.clone(), with: Fields(self.with.clone()) }.write()
        }
    }
    fn describe(m: &mut crate::data::Manual) -> String {
        format!("\"name\"|{}", UseForm::describe(m))
    }
}
record! {
    UseForm {
        /// looked for beside the scene, as NAME.material.json and in `materials/`;
        /// then in the folders of RENDER_MATERIALS; then in our library. Or the
        /// path of such a file
        name: String,
        /// fields to change, such as { "roughness": 0.2 }
        with: Fields = Fields(crate::json::Json::Object(vec![])),
    }
}
/// Fields of something else, read when it is known what.
#[derive(Clone, Debug, PartialEq)]
pub struct Fields(pub crate::json::Json);
impl crate::data::Data for Fields {
    fn read(n: &crate::json::Node, path: &str, p: &mut crate::data::Problems) -> Option<Self> {
        if let crate::json::Json::Object(_) = n.value {
            return Some(Fields(n.value.clone()));
        }
        p.push(crate::data::problem(
            n,
            path,
            format!("expected an object of fields to change, found {}", n.value.kind()),
        ));
        None
    }
    fn write(&self) -> crate::json::Json {
        self.0.clone()
    }
    fn describe(_: &mut crate::data::Manual) -> String {
        "{ \"field\": value, ... }".into()
    }
}

record! {
    /// A file of one material, NAME.material.json. The scene format has no
    /// materials but these: ours are files of the same kind.
    MaterialFile {
        source: Source,
        /// as in a scene's `materials`; pictures by path from this file
        material: Material,
    }
}
record! {
    Source {
        /// who measured it, or where the numbers are from
        from: String,
        /// of the data, if known
        licence: String = String::new(),
        how: How,
        /// what a user should know, such as which number is only a guess
        note: String = String::new(),
    }
}
words! {
    How {
        "measured" => Measured,
        /// worked out so that it looks or behaves as something measured does
        "fitted" => Fitted,
        /// at least one number that shows is a guess
        "judged by eye" => Judged,
    }
}

/// An index of refraction by wavelength. A bare number is the same at every
/// wavelength, which no real glass is.
#[derive(Clone, Debug, PartialEq)]
pub enum Dispersion {
    Flat(f64),
    Points(Vec<[f64; 2]>),
    Sellmeier(Sellmeier),
    Abbe(Abbe),
}
impl crate::data::Data for Dispersion {
    fn read(n: &crate::json::Node, path: &str, p: &mut crate::data::Problems) -> Option<Self> {
        if let crate::json::Json::Number(v) = n.value {
            return Some(Dispersion::Flat(v));
        }
        DispersionForm::read(n, path, p).map(|d| match d {
            DispersionForm::Points(v) => Dispersion::Points(v),
            DispersionForm::Sellmeier(v) => Dispersion::Sellmeier(v),
            DispersionForm::Abbe(v) => Dispersion::Abbe(v),
        })
    }
    fn write(&self) -> crate::json::Json {
        match self {
            Dispersion::Flat(v) => v.write(),
            Dispersion::Points(v) => DispersionForm::Points(v.clone()).write(),
            Dispersion::Sellmeier(v) => DispersionForm::Sellmeier(v.clone()).write(),
            Dispersion::Abbe(v) => DispersionForm::Abbe(v.clone()).write(),
        }
    }
    fn describe(m: &mut crate::data::Manual) -> String {
        format!("number|{}", DispersionForm::describe(m))
    }
}
choice! {
    /// An index of refraction by wavelength.
    DispersionForm {
        /// [nanometres, index] in rising order, straight lines between
        "points" => Points(Vec<[f64; 2]>),
        "sellmeier" => Sellmeier(Sellmeier),
        "abbe" => Abbe(Abbe),
    }
}
record! {
    /// The formula of glass catalogues: n^2 = 1 + the sum of b w^2 / (w^2 - c),
    /// w the wavelength in micrometres and c in square micrometres.
    Sellmeier {
        /// one to three
        b: Vec<f64>,
        /// as many
        c: Vec<f64>,
    }
}
record! {
    /// The two numbers on a glass's label: index at 587.6 nm, and Abbe number.
    Abbe { nd: f64, vd: f64 }
}

/// A function of wavelength. A bare number is the same at every wavelength.
#[derive(Clone, Debug, PartialEq)]
pub enum Curve {
    Flat(f64),
    Rgb([f64; 3]),
    Points(Vec<[f64; 2]>),
    Blackbody(f64),
}

impl crate::data::Data for Curve {
    fn read(n: &crate::json::Node, path: &str, p: &mut crate::data::Problems) -> Option<Self> {
        if let crate::json::Json::Number(v) = n.value {
            return Some(Curve::Flat(v));
        }
        CurveForm::read(n, path, p).map(|c| match c {
            CurveForm::Rgb(v) => Curve::Rgb(v),
            CurveForm::Points(v) => Curve::Points(v),
            CurveForm::Blackbody(v) => Curve::Blackbody(v),
        })
    }
    fn write(&self) -> crate::json::Json {
        match self {
            Curve::Flat(v) => v.write(),
            Curve::Rgb(v) => CurveForm::Rgb(*v).write(),
            Curve::Points(v) => CurveForm::Points(v.clone()).write(),
            Curve::Blackbody(v) => CurveForm::Blackbody(*v).write(),
        }
    }
    fn describe(m: &mut crate::data::Manual) -> String {
        format!("number|{}", CurveForm::describe(m))
    }
}
choice! {
    /// A function of wavelength. A bare number is the same everywhere.
    CurveForm {
        /// linear Rec.709, 0 to 1, turned into a smooth spectrum
        "rgb" => Rgb([f64; 3]),
        /// [nanometres, value] in rising order, straight lines between
        "points" => Points(Vec<[f64; 2]>),
        /// glow of a hot body, in kelvin
        "blackbody" => Blackbody(f64),
    }
}

/// Reads a scene. On failure, every problem found.
pub fn parse(text: &str) -> Result<Scene, crate::data::Problems> {
    read(&tree(text)?)
}

pub fn tree(text: &str) -> Result<crate::json::Node, crate::data::Problems> {
    tree_within(text, &crate::limits::Limits::OPEN)
}

pub fn tree_within(
    text: &str,
    limits: &crate::limits::Limits,
) -> Result<crate::json::Node, crate::data::Problems> {
    if text.len() > limits.text {
        return Err(vec![crate::data::Problem {
            path: String::new(),
            spot: Default::default(),
            message: format!(
                "this scene has {} bytes; at most {} are read, so put large meshes in files",
                text.len(),
                limits.text
            ),
        }]);
    }
    crate::json::parse_within(text, limits.values).map_err(|e| {
        vec![crate::data::Problem { path: String::new(), spot: e.spot, message: e.message }]
    })
}

pub fn read(node: &crate::json::Node) -> Result<Scene, crate::data::Problems> {
    let mut problems = Vec::new();
    match <Scene as crate::data::Data>::read(node, "", &mut problems) {
        Some(s) if problems.is_empty() => Ok(s),
        _ => Err(problems),
    }
}

pub fn write(scene: &Scene) -> String {
    crate::data::Data::write(scene).pretty()
}

pub fn manual() -> String {
    let mut m = crate::data::Manual::new();
    <Scene as crate::data::Data>::describe(&mut m);
    <MaterialFile as crate::data::Data>::describe(&mut m);
    m.remove("Scene")
        .map(|s| format!("Scene\n{s}"))
        .into_iter()
        .chain([crate::library::manual()])
        .chain(m.into_iter().map(|(k, v)| format!("{k}\n{v}")))
        .collect::<Vec<_>>()
        .join("\n")
}
