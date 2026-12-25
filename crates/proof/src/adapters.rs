//! Our renderer, built from the same scene data as the oracle and Mitsuba.
#![cfg(feature = "trace")]
use crate::refs::{Mat, Prim, Renderer, Scene};
use spectra::*;
use std::sync::Arc;
use trace::{basic, Instance, Object, Pose, Quad, Settings, Sphere, World};

/// `trace` with its own simple materials, or with those of `look`.
/// `batches` follows many paths at a time, as `render` does.
pub struct Traced {
    pub look: bool,
    pub stratified: bool,
    pub batches: bool,
}

impl Traced {
    fn tracer(&self) -> Option<Arc<dyn trace::render::Tracer>> {
        #[cfg(feature = "render")]
        if self.batches {
            return Some(Arc::new(stream::Stream::default()));
        }
        assert!(!self.batches, "batches come with the feature `render`");
        None
    }
    fn material(&self, m: Mat) -> Arc<dyn Material> {
        match m {
            #[cfg(feature = "look")]
            Mat::Lambert(a) if self.look => Arc::new(look::material::Diffuse::new(a)),
            #[cfg(feature = "look")]
            Mat::Glass(n) if self.look => {
                Arc::new(look::material::Dielectric::polished(look_index(n)))
            }
            Mat::Lambert(a) => Arc::new(basic::Matte(Arc::new(a))),
            Mat::Glass(n) => Arc::new(basic::ClearGlass { ior: Arc::new(n) }),
            Mat::Glow { e, rho, inward: false } if rho == 0.0 => {
                Arc::new(basic::Glow { radiance: Arc::new(e), two_sided: false })
            }
            // Emits and reflects at once: only the reference material does.
            Mat::Glow { .. } => m.build().into(),
        }
    }
    fn shape(p: Prim) -> Arc<dyn Shape> {
        match p {
            Prim::Ball { c, r, v } => {
                let s = Arc::new(Sphere { center: vec3(0.0, 0.0, 0.0), radius: r });
                let at = |p: Vec3| Pose { translate: p, ..Pose::IDENTITY };
                if v == vec3(0.0, 0.0, 0.0) {
                    return Arc::new(Sphere { center: c, radius: r });
                }
                Arc::new(
                    Instance::moving(s, vec![(0.0, at(c)), (1.0, at(c + v))], (0.0, 1.0))
                        .expect("two keys"),
                )
            }
            Prim::Floor { y, half } => Arc::new(
                Quad::new(
                    vec3(-half, y, -half),
                    vec3(0.0, 0.0, 2.0 * half),
                    vec3(2.0 * half, 0.0, 0.0),
                )
                .expect("square"),
            ),
        }
    }
}

/// a + b/λ² written as a catalogue would: index at the d line and Abbe number.
#[cfg(feature = "look")]
pub fn look_index(n: crate::refs::Cauchy) -> look::optics::Index {
    let f = |um: f64| n.0 + n.1 / (um * um);
    let nd = f(0.587_561_8);
    look::optics::Index::Abbe { nd, vd: (nd - 1.0) / (f(0.486_132_7) - f(0.656_272_5)) }
}

impl Renderer for Traced {
    fn name(&self) -> &str {
        match (self.batches, self.look, self.stratified) {
            (false, true, _) => "trace+look",
            (false, false, true) => "trace",
            (false, false, false) => "trace indep.",
            (true, true, _) => "stream+look",
            (true, false, true) => "stream",
            (true, false, false) => "stream indep.",
        }
    }
    fn stratified(&self) -> bool {
        self.stratified
    }
    fn render(&self, s: &Scene, size: usize, spp: u32, seed: u64) -> Frame {
        let objects = s
            .things
            .iter()
            .map(|&(p, m)| Object { shape: Self::shape(p), material: self.material(m) })
            .collect();
        let world = World::new(objects, Arc::new(basic::EvenSky(Arc::new(s.sky))));
        let up = if (s.at - s.eye).normalized().y.abs() > 0.99 {
            vec3(0.0, 0.0, 1.0)
        } else {
            vec3(0.0, 1.0, 0.0)
        };
        let mut cam = basic::Pinhole::look_at(s.eye, s.at, up, 1.0, 1.0);
        cam.tan_half_height = s.tan_half;
        cam.shutter = (0.0, 1.0);
        trace::render(
            &world,
            &cam,
            &Settings {
                width: size,
                height: size,
                samples: spp,
                seed,
                max_depth: 2000,
                stratified: self.stratified,
                filter: 0.5,
                tracer: self.tracer(),
                ..Settings::default()
            },
        )
        .frame
    }
}
