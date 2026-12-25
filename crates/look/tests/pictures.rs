//! Every kind of PNG there is, written here the long way round.
use look::deflate::zlib;
use look::raster::{read_png, Codes, Raster};
use spectra::Rng;

fn crc(d: &[u8]) -> u32 {
    !d.iter().fold(!0u32, |c, &b| {
        (0..8)
            .fold(c ^ u32::from(b), |c, _| if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 })
    })
}
fn file(
    w: usize,
    h: usize,
    bits: u8,
    kind: u8,
    laced: u8,
    extra: &[(&[u8; 4], Vec<u8>)],
    rows: &[u8],
) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |k: &[u8; 4], d: &[u8]| {
        let body = [&k[..], d].concat();
        out.extend((d.len() as u32).to_be_bytes());
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    };
    chunk(
        b"IHDR",
        &[&(w as u32).to_be_bytes()[..], &(h as u32).to_be_bytes(), &[bits, kind, 0, 0, laced]]
            .concat(),
    );
    for (k, d) in extra {
        chunk(k, d);
    }
    // In pieces, as many programs write it.
    for part in zlib(rows).chunks(1000) {
        chunk(b"IDAT", part);
    }
    chunk(b"IEND", &[]);
    out
}
/// Rows of samples packed into bytes, each row with another filter.
fn pack(samples: &[u16], per_row: usize, bits: usize, step: usize) -> Vec<u8> {
    let mut above = vec![0u8; (per_row * bits).div_ceil(8)];
    samples
        .chunks(per_row)
        .enumerate()
        .flat_map(|(y, s)| {
            let mut row = vec![0u8; above.len()];
            for (i, &v) in s.iter().enumerate() {
                match bits {
                    16 => row[2 * i..2 * i + 2].copy_from_slice(&v.to_be_bytes()),
                    8 => row[i] = v as u8,
                    _ => row[i * bits / 8] |= (v as u8) << (8 - bits - i * bits % 8),
                }
            }
            let kind = (y % 5) as u8;
            let of = |r: &[u8], i: usize| if i >= step { i32::from(r[i - step]) } else { 0 };
            let line: Vec<u8> = std::iter::once(kind)
                .chain((0..row.len()).map(|i| {
                    let (a, b, c) = (of(&row, i), i32::from(above[i]), of(&above, i));
                    let p = a + b - c;
                    let near = [a, b, c].into_iter().min_by_key(|v| (p - v).abs()).unwrap();
                    row[i].wrapping_sub([0, a, b, (a + b) / 2, near][kind as usize] as u8)
                }))
                .collect();
            above = row;
            line
        })
        .collect()
}

#[test]
fn every_kind_of_png_is_read() {
    let mut r = Rng::new(2, 0, 0, 0);
    for (kind, parts, depths) in [
        (0u8, 1usize, &[1usize, 2, 4, 8, 16][..]),
        (2, 3, &[8, 16]),
        (3, 1, &[1, 2, 4, 8]),
        (4, 2, &[8, 16]),
        (6, 4, &[8, 16]),
    ] {
        for &bits in depths {
            for (w, h) in [(1, 1), (13, 11), (40, 57)] {
                let full = ((1u32 << bits) - 1) as u16;
                let alpha = kind >= 4;
                let mut samples: Vec<u16> = (0..w * h * parts)
                    .map(|i| {
                        if alpha && i % parts == parts - 1 {
                            full
                        } else {
                            (r.f64() * (f64::from(full) + 1.0)) as u16
                        }
                    })
                    .collect();
                let palette: Vec<u8> = (0..3 * (usize::from(full) + 1).min(256))
                    .map(|_| (r.f64() * 256.0) as u8)
                    .collect();
                let step = (parts * bits).div_ceil(8);
                let extra = if kind == 3 {
                    vec![(b"PLTE", palette.clone()), (b"tRNS", vec![255, 255])]
                } else {
                    vec![(b"tEXt", b"Title\0x".to_vec())]
                };
                let make = |s: &[u16]| {
                    file(w, h, bits as u8, kind, 0, &extra, &pack(s, w * parts, bits, step))
                };
                let want: Vec<[u16; 3]> = samples
                    .chunks(parts)
                    .map(|p| match kind {
                        0 | 4 => [p[0]; 3],
                        3 => [0, 1, 2].map(|k| u16::from(palette[usize::from(p[0]) * 3 + k])),
                        _ => [p[0], p[1], p[2]],
                    })
                    .collect();
                let got = read_png(&make(&samples))
                    .unwrap_or_else(|e| panic!("kind {kind}, {bits} bits: {e}"));
                assert_eq!((got.width, got.height), (w, h));
                match got.codes {
                    Codes::Sixteen(c) => {
                        assert!(bits == 16 && c == want, "kind {kind}, {bits} bits")
                    }
                    Codes::Eight(c) => {
                        let k = if kind == 3 { 1 } else { 255 / full };
                        assert!(
                            bits < 16
                                && c.iter()
                                    .zip(&want)
                                    .all(|(c, w)| c.map(u16::from) == w.map(|v| v * k)),
                            "kind {kind}, {bits} bits"
                        )
                    }
                }
                if alpha {
                    samples[parts - 1] = 0;
                    assert!(read_png(&make(&samples)).unwrap_err().contains("see-through"));
                }
            }
        }
    }
}

#[test]
fn files_that_cannot_be_used_say_why() {
    let row = |w: usize| pack(&vec![9; w * 4], w, 8, 1);
    assert!(read_png(&file(8, 4, 8, 0, 1, &[], &row(8))).unwrap_err().contains("interlaced"));
    assert!(read_png(&file(100_000, 1, 8, 0, 0, &[], &[])).unwrap_err().contains("most on a side"));
    assert!(read_png(&file(8, 0, 8, 0, 0, &[], &[])).unwrap_err().contains("no pixels"));
    // Claims more rows than it holds, a palette that is too short, a colour type that does not exist.
    assert!(read_png(&file(8, 5, 8, 0, 0, &[], &row(8))).unwrap_err().contains("unpack"));
    assert!(read_png(&file(8, 4, 8, 3, 0, &[(b"PLTE", vec![1; 12])], &row(8)))
        .unwrap_err()
        .contains("does not hold"));
    assert!(read_png(&file(8, 4, 8, 5, 0, &[], &row(8))).unwrap_err().contains("colour type"));
    assert!(read_png(b"RIFF....WEBP").unwrap_err().contains("WebP"));
    // Cut anywhere, it is refused and nothing panics.
    let whole = file(8, 4, 8, 0, 0, &[], &row(8));
    assert_eq!(
        read_png(&whole),
        Ok(Raster { width: 8, height: 4, codes: Codes::Eight(vec![[9; 3]; 32]) })
    );
    for n in 0..whole.len() {
        assert!(read_png(&whole[..n]).is_err(), "{n} bytes");
    }
}
