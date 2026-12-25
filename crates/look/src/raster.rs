//! Pictures from outside, read from scratch: PNG in every bit depth and colour
//! type but interlaced. What is wrong with a file is said in words that help.

use crate::image::crc32;
use crate::inflate::unzlib;

/// sRGB codes, row by row from the top left.
#[derive(Clone, Debug, PartialEq)]
pub enum Codes {
    Eight(Vec<[u8; 3]>),
    Sixteen(Vec<[u16; 3]>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub codes: Codes,
}

/// Largest side. Its rows then fit in memory whatever the header claims.
const MOST: usize = 32_768;

pub fn read_png(file: &[u8]) -> Result<Raster, String> {
    read_png_within(file, usize::MAX)
}

/// As `read_png`, for at most `most` pixels: a small file can unpack to a huge one.
pub fn read_png_within(file: &[u8], most: usize) -> Result<Raster, String> {
    let Some(mut rest) = file.strip_prefix(b"\x89PNG\r\n\x1a\n") else {
        let kind = match file {
            [0xFF, 0xD8, ..] => "a JPEG",
            [b'R', b'I', b'F', b'F', ..] => "a WebP",
            [b'G', b'I', b'F', ..] => "a GIF",
            [0x76, 0x2F, 0x31, 0x01, ..] => "an EXR",
            [] => "empty",
            _ => "something else",
        };
        return Err(format!("only PNG pictures can be read, and this is {kind}"));
    };
    let damaged = |what: &str| format!("the PNG is damaged: {what}");
    let (mut head, mut palette, mut clear, mut packed) = (None, Vec::new(), None, Vec::new());
    loop {
        let cut = || damaged("it ends too early");
        let (n, after) = rest.split_first_chunk::<4>().ok_or_else(cut)?;
        let n = u32::from_be_bytes(*n) as usize;
        let (kind, after) = after.split_first_chunk::<4>().ok_or_else(cut)?;
        if after.len() < n.saturating_add(4) {
            return Err(cut());
        }
        let (data, after) = after.split_at(n);
        let (sum, after) = after.split_first_chunk::<4>().ok_or_else(cut)?;
        // Extra notes may be wrong without harm.
        if kind[0].is_ascii_uppercase() && crc32(&[kind, data]) != u32::from_be_bytes(*sum) {
            return Err(damaged("a checksum does not match"));
        }
        rest = after;
        match kind {
            b"IHDR" => {
                head = Some(
                    <[u8; 13]>::try_from(data)
                        .map_err(|_| damaged("its header has the wrong size"))?,
                )
            }
            b"PLTE" => palette = data.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
            b"tRNS" => clear = Some(data.to_vec()),
            b"IDAT" => packed.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
    }
    let [w0, w1, w2, w3, h0, h1, h2, h3, bits, kind, 0, 0, laced] =
        head.ok_or_else(|| damaged("it has no header"))?
    else {
        return Err(damaged("it uses a method that PNG does not have"));
    };
    let (width, height) = (
        u32::from_be_bytes([w0, w1, w2, w3]) as usize,
        u32::from_be_bytes([h0, h1, h2, h3]) as usize,
    );
    if laced != 0 {
        return Err(
            "the PNG is interlaced, which cannot be read yet; save it without interlacing".into()
        );
    }
    if width == 0 || height == 0 {
        return Err(damaged("it has no pixels"));
    }
    if width > MOST || height > MOST {
        return Err(format!("the picture is {width}x{height}; {MOST} is the most on a side"));
    }
    if width * height > most {
        return Err(format!(
            "the picture has {} pixels and there is room for {most}",
            width * height
        ));
    }
    let parts = match (kind, bits) {
        (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) => 1,
        (2, 8 | 16) => 3,
        (4, 8 | 16) => 2,
        (6, 8 | 16) => 4,
        _ => return Err(damaged("it has a colour type that PNG does not have")),
    };
    let bits = bits as usize;
    let row = (width * parts * bits).div_ceil(8);
    let mut data =
        unzlib(&packed, (row + 1) * height).ok_or_else(|| damaged("its pixels do not unpack"))?;
    unfilter(&mut data, row, (parts * bits).div_ceil(8))
        .ok_or_else(|| damaged("it uses a filter that PNG does not have"))?;

    let line = |y: usize| &data[y * (row + 1) + 1..(y + 1) * (row + 1)];
    // The value of part `k` of pixel `x`, as it is stored.
    let value = |line: &[u8], x: usize, k: usize| -> u16 {
        let i = x * parts + k;
        match bits {
            16 => u16::from_be_bytes([line[2 * i], line[2 * i + 1]]),
            8 => line[i].into(),
            _ => u16::from(line[i * bits / 8] >> (8 - bits - i * bits % 8) & ((1 << bits) - 1)),
        }
    };
    let full = ((1u32 << bits) - 1) as u16;
    let pixels = || (0..height).flat_map(|y| (0..width).map(move |x| (y, x)));
    let grey = kind == 0 || kind == 4;
    let opaque = match kind {
        4 | 6 => pixels().all(|(y, x)| value(line(y), x, parts - 1) == full),
        3 => {
            let c = clear.unwrap_or_default();
            c.iter().all(|&a| a == 255)
                || pixels()
                    .all(|(y, x)| c.get(value(line(y), x, 0) as usize).is_none_or(|&a| a == 255))
        }
        _ => match clear.as_deref().map(|c| {
            c.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect::<Vec<_>>()
        }) {
            Some(c) if c.len() == parts => {
                !pixels().any(|(y, x)| (0..parts).all(|k| value(line(y), x, k) == c[k]))
            }
            _ => true,
        },
    };
    if !opaque {
        return Err("the picture has see-through parts, which a surface cannot have yet; save it without transparency".into());
    }
    let codes = if kind == 3 {
        Codes::Eight(
            pixels()
                .map(|(y, x)| palette.get(value(line(y), x, 0) as usize).copied())
                .collect::<Option<_>>()
                .ok_or_else(|| damaged("it names colours that it does not hold"))?,
        )
    } else if bits == 16 {
        Codes::Sixteen(
            pixels()
                .map(|(y, x)| [0, 1, 2].map(|k| value(line(y), x, if grey { 0 } else { k })))
                .collect(),
        )
    } else {
        Codes::Eight(
            pixels()
                .map(|(y, x)| {
                    [0, 1, 2]
                        .map(|k| (value(line(y), x, if grey { 0 } else { k }) * (255 / full)) as u8)
                })
                .collect(),
        )
    };
    Ok(Raster { width, height, codes })
}

/// Undoes the filter that each row names in its first byte.
fn unfilter(data: &mut [u8], row: usize, step: usize) -> Option<()> {
    let mut above = vec![0u8; row];
    for line in data.chunks_exact_mut(row + 1) {
        let (kind, line) = line.split_first_mut()?;
        for i in 0..row {
            let (a, b, c) = if i >= step {
                (line[i - step], above[i], above[i - step])
            } else {
                (0, above[i], 0)
            };
            let guess = match kind {
                0 => break,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => {
                    let (x, y, z) = (i32::from(a), i32::from(b), i32::from(c));
                    let (pa, pb, pc) = ((y - z).abs(), (x - z).abs(), (x + y - 2 * z).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => return None,
            };
            line[i] = line[i].wrapping_add(guess);
        }
        above.copy_from_slice(line);
    }
    Some(())
}
