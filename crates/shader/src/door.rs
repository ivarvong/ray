//! What a shader may ask for and give back: the whole of its world. Each stage
//! is a function the file exports; it takes nothing and returns nothing, and
//! talks through these imports from `render`.
//!
//! Directions are unit vectors in the surface's own frame: z is the normal on
//! the side the ray came from, and both `out` and `in` point away from it.
//! Places and normals are in the shape's own space, in metres.

use crate::wasm::{Num, Num::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    /// Once for each place a ray lands: work that the two after it share.
    Surface,
    /// How much light goes from one direction to another, for four wavelengths.
    Eval,
    /// Picks a direction, as likely as `Eval` says.
    Sample,
    /// A colour for one of our own materials, for four wavelengths.
    Color,
    /// A number for one of our own materials.
    Number,
    /// Light a surface gives off by itself, for four wavelengths.
    Glow,
    /// Light from outside the scene, for four wavelengths.
    Sky,
    /// Before the first ray, for each of a few numbers: a small bright place in
    /// the sky, so that no ray has to find it by luck.
    Aim,
    /// Before the first ray, for each place a shape is looked for at: how far
    /// that is from its surface.
    Distance,
    /// Once, before that: how far a shape goes.
    Reach,
    /// Where the ray of a point on film leaves the camera, and which way.
    Ray,
}
pub const STAGES: [Stage; 11] = [
    Stage::Surface,
    Stage::Eval,
    Stage::Sample,
    Stage::Color,
    Stage::Number,
    Stage::Glow,
    Stage::Sky,
    Stage::Aim,
    Stage::Distance,
    Stage::Reach,
    Stage::Ray,
];

/// Values a stage starts with, in the order its function takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum In {
    /// Where this material's numbers start in `knobs`. The shader never sees it.
    Base,
    Place(u8),
    Normal(u8),
    Uv(u8),
    /** how wide a patch the ray stands for, in metres */
    Width,
    /// Seconds from the start of the scene, as the ray saw it: it runs on while
    /// the shutter is open, so what changes is blurred.
    Time,
    /// Nanometres, four to a path.
    Nm(u8),
    Kept(u8),
    Out(u8),
    Into(u8),
    Random(u8),
    /// Looking out of the scene: east, north and up, or x, y and z.
    Way(u8),
    /** which bright place is asked for */
    Which,
    /// On film: to the right, up, how wide it is and how high.
    Film(u8),
    /// What the scene asks of a lens: its focal length, the radius of its opening, and how far it is sharp.
    Asked(u8),
}
/// Values a stage may set, in the order its function returns them. After them
/// come the turns its loops had left, a whole number, and a truth value:
/// whether it ran to its end without a trap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Give {
    Keep(u8),
    Tilt(u8),
    Value(u8),
    Density,
    Go(u8),
    Color(u8),
    Number,
    Shine(u8),
    Radius,
    Away,
    /** where on the lens a ray leaves it */
    From(u8),
    Weight,
}

/// Numbers `surface` can hand on.
pub const KEPT: u8 = 8;
/// Bright places a sky can point out.
pub const PLACES: u8 = 8;
/// The brightest that anything may shine, in W/(m² sr nm): hundreds of Suns.
pub const BRIGHTEST: f32 = 1e7;
/// How far from the eye a ray may leave a lens, in metres, and the most it may count.
pub const FARTHEST: f32 = 1e4;
pub const HEAVIEST: f32 = 1e3;

/// Numbers that tell of a place: where, which way, its own coordinates, how wide, when.
pub const PLACE: usize = 10;

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Surface => "surface",
            Stage::Eval => "eval",
            Stage::Sample => "sample",
            Stage::Color => "color",
            Stage::Number => "number",
            Stage::Glow => "glow",
            Stage::Sky => "sky",
            Stage::Aim => "aim",
            Stage::Distance => "distance",
            Stage::Reach => "reach",
            Stage::Ray => "ray",
        }
    }
    pub fn of(name: &str) -> Option<Stage> {
        STAGES.into_iter().find(|s| s.name() == name)
    }
    pub fn takes(self) -> Vec<In> {
        let n = |n: u8, f: fn(u8) -> In| (0..n).map(f).collect::<Vec<_>>();
        let place = || {
            [n(3, In::Place), n(3, In::Normal), n(2, In::Uv), vec![In::Width, In::Time]].concat()
        };
        [
            vec![In::Base],
            match self {
                Stage::Surface | Stage::Number => place(),
                Stage::Color => [place(), n(4, In::Nm)].concat(),
                Stage::Glow => [place(), n(4, In::Nm), n(3, In::Out)].concat(),
                Stage::Sky => [n(3, In::Way), vec![In::Time], n(4, In::Nm)].concat(),
                Stage::Aim => vec![In::Which, In::Time],
                Stage::Distance => [n(3, In::Place), vec![In::Width]].concat(),
                Stage::Reach => vec![],
                Stage::Ray => {
                    [n(4, In::Film), n(3, In::Asked), n(4, In::Nm), n(2, In::Random)].concat()
                }
                Stage::Eval => {
                    [n(KEPT, In::Kept), n(4, In::Nm), n(3, In::Out), n(3, In::Into)].concat()
                }
                Stage::Sample => [n(KEPT, In::Kept), n(3, In::Out), n(4, In::Random)].concat(),
            },
        ]
        .concat()
    }
    pub fn gives(self) -> Vec<Give> {
        let n = |n: u8, f: fn(u8) -> Give| (0..n).map(f).collect::<Vec<_>>();
        match self {
            Stage::Surface => [n(KEPT, Give::Keep), n(3, Give::Tilt)].concat(),
            Stage::Eval => [n(4, Give::Value), vec![Give::Density]].concat(),
            Stage::Sample => n(3, Give::Go),
            Stage::Color => n(4, Give::Color),
            Stage::Number => vec![Give::Number],
            Stage::Glow | Stage::Sky => n(4, Give::Shine),
            Stage::Aim => [n(3, Give::Go), vec![Give::Radius]].concat(),
            Stage::Distance => vec![Give::Away],
            Stage::Reach => vec![Give::Radius],
            Stage::Ray => [n(3, Give::From), n(3, Give::Go), vec![Give::Weight]].concat(),
        }
    }
}

/// What an import does.
#[derive(Clone, Copy, Debug)]
pub enum Does {
    Read(In),
    /// The i-th of several, by its argument.
    ReadAt(fn(u8) -> In, u8),
    Write(&'static [Give]),
    /// Sets the i-th of several, by its first argument.
    WriteAt(fn(u8) -> Give, u8),
    /// A number the scene sets: `param(i)`.
    Param,
    /// A curve of wavelength the scene sets: `curve(i, k)`.
    Curve,
    /// A row of numbers the scene sets, read between knots: `table(i, x)`, x from 0 to 1.
    Table,
}

pub struct Host {
    pub name: &'static str,
    pub params: &'static [Num],
    pub result: Option<Num>,
    pub does: Does,
    pub help: &'static str,
}
const fn read(name: &'static str, i: In, help: &'static str) -> Host {
    Host { name, params: &[], result: Some(F32), does: Does::Read(i), help }
}

/// Everything `render` offers besides `maths`, whose functions are a shader
/// file themselves.
pub const HOSTS: &[Host] = &[
    read("place_x", In::Place(0), "where on the shape, in metres, in its own space"),
    read("place_y", In::Place(1), ""), read("place_z", In::Place(2), ""),
    read("normal_x", In::Normal(0), "which way the surface faces there, out of the solid"),
    read("normal_y", In::Normal(1), ""), read("normal_z", In::Normal(2), ""),
    read("u", In::Uv(0), "the shape's own coordinates, where it has some, else 0"), read("v", In::Uv(1), ""),
    read("width", In::Width, "how wide a patch this ray stands for, in metres; leave out detail finer than that. For `distance`, the cells the shape is made of"),
    read("time", In::Time, "seconds from the start of the scene; it runs on while the shutter is open. In `aim`, those at the middle of the frame"),
    Host { name: "nm", params: &[I32], result: Some(F32), does: Does::ReadAt(In::Nm, 4), help: "wavelength k, 0 to 3, in nanometres from 360 to 830" },
    Host { name: "kept", params: &[I32], result: Some(F32), does: Does::ReadAt(In::Kept, KEPT), help: "what `surface` kept under this number, 0 to 7" },
    read("out_x", In::Out(0), "towards where the path came from, which for `glow` is where the light goes"), read("out_y", In::Out(1), ""), read("out_z", In::Out(2), "always above 0"),
    read("in_x", In::Into(0), "towards where light comes from"), read("in_y", In::Into(1), ""), read("in_z", In::Into(2), "always above 0"),
    Host { name: "random", params: &[I32], result: Some(F32), does: Does::ReadAt(In::Random, 4), help: "0 up to but not 1. 0 and 1 go together, evenly over a square; so do 2 and 3. `ray` has only the first two" },
    read("way_x", In::Way(0), "the direction looked in, out of the scene, one long"), read("way_y", In::Way(1), ""), read("way_z", In::Way(2), "1 is straight up"),
    read("which", In::Which, "which bright place is asked for: 0, then 1, up to 7"),
    read("film_x", In::Film(0), "for `ray`: where on film, in metres right of its middle, as the picture will show it"), read("film_y", In::Film(1), "above its middle"),
    read("film_width", In::Film(2), "size of the film, in metres"), read("film_height", In::Film(3), ""),
    read("focal", In::Asked(0), "focal length the scene asks for, in metres"), read("aperture", In::Asked(1), "radius of the opening it asks for, in metres: half the focal length over the f-number"), read("focus", In::Asked(2), "how far in front of the camera it asks to be sharp, in metres"),
    Host { name: "param", params: &[I32], result: Some(F32), does: Does::Param, help: "parameter i of your list, a `number`" },
    Host { name: "curve", params: &[I32, I32], result: Some(F32), does: Does::Curve, help: "parameter i of your list, a `curve` or a `light`, at wavelength k" },
    Host { name: "table", params: &[I32, F32], result: Some(F32), does: Does::Table, help: "parameter i of your list, a `table`, at x from 0 to 1" },
    Host { name: "keep", params: &[I32, F32], result: None, does: Does::WriteAt(Give::Keep, KEPT), help: "hands a number on to `eval` and `sample`" },
    Host { name: "tilt", params: &[F32, F32, F32], result: None, does: Does::Write(&[Give::Tilt(0), Give::Tilt(1), Give::Tilt(2)]), help: "another normal, in the shape's space, for bumps finer than the shape" },
    Host { name: "value", params: &[I32, F32], result: None, does: Does::WriteAt(Give::Value, 4), help: "share of light at wavelength k sent on, per steradian, times in_z" },
    Host { name: "density", params: &[F32], result: None, does: Does::Write(&[Give::Density]), help: "how likely `sample` is to pick this `in`, per steradian" },
    Host { name: "go", params: &[F32, F32, F32], result: None, does: Does::Write(&[Give::Go(0), Give::Go(1), Give::Go(2)]), help: "the direction picked; none means the light is absorbed. In `aim`, where the bright place is; none means there are no more. In `ray`, the way it goes: x to the right, y up, z ahead; none means it is blocked" },
    Host { name: "color", params: &[I32, F32], result: None, does: Does::WriteAt(Give::Color, 4), help: "share of light reflected at wavelength k, 0 to 1" },
    Host { name: "number", params: &[F32], result: None, does: Does::Write(&[Give::Number]), help: "the number" },
    Host { name: "shine", params: &[I32, F32], result: None, does: Does::WriteAt(Give::Shine, 4), help: "light given off at wavelength k, in W/(m² sr nm); a `light` parameter comes in these units" },
    Host { name: "radius", params: &[F32], result: None, does: Does::Write(&[Give::Radius]), help: "for `aim`, how far the bright place reaches from its middle, in radians; the Sun's is 0.0047. For `reach`, how far the shape goes from its origin, in metres" },
    Host { name: "away", params: &[F32], result: None, does: Does::Write(&[Give::Away]), help: "how far this place is from the surface, in metres, below 0 inside. Less is safe, more is not" },
    Host { name: "from", params: &[F32, F32, F32], result: None, does: Does::Write(&[Give::From(0), Give::From(1), Give::From(2)]), help: "where the ray leaves the lens, in metres: right of the eye, above it, ahead of it" },
    Host { name: "weight", params: &[F32], result: None, does: Does::Write(&[Give::Weight]), help: "how much the ray counts: 1, if nothing is said, is as bright as the middle of an ideal lens at this f-number" },
];
