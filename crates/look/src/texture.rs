//! A picture as a function of place: any point, at any width of blur, from a
//! stack of ever smaller copies. Values are linear Rec.709, so a blur is what an
//! eye too far away to tell the texels apart would see.

use crate::color::{from_srgb, Rgb};
use crate::image::parallel;
use crate::raster::{Codes, Raster};
use std::sync::OnceLock;

pub struct Texture {
    levels: Vec<Level>,
}

struct Level {
    width: usize,
    height: usize,
    texels: Texels,
}
/// The full size keeps its codes, for a quarter of the memory.
enum Texels {
    Codes(Codes),
    Linear(Vec<[f32; 3]>),
}

/// What lies past the edges of the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /** the picture again */
    Repeat,
    /** its last texel */
    Hold,
}

impl Texture {
    pub fn new(r: Raster) -> Texture {
        let mut levels =
            vec![Level { width: r.width, height: r.height, texels: Texels::Codes(r.codes) }];
        while let Some(next) =
            levels.last().filter(|l| l.width > 1 || l.height > 1).map(Level::half)
        {
            levels.push(next);
        }
        Texture { levels }
    }
    pub fn size(&self) -> [usize; 2] {
        [self.levels[0].width, self.levels[0].height]
    }

    /// The colour at `[u, v]`, which runs from 0 to 1 over the picture with v
    /// going up, blurred over about `width` texels.
    pub fn at(&self, [u, v]: [f64; 2], width: f64, edges: [Edge; 2]) -> Rgb {
        let top = self.levels.len() - 1;
        let level = width.max(1.0).log2().min(top as f64);
        let (i, f) = (level as usize, level.fract());
        let uv = [u, 1.0 - v];
        let near = self.levels[i].at(uv, edges);
        if f == 0.0 {
            return near;
        }
        let far = self.levels[i + 1].at(uv, edges);
        std::array::from_fn(|k| near[k] * (1.0 - f) + far[k] * f)
    }
}

impl Level {
    fn texel(&self, x: usize, y: usize) -> Rgb {
        let i = y * self.width + x;
        match &self.texels {
            Texels::Codes(Codes::Eight(c)) => {
                let t = table8();
                c[i].map(|c| t[c as usize] as f64)
            }
            Texels::Codes(Codes::Sixteen(c)) => {
                let t = table16();
                c[i].map(|c| t[c as usize] as f64)
            }
            Texels::Linear(c) => c[i].map(f64::from),
        }
    }
    /// Straight lines between the middles of texels, v going down.
    fn at(&self, uv: [f64; 2], edges: [Edge; 2]) -> Rgb {
        let along = |u: f64, n: usize, edge: Edge| {
            let x = match edge {
                Edge::Repeat => u - u.floor(),
                Edge::Hold => u.clamp(0.0, 1.0),
            } * n as f64
                - 0.5;
            let i = x.floor();
            let place = |i: isize| match edge {
                Edge::Repeat => i.rem_euclid(n as isize),
                Edge::Hold => i.clamp(0, n as isize - 1),
            } as usize;
            (place(i as isize), place(i as isize + 1), x - i)
        };
        let (x0, x1, fx) = along(uv[0], self.width, edges[0]);
        let (y0, y1, fy) = along(uv[1], self.height, edges[1]);
        let [a, b, c, d] =
            [self.texel(x0, y0), self.texel(x1, y0), self.texel(x0, y1), self.texel(x1, y1)];
        std::array::from_fn(|k| {
            (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy
        })
    }
    /// Half the size, rounded down. Each texel is the exact mean of what it covers,
    /// so the mean of the picture stays what it was.
    fn half(&self) -> Level {
        let (width, height) = ((self.width / 2).max(1), (self.height / 2).max(1));
        // Which texels each new one covers, and how much of it each makes up.
        let spans = |from: usize, to: usize| {
            (0..to)
                .map(|i| {
                    let k = from as f64 / to as f64;
                    let (a, b) = (i as f64 * k, (i + 1) as f64 * k);
                    (a as usize..(b.ceil() as usize).min(from))
                        .map(|j| (j, ((j as f64 + 1.0).min(b) - (j as f64).max(a)) / k))
                        .filter(|s| s.1 > 1e-9)
                        .collect()
                })
                .collect::<Vec<Vec<(usize, f64)>>>()
        };
        let (xs, ys) = (spans(self.width, width), spans(self.height, height));
        let rows = parallel(height, |y| {
            xs.iter()
                .map(|xs| {
                    let mut sum = [0.0; 3];
                    for &(j, wy) in &ys[y] {
                        for &(i, wx) in xs {
                            let c = self.texel(i, j);
                            for k in 0..3 {
                                sum[k] += c[k] * wx * wy;
                            }
                        }
                    }
                    sum.map(|v| v as f32)
                })
                .collect::<Vec<_>>()
        });
        Level { width, height, texels: Texels::Linear(rows.concat()) }
    }
}

fn table8() -> &'static [f32; 256] {
    static T: OnceLock<[f32; 256]> = OnceLock::new();
    T.get_or_init(|| std::array::from_fn(|i| from_srgb(i as f64 / 255.0) as f32))
}
fn table16() -> &'static [f32] {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| (0..65_536).map(|i| from_srgb(i as f64 / 65_535.0) as f32).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use spectra::Rng;

    fn noise(width: usize, height: usize) -> Texture {
        let mut r = Rng::new(9, 0, 0, 0);
        Texture::new(Raster {
            width,
            height,
            codes: Codes::Eight(
                (0..width * height)
                    .map(|_| std::array::from_fn(|_| (r.f64() * 256.0) as u8))
                    .collect(),
            ),
        })
    }
    #[test]
    fn every_copy_has_the_same_mean() {
        for (w, h) in [(64, 64), (37, 90), (1, 5), (301, 7)] {
            let t = noise(w, h);
            let mean = |l: &Level| {
                (0..l.height).flat_map(|y| (0..l.width).map(move |x| l.texel(x, y)[1])).sum::<f64>()
                    / (l.width * l.height) as f64
            };
            let want = mean(&t.levels[0]);
            for l in &t.levels {
                assert!((mean(l) - want).abs() < 1e-6, "{w}x{h} at {}x{}", l.width, l.height);
            }
            let last = t.levels.last().unwrap();
            assert_eq!((last.width, last.height), (1, 1));
            // However it is asked for, a wide blur is the mean.
            assert!((t.at([0.3, 0.8], 1e9, [Edge::Repeat; 2])[1] - want).abs() < 1e-6);
        }
    }
    #[test]
    fn texels_are_where_they_should_be() {
        // Two by two: red and green above, blue and white below.
        let t = Texture::new(Raster {
            width: 2,
            height: 2,
            codes: Codes::Eight(vec![[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]]),
        });
        for (uv, want) in [
            ([0.25, 0.75], [1.0, 0.0, 0.0]),
            ([0.75, 0.75], [0.0, 1.0, 0.0]),
            ([0.25, 0.25], [0.0, 0.0, 1.0]),
            ([0.75, 0.25], [1.0; 3]),
        ] {
            assert_eq!(t.at(uv, 0.0, [Edge::Hold; 2]), want);
            assert_eq!(t.at([uv[0] - 3.0, uv[1] + 7.0], 0.0, [Edge::Repeat; 2]), want);
        }
        assert_eq!(t.at([0.0, 0.75], 0.0, [Edge::Hold; 2]), [1.0, 0.0, 0.0]);
        assert_eq!(t.at([0.0, 0.75], 0.0, [Edge::Repeat; 2]), [0.5, 0.5, 0.0]);
        assert_eq!(t.at([0.5, 0.5], 0.0, [Edge::Repeat; 2]), [0.5; 3]);
    }
    #[test]
    fn blur_grows_without_steps_and_never_leaves_the_range() {
        let t = noise(50, 33);
        let mut r = Rng::new(1, 0, 0, 0);
        for _ in 0..2000 {
            let (uv, w) = ([r.f64() * 4.0 - 2.0, r.f64() * 4.0 - 2.0], 60f64.powf(r.f64()));
            let (a, b) = (t.at(uv, w, [Edge::Repeat; 2]), t.at(uv, w * 1.0001, [Edge::Repeat; 2]));
            for k in 0..3 {
                assert!((a[k] - b[k]).abs() < 1e-3 && (0.0..=1.0).contains(&a[k]));
            }
        }
    }
}
