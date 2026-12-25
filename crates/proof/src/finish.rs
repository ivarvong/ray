//! Finished pictures and clips, looked at pixel by pixel. This knows nothing of
//! the scene: it asks whether any pixel stands far from all around it, which
//! noise cleanup, filters and rare bright paths can leave behind, and whether
//! a file for further work holds values that are not light.
//!
//! Files are read through `ffmpeg`, as floats, so every format goes one way.
use crate::par;
use std::io::Read;
use std::process::{Command, Stdio};

pub struct Picture {
    pub width: usize,
    pub height: usize,
    /** red, green, blue, as stored */
    pub rgb: Vec<[f32; 3]>,
}

/// A small patch unlike all that surrounds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub frame: usize,
    pub x: usize,
    pub y: usize,
    /** how far off, in steps of the display from 0 to 1 */
    pub by: f32,
    /** pixels in it */
    pub size: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Broken {
    pub negative: usize,
    pub lowest: f32,
    pub not_numbers: usize,
}

fn size(path: &str) -> Result<(usize, usize), String> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0",
            path,
        ])
        .output()
        .map_err(|e| format!("ffprobe: {e}"))?;
    let t = String::from_utf8_lossy(&out.stdout);
    let mut n = t.trim().split(',').map(|v| v.trim().parse::<usize>());
    match (n.next(), n.next()) {
        (Some(Ok(w)), Some(Ok(h))) => Ok((w, h)),
        _ => Err(format!("{path}: {}", String::from_utf8_lossy(&out.stderr))),
    }
}

/// Calls `each` with every frame in turn. Stills have one.
pub fn read(path: &str, mut each: impl FnMut(usize, Picture)) -> Result<usize, String> {
    let (width, height) = size(path)?;
    let mut run = Command::new("ffmpeg")
        .args(["-v", "error", "-i", path, "-f", "rawvideo", "-pix_fmt", "gbrpf32le", "-"])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    let mut from = run.stdout.take().unwrap();
    let mut bytes = vec![0u8; width * height * 12];
    let mut n = 0;
    while from.read_exact(&mut bytes).is_ok() {
        let at = |plane: usize, i: usize| {
            let k = (plane * width * height + i) * 4;
            f32::from_le_bytes([bytes[k], bytes[k + 1], bytes[k + 2], bytes[k + 3]])
        };
        each(
            n,
            Picture {
                width,
                height,
                rgb: (0..width * height).map(|i| [at(2, i), at(0, i), at(1, i)]).collect(),
            },
        );
        n += 1;
    }
    let done = run.wait().map_err(|e| e.to_string())?;
    if n == 0 || !done.success() {
        return Err(format!("{path}: read {n} frames, then {done}"));
    }
    Ok(n)
}

pub fn broken(p: &Picture) -> Broken {
    let mut b = Broken::default();
    for &v in p.rgb.iter().flatten() {
        if !v.is_finite() {
            b.not_numbers += 1
        } else if v < 0.0 {
            b.negative += 1;
            b.lowest = b.lowest.min(v);
        }
    }
    b
}

/// Linear light as a screen would show it, bright enough that few pixels clip.
pub fn shown(p: &Picture) -> Picture {
    let mut y: Vec<f32> = p.rgb.iter().map(|c| c[1]).filter(|v| v.is_finite()).collect();
    let k = y.len() * 95 / 100;
    let white = y.select_nth_unstable_by(k, f32::total_cmp).1.max(1e-30);
    Picture {
        rgb: p.rgb.iter().map(|c| c.map(|v| (v / white).clamp(0.0, 1.0).powf(1.0 / 2.2))).collect(),
        ..*p
    }
}

/// How far from its surroundings a pixel must stand, as shown on screen.
pub const FAR: f32 = 0.1;
/// What it is compared with: the edge of a square this far out each way. A spot
/// smaller than that leaves the edge alone.
const REACH: usize = 4;

/// Pixels far outside everything on the square around them, where that square
/// is even. Sparkle inside a gem has uneven surroundings and does not count.
/// Pixels that touch make one spot.
pub fn spots(p: &Picture, frame: usize) -> Vec<Spot> {
    let (w, h) = (p.width, p.height);
    let r = REACH as isize;
    let ring: Vec<(isize, isize)> =
        (-r..=r).flat_map(|a| [(a, -r), (a, r), (-r, a), (r, a)]).collect();
    let rows = par::map(h, |y| {
        (0..w)
            .map(|x| {
                if x < REACH || y < REACH || x + REACH >= w || y + REACH >= h {
                    return 0.0;
                }
                let me = p.rgb[y * w + x];
                let mut by = 0.0f32;
                let mut even = true;
                for c in 0..3 {
                    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
                    for (dx, dy) in &ring {
                        let v =
                            p.rgb[(y as isize + dy) as usize * w + (x as isize + dx) as usize][c];
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                    if hi - lo > FAR {
                        even = false;
                    }
                    by = by.max((lo - me[c]).max(me[c] - hi));
                }
                if even && by > FAR {
                    by
                } else {
                    0.0
                }
            })
            .collect::<Vec<f32>>()
    })
    .concat();
    let mut left = rows;
    let mut out = vec![];
    for i in 0..left.len() {
        if left[i] == 0.0 {
            continue;
        }
        let mut spot = Spot { frame, x: i % w, y: i / w, by: left[i], size: 0 };
        let mut todo = vec![i];
        while let Some(i) = todo.pop() {
            if left[i] == 0.0 {
                continue;
            }
            spot.size += 1;
            if left[i] > spot.by {
                spot = Spot { x: i % w, y: i / w, by: left[i], ..spot };
            }
            left[i] = 0.0;
            for y in (i / w).saturating_sub(1)..=(i / w + 1).min(h - 1) {
                for x in (i % w).saturating_sub(1)..=(i % w + 1).min(w - 1) {
                    todo.push(y * w + x);
                }
            }
        }
        out.push(spot);
    }
    out
}
