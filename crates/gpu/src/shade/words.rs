//! What every word of every buffer means. `scene` writes them, the kernels read
//! them.

use kernel::{Input, Output, F, U};

pub const ARGS: Input<U> = Input::new("args");
pub const CAMERA: Input<F> = Input::new("camera");
pub const NODES: Input<U> = Input::new("nodes");
pub const PRIMS: Input<U> = Input::new("prims");
pub const NORMALS: Input<F> = Input::new("normals");
pub const MATERIALS: Input<U> = Input::new("materials");
/// Roughest metal that still throws light worth following from the lamp, as in `look`.
pub const FOCUSES: f32 = 0.25;
/// The map of a shader's sky; see `shader::sky::map`.
pub const HEAVEN: Input<F> = Input::new("heaven");
/// What each item of `path` does.
pub const TASKS: Input<U> = Input::new("tasks");
/// Curves of wavelength, one number per nanometre from 360 to 830, then loss tables.
pub const TABLES: Input<F> = Input::new("tables");
pub const LIGHTS: Input<U> = Input::new("lights");
pub const MOVERS: Input<F> = Input::new("movers");
/// A real lens; see `glass`.
pub const LENS: Input<F> = Input::new("lens");
pub const BRANCHES: Input<U> = Input::new("branches");
/// Polished things that throw light around, and what each is made of.
pub const CASTERS: Input<U> = Input::new("casters");
pub const FACETS: Input<U> = Input::new("facets");
/// Light that landed. Then, by bucket, all that landed in reach of a place that
/// falls into it: where that is, seen from the eye, and its number in `near`, all
/// the x first, then the y, z and numbers. And where each bucket starts.
pub const NEAR: Input<U> = Input::new("near");
pub const CLOSE: Input<U> = Input::new("close");
pub const STARTS: Input<U> = Input::new("starts");
/// The same as it lands, one record for each light path.
pub const LANDED: Output<U> = Output::new("landed");
/// Words of one: what it landed on and one, 0 if it did not; the rays that took;
/// where, seen from the eye; back to where it came from; its power per nanometre
/// at four wavelengths, and those; and how likely light paths were to set out that way.
pub mod landed {
    pub const STRIDE: u32 = 17;
    pub const OBJECT: u32 = 0;
    pub const RAYS: u32 = 1;
    pub const SENT: u32 = 16;
    pub const PLACE: u32 = 2;
    pub const FROM: u32 = 5;
    pub const POWER: u32 = 8;
    pub const NM: u32 = 12;
}
/// Cubes further out than this many are left alone, by both sides: numbers of cubes
/// have to be told apart from the next. That is thousands of times as far as most light lands.
pub const OUTMOST: f32 = 4_194_304.0;
/// How wide a cube is over the largest power of two within the reach there, so
/// that a reach is a third to two thirds of a cube.
pub const CUBE: f32 = 3.0;
/// Half width in nanometres of the triangle within which wavelengths match, as in `trace::near`.
pub const BAND: f32 = 20.0;
/// Pictures on surfaces; see `picture`.
pub const PICTURES: Input<U> = Input::new("pictures");
pub const FILM: Output<F> = Output::new("film");

/// Words of `args`.
pub mod arg {
    pub const WIDTH: u32 = 0;
    pub const HEIGHT: u32 = 1;
    pub const SEED: u32 = 4;
    pub const DEPTH: u32 = 5;
    pub const ENDLESS: u32 = 6;
    pub const LIGHTS: u32 = 7;
    pub const ROOT: u32 = 8;
    pub const SKY: u32 = 9;
    /// How bright the camera sees the sky, for each unit of its light, a float.
    pub const SKY_SEEN: u32 = 12;
    /// Light paths for each camera path, a float; 0 leaves all light to camera paths.
    pub const RATE: u32 = 13;
    pub const CASTERS: u32 = 14;
    /// Brightness times size, over all lamps.
    pub const PULL: u32 = 15;
    /// The first light path of a run.
    pub const PATH: u32 = 16;
    /// Of light that landed: how far to look for it for each metre from the eye,
    /// 0 without any; the most that may be; how many buckets there are, less one;
    /// how far apart x, y, z and numbers are in `close`; what the power close by is
    /// to be scaled by, but for the reach; and the density of camera paths that go
    /// on instead, but for what `shade::near::seen` knows.
    pub const REACH: u32 = 17;
    pub const MOST: u32 = 18;
    pub const BUCKETS: u32 = 19;
    pub const APART: u32 = 20;
    pub const SHARE: u32 = 21;
    pub const GOING: u32 = 22;
    /// Seconds into the scene when the shutter opens, and for how many it is open, floats.
    pub const OPEN: u32 = 23;
    pub const SPAN: u32 = 24;
    /// Where in `tables` the map of bright places on lamps starts, see `trace::glow`.
    pub const WORTH: u32 = 25;
    pub const COUNT: usize = 26;
}
/// Words of one task: samples `FIRST`.. of a pixel, `COUNT` of them.
pub mod task {
    pub const STRIDE: u32 = 3;
    pub const PIXEL: u32 = 0;
    pub const FIRST: u32 = 1;
    pub const COUNT: u32 = 2;
}
/// Words of `camera`.
pub mod cam {
    pub const RIGHT: u32 = 0;
    pub const UP: u32 = 3;
    pub const FORWARD: u32 = 6;
    pub const WIDTH: u32 = 9;
    pub const HEIGHT: u32 = 10;
    pub const BACK: u32 = 11;
    pub const RADIUS: u32 = 12;
    pub const FOCUS: u32 = 13;
    pub const FOCAL: u32 = 14;
    pub const FILTER: u32 = 15;
    /** where the eye has gone since the scene was laid out around it: turns the view without laying it out again */
    pub const EYE: u32 = 16;
    /** of the iris, 0 for a circle */
    pub const BLADES: u32 = 19;
    /** 0 is straight blades, 1 a circle */
    pub const ROUND: u32 = 20;
    /** in whole turns */
    pub const TURN: u32 = 21;
    /** mean of its radius squared, 1 at a corner */
    pub const MEAN: u32 = 22;
    /** radius in the middle of a blade */
    pub const EDGE: u32 = 23;
    pub const COUNT: usize = 24;
}
/// Numbers of `lens`, in metres.
pub mod glass {
    pub const SURFACES: u32 = 0;
    pub const STOP: u32 = 1;
    pub const REACH: u32 = 2;
    /** 4N²/π */
    pub const NORM: u32 = 3;
    /** film to the front glass */
    pub const LENGTH: u32 = 4;
    /** radius of what can be seen through, at the front */
    pub const OPEN: u32 = 5;
    /// Surfaces from the film out: vertex, curvature (0 is the stop), radius
    /// squared, and index a + b/λ² on the scene's side and on the film's, λ in µm.
    pub const FIRST: u32 = 8;
    pub const STRIDE: u32 = 8;
    pub const MOST: u32 = 24;
    pub const Z: u32 = 0;
    pub const BEND: u32 = 1;
    pub const HALF2: u32 = 2;
    pub const FRONT: u32 = 3;
    pub const BACK: u32 = 5;
    /// For rings of the film, a corner and the size of where light passes the rear glass.
    pub const PUPILS: u32 = FIRST + MOST * STRIDE;
    pub const RINGS: u32 = 64;
    /// Which way the middle of each blade is.
    pub const AXES: u32 = PUPILS + 4 * RINGS;
    /// 1/λ² of the green helium line, 587.5618 nm.
    pub const DESIGN: f32 = 2.896_608_5;
}
/// Words of one primitive. Triangles and quads hold a corner and two edges;
/// spheres a centre and radius; disks and planes a point, a normal and a radius.
pub mod prim {
    pub const STRIDE: u32 = 16;
    pub const KIND: u32 = 0;
    pub const DATA: u32 = 2;
    /// Its material's place, and from bit `WHAT` up, which of `what` it is.
    pub const MATERIAL: u32 = 1;
    pub const WHAT: u32 = 28;
    /// Of a triangle or quad: how much wider than itself it is met, for each
    /// metre of the numbers it is met with, times its longer edge. Neighbours
    /// round apart by less, so nothing slips between them.
    pub const SLACK: u32 = 11;
    pub const LOOSE: f64 = 1.0 / 16_777_216.0;
    /// Its place among the lamps, or `NONE`.
    pub const LAMP: u32 = 12;
    /// Where its corner normals are, or `NONE`.
    pub const SMOOTH: u32 = 13;
    /// If it is polished, its place among the casters. If not, the object it is
    /// part of. `NONE` if light is neither aimed at it nor kept where it lands.
    pub const CASTER: u32 = 14;
    /// Its place among the movers, or `NONE`.
    pub const MOVER: u32 = 15;
    pub const TRIANGLE: u32 = 0;
    pub const QUAD: u32 = 1;
    pub const SPHERE: u32 = 2;
    pub const DISK: u32 = 3;
    pub const PLANE: u32 = 4;
}
/// Words of one thing that moves while the shutter is open; the camera is the
/// first. `KEYS` poses spread evenly over that time: a turn as a quaternion,
/// then where the point it turns about is.
pub mod mover {
    pub const PIVOT: u32 = 0;
    pub const KEY: u32 = 4;
    pub const POSE: u32 = 8;
    pub const KEYS: u32 = 9;
    pub const STRIDE: u32 = KEY + KEYS * POSE;
}
/// Words of one branch of the search tree that moves: its top link, and who moves it.
pub mod branch {
    pub const STRIDE: u32 = 2;
    pub const ROOT: u32 = 0;
    pub const MOVER: u32 = 1;
}
/// What a ray may end on, as far as the work that follows differs.
pub mod what {
    pub const SKY: u32 = 0;
    pub const LIGHT: u32 = 1;
    pub const MATTE: u32 = 2;
    pub const METAL: u32 = 3;
    /** mirrors and glass */
    pub const CLEAR: u32 = 4;
    /** colour under a clear coat */
    pub const PLASTIC: u32 = 5;
    /** rough glass */
    pub const FROSTED: u32 = 6;
    /** metal under a clear coat */
    pub const LACQUER: u32 = 7;
    /** from here on, one for each shader file */
    pub const COUNT: u32 = 8;
}
/// Words of one material. Curves and tables go by where they start in `tables`.
pub mod mat {
    pub const STRIDE: u32 = 16;
    pub const KIND: u32 = 0;
    pub const FIRST: u32 = 1;
    pub const SECOND: u32 = 2;
    pub const ALPHA: u32 = 3;
    pub const LOSS: u32 = 4;
    pub const LOSS_MEAN: u32 = 5;
    pub const AGAIN: u32 = 6;
    pub const SPREADS: u32 = 7;
    pub const BOTH_SIDES: u32 = 8;
    pub const ABSORBS: u32 = 9;
    pub const MATTE: u32 = 0;
    pub const MIRROR: u32 = 1;
    pub const METAL: u32 = 2;
    pub const GLASS: u32 = 3;
    pub const LIGHT: u32 = 4;
    pub const PLASTIC: u32 = 5;
    pub const FROSTED: u32 = 6;
    pub const LACQUER: u32 = 7;
    /// And from here on, one for each shader file. FIRST is where its numbers
    /// start in `knobs`, SECOND where the rows are that turn places into those of
    /// the shape.
    /// SPREADS says that it bunches light like a mirror: `shader::material::Ready::focuses`.
    pub const SHADER: u32 = 8;
    /// Of matte and plastic coloured by a pattern: which of the scene's patterns,
    /// plus one, where its numbers start in `knobs`, and what SECOND is to a shader.
    pub const PATTERN: u32 = SPREADS;
    pub const ASKED: u32 = FIRST;
    pub const HOME: u32 = AGAIN;
    /// Of plastic: SECOND is a table of what the coat lets in by cosine, LOSS_MEAN
    /// scales light that bounced more than once on the coat, INDEX is the coat's
    /// and INSIDE the share of light it sends back down to the base.
    pub const INDEX: u32 = 10;
    pub const INSIDE: u32 = 11;
    /// Where in `pictures` the row of what colours it is, in place of FIRST, or NONE.
    pub const PICTURE: u32 = 12;
    /// Of metal and plastic as rough as a pattern says: which of the scene's
    /// patterns, plus one, where its numbers start in `knobs`, and where the rows
    /// are that turn places into those of the shape. Then every table that goes
    /// with roughness is there `GRADES` times, one after another, LOSS_MEAN is
    /// where in `tables` `GRADED` numbers of each grade are, and SPREADS says
    /// whether light paths are sent to it.
    pub const RUB: u32 = 13;
    pub const RUB_ASKED: u32 = 14;
    pub const RUB_HOME: u32 = 15;
    /// The mean loss, the share of it that crosses a coat, and INSIDE.
    pub const GRADED: u32 = 3;
    /// Of rough glass: SPREADS says that colours part by more than the roughness
    /// blurs, and INDEX is the index in the middle. SECOND is a table of what a
    /// straight line in the index makes of losses, a value at the middle and a
    /// slope each time: the mean loss from outside, from inside, the light that
    /// gets in, then by cosine the loss from outside and from inside.
    pub const LOSSES: u32 = 6;
    /// Of metal under a coat: all is as of bare metal, ALPHA 0 if that is
    /// polished, INDEX is the coat's and INSIDE its roughness. After the curve
    /// that AGAIN names come the coat's mean loss from outside, from inside, the
    /// light that gets in, then its loss by cosine from outside, and from inside.
    pub const COAT: u32 = 3;
}
/// `pictures`: what each sRGB code stands for, at `UPLIFT` the smooth reflectances
/// of a grid of colours, then levels, lists of them, and rows, one for each
/// painted object.
pub mod picture {
    /// Colours to a side of the grid, spaced as squares; red runs fastest.
    pub const STEPS: u32 = 17;
    pub const UPLIFT: u32 = 256;
    /// Words of a level in a list: where it starts, how wide, how high. `CODED` first
    /// levels have a word a texel, three codes; others two, the roots of three numbers.
    pub const LEVEL: u32 = 3;
    /// Words of a row: how it lies, its levels, the number of the last, whether it ends
    /// at its edges, texels a sample covers for each metre from the eye.
    pub const LAY: u32 = 0;
    pub const LEVELS: u32 = 1;
    pub const TOP: u32 = 2;
    pub const HOLD: u32 = 3;
    pub const FINE: u32 = 5;
    pub const CODED: u32 = 6;
    /// What turns the first three rows into the way a normal points in the shape's own space.
    pub const SCALE: u32 = 7;
    /// Rows that a place in the world, laid out, goes through: across and down the
    /// picture, or the shape's x, y and z over the size of a tile across, across
    /// and up, then y up. Of a globe, its axes.
    pub const ROWS: u32 = 10;
    pub const STRIDE: u32 = 26;
    pub const LINEAR: u32 = 0;
    pub const AROUND: u32 = 1;
    pub const GLOBE: u32 = 2;
    /** by the uvs that come after a triangle's normals */
    pub const MESH: u32 = 3;
}
/// Words of one lamp: which primitive, its middle, size and brightness. One made
/// of triangles has `COUNT` facets from `FIRST` on, and PRIM is any of them. One
/// that is far from even has a `trace::glow::Spot`; without it, FINE is 0.
pub mod lamp {
    pub const STRIDE: u32 = 14;
    pub const FINE: u32 = 9;
    pub const MIN: u32 = 10;
    pub const SALT: u32 = 13;
    pub const PRIM: u32 = 0;
    pub const CENTER: u32 = 1;
    pub const RADIUS2: u32 = 4;
    pub const BRIGHTNESS: u32 = 5;
    pub const AREA: u32 = 6;
    pub const FIRST: u32 = 7;
    pub const COUNT: u32 = 8;
}
/// Words of one caster: a ball around it, its area, and where its facets are.
pub mod caster {
    pub const STRIDE: u32 = 8;
    pub const CENTER: u32 = 0;
    pub const RADIUS2: u32 = 3;
    pub const AREA: u32 = 4;
    pub const FIRST: u32 = 5;
    pub const FACETS: u32 = 6;
    /** a float: how often `shade::glint` finds a lamp in it, 0 if it is not to look */
    pub const WORTH: u32 = 7;
}
/// Words of one facet. Picking one evenly, then `OWN` or `OTHER` by whether a
/// random number is below `KEEP`, picks primitives by area (Walker's aliases).
pub mod facet {
    pub const STRIDE: u32 = 4;
    pub const KEEP: u32 = 0;
    pub const OWN: u32 = 1;
    pub const OTHER: u32 = 2;
}
/// Floats per task of `film`: X, Y, Z, Y², samples kept, rays, then the
/// denoiser's guides: albedo, normal, depth, surfaces; then X² + Z², by which
/// the noise of colours is judged; then how many samples a shader lost light in,
/// by a trap or for want of turns, and which shader it was last, plus one.
pub mod film {
    pub const STRIDE: u32 = 17;
    pub const LOST: u32 = 15;
    pub const WHO: u32 = 16;
    pub const COLOR2: u32 = 14;
    pub const KEPT: u32 = 4;
    pub const RAYS: u32 = 5;
    pub const ALBEDO: u32 = 6;
    pub const NORMAL: u32 = 9;
    pub const DEPTH: u32 = 12;
    pub const SURFACES: u32 = 13;
}

pub const NONE: u32 = u32::MAX;
pub const CURVE: u32 = 471;
pub const KNOTS: u32 = 64;
/// Roughnesses that losses are worked out for, where a pattern has a say: see `look::worn`.
pub const GRADES: u32 = look::worn::GRADES as u32;
/// Node links: this bit marks a run of primitives, three bits below it hold
/// their number less one, the rest where they start.
pub const LEAF: u32 = 1 << 31;
/// A leaf that is a branch of its own: the rest is its place in `branches`.
pub const BRANCH: u32 = LEAF | 7 << 28;
/// Words of a node: the lower x of its four boxes, the lower y, z, then the upper
/// ones, then the four links.
pub const NODE: u32 = 32;
pub const STACK: u32 = 40;
