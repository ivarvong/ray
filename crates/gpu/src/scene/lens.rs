//! The camera's lens as the words of `shade::lens` and `shade::glass_lens`.

use crate::shade::{glass, Needs};
use look::{
    camera::{Body, Iris, Optics},
    lens::Elements,
};
use spectra::SpectralFn;

/// What `cam::BLADES` and the words after it hold.
fn blades(iris: &Iris) -> [f64; 5] {
    let (blades, round, turn, mean) = iris.parts();
    let edge = if blades == 0 { 1.0 } else { (std::f64::consts::PI / blades as f64).cos() };
    [blades as f64, round, turn / std::f64::consts::TAU, mean, edge]
}

/// The iris, the lens if it is a real one, and what they need.
pub fn lens(body: &Body, needs: Needs) -> Result<([f64; 5], Vec<f64>, Needs), String> {
    let (iris, words, needs) = match &body.optics {
        Optics::Thin { iris, .. } => (*iris, vec![], needs),
        // Its words come from the shader; see `shaded`.
        Optics::Other(o) => {
            (Iris::ROUND, vec![], Needs { shader_lens: true, fringes: o.disperses(), ..needs })
        }
        Optics::Elements(e) => {
            (e.iris(), glass(e)?, Needs { glass_lens: true, fringes: e.is_chromatic(), ..needs })
        }
    };
    let iris = blades(&iris);
    Ok((iris, words, Needs { blades: iris[0] > 0.0, ..needs }))
}

/// What `shade::custom::sees` reads: where the lens's numbers start in `knobs`,
/// then which point of the film looks where.
pub fn shaded(l: &shader::lens::Lens, knobs: u32) -> Vec<u32> {
    std::iter::once(knobs).chain(l.film.iter().flatten().map(|v| v.to_bits())).collect()
}

fn glass(e: &Elements) -> Result<Vec<f64>, String> {
    let (iris, surfaces, pupils) = (e.iris(), e.surfaces(), e.pupils());
    let mut w = vec![0.0; glass::AXES as usize];
    let mut set = |at: u32, v: &[f64]| w[at as usize..at as usize + v.len()].copy_from_slice(v);
    if surfaces.len() > glass::MOST as usize || pupils.len() != glass::RINGS as usize {
        return Err("this lens has more surfaces than the kernel has room for".into());
    }
    let front = surfaces.last().ok_or("a lens without glass")?;
    set(glass::SURFACES, &[surfaces.len() as f64]);
    set(glass::STOP, &[e.stop()]);
    set(glass::REACH, &[e.reach()]);
    set(glass::NORM, &[4.0 * e.f_stop().powi(2) / std::f64::consts::PI]);
    set(glass::LENGTH, &[front.z]);
    set(glass::OPEN, &[e.opening()]);
    for (k, s) in surfaces.iter().enumerate() {
        // n = a + b/λ², which is what the lens is made of.
        let line = |i: &look::optics::Index| {
            let over = |nm: f64| (nm * 1e-3).powi(-2);
            let b = (i.at(450.0) - i.at(650.0)) / (over(450.0) - over(650.0));
            let a = i.at(650.0) - b * over(650.0);
            if (a + b * over(550.0) - i.at(550.0)).abs() > 1e-6 {
                return Err("this lens has a glass that the kernel cannot describe".to_string());
            }
            Ok([a, b])
        };
        let ([fa, fb], [ba, bb]) = (line(&s.front)?, line(&s.back)?);
        let bend = if s.radius == 0.0 { 0.0 } else { 1.0 / s.radius };
        set(glass::FIRST + k as u32 * glass::STRIDE, &[s.z, bend, s.half * s.half, fa, fb, ba, bb]);
    }
    for (k, p) in pupils.iter().enumerate() {
        let size = [p.max[0] - p.min[0], p.max[1] - p.min[1]];
        if size.iter().all(|s| *s > 0.0 && s.is_finite()) {
            set(glass::PUPILS + 4 * k as u32, &[p.min[0], p.min[1], size[0], size[1]]);
        }
    }
    let (blades, _, turn, _) = iris.parts();
    for k in 0..blades {
        let (s, c) = (turn + (2 * k + 1) as f64 * std::f64::consts::PI / blades as f64).sin_cos();
        w.extend([c, s]);
    }
    Ok(w)
}
