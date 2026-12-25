//! What happens to a frame after the light is counted.

use crate::{scene as s, stage::Stage};
use look::denoise::{denoise_ready, Ready, Settings};
use look::film::{Grain, Response};
use spectra::{Frame, Guides};
use std::borrow::Cow;
use std::io;
use std::path::Path;

/// A frame as traced, with what the noise remover wants to know.
pub struct Shot {
    pub frame: Frame,
    pub guides: Guides,
}

const MAGIC: &[u8; 8] = b"FRAME01\n";

impl Shot {
    /// Little-endian floats, plane by plane, after a short header. Rare light
    /// comes last, pixel by pixel, where there is any.
    pub fn to_bytes(&self) -> Vec<u8> {
        let f = &self.frame;
        let mut bytes = Vec::with_capacity(20 + f.xyz.len() * 44);
        bytes.extend(MAGIC);
        for v in [f.width as u32, f.height as u32, f.samples] {
            bytes.extend(v.to_le_bytes());
        }
        let mut put = |v: f32| bytes.extend(v.to_le_bytes());
        for p in [&f.xyz, &self.guides.albedo, &self.guides.normal] {
            p.iter().flatten().for_each(|v| put(*v));
        }
        for p in [&f.variance_y, &self.guides.depth] {
            p.iter().for_each(|v| put(*v));
        }
        for (at, v) in &self.guides.rare {
            bytes.extend(at.to_le_bytes());
            v.iter().for_each(|v| bytes.extend(v.to_le_bytes()));
        }
        bytes
    }

    /// The file appears whole or not at all.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let part = path.with_extension("part");
        std::fs::write(&part, self.to_bytes())?;
        std::fs::rename(part, path)
    }

    /// The frame without the light that too few paths brought.
    pub fn sure(&self) -> Cow<'_, Frame> {
        if self.guides.rare.is_empty() {
            return Cow::Borrowed(&self.frame);
        }
        let mut f = self.frame.clone();
        for (at, v) in &self.guides.rare {
            let at = *at as usize;
            for c in 0..3 {
                f.xyz[at][c] -= v[c];
            }
            f.variance_y[at] = (f.variance_y[at] - v[3]).max(0.0);
        }
        Cow::Owned(f)
    }

    pub fn load(path: &Path) -> io::Result<Shot> {
        Shot::from_bytes(&std::fs::read(path)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> io::Result<Shot> {
        let bad = |m| io::Error::new(io::ErrorKind::InvalidData, m);
        if bytes.len() < 20 || &bytes[..8] != MAGIC {
            return Err(bad("not a raw frame"));
        }
        let head: Vec<u32> = bytes[8..20]
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        let (width, height, samples) = (head[0] as usize, head[1] as usize, head[2]);
        let Some(n) = width.checked_mul(height).filter(|n| n.checked_mul(44).is_some()) else {
            return Err(bad("the raw frame is too large"));
        };
        let Some((planes, rare)) = bytes[20..].split_at_checked(n * 44) else {
            return Err(bad("the raw frame is cut short"));
        };
        if rare.len() % 20 != 0 {
            return Err(bad("the raw frame is cut short"));
        }
        let rare: Vec<(u32, [f32; 4])> = rare
            .chunks_exact(20)
            .map(|c| {
                let four = |i: usize| [c[i], c[i + 1], c[i + 2], c[i + 3]];
                (
                    u32::from_le_bytes(four(0)),
                    std::array::from_fn(|k| f32::from_le_bytes(four(4 + 4 * k))),
                )
            })
            .collect();
        if rare.iter().any(|r| r.0 as usize >= n) {
            return Err(bad("the raw frame has light outside of the picture"));
        }
        let mut v = planes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        let mut take3 = || -> Vec<[f32; 3]> {
            (0..n).map(|_| std::array::from_fn(|_| v.next().unwrap_or(0.0))).collect()
        };
        let (xyz, albedo, normal) = (take3(), take3(), take3());
        let variance_y = v.by_ref().take(n).collect();
        let depth = v.collect();
        Ok(Shot {
            frame: Frame { width, height, xyz, variance_y, samples },
            guides: Guides { albedo, normal, depth, rare },
        })
    }
}

/// All that can be worked out about a frame before its neighbours are there.
/// In a clip each frame helps to finish five, so it is done once.
pub struct Prepared<'a> {
    /** all light, in colour */
    whole: Cow<'a, Frame>,
    /** without the light that too few paths brought */
    sure: Option<Frame>,
    guides: Cow<'a, Guides>,
    ready: Option<Ready>,
    /** to be cleaned with its neighbours */
    clip: bool,
}

/// A frame of a clip is cleaned without `keep_light`, which makes it flicker a
/// little more. To have it in clips too, write `true` for `!clip`.
fn settings(film: &s::Film, clip: bool) -> Settings {
    let usual = Settings { keep_light: !clip, ..Settings::default() };
    if film.keep_relief {
        Settings { tilt: 0.0015, strength: 0.36, ..usual }
    } else {
        usual
    }
}

/// Sensor to colour, and a first cleaning. `clip`: neighbours will help.
pub fn prepare<'a>(stage: &Stage, shot: &'a Shot, clip: bool) -> Prepared<'a> {
    let film = &stage.scene.film;
    let colour = |f: Cow<'a, Frame>| match film.sensor {
        s::Sensor::Eye => f,
        s::Sensor::Canon5dMarkIv => Cow::Owned(Response::canon_5d_mark_iv().develop(&f)),
    };
    let sure =
        (film.denoise && !shot.guides.rare.is_empty()).then(|| colour(shot.sure()).into_owned());
    let mut p = Prepared {
        whole: colour(Cow::Borrowed(&shot.frame)),
        sure,
        guides: Cow::Borrowed(&shot.guides),
        ready: None,
        clip,
    };
    if film.denoise {
        p.ready = Some(Ready::new(&p.shot(), &settings(film, clip)));
    }
    p
}

impl Prepared<'_> {
    fn shot(&self) -> look::denoise::Shot<'_> {
        look::denoise::Shot {
            frame: self.sure.as_ref().unwrap_or(&self.whole),
            guides: Some(&self.guides),
        }
    }
    /// Free of the shot it was made from.
    pub fn into_owned(self) -> Prepared<'static> {
        Prepared {
            whole: Cow::Owned(self.whole.into_owned()),
            sure: self.sure,
            guides: Cow::Owned(self.guides.into_owned()),
            ready: self.ready,
            clip: self.clip,
        }
    }
}

/// Noise out using neighbouring frames, grain in.
pub fn finish_prepared(stage: &Stage, shots: &[&Prepared], at: usize, frame: u32) -> Frame {
    let film = &stage.scene.film;
    let ready: Vec<&Ready> = shots.iter().filter_map(|s| s.ready.as_ref()).collect();
    let clean = if film.denoise {
        denoise_ready(
            &shots.iter().map(|s| s.shot()).collect::<Vec<_>>(),
            &shots.iter().map(|s| &*s.whole).collect::<Vec<_>>(),
            &ready,
            at,
            &settings(film, shots[at].clip),
        )
    } else {
        shots[at].whole.clone().into_owned()
    };
    let clean = match stage.scene.camera.glare {
        share if share > 0.0 => look::glare::glare(&clean, share),
        _ => clean,
    };
    if !film.grain {
        return clean;
    }
    Grain::FULL_FRAME.expose(
        &clean,
        Response::canon_5d_mark_iv(),
        &stage.exposure(),
        film.seed as u64,
        frame,
    )
}

/// Sensor to colour, noise out using neighbouring frames, grain in.
pub fn finish(stage: &Stage, shots: &[&Shot], at: usize, frame: u32) -> Frame {
    let shots: Vec<Prepared> = shots.iter().map(|s| prepare(stage, s, shots.len() > 1)).collect();
    finish_prepared(stage, &shots.iter().collect::<Vec<_>>(), at, frame)
}
