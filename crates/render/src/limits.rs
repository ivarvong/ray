//! How much a scene may ask for. A few characters of scene can ask for any
//! amount of memory or work, so everything large is counted before it is made.

/// The most of each thing. What goes past one is refused with the number it had.
#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    /// bytes of scene text
    pub text: usize,
    /// values in the text: every number, list, object and piece of text
    pub values: usize,
    /// bytes of one file that the scene names
    pub file: usize,
    pub objects: usize,
    pub materials: usize,
    /// places over time of one object, or views of the camera
    pub keys: usize,
    /// triangles in all meshes together, however they were described
    pub triangles: usize,
    /// pixels in all pictures and heights in all maps together; each takes about 10 bytes once it is ready
    pub texels: usize,
    /// Work to get materials and lenses ready, in twentieths of a second: a rough
    /// coat takes 1, rough glass 10, a view through the double gauss 5,
    /// a shader 10, as its light is tried out.
    pub prepared: usize,
    /// longest name of an object or a material
    pub name: usize,
    /// Metres. Far beyond it distances lose their digits and squares overflow.
    pub reach: f64,
    pub pixels: u64,
    pub samples: u32,
    pub bounces: u32,
    pub light_paths: f64,
    pub frames: u32,
    /// turns that a shader's loops may take for one ray: when the scene does not say, and at most
    pub turns: [u32; 2],
    /// operations a shader may cost one ray, if its loops took all of those
    pub operations: u64,
    /// operations that finding the surface of one shape may take
    pub sculpting: u64,
    /// Ground and fog. How many steps they take for one ray has no bound yet.
    pub endless: bool,
}

impl Limits {
    /// For scenes of our own on a machine of our own: only what cannot work.
    pub const OPEN: Limits = Limits {
        text: 1 << 30,
        values: 1 << 28,
        file: usize::MAX,
        objects: 1 << 22,
        materials: 1 << 20,
        keys: 1 << 20,
        triangles: 500_000_000,
        texels: 1 << 30,
        prepared: 1 << 20,
        name: 1 << 16,
        reach: 1e15,
        pixels: 1 << 30,
        samples: 1_000_000_000,
        bounces: 100_000,
        light_paths: 1e9,
        frames: u32::MAX,
        turns: [4096, 1_000_000],
        operations: u64::MAX,
        sculpting: 2_000_000_000_000,
        endless: true,
    };
    /// For scenes that anyone may send. What fits a sandbox of 128 MB, with
    /// room for the work: a triangle takes about 200 bytes once it is ready.
    pub const HOSTED: Limits = Limits {
        text: 4 << 20,
        values: 1_000_000,
        file: 32 << 20,
        objects: 4000,
        materials: 1000,
        keys: 1000,
        triangles: 400_000,
        texels: 4 << 20,
        prepared: 80,
        name: 200,
        reach: 1e7,
        pixels: 7680 * 4320,
        samples: 16_384,
        bounces: 64,
        light_paths: 4096.0,
        frames: 10_000,
        turns: [256, 4096],
        operations: 250_000,
        sculpting: 4_000_000_000,
        endless: false,
    };
}

/// The start of a text, for a message about it: at most `most` characters.
pub fn short(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}... ({} characters)", &text[..at], text.chars().count()),
        None => text.into(),
    }
}
/// Longest message about one mistake, and most mistakes told at once.
pub const MESSAGE: usize = 600;
pub const MISTAKES: usize = 100;
