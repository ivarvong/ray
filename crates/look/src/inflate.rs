//! zlib decompression (RFC 1950/1951), for pictures that come from elsewhere.
//! Every length is checked, so a damaged file is an error and never a surprise.

use crate::deflate::{DIST_BASE, DIST_BITS, LEN_BASE, LEN_BITS};

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
}

impl Bits<'_> {
    /// At least 32 bits ahead; past the end they read as zero.
    fn fill(&mut self) {
        while self.count <= 56 {
            self.held |= u64::from(self.data.get(self.at).copied().unwrap_or(0)) << self.count;
            self.at += 1;
            self.count += 8;
        }
    }
    fn take(&mut self, n: u32) -> usize {
        self.fill();
        let v = self.held & ((1 << n) - 1);
        self.held >>= n;
        self.count -= n;
        v as usize
    }
    fn overrun(&self) -> bool {
        self.at - self.count as usize / 8 > self.data.len()
    }
}

/// Canonical Huffman codes: how many of each length, and the symbols in order.
struct Codes {
    counts: [u16; 16],
    symbols: Vec<u16>,
    /** symbol and length for the next `QUICK` bits; length 0 if longer */
    quick: Vec<(u16, u8)>,
}
const QUICK: u32 = 10;

impl Codes {
    fn new(lengths: &[u8]) -> Option<Codes> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        let mut left = 1i32;
        for &c in &counts[1..] {
            left = 2 * left - i32::from(c);
            if left < 0 {
                return None;
            }
        }
        let mut next = [0u16; 16];
        for l in 1..16 {
            next[l] = next[l - 1] + counts[l - 1];
        }
        let mut symbols = vec![0; lengths.iter().filter(|&&l| l > 0).count()];
        for (s, &l) in lengths.iter().enumerate().filter(|x| *x.1 > 0) {
            symbols[next[l as usize] as usize] = s as u16;
            next[l as usize] += 1;
        }
        let mut codes = Codes { counts, symbols, quick: vec![(0, 0); 1 << QUICK] };
        codes.quick = (0..1u64 << QUICK)
            .map(|bits| codes.walk(bits).filter(|c| u32::from(c.1) <= QUICK).unwrap_or((0, 0)))
            .collect();
        Some(codes)
    }
    /// One bit at a time.
    fn walk(&self, mut bits: u64) -> Option<(u16, u8)> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for l in 1..16 {
            code |= (bits & 1) as i32;
            bits >>= 1;
            let count = i32::from(self.counts[l]);
            if code - count < first {
                return Some((self.symbols[(index + code - first) as usize], l as u8));
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
    fn read(&self, b: &mut Bits) -> Option<usize> {
        b.fill();
        let quick = self.quick[(b.held & ((1 << QUICK) - 1)) as usize];
        let (symbol, l) = if quick.1 > 0 { quick } else { self.walk(b.held)? };
        b.held >>= l;
        b.count -= u32::from(l);
        Some(symbol.into())
    }
}

/// The `size` bytes that `data` unpacks to. `None` if it is damaged or is not
/// exactly that long.
pub fn unzlib(data: &[u8], size: usize) -> Option<Vec<u8>> {
    let (&[method, flags], body) = data.split_first_chunk::<2>()?;
    if method & 15 != 8 || (u32::from(method) << 8 | u32::from(flags)) % 31 != 0 || flags & 32 != 0
    {
        return None;
    }
    let mut b = Bits { data: body, at: 0, held: 0, count: 0 };
    let mut out = Vec::with_capacity(size);
    loop {
        let last = b.take(1) == 1;
        match b.take(2) {
            0 => {
                b.take(b.count % 8);
                let n = b.take(16);
                if n ^ 0xFFFF != b.take(16) || out.len() + n > size {
                    return None;
                }
                // Whole bytes held ahead go back.
                let from = b.at - b.count as usize / 8;
                out.extend_from_slice(body.get(from..from + n)?);
                b = Bits { data: body, at: from + n, held: 0, count: 0 };
            }
            kind @ (1 | 2) => {
                let (literals, distances) = if kind == 1 {
                    let l: Vec<u8> = (0..288)
                        .map(|s| match s {
                            0..=143 => 8,
                            144..=255 => 9,
                            256..=279 => 7,
                            _ => 8,
                        })
                        .collect();
                    (Codes::new(&l)?, Codes::new(&[5; 30])?)
                } else {
                    tables(&mut b)?
                };
                loop {
                    match literals.read(&mut b)? {
                        256 => break,
                        s @ 0..=255 => {
                            if out.len() == size {
                                return None;
                            }
                            out.push(s as u8);
                        }
                        s => {
                            let s = s - 257;
                            let n = usize::from(*LEN_BASE.get(s)?) + b.take(LEN_BITS[s].into());
                            let d = distances.read(&mut b)?;
                            let back =
                                usize::from(*DIST_BASE.get(d)?) + b.take(DIST_BITS[d].into());
                            if back > out.len() || out.len() + n > size {
                                return None;
                            }
                            let from = out.len() - back;
                            for i in from..from + n {
                                out.push(out[i]);
                            }
                        }
                    }
                    if b.overrun() {
                        return None;
                    }
                }
            }
            _ => return None,
        }
        if b.overrun() {
            return None;
        }
        if last {
            break;
        }
    }
    b.take(b.count % 8);
    let sum = (0..4).fold(0u32, |s, _| s << 8 | b.take(8) as u32);
    (out.len() == size && !b.overrun() && sum == crate::deflate::adler32(&out)).then_some(out)
}

fn tables(b: &mut Bits) -> Option<(Codes, Codes)> {
    let (literals, distances, n) = (b.take(5) + 257, b.take(5) + 1, b.take(4) + 4);
    let mut lengths = [0u8; 19];
    for &i in &[16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15][..n] {
        lengths[i] = b.take(3) as u8;
    }
    let codes = Codes::new(&lengths)?;
    let mut all: Vec<u8> = Vec::with_capacity(320);
    while all.len() < literals + distances {
        let (v, n) = match codes.read(b)? {
            16 => (*all.last()?, 3 + b.take(2)),
            17 => (0, 3 + b.take(3)),
            18 => (0, 11 + b.take(7)),
            v => (v as u8, 1),
        };
        all.extend(std::iter::repeat_n(v, n));
    }
    if all.len() != literals + distances || all[256] == 0 {
        return None;
    }
    Some((Codes::new(&all[..literals])?, Codes::new(&all[literals..])?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deflate::zlib;
    use spectra::Rng;

    fn data() -> Vec<Vec<u8>> {
        let mut r = Rng::new(3, 0, 0, 0);
        vec![
            vec![],
            vec![7],
            vec![0; 100_000],
            (0..70_000).map(|_| (r.f64() * 256.0) as u8).collect(),
            (0..200_000u32).map(|i| ((i / 7) % 251) as u8 ^ (i >> 12) as u8).collect(),
            (0..90_000)
                .map(|i| if r.f64() < 0.9 { b'a' + (i % 5) as u8 } else { (r.f64() * 256.0) as u8 })
                .collect(),
        ]
    }
    #[test]
    fn what_was_packed_comes_back() {
        for d in data() {
            assert!(unzlib(&zlib(&d), d.len()).as_deref() == Some(&d[..]), "{} bytes", d.len());
        }
        // Stored blocks and fixed codes, which our own packer never writes: "abc" and "aaaaaaaaaa" by zlib.
        assert_eq!(
            unzlib(&[0x78, 1, 1, 3, 0, 0xfc, 0xff, b'a', b'b', b'c', 2, 0x4d, 1, 0x27], 3).unwrap(),
            b"abc"
        );
        assert_eq!(
            unzlib(&[0x78, 0x9c, 0x4b, 0x4c, 0x84, 1, 0, 0x14, 0xe1, 3, 0xcb], 10).unwrap(),
            b"aaaaaaaaaa"
        );
    }
    /// Damage is noticed, whatever and wherever it is, and nothing panics.
    #[test]
    fn damage_is_noticed() {
        let mut r = Rng::new(4, 0, 0, 0);
        for d in data().iter().skip(1) {
            let z = zlib(d);
            assert!(unzlib(&z, d.len() + 1).is_none() && unzlib(&z, d.len() - 1).is_none());
            for _ in 0..60 {
                let mut bad = z.clone();
                let i = (r.f64() * bad.len() as f64) as usize;
                bad[i] ^= 1 << (r.f64() * 8.0) as u32;
                // The window size in the first byte is the one thing that may differ.
                assert!(
                    i == 0 || unzlib(&bad, d.len()).is_none_or(|v| v == *d),
                    "byte {i} of {}",
                    z.len()
                );
                assert!(unzlib(&z[..i], d.len()).is_none());
            }
        }
    }
}
