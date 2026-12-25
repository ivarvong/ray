//! zlib compression (RFC 1950/1951) for PNG and EXR: hash-chain LZ77 and
//! dynamic Huffman blocks with optimal length-limited codes.
const WINDOW: usize = 32768;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const CHAIN: usize = 32;
const BLOCK: usize = 1 << 16;

pub(crate) const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
pub(crate) const LEN_BITS: [u8; 29] =
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
pub(crate) const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
pub(crate) const DIST_BITS: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

#[derive(Clone, Copy)]
enum Token {
    Literal(u8),
    Copy { len: u16, dist: u16 },
}

fn tokens(data: &[u8]) -> Vec<Token> {
    const NONE: u32 = u32::MAX;
    let mut head = vec![NONE; 1 << 15];
    let mut prev = vec![NONE; WINDOW];
    let hash = |i: usize| {
        ((u32::from(data[i]) | u32::from(data[i + 1]) << 8 | u32::from(data[i + 2]) << 16)
            .wrapping_mul(0x9E37_79B1)
            >> 17) as usize
    };
    let mut out = Vec::with_capacity(data.len() / 2);
    let mut i = 0;
    while i < data.len() {
        let limit = (data.len() - i).min(MAX_MATCH);
        let (mut len, mut dist) = (0, 0);
        if limit >= MIN_MATCH {
            let mut at = head[hash(i)];
            for _ in 0..CHAIN {
                if at == NONE || i - at as usize > WINDOW - 1 {
                    break;
                }
                let a = at as usize;
                if len == 0 || data[a + len] == data[i + len] {
                    let n = (0..limit).take_while(|&k| data[a + k] == data[i + k]).count();
                    if n > len {
                        (len, dist) = (n, i - a)
                    }
                    if len == limit {
                        break;
                    }
                }
                at = prev[a % WINDOW];
            }
        }
        let step = if len >= MIN_MATCH {
            out.push(Token::Copy { len: len as u16, dist: dist as u16 });
            len
        } else {
            out.push(Token::Literal(data[i]));
            1
        };
        for k in i..(i + step).min(data.len().saturating_sub(MIN_MATCH - 1)) {
            let h = hash(k);
            prev[k % WINDOW] = head[h];
            head[h] = k as u32;
        }
        i += step;
    }
    out
}

/// Optimal code lengths no longer than `limit` (package-merge).
fn code_lengths(freq: &[u32], limit: usize) -> Vec<u8> {
    let mut used: Vec<(u64, Vec<u16>)> = freq
        .iter()
        .enumerate()
        .filter(|(_, &f)| f > 0)
        .map(|(i, &f)| (u64::from(f), vec![i as u16]))
        .collect();
    let mut lengths = vec![0u8; freq.len()];
    match used.len() {
        0 => {}
        1 => lengths[used[0].1[0] as usize] = 1,
        n => {
            used.sort_by_key(|c| c.0);
            let mut row = used.clone();
            for _ in 1..limit {
                let pairs = row
                    .chunks_exact(2)
                    .map(|p| (p[0].0 + p[1].0, [p[0].1.as_slice(), &p[1].1].concat()));
                row = used.iter().cloned().chain(pairs).collect();
                row.sort_by_key(|c| c.0);
            }
            for s in row.into_iter().take(2 * n - 2).flat_map(|c| c.1) {
                lengths[s as usize] += 1
            }
        }
    }
    lengths
}

/// Canonical codes, bit-reversed as deflate writes them.
fn codes(lengths: &[u8]) -> Vec<u16> {
    let mut count = [0u16; 16];
    for &l in lengths {
        count[l as usize] += 1
    }
    count[0] = 0;
    let mut next = [0u16; 16];
    for i in 1..16 {
        next[i] = (next[i - 1] + count[i - 1]) << 1
    }
    lengths
        .iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next[l as usize];
            next[l as usize] += 1;
            c.reverse_bits() >> (16 - l)
        })
        .collect()
}

#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    hold: u64,
    n: u32,
}
impl Bits {
    fn put(&mut self, v: u32, n: u8) {
        self.hold |= u64::from(v) << self.n;
        self.n += u32::from(n);
        while self.n >= 8 {
            self.out.push(self.hold as u8);
            self.hold >>= 8;
            self.n -= 8
        }
    }
    fn align(&mut self) {
        if self.n > 0 {
            self.out.push(self.hold as u8);
            self.hold = 0;
            self.n = 0
        }
    }
}

fn slot(base: &[u16], v: u16) -> usize {
    base.partition_point(|&b| b <= v) - 1
}

fn block(bits: &mut Bits, tokens: &[Token], last: bool) {
    let mut lit = [0u32; 286];
    let mut dst = [0u32; 30];
    lit[256] = 1;
    for t in tokens {
        match *t {
            Token::Literal(b) => lit[b as usize] += 1,
            Token::Copy { len, dist } => {
                lit[257 + slot(&LEN_BASE, len)] += 1;
                dst[slot(&DIST_BASE, dist)] += 1
            }
        }
    }
    // Two codes at least, so every decoder accepts the table.
    if dst.iter().filter(|&&f| f > 0).count() < 2 {
        for d in dst.iter_mut().take(2) {
            *d = (*d).max(1)
        }
    }
    let (ll, dl) = (code_lengths(&lit, 15), code_lengths(&dst, 15));
    let (lc, dc) = (codes(&ll), codes(&dl));

    let nl = ll.iter().rposition(|&l| l > 0).map_or(257, |i| (i + 1).max(257));
    let nd = dl.iter().rposition(|&l| l > 0).map_or(1, |i| i + 1);
    let all = [&ll[..nl], &dl[..nd]].concat();
    // Run-length symbols: (symbol, extra value, extra bits).
    let mut runs: Vec<(u8, u8, u8)> = Vec::new();
    let mut i = 0;
    while i < all.len() {
        let n = all[i..].iter().take_while(|&&l| l == all[i]).count();
        let take = match (all[i], n) {
            (0, 11..) => {
                let k = n.min(138);
                runs.push((18, (k - 11) as u8, 7));
                k
            }
            (0, 3..) => {
                runs.push((17, (n - 3) as u8, 3));
                n
            }
            (l, 4..) => {
                let k = (n - 1).min(6);
                runs.push((l, 0, 0));
                runs.push((16, (k - 3) as u8, 2));
                k + 1
            }
            (l, _) => {
                runs.push((l, 0, 0));
                1
            }
        };
        i += take;
    }
    let mut cf = [0u32; 19];
    for r in &runs {
        cf[r.0 as usize] += 1
    }
    if cf.iter().filter(|&&f| f > 0).count() < 2 {
        cf[0] += 1;
        cf[1] += 1
    }
    let cl = code_lengths(&cf, 7);
    let cc = codes(&cl);
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let nc = ORDER.iter().rposition(|&o| cl[o] > 0).map_or(4, |i| (i + 1).max(4));

    bits.put(u32::from(last), 1);
    bits.put(2, 2);
    bits.put(nl as u32 - 257, 5);
    bits.put(nd as u32 - 1, 5);
    bits.put(nc as u32 - 4, 4);
    for &o in &ORDER[..nc] {
        bits.put(u32::from(cl[o]), 3)
    }
    for (s, extra, n) in runs {
        bits.put(u32::from(cc[s as usize]), cl[s as usize]);
        bits.put(u32::from(extra), n);
    }
    for t in tokens {
        match *t {
            Token::Literal(b) => bits.put(u32::from(lc[b as usize]), ll[b as usize]),
            Token::Copy { len, dist } => {
                let (l, d) = (slot(&LEN_BASE, len), slot(&DIST_BASE, dist));
                bits.put(u32::from(lc[257 + l]), ll[257 + l]);
                bits.put(u32::from(len - LEN_BASE[l]), LEN_BITS[l]);
                bits.put(u32::from(dc[d]), dl[d]);
                bits.put(u32::from(dist - DIST_BASE[d]), DIST_BITS[d]);
            }
        }
    }
    bits.put(u32::from(lc[256]), ll[256]);
}

pub(crate) fn adler32(data: &[u8]) -> u32 {
    let (a, b) = data.chunks(5552).fold((1u32, 0u32), |(a, b), c| {
        let (a, b) = c.iter().fold((a, b), |(a, b), &v| (a + u32::from(v), b + a + u32::from(v)));
        (a % 65521, b % 65521)
    });
    b << 16 | a
}

pub fn zlib(data: &[u8]) -> Vec<u8> {
    let mut bits = Bits { out: vec![0x78, 0x9C], ..Bits::default() };
    let t = tokens(data);
    let n = t.len().div_ceil(BLOCK).max(1);
    if t.is_empty() {
        block(&mut bits, &[], true)
    }
    for (i, c) in t.chunks(BLOCK).enumerate() {
        block(&mut bits, c, i + 1 == n)
    }
    bits.align();
    bits.out.extend(adler32(data).to_be_bytes());
    bits.out
}
