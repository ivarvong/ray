//! Light that a lens scatters: glass, its coats, dust and a mist filter send a
//! little of what is very bright to places around it. Nothing is lost by it.

use spectra::{host, Frame};

/// How wide each ring is, as a part of the picture's width, and its share. Each is
/// about three times as wide as the last and brings a little less, so brightness
/// falls off with somewhat more than the square of the distance, as measured
/// in lenses.
const RINGS: [(f64, f64); 5] =
    [(0.0012, 0.34), (0.004, 0.26), (0.012, 0.18), (0.036, 0.13), (0.1, 0.09)];

/// Spreads `share` of all light, 0 to 1. What would land beside the picture is
/// put back at its edge.
pub fn glare(f: &Frame, share: f64) -> Frame {
    let mut out = f.clone();
    if share <= 0.0 {
        return out;
    }
    let (w, h) = (f.width, f.height);
    let mut sum = vec![[0.0f32; 3]; w * h];
    let mut layer = f.xyz.clone();
    for (wide, part) in RINGS {
        let wide = (wide * w as f64).max(0.7);
        if wide < 16.0 {
            // A bell, which is the one shape that comes out round when it is laid
            // along rows and then along columns.
            let half = (4.0 * wide).ceil() as isize;
            let bell: Vec<f64> =
                (-half..=half).map(|i| (-0.5 * (i as f64 / wide).powi(2)).exp()).collect();
            let all: f64 = bell.iter().sum();
            let bell: Vec<f32> = bell.iter().map(|b| (b / all) as f32).collect();
            layer = belled(&belled(&layer, w, h, &bell), h, w, &bell);
        } else {
            // Six boxes make a bell to within what an eye could see.
            const BOXES: usize = 6;
            let r = (wide * (3.0 / BOXES as f64).sqrt() - 0.5).round() as usize;
            for _ in 0..BOXES {
                layer = turned(&turned(&layer, w, h, r), h, w, r);
            }
        }
        for (s, v) in sum.iter_mut().zip(&layer) {
            (0..3).for_each(|c| s[c] += part as f32 * v[c]);
        }
    }
    let share = share.min(1.0) as f32;
    for (p, s) in out.xyz.iter_mut().zip(&sum) {
        (0..3).for_each(|c| p[c] = p[c] * (1.0 - share) + s[c] * share);
    }
    out
}

/// A box blur along rows, laid on its side, so that twice does both ways.
/// Each row keeps its light: what a box would take from beyond an end, it takes
/// mirrored from this side.
fn turned(a: &[[f32; 3]], w: usize, h: usize, r: usize) -> Vec<[f32; 3]> {
    let r = r.min(w) as isize;
    let rows = host::map(h, |y| {
        let row = &a[y * w..(y + 1) * w];
        let at = |i: isize| {
            let w = w as isize;
            let i = if i < 0 { -1 - i } else { i };
            row[if i >= w { 2 * w - 1 - i } else { i }.clamp(0, w - 1) as usize]
        };
        let mut s = [0.0f64; 3];
        for i in -r..=r {
            (0..3).for_each(|c| s[c] += at(i)[c] as f64);
        }
        (0..w as isize)
            .map(|x| {
                let out = s.map(|v| (v.max(0.0) / (2 * r + 1) as f64) as f32);
                let (new, old) = (at(x + r + 1), at(x - r));
                (0..3).for_each(|c| s[c] += new[c] as f64 - old[c] as f64);
                out
            })
            .collect::<Vec<_>>()
    });
    on_its_side(&rows, w, h)
}

/// The same for a short bell, summed as it stands.
fn belled(a: &[[f32; 3]], w: usize, h: usize, bell: &[f32]) -> Vec<[f32; 3]> {
    let half = (bell.len() / 2) as isize;
    let rows = host::map(h, |y| {
        let row = &a[y * w..(y + 1) * w];
        let w = w as isize;
        (0..w)
            .map(|x| {
                let mut s = [0.0f32; 3];
                for (k, b) in bell.iter().enumerate() {
                    let i = x + k as isize - half;
                    let i = if i < 0 { -1 - i } else { i };
                    let i = if i >= w { 2 * w - 1 - i } else { i }.clamp(0, w - 1);
                    (0..3).for_each(|c| s[c] += b * row[i as usize][c]);
                }
                s
            })
            .collect::<Vec<_>>()
    });
    on_its_side(&rows, w, h)
}

fn on_its_side(rows: &[Vec<[f32; 3]>], w: usize, h: usize) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0f32; 3]; w * h];
    for (y, row) in rows.iter().enumerate() {
        for (x, v) in row.iter().enumerate() {
            out[x * h + y] = *v;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: usize, h: usize, spots: &[(usize, usize)]) -> Frame {
        let mut xyz = vec![[0.0; 3]; w * h];
        spots.iter().for_each(|&(x, y)| xyz[y * w + x] = [900.0, 1000.0, 300.0]);
        Frame { width: w, height: h, xyz, variance_y: vec![0.0; w * h], samples: 1 }
    }

    #[test]
    fn no_light_is_lost_or_made() {
        let f = frame(160, 90, &[(80, 45), (0, 0), (159, 20)]);
        let g = glare(&f, 0.3);
        for c in 0..3 {
            let sum = |f: &Frame| f.xyz.iter().map(|p| p[c] as f64).sum::<f64>();
            assert!((sum(&g) / sum(&f) - 1.0).abs() < 1e-4);
        }
        assert_eq!(glare(&f, 0.0).xyz, f.xyz);
    }

    #[test]
    fn rings_are_round_and_weaken_outwards() {
        let g = glare(&frame(161, 161, &[(80, 80)]), 0.2);
        let y = |x: usize, y: usize| g.xyz[y * 161 + x][1];
        assert!((y(80, 80) - 800.0).abs() < 40.0);
        for d in [3, 9, 30] {
            assert!((y(80 + d, 80) / y(80, 80 - d) - 1.0).abs() < 1e-3);
            assert!(y(80 + d, 80) > 2.0 * y(80 + 2 * d, 80));
            assert!(y(80 + 2 * d, 80) > 0.0);
            // As bright on the slant as straight on, at the same distance.
            let s = (d as f64 * 0.5f64.sqrt()).round() as usize;
            let r = (2.0f64).sqrt() * s as f64;
            let (lo, hi) = (y(80 + r.floor() as usize, 80), y(80 + r.ceil() as usize, 80));
            let slant = y(80 + s, 80 + s);
            assert!(slant < 1.12 * lo && slant > 0.88 * hi, "{d}: {hi} {slant} {lo}");
        }
    }
}
