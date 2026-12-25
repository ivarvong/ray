//! EXR masters and PNG previews, written from scratch.
use crate::color::{luminance_unit, mul, Primaries};
use crate::deflate::zlib;
use crate::sensor::Picture;
use spectra::{Frame, Rng};
use std::io;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /** dithered by one level so skies do not band */
    Eight,
    Sixteen,
}

/// Run `f` over 0..n on every core, results in order.
pub(crate) fn parallel<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    spectra::host::map(n, f)
}

pub(crate) fn crc32(chunks: &[&[u8]]) -> u32 {
    !chunks.iter().flat_map(|c| c.iter()).fold(!0u32, |c, &b| {
        (0..8)
            .fold(c ^ u32::from(b), |c, _| if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 })
    })
}

pub fn png(p: &Picture, depth: Depth) -> Vec<u8> {
    let (bits, bpp) = match depth {
        Depth::Eight => (8u8, 3),
        Depth::Sixteen => (16u8, 6),
    };
    let row = |y: usize| -> Vec<u8> {
        p.rgb[y * p.width..(y + 1) * p.width]
            .iter()
            .enumerate()
            .flat_map(|(x, c)| {
                let mut rng = Rng::new(0, 0, (y * p.width + x) as u64, 0);
                c.iter()
                    .flat_map(|&v| match depth {
                        Depth::Eight => {
                            // Only between black and white, so both stay clean.
                            let v = f64::from(v) * 255.0;
                            let q = if v <= 0.0 || v >= 255.0 { v } else { v + rng.f64() - 0.5 };
                            vec![q.round().clamp(0.0, 255.0) as u8]
                        }
                        Depth::Sixteen => ((f64::from(v) * 65535.0).round().clamp(0.0, 65535.0)
                            as u16)
                            .to_be_bytes()
                            .to_vec(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let rows = parallel(p.height, row);
    let blank = vec![0u8; p.width * bpp];
    let filtered =
        parallel(p.height, |y| filter(&rows[y], if y == 0 { &blank } else { &rows[y - 1] }, bpp))
            .concat();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(kind);
        out.extend(data);
        out.extend(crc32(&[kind, data]).to_be_bytes());
    };
    let size = [(p.width as u32).to_be_bytes(), (p.height as u32).to_be_bytes()].concat();
    chunk(b"IHDR", &[size, vec![bits, 2, 0, 0, 0]].concat());
    chunk(b"sRGB", &[0]);
    chunk(b"IDAT", &zlib(&filtered));
    chunk(b"IEND", &[]);
    out
}

/// Whichever of the five PNG filters leaves the smallest residue.
fn filter(row: &[u8], up: &[u8], bpp: usize) -> Vec<u8> {
    let at = |r: &[u8], i: usize| if i >= bpp { i32::from(r[i - bpp]) } else { 0 };
    let paeth = |a: i32, b: i32, c: i32| {
        let p = a + b - c;
        let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
        if pa <= pb && pa <= pc {
            a
        } else if pb <= pc {
            b
        } else {
            c
        }
    };
    (0..5u8)
        .map(|k| {
            let r = row.iter().enumerate().map(|(i, &v)| {
                let (a, b, c) = (at(row, i), i32::from(up[i]), at(up, i));
                let guess = match k {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => (a + b) / 2,
                    _ => paeth(a, b, c),
                };
                v.wrapping_sub(guess as u8)
            });
            std::iter::once(k).chain(r).collect::<Vec<_>>()
        })
        .min_by_key(|r| r[1..].iter().map(|&v| u32::from((v as i8).unsigned_abs())).sum::<u32>())
        .expect("five filters")
}

/// One named plane of 32-bit floats.
pub struct Channel<'a> {
    pub name: &'a str,
    pub data: Vec<f32>,
}

/// OpenEXR 2, one scanline part, ZIP, 32-bit float. `primaries` names what
/// R, G and B mean, `white_luminance` the cd/m² of RGB (1, 1, 1). 32 bits because the Sun's disc overflows half floats.
pub fn exr(
    width: usize,
    height: usize,
    primaries: Primaries,
    white_luminance: f64,
    notes: &[(&str, String)],
    mut channels: Vec<Channel>,
) -> Vec<u8> {
    assert!(channels.iter().all(|c| c.data.len() == width * height), "channel size");
    channels.sort_by(|a, b| a.name.cmp(b.name));
    let mut out = vec![0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0];
    let mut attr = |name: &str, kind: &str, v: Vec<u8>| {
        out.extend(
            [name.as_bytes(), &[0], kind.as_bytes(), &[0], &(v.len() as i32).to_le_bytes(), &v]
                .concat(),
        );
    };
    let ints = |v: &[i32]| v.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<_>>();
    let floats = |v: &[f32]| v.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<_>>();
    let list = channels
        .iter()
        .flat_map(|c| [c.name.as_bytes(), &[0], &ints(&[2, 0, 1, 1])].concat())
        .chain([0])
        .collect();
    let window = ints(&[0, 0, width as i32 - 1, height as i32 - 1]);
    attr("channels", "chlist", list);
    attr("chromaticities", "chromaticities", floats(&primaries.chromaticities().map(|v| v as f32)));
    attr("compression", "compression", vec![3]);
    attr("dataWindow", "box2i", window.clone());
    attr("displayWindow", "box2i", window);
    attr("lineOrder", "lineOrder", vec![0]);
    attr("pixelAspectRatio", "float", floats(&[1.0]));
    attr("screenWindowCenter", "v2f", floats(&[0.0, 0.0]));
    attr("screenWindowWidth", "float", floats(&[1.0]));
    attr("whiteLuminance", "float", floats(&[white_luminance as f32]));
    for (k, v) in notes {
        attr(k, "string", v.as_bytes().to_vec())
    }
    out.push(0);

    const LINES: usize = 16;
    let blocks = parallel(height.div_ceil(LINES), |b| {
        let raw: Vec<u8> = (b * LINES..((b + 1) * LINES).min(height))
            .flat_map(|y| {
                channels.iter().flat_map(move |c| {
                    c.data[y * width..(y + 1) * width].iter().flat_map(|v| v.to_le_bytes())
                })
            })
            .collect();
        // EXR's zip preconditioning: even bytes, odd bytes, then differences.
        let split: Vec<u8> =
            raw.iter().step_by(2).chain(raw.iter().skip(1).step_by(2)).copied().collect();
        let delta: Vec<u8> = std::iter::once(split[0])
            .chain(split.windows(2).map(|w| w[1].wrapping_sub(w[0]).wrapping_add(128)))
            .collect();
        let packed = zlib(&delta);
        if packed.len() < raw.len() {
            packed
        } else {
            raw
        }
    });
    let mut at = (out.len() + 8 * blocks.len()) as u64;
    for b in &blocks {
        out.extend(at.to_le_bytes());
        at += 8 + b.len() as u64
    }
    for (i, b) in blocks.iter().enumerate() {
        out.extend(((i * LINES) as i32).to_le_bytes());
        out.extend((b.len() as i32).to_le_bytes());
        out.extend(b);
    }
    out
}

/// The master: scene-linear ACEScg in the units of `Frame`, untouched by
/// exposure or grade. `whiteLuminance` gives the cd/m² of 1, with the noise estimate beside it.
pub fn master(f: &Frame) -> Vec<u8> {
    let m = Primaries::AcesCg.from_xyz_adapted();
    let rgb: Vec<[f64; 3]> = f.xyz.iter().map(|p| mul(&m, p.map(f64::from))).collect();
    let plane = |k: usize| rgb.iter().map(|c| c[k] as f32).collect();
    exr(
        f.width,
        f.height,
        Primaries::AcesCg,
        luminance_unit(),
        &[("samples", f.samples.to_string())],
        vec![
            Channel { name: "R", data: plane(0) },
            Channel { name: "G", data: plane(1) },
            Channel { name: "B", data: plane(2) },
            Channel { name: "variance.Y", data: f.variance_y.clone() },
        ],
    )
}

pub fn write_master(f: &Frame, path: impl AsRef<Path>) -> io::Result<()> {
    std::fs::write(path, master(f))
}
pub fn write_png(p: &Picture, depth: Depth, path: impl AsRef<Path>) -> io::Result<()> {
    std::fs::write(path, png(p, depth))
}
