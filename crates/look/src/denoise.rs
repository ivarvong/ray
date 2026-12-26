//! Noise removal across space and time, always a separate picture beside the
//! raw one. Biased by nature: use the raw frame for measurement.
//!
//! Non-local means (Buades 2005) driven by the renderer's own noise estimate
//! (Rousselle, Knaus & Zwicker 2012): a pixel is averaged with others whose
//! surroundings differ by no more than their noise explains. Neighbouring
//! frames are searched too, along estimated motion, and that is what stops
//! flicker: consecutive outputs are averages of nearly the same samples.
use crate::image::parallel;
use spectra::{host, Frame, Guides};

/// One rendered frame and, if there are any, its guides.
#[derive(Clone, Copy)]
pub struct Shot<'a> {
    pub frame: &'a Frame,
    pub guides: Option<&'a Guides>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// How many standard deviations of difference still count as noise.
    pub strength: f32,
    /// Pixels searched each way around the expected position.
    pub search: i32,
    /// Farthest motion looked for between neighbouring frames, pixels.
    pub motion: i32,
    /// How far two normals may lean apart, as 1 less their cosine, before it
    /// counts against averaging. 0.1 is loose; 0.0015, about 3 degrees, keeps
    /// relief such as brush marks or printed layers, where all of it is in focus.
    pub tilt: f32,
    /// Lose as little light as can be. A still comes out nearer to the truth;
    /// a clip would too, but flickers a little more, so for now clips are
    /// cleaned without (`render::output`).
    pub keep_light: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self { strength: 0.45, search: 5, motion: 32, tilt: 0.1, keep_light: true }
    }
}

const TILE: usize = 32;
/// Tiles start this far apart and fade into each other over the overlap, so
/// two tiles that judged motion differently leave no edge.
const STEP: usize = 24;
const PATCH: i32 = 2;

/// Clean `shots[at]` using every shot given: pass the frame alone for a still,
/// or two on either side for film.
///
/// Twice over. The first time goes carefully, so little real detail is lost.
/// What is alike shows far better in those pictures than in noisy ones, so the
/// second time can average boldly, and still averages the raw pixels. Where
/// that smears detail the first time had kept, the raw picture tells: it
/// strays from the bold one by more than its noise explains (Stein 1981).
/// So each spot takes whichever of the two should be nearer to the truth.
///
/// Of what is dropped as a stray, what many paths agree on comes back.
pub fn denoise(shots: &[Shot], at: usize, s: &Settings) -> Frame {
    denoise_whole(shots, &shots.iter().map(|s| s.frame).collect::<Vec<_>>(), at, s)
}

/// The same for shots that leave out light too rare to clean. `whole` are
/// their frames with that light, so that it can come back too.
pub fn denoise_whole(shots: &[Shot], whole: &[&Frame], at: usize, s: &Settings) -> Frame {
    let ready: Vec<Ready> = shots.iter().map(|shot| Ready::new(shot, s)).collect();
    denoise_ready(shots, whole, &ready.iter().collect::<Vec<_>>(), at, s)
}

/// What there is to work out about a shot by itself. In a clip each frame
/// helps to clean five, so keep this and it is done once.
pub struct Ready {
    basics: Basics,
    /** cleaned by itself, with care */
    once: Frame,
    /** how much each pixel counts in that */
    own: Vec<f32>,
}
impl Ready {
    pub fn new(shot: &Shot, s: &Settings) -> Self {
        let basics = Basics::new(shot, s.keep_light);
        let (once, own) =
            clean(&[&Layer { shot: *shot, once: None, basics: &basics }], 0, &[], &careful(s));
        Self { basics, once, own }
    }
}
fn careful(s: &Settings) -> Settings {
    Settings { strength: if s.keep_light { 0.7 } else { 0.8 } * s.strength, ..*s }
}

/// The same again, with `ready` made from the shots and these settings.
pub fn denoise_ready(
    shots: &[Shot],
    whole: &[&Frame],
    ready: &[&Ready],
    at: usize,
    s: &Settings,
) -> Frame {
    assert!(
        shots.len() == whole.len() && shots.len() == ready.len(),
        "every shot needs its whole frame, and what is ready of it"
    );
    let mut layers: Vec<Layer> = shots
        .iter()
        .zip(ready)
        .map(|(shot, r)| Layer { shot: *shot, once: None, basics: &r.basics })
        .collect();
    // Where each frame's tiles went is the same question both times.
    let moves = moves(&layers, at, s.motion);
    let (first, own) = if shots.len() == 1 {
        (ready[0].once.clone(), ready[0].own.clone())
    } else {
        clean(&layers.iter().collect::<Vec<_>>(), at, &moves, &careful(s))
    };
    for (l, r) in layers.iter_mut().zip(ready) {
        l.once = Some(&r.once);
    }
    let bold = Settings { strength: 2.9 * s.strength, search: s.search + 2, ..*s };
    let (mut out, bold_own) = clean(&layers.iter().collect::<Vec<_>>(), at, &moves, &bold);
    let me = &layers[at];
    // Expected squared error, but for a part that both have in common.
    let gain: Vec<f32> = (0..own.len())
        .map(|p| {
            if me.stray[p] {
                return 0.0;
            }
            let error = |f: &Frame, own: f32| {
                (f.xyz[p][1] - me.shot.frame.xyz[p][1]).powi(2) + 2.0 * own * me.variance[p]
            };
            error(&first, own[p]) - error(&out, bold_own[p])
        })
        .collect();
    let (gain, noise) = (blur(&gain, me.w, me.h, 4), blur(&me.variance, me.w, me.h, 4));
    for p in 0..gain.len() {
        let k = (0.5 + gain[p] / (0.3 * noise[p] + 1e-30)).clamp(0.0, 1.0);
        let mix = |bold: f32, careful: f32| careful + k * (bold - careful);
        for c in 0..3 {
            out.xyz[p][c] = mix(out.xyz[p][c], first.xyz[p][c]);
        }
        out.variance_y[p] = mix(out.variance_y[p], first.variance_y[p]);
    }
    if s.keep_light {
        give_back(&mut out, &layers, whole, at);
    }
    out
}

/// Strays are dropped, and light too rare to clean was left out. Together that
/// can be a few percent of the light, so what is sure of it comes back.
///
/// Spread over the pixels near it, in proportion to what each has and how
/// unsure it is, it raises them by a shade and draws no spot. Not further: what
/// a mirror lost would then light the clean wall beside it. And one stroke of
/// luck says little about how much is missing, so chance is taken off first:
/// where many paths tell the same nearly all comes back, where one does none.
///
/// All shots say how much is missing, the nearest most, or a clip would flicker.
fn give_back(out: &mut Frame, layers: &[Layer], whole: &[&Frame], at: usize) {
    /// Twice this far, falling off evenly.
    const FAR: i32 = 4;
    /// No pixel hands back more than this many times what those near it have.
    const MOST: f32 = 10.0;
    /// What is missing counts as far as its square is more than this many times
    /// its variance. By trial: with 3 some places get light that isn't theirs.
    const DOUBT: f32 = 6.0;
    let (w, h) = (out.width as i32, out.height as i32);
    let soft = |v: &[f32]| blur(&blur(v, w, h, FAR), w, h, FAR);
    // The mean of the squares of its weights, over the square of their mean:
    // from the variance of one pixel to that of the soft mean.
    let calmer = (2.0 / 3.0 / (2 * FAR + 1) as f32).powi(2);
    let counts: Vec<f32> =
        (0..layers.len()).map(|k| 3usize.saturating_sub(k.abs_diff(at)).max(1) as f32).collect();
    let all: f32 = counts.iter().sum();
    // Half of its full share for a pixel that is unsure by a tenth.
    let takes: Vec<f32> = out
        .xyz
        .iter()
        .zip(&layers[at].variance)
        .map(|(v, noise)| {
            let unsure = noise.max(0.0).sqrt();
            unsure / (unsure + 0.1 * v[1].max(0.0) + 1e-20)
        })
        .collect();
    let more = parallel(3, |c| {
        let near = soft(
            &out.xyz
                .iter()
                .zip(&takes)
                .map(|(v, takes)| v[c].max(0.0) * takes)
                .collect::<Vec<f32>>(),
        );
        let mut back = vec![0.0f32; near.len()];
        for ((l, whole), count) in layers.iter().zip(whole).zip(&counts) {
            for (p, (all_light, sure)) in whole.xyz.iter().zip(&l.shot.frame.xyz).enumerate() {
                let light = all_light[c]
                    - if l.stray[p] { l.once.map_or(0.0, |o| o.xyz[p][c]) } else { sure[c] };
                let light = light.clamp(-MOST * near[p], MOST * near[p]);
                if light != 0.0 {
                    back[p] += count / all * light / near[p];
                }
            }
        }
        let square = soft(&back.iter().map(|b| b * b).collect::<Vec<f32>>());
        let mean = soft(&back);
        for ((b, mean), square) in back.iter_mut().zip(mean).zip(square) {
            *b *= (1.0 - DOUBT * calmer * square / (mean * mean + 1e-30)).max(0.0)
        }
        soft(&back)
    });
    for (p, v) in out.xyz.iter_mut().enumerate() {
        for c in 0..3 {
            v[c] *= (1.0 + takes[p] * more[c][p]).max(0.0)
        }
    }
}

/// The tiles of a picture: how many across and down, and how far apart. A frame
/// cleaned by itself has no motion to judge, so its tiles agree where they
/// overlap, and need not.
struct Tiles {
    across: usize,
    down: usize,
    step: usize,
}
impl Tiles {
    fn new(w: usize, h: usize, alone: bool) -> Self {
        let step = if alone { TILE } else { STEP };
        let more = usize::from(!alone);
        Self { across: w.div_ceil(step) + more, down: h.div_ceil(step) + more, step }
    }
    fn origin(&self, i: usize) -> [i32; 2] {
        [i % self.across, i / self.across]
            .map(|k| (k * self.step) as i32 - (TILE - self.step) as i32)
    }
}

/// Where each tile of `layers[at]` went in every other layer.
fn moves(layers: &[Layer], at: usize, reach: i32) -> Vec<Vec<[i32; 2]>> {
    if layers.len() == 1 {
        return vec![];
    }
    let tiles = Tiles::new(layers[at].w as usize, layers[at].h as usize, false);
    layers
        .iter()
        .enumerate()
        .map(|(k, l)| {
            if k == at {
                return vec![[0, 0]; tiles.across * tiles.down];
            }
            let found = parallel(tiles.across * tiles.down, |i| {
                motion(&layers[at], l, tiles.origin(i), reach)
            });
            settle(&found, tiles.across, tiles.down)
        })
        .collect()
}

/// One pass: the picture, and how much each pixel counts in its own average.
/// `moves` as the function of that name has them; none for a frame alone.
fn clean(layers: &[&Layer], at: usize, moves: &[Vec<[i32; 2]>], s: &Settings) -> (Frame, Vec<f32>) {
    let shots: Vec<Shot> = layers.iter().map(|l| l.shot).collect();
    let (w, h) = (shots[at].frame.width, shots[at].frame.height);
    assert!(
        shots.iter().all(|s| (s.frame.width, s.frame.height) == (w, h)),
        "frames differ in size"
    );
    let grid = Tiles::new(w, h, layers.len() == 1);
    let (tx, ty, lead) = (grid.across, grid.down, (TILE - grid.step) as i32);
    let origin = |i: usize| grid.origin(i);
    // Where neighbouring tiles overlap and agree on every motion, both would find
    // the same: the later one takes it over from the earlier.
    let went = |i: usize| moves.iter().map(move |m| m[i]);
    let shares = |i: usize| {
        (lead > 0)
            .then(|| [i % tx > 0 && went(i).eq(went(i - 1)), i >= tx && went(i).eq(went(i - tx))])
            .unwrap_or_default()
    };
    let mut tiles = parallel(tx * ty, |i| {
        clean_tile(
            layers,
            at,
            origin(i),
            &if moves.is_empty() { vec![[0, 0]] } else { went(i).collect() },
            shares(i).map(|s| if s { lead as usize } else { 0 }),
            s,
        )
    });
    for i in 0..tiles.len() {
        let [left, up] = shares(i);
        for (yes, from, wide, high, by) in [
            (up, i.wrapping_sub(tx), TILE, TILE - grid.step, grid.step * TILE),
            (left, i.wrapping_sub(1), TILE - grid.step, TILE, grid.step),
        ] {
            if !yes {
                continue;
            }
            let (before, now) = tiles.split_at_mut(i);
            for y in 0..high {
                now[0][y * TILE..][..wide].copy_from_slice(&before[from][y * TILE + by..][..wide])
            }
        }
    }
    // Rises over the overlap, so neighbouring tiles always add up to 1.
    let fade = |k: usize| {
        if lead == 0 {
            1.0
        } else {
            ((k as f32 + 0.5) / lead as f32)
                .min((TILE as f32 - k as f32 - 0.5) / lead as f32)
                .min(1.0)
        }
    };
    let mut out = shots[at].frame.clone();
    out.xyz.fill([0.0; 3]);
    out.variance_y.fill(0.0);
    let mut own = vec![0.0f32; w * h];
    for (i, t) in tiles.into_iter().enumerate() {
        let [x0, y0] = origin(i);
        for (k, (xyz, var, itself)) in t.into_iter().enumerate() {
            let (x, y) = (x0 + (k % TILE) as i32, y0 + (k / TILE) as i32);
            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                continue;
            }
            let (p, f) = (y as usize * w + x as usize, fade(k % TILE) * fade(k / TILE));
            for c in 0..3 {
                out.xyz[p][c] += f * xyz[c]
            }
            out.variance_y[p] += f * var;
            own[p] += f * itself;
        }
    }
    (out, own)
}

/// Take the vector in each 3×3 neighbourhood that is nearest to all the others:
/// a lone tile misled by noise falls in line, real edges of motion stay.
fn settle(v: &[[i32; 2]], w: usize, h: usize) -> Vec<[i32; 2]> {
    (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let near: Vec<[i32; 2]> = (y.saturating_sub(1)..(y + 2).min(h))
                .flat_map(|b| (x.saturating_sub(1)..(x + 2).min(w)).map(move |a| v[b * w + a]))
                .collect();
            let far = |m: &[i32; 2]| {
                near.iter()
                    .map(|n| f64::from((m[0] - n[0]).pow(2) + (m[1] - n[1]).pow(2)).sqrt())
                    .sum::<f64>()
            };
            near.iter().copied().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(v[i])
        })
        .collect()
}

/// A frame made ready for comparing.
struct Layer<'a> {
    shot: Shot<'a>,
    /** the same cleaned once already: what to compare by, the second time */
    once: Option<&'a Frame>,
    basics: &'a Basics,
}
impl std::ops::Deref for Layer<'_> {
    type Target = Basics;
    fn deref(&self) -> &Basics {
        self.basics
    }
}

/// Variance smoothed, luminance blurred, and so on.
struct Basics {
    /** whose guides to go by: usually the pixel's own */
    guide: Vec<u32>,
    /** guide colours, blurred: on glossy and frosted surfaces they are noisy too */
    albedo: Option<[Vec<f32>; 3]>,
    w: i32,
    h: i32,
    variance: Vec<f32>,
    /** how much more X and Z jitter than Y */
    restless: [Vec<f32>; 2],
    /** mean over 9×9 pixels, and that mean's variance */
    broad: Vec<f32>,
    broad_variance: Vec<f32>,
    stray: Vec<bool>,
    soft: Vec<f32>,
    small: Vec<f32>,
    sw: i32,
    sh: i32,
}

impl Basics {
    fn new(shot: &Shot, keep_light: bool) -> Self {
        let f = shot.frame;
        let (w, h) = (f.width as i32, f.height as i32);
        // One sample gives no estimate; take the pixel itself as its own noise.
        let known: Vec<f32> = f
            .variance_y
            .iter()
            .zip(&f.xyz)
            .map(|(&v, p)| if v.is_finite() { v } else { p[1] * p[1] })
            .collect();
        // A stray path: far brighter than its surroundings, and by its own
        // account mostly noise. Real highlights are bright but certain. A lone
        // path of one wavelength adds little light but much colour, so what is
        // coloured unlike its surroundings is judged by the light it adds.
        let plane = |c: usize| f.xyz.iter().map(|p| p[c]).collect::<Vec<f32>>();
        let planes = [plane(0), plane(1), plane(2)];
        let stray: Vec<bool> = each(w, h, |i| {
            let (p, v) = (i as usize, f.xyz[i as usize]);
            let unsure = known[p].sqrt();
            // It stands alone: light that is really there also reaches the
            // pixels beside it, and in every channel.
            let over: [f32; 3] = std::array::from_fn(|c| {
                v[c] / beside(i, w, h).map(|q| planes[c][q]).fold(1e-20, f32::max)
            });
            // Few samples of one wavelength each make a grain of pure colours, blue
            // the rarest. Those are what the true colour is made of, and to drop
            // the rare ones turns glass yellow. So a stray has no others near.
            let alone = |c: usize| {
                around(i, w, h, 3).filter(|&q| planes[c][q] > 0.3 * v[c]).take(3).count() < 3
            };
            if [0, 2].into_iter().any(|c| over[c] > 2.0 && over[c] > 2.0 * over[1] && alone(c)) {
                return true;
            }
            // Nearly every pixel ends here, without its medians.
            if (0..3).all(|c| common(&planes[c], w, h, i % w, i / w, v[c] / 3.0)) {
                return false;
            }
            let m: [f32; 3] =
                std::array::from_fn(|c| median(&planes[c], w, h, i % w, i / w).max(1e-20));
            (0..3).any(|c| unsure > 0.4 * (v[1] - m[1]).abs() && v[c] > 3.0 * m[c] && alone(c))
        });
        // Strays count for nothing, so they must not widen what looks like noise.
        let (mut quiet, mut y) = (known, plane(1));
        for i in (0..w * h).filter(|&i| stray[i as usize]) {
            quiet[i as usize] = median(&quiet, w, h, i % w, i / w);
            y[i as usize] = median(&y, w, h, i % w, i / w);
        }
        // Few samples miss rare bright paths and then report too little noise.
        // The neighbourhood knows better, so take the larger of two scales. But
        // not where nine pixels are far calmer than all around them: they are
        // right, and would take on light from bright spots beside them.
        let variance = blur(&quiet, w, h, 1)
            .into_iter()
            .zip(blur(&quiet, w, h, 4))
            .map(|(a, b)| a.max(if keep_light { (0.7 * b).min(64.0 * a) } else { 0.7 * b }))
            .collect();
        // From pixel to pixel. Much more where each path carries one wavelength,
        // and elsewhere by the colour.
        let jitter = |v: &[f32]| {
            let calm: Vec<f32> =
                (0..w * h)
                    .map(|i| {
                        if stray[i as usize] {
                            median(v, w, h, i % w, i / w)
                        } else {
                            v[i as usize]
                        }
                    })
                    .collect();
            blur(
                &each(w, h, |i| {
                    let (sum, n) =
                        beside(i, w, h).fold((0.0, 0.0), |(s, n), q| (s + calm[q], n + 1.0));
                    (calm[i as usize] - sum / n).powi(2)
                }),
                w,
                h,
                4,
            )
        };
        let ys = jitter(&planes[1]);
        let restless = [0, 2].map(|c| {
            jitter(&planes[c])
                .into_iter()
                .zip(&ys)
                .map(|(a, b)| (a / (b + 1e-30)).max(0.05))
                .collect()
        });
        // A small lamp would light up a whole square of these means, and all in
        // it would look unlike all around it. So it is left out of them.
        let broad = without_lamps(&y, &quiet, w, h);
        let broad_variance = blur(&quiet, w, h, 4).into_iter().map(|v| v / 81.0).collect();
        // Square root evens out noise between dark and bright.
        let soft = blur(&y.iter().map(|v| v.max(0.0).sqrt()).collect::<Vec<_>>(), w, h, 1);
        let (sw, sh) = (w / 4, h / 4);
        let small = (0..sw * sh)
            .map(|i| {
                let (x, y) = (i % sw * 4, i / sw * 4);
                (0..16).map(|k| soft[((y + k / 4) * w + x + k % 4) as usize]).sum::<f32>() / 16.0
            })
            .collect();
        let guide: Vec<u32> = (0..w * h)
            .map(|i| shot.guides.map_or(i, |g| stand_in(&g.depth, w, h, i)) as u32)
            .collect();
        let albedo = shot.guides.map(|g| {
            std::array::from_fn(|c| {
                blur(&guide.iter().map(|&p| g.albedo[p as usize][c]).collect::<Vec<_>>(), w, h, 1)
            })
        });
        Self {
            guide,
            albedo,
            w,
            h,
            variance,
            restless,
            broad,
            broad_variance,
            stray,
            soft,
            small,
            sw,
            sh,
        }
    }
    fn index(&self, x: i32, y: i32) -> usize {
        (y.clamp(0, self.h - 1) * self.w + x.clamp(0, self.w - 1)) as usize
    }
}

/// Means over the 9×9 around each pixel, without what is far brighter than they
/// are and surely so. What may be luck stays in: it is part of the light there.
fn without_lamps(y: &[f32], variance: &[f32], w: i32, h: i32) -> Vec<f32> {
    /// This many times the mean.
    const FAR: f32 = 4.0;
    /// Its noise is at most this part of it.
    const SURE: f32 = 0.5;
    let mut mean = blur(y, w, h, 4);
    let mut left = 0;
    // Leaving one out brings the mean down, and then others stand out too.
    for _ in 0..3 {
        let stays: Vec<f32> = (0..y.len())
            .map(|p| {
                if y[p] > FAR * mean[p] && variance[p] < (SURE * y[p]).powi(2) {
                    0.0
                } else {
                    1.0
                }
            })
            .collect();
        let out = stays.iter().filter(|s| **s == 0.0).count();
        if out == left {
            break;
        }
        left = out;
        let some = blur(&y.iter().zip(&stays).map(|(y, s)| y * s).collect::<Vec<_>>(), w, h, 4);
        for ((m, some), n) in mean.iter_mut().zip(some).zip(blur(&stays, w, h, 4)) {
            if n > 0.0 {
                *m = some / n
            }
        }
    }
    mean
}

/// The pixels beside `i`.
fn beside(i: i32, w: i32, h: i32) -> impl Iterator<Item = usize> {
    around(i, w, h, 1)
}

/// The pixels up to `r` away from `i`.
fn around(i: i32, w: i32, h: i32, r: i32) -> impl Iterator<Item = usize> {
    let (x, y) = (i % w, i / w);
    (-r..=r)
        .flat_map(move |b| (-r..=r).map(move |a| (x + a, y + b)))
        .filter(move |&(a, b)| (a, b) != (x, y) && a >= 0 && b >= 0 && a < w && b < h)
        .map(move |(a, b)| (b * w + a) as usize)
}

/// With few samples, now and then none of a pixel's paths finds a surface that
/// scatters. It then looks like open sky amid a floor, is matched with nothing
/// and keeps its noise. Such a pixel goes by the guides of one beside it.
fn stand_in(depth: &[f32], w: i32, h: i32, i: i32) -> i32 {
    if depth[i as usize] > 0.0 {
        return i;
    }
    let mut found: Vec<usize> = beside(i, w, h).filter(|&q| depth[q] > 0.0).collect();
    if 2 * found.len() <= beside(i, w, h).count() {
        return i;
    }
    let mid = found.len() / 2;
    *found.select_nth_unstable_by(mid, |a, b| depth[*a].total_cmp(&depth[*b])).1 as i32
}

/// Is the median around a pixel, as `median` has it, at least `least`?
fn common(v: &[f32], w: i32, h: i32, x: i32, y: i32, least: f32) -> bool {
    let (x0, x1) = ((x - 2).max(0) as usize, (x + 2).min(w - 1) as usize);
    let (y0, y1) = ((y - 2).max(0) as usize, (y + 2).min(h - 1) as usize);
    let n = (x1 - x0 + 1) * (y1 - y0 + 1);
    let above = (y0..=y1)
        .map(|y| {
            v[y * w as usize + x0..=y * w as usize + x1]
                .iter()
                .map(|&v| usize::from(v >= least))
                .sum::<usize>()
        })
        .sum::<usize>();
    above >= n - n / 2
}

fn median(v: &[f32], w: i32, h: i32, x: i32, y: i32) -> f32 {
    let (mut near, mut n) = ([0.0; 25], 0);
    for b in (y - 2).max(0)..=(y + 2).min(h - 1) {
        for a in (x - 2).max(0)..=(x + 2).min(w - 1) {
            near[n] = v[(b * w + a) as usize];
            n += 1;
        }
    }
    *near[..n].select_nth_unstable_by(n / 2, f32::total_cmp).1
}

/// Mean over the pixels up to `r` away each way, across and then down.
fn blur(v: &[f32], w: i32, h: i32, r: i32) -> Vec<f32> {
    let (wide, high) = (w as usize, h as usize);
    let reach = |x: i32, n: i32| ((x - r).max(0) as usize, (x + r).min(n - 1) as usize);
    let across = host::map(high, |y| {
        let row = &v[y * wide..][..wide];
        (0..w)
            .map(|x| {
                let (a, b) = reach(x, w);
                row[a..=b].iter().sum::<f32>() / (b - a + 1) as f32
            })
            .collect::<Vec<f32>>()
    });
    host::map(high, |y| {
        let (a, b) = reach(y as i32, h);
        let mut sum = vec![0.0f32; wide];
        for row in &across[a..=b] {
            for (s, v) in sum.iter_mut().zip(row) {
                *s += v
            }
        }
        let n = 1.0 / (b - a + 1) as f32;
        for s in &mut sum {
            *s *= n
        }
        sum
    })
    .into_iter()
    .flatten()
    .collect()
}

/// `f` of every pixel, row by row on every core.
fn each<T: Send>(w: i32, h: i32, f: impl Fn(i32) -> T + Sync) -> Vec<T> {
    host::map(h as usize, |y| (0..w).map(|x| f(y as i32 * w + x)).collect::<Vec<T>>())
        .into_iter()
        .flatten()
        .collect()
}

/// Where this tile went in another frame: coarse search, then fine. Staying
/// put wins unless moving is clearly better, so still areas stay still.
fn motion(a: &Layer, b: &Layer, [x0, y0]: [i32; 2], reach: i32) -> [i32; 2] {
    // Mean squared difference, or infinity once it can't come below `least`.
    let cost =
        |p: &[f32], q: &[f32], w: i32, h: i32, at: [i32; 2], size: i32, d: [i32; 2], least: f32| {
            let span = |at: i32, d: i32, n: i32| (at.max(0).max(-d), (at + size).min(n).min(n - d));
            let ((x0, x1), (y0, y1)) = (span(at[0], d[0], w), span(at[1], d[1], h));
            let n = (x1 - x0).max(0) * (y1 - y0).max(0);
            if n < size * size / 3 {
                return f32::INFINITY;
            }
            let (n, long) = (n as f32, (x1 - x0) as usize);
            let mut sum = 0.0f32;
            for y in y0..y1 {
                let (a, b) = (
                    part(p, (y * w + x0) as usize, long),
                    part(q, ((y + d[1]) * w + x0 + d[0]) as usize, long),
                );
                let mut lanes = [0.0f32; 8];
                for (a, b) in a.chunks(8).zip(b.chunks(8)) {
                    for ((l, a), b) in lanes.iter_mut().zip(a).zip(b) {
                        *l += (a - b) * (a - b)
                    }
                }
                sum += lanes.iter().sum::<f32>();
                if sum > least * n {
                    return f32::INFINITY;
                }
            }
            sum / n
        };
    let best = |from: [i32; 2], r: i32, f: &dyn Fn([i32; 2], f32) -> f32| {
        let mut least = (f32::INFINITY, from);
        for y in -r..=r {
            for x in -r..=r {
                let d = [from[0] + x, from[1] + y];
                let c = f(d, least.0);
                if c < least.0 {
                    least = (c, d)
                }
            }
        }
        least.1
    };
    let t = TILE as i32;
    let coarse = best([0, 0], reach / 4, &|d, least| {
        cost(&a.small, &b.small, a.sw, a.sh, [x0 / 4 - 2, y0 / 4 - 2], t / 4 + 4, d, least)
    });
    let full = |d, least| cost(&a.soft, &b.soft, a.w, a.h, [x0 - 4, y0 - 4], t + 8, d, least);
    let fine = best([coarse[0] * 4, coarse[1] * 4], 4, &full);
    if full(fine, f32::INFINITY) < 0.8 * full([0, 0], f32::INFINITY) {
        fine
    } else {
        [0, 0]
    }
}

/// Everything a tile's comparisons ask of one frame, copied out side by side
/// so that they run over plain rows, many pixels at a time.
struct Window {
    side: usize,
    xyz: [Vec<f32>; 3],
    /** what to compare by, and its noise */
    seen: [Vec<f32>; 3],
    doubt: Vec<f32>,
    restless: [Vec<f32>; 2],
    variance: Vec<f32>,
    /** 0 where a pixel counts, 1 where it is a stray */
    stray: Vec<f32>,
    /** the same, or off the picture */
    no: Vec<f32>,
    broad: Vec<f32>,
    broad_variance: Vec<f32>,
    albedo: [Vec<f32>; 3],
    normal: [Vec<f32>; 3],
    depth: Vec<f32>,
    /** the pixel's own normal, for the line that light is fitted to */
    fit: [Vec<f32>; FIT],
}
const FIT: usize = 3;

impl Window {
    fn new(l: &Layer, [x0, y0]: [i32; 2], side: i32) -> Self {
        let at: Vec<u32> =
            (0..side * side).map(|i| l.index(x0 + i % side, y0 + i / side) as u32).collect();
        let of = |f: &dyn Fn(usize) -> f32| at.iter().map(|&p| f(p as usize)).collect::<Vec<f32>>();
        let g = l.shot.guides.zip(l.albedo.as_ref());
        Self {
            side: side as usize,
            xyz: std::array::from_fn(|c| of(&|p| l.shot.frame.xyz[p][c])),
            seen: std::array::from_fn(|c| of(&|p| l.once.unwrap_or(l.shot.frame).xyz[p][c])),
            doubt: of(&|p| {
                l.once.map_or(l.variance[p], |o| 1.2 * o.variance_y[p] + 0.05 * l.variance[p])
            }),
            restless: std::array::from_fn(|c| of(&|p| l.restless[c][p])),
            variance: of(&|p| l.variance[p]),
            stray: of(&|p| f32::from(u8::from(l.once.is_none() && l.stray[p]))),
            no: (0..side * side)
                .zip(&at)
                .map(|(i, &p)| {
                    let (x, y) = (x0 + i % side, y0 + i / side);
                    f32::from(u8::from(
                        l.stray[p as usize] || x < 0 || y < 0 || x >= l.w || y >= l.h,
                    ))
                })
                .collect(),
            broad: of(&|p| l.broad[p]),
            broad_variance: of(&|p| l.broad_variance[p]),
            // Without guides every pixel is built alike.
            albedo: std::array::from_fn(|c| of(&|p| g.map_or(0.0, |g| g.1[c][p]))),
            normal: std::array::from_fn(|c| {
                of(&|p| g.map_or(0.0, |g| g.0.normal[l.guide[p] as usize][c]))
            }),
            depth: of(&|p| g.map_or(0.0, |g| g.0.depth[l.guide[p] as usize])),
            fit: std::array::from_fn(|k| of(&|p| g.map_or(0.0, |g| g.0.normal[p][k]))),
        }
    }
    /// `n` pixels of row `y` from `x` on.
    fn row(&self, x: usize, y: usize, n: usize) -> Row<'_> {
        let from = y * self.side + x;
        Row {
            xyz: [
                part(&self.xyz[0], from, n),
                part(&self.xyz[1], from, n),
                part(&self.xyz[2], from, n),
            ],
            seen: [
                part(&self.seen[0], from, n),
                part(&self.seen[1], from, n),
                part(&self.seen[2], from, n),
            ],
            doubt: part(&self.doubt, from, n),
            restless: [part(&self.restless[0], from, n), part(&self.restless[1], from, n)],
            variance: part(&self.variance, from, n),
            stray: part(&self.stray, from, n),
            no: part(&self.no, from, n),
            broad: part(&self.broad, from, n),
            broad_variance: part(&self.broad_variance, from, n),
            albedo: [
                part(&self.albedo[0], from, n),
                part(&self.albedo[1], from, n),
                part(&self.albedo[2], from, n),
            ],
            normal: [
                part(&self.normal[0], from, n),
                part(&self.normal[1], from, n),
                part(&self.normal[2], from, n),
            ],
            depth: part(&self.depth, from, n),
        }
    }
}
struct Row<'a> {
    xyz: [&'a [f32]; 3],
    seen: [&'a [f32]; 3],
    doubt: &'a [f32],
    restless: [&'a [f32]; 2],
    variance: &'a [f32],
    stray: &'a [f32],
    no: &'a [f32],
    broad: &'a [f32],
    broad_variance: &'a [f32],
    albedo: [&'a [f32]; 3],
    normal: [&'a [f32]; 3],
    depth: &'a [f32],
}
fn part(v: &[f32], from: usize, n: usize) -> &[f32] {
    &v[from..from + n]
}

const SIDE: usize = TILE + 2 * PATCH as usize;

/// The first `left` columns and `up` rows are not asked for, and come out as
/// anything.
fn clean_tile(
    layers: &[&Layer],
    at: usize,
    [x0, y0]: [i32; 2],
    moves: &[[i32; 2]],
    [left, up]: [usize; 2],
    s: &Settings,
) -> Vec<([f32; 3], f32, f32)> {
    const R: usize = PATCH as usize;
    let me = layers[at];
    let k2 = s.strength * s.strength;
    let n = TILE - left;
    let mut sum = [[0.0f32; TILE * TILE]; 3];
    let mut sum_var = [0.0f32; TILE * TILE];
    let mut total = [0.0f32; TILE * TILE];
    let mut most = [0.0f32; TILE * TILE];
    let mut dist = [0.0f32; SIDE * SIDE];
    let mut rows = [0.0f32; SIDE * SIDE];
    let mine = Window::new(me, [x0 - PATCH, y0 - PATCH], SIDE as i32);
    // A mean smears what changes within it: a wire, a curved wall, thin needles.
    // Most of that comes from which way things face, and the normals are nearly
    // free of noise. So light is taken as a straight line in them, fitted to the
    // pixels averaged, and read off at the pixel's own (Bitterli et al. 2016).
    // The surface's colour would help a little more, but under a coat it is
    // noisy itself. For the line, sums of weight times how much the normals
    // differ, times those among each other and times light. Where all face the
    // same way there is nothing to follow.
    const PAIRS: usize = FIT * (FIT + 1) / 2;
    let on = mine.fit.iter().any(|f| {
        let (low, high) = f.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
        high - low > 0.03
    });
    let cells = if on { TILE * TILE } else { 0 };
    let (mut one, mut two, mut lit) =
        (vec![0.0f32; cells * FIT], vec![0.0f32; cells * PAIRS], vec![0.0f32; cells * FIT * 3]);
    for (li, other) in layers.iter().enumerate() {
        let m = moves[li];
        let theirs = Window::new(
            other,
            [x0 + m[0] - PATCH - s.search, y0 + m[1] - PATCH - s.search],
            SIDE as i32 + 2 * s.search,
        );
        for oy in 0..=2 * s.search as usize {
            for ox in 0..=2 * s.search as usize {
                if li == at && m == [0, 0] && [ox, oy] == [s.search as usize; 2] {
                    continue;
                }
                let differ = if s.keep_light { differ::<true> } else { differ::<false> };
                for y in up..SIDE {
                    differ(
                        &mine.row(left, y, SIDE - left),
                        &theirs.row(ox + left, y + oy, SIDE - left),
                        k2,
                        part_mut(&mut dist, y * SIDE + left, SIDE - left),
                    );
                }
                box_mean(&dist, [left, up], &mut rows);
                for y in up..TILE {
                    let (a, b) =
                        (mine.row(R + left, y + R, n), theirs.row(ox + R + left, y + R + oy, n));
                    let patch = part(&rows, (y + R) * SIDE + R + left, n);
                    // Often none in a whole row is alike.
                    if patch.iter().all(|&d| d >= 20.0) {
                        continue;
                    }
                    let mut w = [0.0f32; TILE];
                    let w = &mut w[..n];
                    weigh(&a, &b, patch, s.tilt, w);
                    let w = &*w;
                    let i = y * TILE + left;
                    for (sum, xyz) in sum.iter_mut().zip(b.xyz) {
                        for ((s, v), w) in part_mut(sum, i, n).iter_mut().zip(xyz).zip(w) {
                            *s += w * v
                        }
                    }
                    for ((s, v), w) in
                        part_mut(&mut sum_var, i, n).iter_mut().zip(b.variance).zip(w)
                    {
                        *s += w * w * v
                    }
                    for (t, w) in part_mut(&mut total, i, n).iter_mut().zip(w) {
                        *t += w
                    }
                    if on {
                        let (from_a, from_b) = (
                            (y + R) * mine.side + R + left,
                            (y + R + oy) * theirs.side + ox + R + left,
                        );
                        let d: [[f32; TILE]; FIT] = std::array::from_fn(|k| {
                            let (a, b) =
                                (part(&mine.fit[k], from_a, n), part(&theirs.fit[k], from_b, n));
                            let mut d = [0.0; TILE];
                            for j in 0..n {
                                d[j] = b[j] - a[j]
                            }
                            d
                        });
                        let mut pair = 0;
                        for k in 0..FIT {
                            let wd: [f32; TILE] =
                                std::array::from_fn(|j| if j < n { w[j] * d[k][j] } else { 0.0 });
                            for (s, v) in
                                part_mut(&mut one, k * TILE * TILE + i, n).iter_mut().zip(&wd)
                            {
                                *s += v
                            }
                            for d in &d[..=k] {
                                for ((s, v), d) in part_mut(&mut two, pair * TILE * TILE + i, n)
                                    .iter_mut()
                                    .zip(&wd)
                                    .zip(d)
                                {
                                    *s += v * d
                                }
                                pair += 1;
                            }
                            for c in 0..3 {
                                for ((s, v), x) in
                                    part_mut(&mut lit, (k * 3 + c) * TILE * TILE + i, n)
                                        .iter_mut()
                                        .zip(&wd)
                                        .zip(b.xyz[c])
                                {
                                    *s += v * x
                                }
                            }
                        }
                    }
                    for (m, w) in part_mut(&mut most, i, n).iter_mut().zip(w) {
                        *m = if *w > *m { *w } else { *m }
                    }
                }
            }
        }
    }
    (0..TILE * TILE)
        .map(|i| {
            let p = me.index(x0 + (i % TILE) as i32, y0 + (i / TILE) as i32);
            // The pixel itself counts as much as its best match.
            let w = if total[i] == 0.0 {
                1.0
            } else if me.stray[p] {
                0.0
            } else {
                most[i].max(1e-6)
            };
            let n = total[i] + w;
            if on && n > 0.0 {
                /// Pulls the line towards the mean, or noise in the normals would
                /// show. As a square of how much they differ.
                const DOUBT: f32 = 0.02;
                let cell = |v: &[f32], k: usize| v[k * TILE * TILE + i] as f64;
                let doubt = (DOUBT * n) as f64;
                let mut m = [[0.0f64; FIT]; FIT];
                let mut pair = 0;
                for k in 0..FIT {
                    for l in 0..=k {
                        m[k][l] = cell(&two, pair);
                        pair += 1;
                    }
                    m[k][k] += doubt;
                }
                // Cholesky, then the weights g that solve m g = one.
                for k in 0..FIT {
                    for l in 0..=k {
                        let s = m[k][l] - (0..l).map(|j| m[k][j] * m[l][j]).sum::<f64>();
                        m[k][l] = if k == l { s.max(1e-12).sqrt() } else { s / m[l][l] };
                    }
                }
                let mut g = [0.0f64; FIT];
                for k in 0..FIT {
                    g[k] = (cell(&one, k) - (0..k).map(|j| m[k][j] * g[j]).sum::<f64>()) / m[k][k];
                }
                for k in (0..FIT).rev() {
                    g[k] = (g[k] - (k + 1..FIT).map(|j| m[j][k] * g[j]).sum::<f64>()) / m[k][k];
                }
                let less = (0..FIT).map(|k| g[k] * cell(&one, k)).sum::<f64>() as f32;
                // Not far from the mean: past that a pixel is left alone with its noise.
                let d = (n - less).max(0.8 * n);
                let xyz = std::array::from_fn(|c| {
                    (sum[c][i] + w * me.shot.frame.xyz[p][c]
                        - (0..FIT).map(|k| g[k] * cell(&lit, k * 3 + c)).sum::<f64>() as f32
                            * ((n - d) / less.max(1e-20)).min(1.0))
                        / d
                });
                return (xyz, (sum_var[i] + w * w * me.variance[p]) / (d * d), w / d);
            }
            (
                std::array::from_fn(|c| (sum[c][i] + w * me.shot.frame.xyz[p][c]) / n),
                (sum_var[i] + w * w * me.variance[p]) / (n * n),
                w / n,
            )
        })
        .collect()
}

/// How much a row of pixels differs from another, beyond what noise explains.
fn differ<const KEEP_LIGHT: bool>(a: &Row, b: &Row, k2: f32, out: &mut [f32]) {
    let n = out.len();
    let [ax, ay, az] = a.seen.map(|v| part(v, 0, n));
    let [bx, by, bz] = b.seen.map(|v| part(v, 0, n));
    let ([xa, za], [xb, zb]) =
        (a.restless.map(|v| part(v, 0, n)), b.restless.map(|v| part(v, 0, n)));
    let (va, vb, sa, sb) =
        (part(a.doubt, 0, n), part(b.doubt, 0, n), part(a.stray, 0, n), part(b.stray, 0, n));
    for i in 0..n {
        // Of two pixels that differ in noise, the louder counts for no more than
        // twice the quieter, whichever is being cleaned. Else a small highlight
        // is averaged with the dark around it, but that not with the highlight,
        // and half of its light is gone.
        let less = |x: f32, y: f32| if x < y { x } else { y };
        let noise = if KEEP_LIGHT {
            less(va[i], 2.0 * vb[i]) + less(vb[i], 2.0 * va[i])
        } else {
            va[i] + less(va[i], vb[i])
        };
        // X and Z have no estimate of their own; scale Y's.
        let scale = |a: f32, b: f32| 2.0 * if a < b { a } else { b };
        let one = |a: f32, b: f32, n: f32| {
            ((a - b) * (a - b) - n) / (1e-6 * (a * a + b * b) + 1e-30 + k2 * n)
        };
        let d = one(ax[i], bx[i], noise * scale(xa[i], xb[i]))
            + one(ay[i], by[i], noise)
            + one(az[i], bz[i], noise * scale(za[i], zb[i]));
        out[i] = if sa[i] + sb[i] > 0.0 { 0.0 } else { d * (1.0 / 3.0) };
    }
}

/// What a row of pixels counts for in cleaning another, 0 to 1.
fn weigh(a: &Row, b: &Row, patch: &[f32], lean: f32, out: &mut [f32]) {
    let n = out.len();
    let more = |x: f32, y: f32| if x > y { x } else { y };
    let less = |x: f32, y: f32| if x < y { x } else { y };
    let (patch, no) = (part(patch, 0, n), part(b.no, 0, n));
    let (ma, mb, va, vb) = (
        part(a.broad, 0, n),
        part(b.broad, 0, n),
        part(a.broad_variance, 0, n),
        part(b.broad_variance, 0, n),
    );
    let ([a0, a1, a2], [b0, b1, b2]) =
        (a.albedo.map(|v| part(v, 0, n)), b.albedo.map(|v| part(v, 0, n)));
    let ([n0, n1, n2], [m0, m1, m2]) =
        (a.normal.map(|v| part(v, 0, n)), b.normal.map(|v| part(v, 0, n)));
    let (da, db) = (part(a.depth, 0, n), part(b.depth, 0, n));
    let per = 1.0 / lean;
    for i in 0..n {
        // Heavy noise makes any two small patches look alike. Their 9×9 means
        // are far steadier and tell a bright area from a dark one; a tenth or
        // so is let pass.
        let (x, y, noise) = (ma[i], mb[i], va[i] + vb[i]);
        let let_pass = 0.08 * (x + y);
        let broad = less(
            more((x - y) * (x - y) - noise, 0.0) / (2.0 * noise + let_pass * let_pass + 1e-30),
            6.0,
        );
        // How differently the two are built: colour of the surface, its tilt,
        // its distance. Tolerances let through what depth of field blurs.
        let square = |x: f32| x * x;
        let albedo = (square(a0[i] - b0[i]) + square(a1[i] - b1[i]) + square(a2[i] - b2[i]))
            * (1.0 / (0.08 * 0.08));
        let (x, y) = (da[i], db[i]);
        // A miss has a zero normal on both sides: same thing.
        let tilt = if x + y == 0.0 {
            0.0
        } else {
            more(1.0 - (n0[i] * m0[i] + n1[i] * m1[i] + n2[i] * m2[i]), 0.0) * per
        };
        let depth = square((x - y) / (0.05 * (x + y) + 1e-20));
        // Capped, so a pixel whose guides came out odd is not left alone with
        // its noise.
        let built = less(0.5 * (albedo + tilt + depth), 6.0);
        let e = more(patch[i], 0.0) + broad + built;
        out[i] = if e < 20.0 && no[i] == 0.0 { falling(e) } else { 0.0 };
    }
}

/// e to the minus `x`, for `x` from 0 to 20, within 1 part in 100,000. Plain
/// arithmetic, so that it runs many at a time and gives the same everywhere.
fn falling(x: f32) -> f32 {
    let t = -x * std::f32::consts::LOG2_E;
    // Adding this leaves the nearest whole number in the lowest bits.
    let whole = t + 12_582_912.0;
    let f = (t - (whole - 12_582_912.0)) * std::f32::consts::LN_2;
    let near = 1.0 + f * (1.0 + f * (0.5 + f * (1.0 / 6.0 + f * (1.0 / 24.0 + f * (1.0 / 120.0)))));
    f32::from_bits(near.to_bits().wrapping_add(whole.to_bits() << 23))
}

/// Mean over the patch, separably. Values within `PATCH` of the edge are unset.
fn box_mean(v: &[f32; SIDE * SIDE], [left, up]: [usize; 2], out: &mut [f32; SIDE * SIDE]) {
    const R: usize = PATCH as usize;
    let n = SIDE - 2 * R - left;
    let mut across = [0.0f32; SIDE * SIDE];
    for y in up..SIDE {
        let ([p, q, r, s, t], a) = (
            std::array::from_fn(|k| part(v, y * SIDE + left + k, n)),
            part_mut(&mut across, y * SIDE, n),
        );
        for i in 0..n {
            a[i] = p[i] + q[i] + r[i] + s[i] + t[i]
        }
    }
    for y in R + up..SIDE - R {
        let ([p, q, r, s, t], o) = (
            std::array::from_fn(|k| part(&across, (y - R + k) * SIDE, n)),
            part_mut(out, y * SIDE + R + left, n),
        );
        for i in 0..n {
            o[i] = (p[i] + q[i] + r[i] + s[i] + t[i]) * (1.0 / ((2 * R + 1) * (2 * R + 1)) as f32)
        }
    }
}
fn part_mut(v: &mut [f32], from: usize, n: usize) -> &mut [f32] {
    &mut v[from..from + n]
}
