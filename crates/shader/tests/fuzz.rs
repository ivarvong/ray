//! Random programs, and broken ones. `SHADER_FUZZ=N` sets how many of each.

use kernel::{Interpreter, Tiny};
use shader::{
    door::{Stage, HOSTS},
    wasm::{Num, Num::*, Op},
    Shader,
};

mod node;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = self.0;
        let z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 33) as usize % n
    }
    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}
fn times(usual: usize) -> usize {
    std::env::var("SHADER_FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(usual)
}

fn leb(mut v: u32, o: &mut Vec<u8>) {
    loop {
        let b = (v & 127) as u8;
        v >>= 7;
        if v == 0 {
            o.push(b);
            return;
        }
        o.push(b | 128);
    }
}
fn sleb(mut v: i32, o: &mut Vec<u8>) {
    loop {
        let b = (v & 127) as u8;
        v >>= 7;
        if v == 0 && b & 64 == 0 || v == -1 && b & 64 != 0 {
            o.push(b);
            return;
        }
        o.push(b | 128);
    }
}
fn section(id: u8, items: Vec<Vec<u8>>, o: &mut Vec<u8>) {
    let mut b = vec![];
    leb(items.len() as u32, &mut b);
    items.into_iter().for_each(|i| b.extend(i));
    o.push(id);
    leb(b.len() as u32, o);
    o.extend(b);
}
fn text(s: &str, o: &mut Vec<u8>) {
    leb(s.len() as u32, o);
    o.extend(s.as_bytes());
}

const FLOATS: usize = 5;
const WHOLES: usize = 5;
/// Names of imports, in the order of their numbers; then our own functions.
const IMPORTS: [&str; 9] =
    ["place_x", "place_y", "normal_x", "u", "width", "keep", "noise", "exp", "clamp"];
const HELPER: u32 = IMPORTS.len() as u32;
const DATA_AT: u32 = 1032;

/// Writes one random function body. Locals: five floats, five integers, then
/// counters for loops.
struct Writer<'a> {
    r: &'a mut Rng,
    o: Vec<u8>,
    counters: usize,
    /** values each open block wants, outermost first */
    labels: Vec<Option<Num>>,
    /** turns so far multiply */
    turns: usize,
    size: usize,
    helper: bool,
}
impl Writer<'_> {
    fn get(&mut self, i: usize) {
        self.o.push(0x20);
        leb(i as u32, &mut self.o);
    }
    fn set(&mut self, i: usize) {
        self.o.push(0x21);
        leb(i as u32, &mut self.o);
    }
    fn int(&mut self, v: i32) {
        self.o.push(0x41);
        sleb(v, &mut self.o);
    }
    fn call(&mut self, name: &str) {
        self.o.push(0x10);
        leb(IMPORTS.iter().position(|n| *n == name).unwrap() as u32, &mut self.o);
    }
    fn op(&mut self, o: Op) {
        let c = o.code();
        if c > 0xFF {
            self.o.push(0xFC);
            leb(c & 0xFF, &mut self.o);
        } else {
            self.o.push(c as u8);
        }
    }
    fn leaf(&mut self, n: Num) {
        match (n, self.r.below(5)) {
            (F32, 0) => {
                let v = match self.r.below(4) {
                    0 => self
                        .r
                        .pick(&[
                            0.0f32,
                            -0.0,
                            1.0,
                            -1.0,
                            0.5,
                            1.5,
                            2.5,
                            8388608.5,
                            4294967296.0,
                            2147483648.0,
                            -2147483648.0,
                            1e-40,
                            f32::MAX,
                            f32::INFINITY,
                            3.0,
                        ])
                        .to_bits(),
                    1 => (self.r.below(2000) as f32 - 1000.0).to_bits(),
                    2 => (self.r.below(1 << 24) as f32 / 65536.0).to_bits(),
                    _ => {
                        let v = self.r.next() as u32;
                        if f32::from_bits(v).is_nan() {
                            0
                        } else {
                            v
                        }
                    }
                };
                self.o.push(0x43);
                self.o.extend(v.to_le_bytes());
            }
            (F32, 1) if !self.helper => {
                let n = self.r.pick(&["place_x", "place_y", "normal_x", "u", "width"]);
                self.call(n);
            }
            (F32, _) => {
                let i = self.r.below(FLOATS);
                self.get(i);
            }
            (I32, 0 | 1) => {
                let v = match self.r.below(3) {
                    0 => self.r.pick(&[0, 1, -1, 2, 31, 32, 33, i32::MIN, i32::MAX, 0xFFFF, 255]),
                    1 => self.r.below(64) as i32,
                    _ => self.r.next() as i32,
                };
                self.int(v);
            }
            (I32, _) => {
                let i = FLOATS + self.r.below(WHOLES);
                self.get(i);
            }
        }
    }
    /// Leaves one value.
    fn value(&mut self, n: Num, depth: usize) {
        self.size += 1;
        if depth == 0 || self.size > 900 {
            return self.leaf(n);
        }
        match self.r.below(20) {
            0 | 1 => self.leaf(n),
            2 => {
                self.value(n, depth - 1);
                self.value(n, depth - 1);
                self.value(I32, depth - 1);
                self.o.push(0x1B);
            }
            3 => {
                // An if that leaves a value.
                self.value(I32, depth - 1);
                self.o.extend([0x04, if n == F32 { 0x7D } else { 0x7F }]);
                self.labels.push(Some(n));
                self.value(n, depth - 1);
                self.o.push(0x05);
                self.value(n, depth - 1);
                self.o.push(0x0B);
                self.labels.pop();
            }
            4 => {
                // A block that may be left early with one.
                self.o.extend([0x02, if n == F32 { 0x7D } else { 0x7F }]);
                self.labels.push(Some(n));
                self.value(n, depth - 1);
                self.value(I32, depth - 1);
                self.o.extend([0x0D, 0, 0x1A]);
                self.value(n, depth - 1);
                self.o.push(0x0B);
                self.labels.pop();
            }
            5 if n == F32 => {
                for _ in 0..3 {
                    self.value(F32, depth - 1);
                }
                let f = self.r.pick(&["noise", "clamp"]);
                self.call(f);
            }
            6 if n == F32 => {
                self.value(F32, depth - 1);
                self.call("exp");
            }
            7 if n == F32 && !self.helper => {
                self.value(F32, depth - 1);
                for _ in 1..FLOATS {
                    self.leaf(F32);
                }
                self.value(I32, depth - 1);
                for _ in 1..WHOLES {
                    self.leaf(I32);
                }
                self.o.push(0x10);
                leb(HELPER, &mut self.o);
            }
            8 if n == I32 => {
                // Constant data, mostly inside.
                self.value(I32, depth - 1);
                let (code, scale, align, last) = self.r.pick(&[
                    (0x28u8, 4, 2u8, 15),
                    (0x2C, 1, 0, 63),
                    (0x2D, 1, 0, 63),
                    (0x2E, 2, 1, 31),
                    (0x2F, 2, 1, 31),
                ]);
                // Elsewhere in memory Wasm reads zeros where we trap, so miss it all.
                if self.r.below(12) > 0 {
                    self.int(last);
                    self.op(Op::IAnd);
                } else {
                    self.int(0x100_0000);
                    self.op(Op::IOr);
                }
                self.int(scale);
                self.op(Op::IMul);
                self.o.extend([code, align]);
                leb(DATA_AT, &mut self.o);
            }
            _ => {
                let all: Vec<Op> = Op::ALL.iter().copied().filter(|o| o.ty().1 == n).collect();
                let o = self.r.pick(&all);
                // Traps are tested, but not so often that nothing else is.
                if matches!(o, Op::TruncS | Op::TruncU) && self.r.below(4) > 0 {
                    self.value(F32, depth - 1);
                    return self.op(if o == Op::TruncS { Op::SatS } else { Op::SatU });
                }
                for &t in o.ty().0 {
                    self.value(t, depth - 1);
                }
                if matches!(o, Op::IDivS | Op::IDivU | Op::IRemS | Op::IRemU) && self.r.below(4) > 0
                {
                    self.int(0xFF);
                    self.op(Op::IAnd);
                    self.int(1);
                    self.op(Op::IOr);
                }
                // Which bits "not a number" has is the chip's business: make them one.
                if matches!(o, Op::AsI | Op::FCopysign) {
                    let t = FLOATS - 1;
                    self.set(t);
                    self.get(t);
                    self.o.push(0x43);
                    self.o.extend(0u32.to_le_bytes());
                    self.get(t);
                    self.get(t);
                    self.op(Op::FEq);
                    self.o.push(0x1B);
                }
                self.op(o);
            }
        }
    }
    fn steps(&mut self, n: usize, depth: usize) {
        for _ in 0..n {
            if self.size > 900 {
                return;
            }
            self.step(depth);
        }
    }
    /// A jump to a block that wants nothing, if there is one.
    fn out(&mut self) -> Option<u32> {
        let l: Vec<u32> = self
            .labels
            .iter()
            .rev()
            .enumerate()
            .filter(|l| l.1.is_none())
            .map(|l| l.0 as u32)
            .collect();
        (!l.is_empty()).then(|| self.r.pick(&l))
    }
    fn step(&mut self, depth: usize) {
        self.size += 1;
        let k = if depth == 0 { 0 } else { self.r.below(12) };
        match k {
            0..=4 => {
                if self.r.below(2) == 0 {
                    self.value(F32, 3);
                    let i = self.r.below(FLOATS);
                    self.set(i);
                } else {
                    self.value(I32, 3);
                    let i = FLOATS + self.r.below(WHOLES);
                    self.set(i);
                }
            }
            5 | 6 => {
                self.value(I32, 2);
                self.o.extend([0x04, 0x40]);
                self.labels.push(None);
                self.steps(2, depth - 1);
                if self.r.below(2) == 0 {
                    self.o.push(0x05);
                    self.steps(2, depth - 1);
                }
                self.o.push(0x0B);
                self.labels.pop();
            }
            7 | 8 => {
                self.o.extend([0x02, 0x40]);
                self.labels.push(None);
                self.steps(1, depth - 1);
                if let Some(l) = self.out() {
                    self.value(I32, 2);
                    self.o.push(0x0D);
                    leb(l, &mut self.o);
                }
                self.steps(2, depth - 1);
                if self.r.below(3) == 0 {
                    if let Some(l) = self.out() {
                        self.o.push(0x0C);
                        leb(l, &mut self.o);
                        self.steps(1, 0);
                    }
                }
                self.o.push(0x0B);
                self.labels.pop();
            }
            9 | 10 if self.turns <= 12 => {
                // Runs a few turns, by a counter nobody else touches; what is
                // inside may leave early. Every other one starts from a number
                // only known as it runs.
                let c = FLOATS + WHOLES + self.counters;
                self.counters += 1;
                let most = 1 + self.r.below(4);
                if self.r.below(2) == 0 {
                    self.int(0);
                } else {
                    let i = FLOATS + self.r.below(WHOLES);
                    self.get(i);
                    self.int(1);
                    self.op(Op::IAnd);
                }
                self.set(c);
                self.turns *= most;
                self.o.extend([0x02, 0x40, 0x03, 0x40]);
                self.labels.push(None);
                // Jumps never go to the loop itself but by its counter.
                self.labels.push(Some(F32));
                self.steps(2, depth - 1);
                self.get(c);
                self.int(1);
                self.op(Op::IAdd);
                self.o.push(0x22);
                leb(c as u32, &mut self.o);
                self.int(most as i32);
                self.op(Op::ILtS);
                self.o.extend([0x0D, 0]);
                self.o.extend([0x0B, 0x0B]);
                self.labels.pop();
                self.labels.pop();
                self.turns /= most;
            }
            11 => {
                let n = 2 + self.r.below(3);
                for _ in 0..n {
                    self.o.extend([0x02, 0x40]);
                    self.labels.push(None);
                }
                self.value(I32, 2);
                self.o.push(0x0E);
                leb(n as u32 - 1, &mut self.o);
                for _ in 0..n {
                    let l = self.r.below(n) as u32;
                    leb(l, &mut self.o);
                }
                for _ in 0..n {
                    self.o.push(0x0B);
                    self.labels.pop();
                    self.steps(1, depth - 1);
                }
            }
            _ => {
                if self.r.below(3) == 0 {
                    self.value(I32, 2);
                    self.o.extend([
                        0x04,
                        0x40,
                        if self.r.below(4) == 0 { 0x00 } else { 0x0F },
                        0x0B,
                    ]);
                }
            }
        }
    }
}

fn program(r: &mut Rng) -> Vec<u8> {
    let mut o = b"\0asm\x01\0\0\0".to_vec();
    let num = |n: &Num| if *n == F32 { 0x7D } else { 0x7F };
    let ty = |p: &[Num], q: &[Num]| {
        let mut t = vec![0x60];
        leb(p.len() as u32, &mut t);
        t.extend(p.iter().map(num));
        leb(q.len() as u32, &mut t);
        t.extend(q.iter().map(num));
        t
    };
    section(
        1,
        vec![
            ty(&[], &[F32]),
            ty(&[I32, F32], &[]),
            ty(&[F32; 3], &[F32]),
            ty(&[F32], &[F32]),
            ty(&[], &[]),
            ty(&[[F32; FLOATS], [I32; WHOLES]].concat(), &[F32]),
        ],
        &mut o,
    );
    section(
        2,
        IMPORTS
            .iter()
            .map(|n| {
                let mut i = vec![];
                text("render", &mut i);
                text(n, &mut i);
                i.push(0);
                i.push(match *n {
                    "keep" => 1,
                    "noise" | "clamp" => 2,
                    "exp" => 3,
                    _ => 0,
                });
                i
            })
            .collect(),
        &mut o,
    );
    section(3, vec![vec![5], vec![4], vec![4]], &mut o);
    section(5, vec![vec![0, 1]], &mut o);
    section(
        7,
        ["surface", "eval"]
            .iter()
            .zip(1..)
            .map(|(n, k)| {
                let mut e = vec![];
                text(n, &mut e);
                e.push(0);
                leb(HELPER + k, &mut e);
                e
            })
            .collect(),
        &mut o,
    );
    let bodies = [true, false].map(|helper| {
        let mut w = Writer {
            r,
            o: vec![],
            counters: 0,
            labels: vec![],
            turns: 1,
            size: if helper { 700 } else { 0 },
            helper,
        };
        if helper {
            w.value(F32, 4);
        } else {
            // The function itself is a block that wants nothing.
            w.labels.push(None);
            let n = 4 + w.r.below(8);
            w.steps(n, 3);
            for k in 0..4 {
                w.int(k);
                w.get(k as usize);
                w.call("keep");
            }
            for k in 4..8 {
                w.int(k);
                w.get(FLOATS + k as usize - 4);
                w.int(if k % 2 == 0 { 0xFF_FFFF } else { 0x7F_FFFF });
                w.op(Op::IAnd);
                w.op(Op::ConvertU);
                w.call("keep");
            }
        }
        let mut b = vec![];
        if helper {
            b.push(0);
        } else {
            b.push(2);
            leb(FLOATS as u32, &mut b);
            b.push(0x7D);
            leb((WHOLES + w.counters) as u32, &mut b);
            b.push(0x7F);
        }
        b.extend(&w.o);
        b.push(0x0B);
        b
    });
    section(
        10,
        bodies
            .into_iter()
            .chain([vec![0, 0x0B]])
            .map(|b| {
                let mut o = vec![];
                leb(b.len() as u32, &mut o);
                o.extend(b);
                o
            })
            .collect(),
        &mut o,
    );
    section(
        11,
        vec![{
            let mut d = vec![0, 0x41];
            sleb(DATA_AT as i32, &mut d);
            d.push(0x0B);
            leb(64, &mut d);
            d.extend((0..64).map(|_| r.next() as u8));
            d
        }],
        &mut o,
    );
    o
}

fn safe(v: u32) -> u32 {
    let f = f32::from_bits(v);
    if (-1e30..=1e30).contains(&f) {
        v
    } else {
        0
    }
}

#[test]
fn random_programs_mean_the_same_everywhere() {
    if !node::here() {
        return;
    }
    let n = times(120);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let seen = std::sync::Mutex::new([0usize; 6]);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if k >= n {
                    return;
                }
                let mut r = Rng(k as u64 * 7919 + 1);
                let file = program(&mut r);
                let fail = |what: String| {
                    let at = std::env::temp_dir().join(format!("fuzz-{k}.wasm"));
                    std::fs::write(&at, &file).unwrap();
                    panic!("program {k} ({at:?}): {what}")
                };
                let s = match Shader::read(&file) {
                    Ok(s) => s,
                    Err(e) => {
                        if !e.why.contains("grows to")
                            && !e.why.contains("comes to")
                            && !e.why.contains("inside one another")
                        {
                            fail(format!("refused: {e}"));
                        }
                        seen.lock().unwrap()[1] += 1;
                        continue;
                    }
                };
                let f = s.stage(Stage::Surface).unwrap();
                const N: usize = 256;
                let odd =
                    [0u32, 0x8000_0000, 0x7F80_0000, 0x7FC0_0000, 1, 0x4B00_0001, 0xCF00_0000];
                let mut asks: Vec<u32> = (0..N * f.params.len())
                    .map(|_| {
                        if r.below(12) == 0 {
                            r.pick(&odd)
                        } else {
                            ((r.below(1 << 20) as f32 / 65536.0 - 8.0)
                                * [1.0, 100.0, 1e-3][r.below(3)])
                            .to_bits()
                        }
                    })
                    .collect();
                asks.iter_mut().step_by(f.params.len()).for_each(|b| *b = 0);
                node::repeat(&mut asks, f.params.len());
                let row = s.row(&[]).unwrap();
                let m = f.body.yields.len();
                let mut b = [row.clone(), asks.clone(), vec![0; N * m]];
                if let Err(e) = Interpreter::new(&s.probe(Stage::Surface), Tiny::Keep)
                    .unwrap()
                    .run(&mut b, N as u32)
                {
                    fail(format!("the interpreter stops: {e}"));
                }
                let want = &b[2];
                if let Some(e) = node::wrong(&s, Stage::Surface, &row, &asks, want, |a, b| a == b) {
                    fail(e);
                }
                let ours = node::ours(&s, Stage::Surface, &row, &asks);
                if let Some(i) = (0..N * m).find(|&i| ours[i] != want[i]) {
                    fail(format!(
                        "our Wasm differs at item {}, result {}: {:x} and {:x}",
                        i / m,
                        i % m,
                        ours[i],
                        want[i]
                    ));
                }
                let theirs = node::theirs(&file, &s, Stage::Surface, &row, &asks);
                let mut lost = 0;
                for i in 0..N {
                    let (a, b) = (&theirs[i * m..][..m], &want[i * m..][..m]);
                    if b[m - 1] == 0 {
                        lost += 1;
                    }
                    if a[m - 1] != b[m - 1] {
                        fail(format!(
                            "item {i}: Wasm {} and we {}",
                            ["traps", "goes through"][a[m - 1] as usize & 1],
                            ["trap", "go through"][b[m - 1] as usize & 1]
                        ));
                    }
                    if (0..8).any(|k| safe(a[k]) != b[k]) {
                        fail(format!("item {i}: node gives {a:x?}, we {b:x?}"));
                    }
                }
                let (mut loops, mut ifs) = (0, 0);
                f.body.each(&mut |s| match s {
                    kernel::ir::Stmt::Loop { .. } => loops += 1,
                    kernel::ir::Stmt::If { .. } => ifs += 1,
                    _ => {}
                });
                let mut t = seen.lock().unwrap();
                for (t, v) in t.iter_mut().zip([
                    1,
                    0,
                    (loops > 0) as usize,
                    (ifs > 0) as usize,
                    (lost > 0) as usize,
                    lost,
                ]) {
                    *t += v;
                }
            });
        }
    });
    let [ran, large, loops, ifs, traps, lost] = seen.into_inner().unwrap();
    println!("{ran} programs agree on the interpreter, the runner, our Wasm and node; {large} were too large; {loops} had loops, {ifs} had ifs, {traps} trapped for some rays ({lost} in all)");
    assert!(ran * 2 > n && loops > 0 && ifs > 0 && traps > 0);
}

/// Bytes changed at random: read, refused or made into sound code, but never a
/// panic, never slow.
#[test]
fn broken_files_do_no_harm() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut seeds: Vec<Vec<u8>> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "wasm"))
        .map(|p| std::fs::read(p).unwrap())
        .collect();
    let mut r = Rng(99);
    seeds.extend((0..20).map(|_| program(&mut r)));
    let (mut taken, mut slowest) = (0, 0.0f64);
    let mut why = std::collections::BTreeMap::new();
    let n = times(120) * 100;
    for k in 0..n {
        let mut file = seeds[r.below(seeds.len())].clone();
        for _ in 0..1 + r.below(4) {
            let at = r.below(file.len());
            match r.below(5) {
                0 => file[at] = r.next() as u8,
                1 => file[at] ^= 1 << r.below(8),
                2 => {
                    file.remove(at);
                }
                3 => file.insert(at, r.next() as u8),
                _ => {
                    let n = r.below(16).min(file.len() - at);
                    let from = r.below(file.len() - n);
                    let piece = file[from..from + n].to_vec();
                    file[at..at + n].copy_from_slice(&piece);
                }
            }
        }
        if k % 10 == 0 {
            file.truncate(r.below(file.len()));
        }
        let t = std::time::Instant::now();
        let s = Shader::read(&file);
        slowest = slowest.max(t.elapsed().as_secs_f64());
        let s = match s {
            Ok(s) => s,
            Err(e) => {
                *why.entry(e.why.chars().take(40).collect::<String>()).or_insert(0) += 1;
                continue;
            }
        };
        taken += 1;
        // Whatever got through must be sound on any numbers at all.
        let Ok(row) = s.row(&[]) else { continue };
        for (stage, f) in s.stages() {
            const N: usize = 16;
            let mut asks: Vec<u32> = (0..N * f.params.len()).map(|_| r.next() as u32).collect();
            asks.iter_mut().step_by(f.params.len()).for_each(|b| *b = 0);
            node::repeat(&mut asks, f.params.len());
            let mut b = [row.clone(), asks, vec![0; N * f.body.yields.len()]];
            Interpreter::new(&s.probe(stage), Tiny::Keep)
                .unwrap()
                .run(&mut b, N as u32)
                .unwrap_or_else(|e| {
                    std::fs::write("/tmp/broken.wasm", &file).unwrap();
                    panic!("file {k}: the interpreter stops: {e}")
                });
        }
    }
    println!("{n} broken files: {taken} still sound, the slowest took {:.0} ms", slowest * 1e3);
    let mut why: Vec<_> = why.into_iter().map(|(w, n)| (n, w)).collect();
    why.sort_by(|a, b| b.cmp(a));
    for (n, w) in why.iter().take(12) {
        println!("  {n} refused: {w}...");
    }
    assert!(slowest < 5.0);
}

#[test]
fn every_import_has_help() {
    for h in HOSTS {
        assert!(h.name.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
    }
}

/// Twenty functions, each calling the next eight times and doing nothing else:
/// a small file that would take 8^19 calls to write out.
#[test]
fn empty_calls_do_not_multiply() {
    let mut o = b"\0asm\x01\0\0\0".to_vec();
    section(1, vec![vec![0x60, 0, 0]], &mut o);
    section(3, vec![vec![0]; 20], &mut o);
    let mut e = vec![];
    text("eval", &mut e);
    e.extend([0, 0]);
    section(7, vec![e], &mut o);
    section(
        10,
        (0..20u8)
            .map(|i| {
                let mut b = vec![0];
                if i < 19 {
                    for _ in 0..8 {
                        b.extend([0x10, i + 1]);
                    }
                }
                b.push(0x0B);
                let mut c = vec![];
                leb(b.len() as u32, &mut c);
                c.extend(b);
                c
            })
            .collect(),
        &mut o,
    );
    let t = std::time::Instant::now();
    assert!(Shader::read(&o).is_err_and(|e| e.why.contains("grows to")));
    assert!(t.elapsed().as_secs_f64() < 1.0, "{:?}", t.elapsed());
}

/// Functions of a module of ours, instruction by instruction, held against the
/// list of what `encode` says it writes. It shares no code with `encode`.
#[test]
fn we_write_only_what_we_say() {
    use shader::encode::{USED, USED_SIMD};
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/shaders");
    let mut met = std::collections::BTreeSet::new();
    let mut read = 0;
    for f in std::fs::read_dir(folder)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "wasm"))
    {
        let w = Shader::read(&std::fs::read(&f).unwrap()).unwrap().wasm(5000);
        let at = std::cell::Cell::new(8);
        let byte = || {
            let b = w[at.get()];
            at.set(at.get() + 1);
            b
        };
        let leb = || {
            let (mut v, mut s) = (0u64, 0);
            loop {
                let b = byte();
                v |= ((b & 127) as u64) << s;
                s += 7;
                if b & 128 == 0 {
                    return v as usize;
                }
            }
        };
        while at.get() < w.len() {
            let (id, size) = (byte(), leb());
            assert!([1, 3, 5, 7, 10].contains(&id), "section {id}");
            if id != 10 {
                at.set(at.get() + size);
                continue;
            }
            for _ in 0..leb() {
                let end = leb() + at.get();
                for _ in 0..leb() {
                    leb();
                    byte();
                }
                while at.get() < end {
                    let c = byte();
                    if c == 0xFD {
                        let c = leb() as u32;
                        assert!(USED_SIMD.iter().any(|u| u.1 == c), "{f:?}: 0xfd {c}");
                        met.insert(1000 + c);
                        match c {
                            12 | 13 => at.set(at.get() + 16),
                            27 | 28 => at.set(at.get() + 1),
                            _ => {}
                        }
                    } else {
                        assert!(USED.iter().any(|u| u.1 == c), "{f:?}: {c:#x}");
                        met.insert(c as u32);
                        match c {
                            0x03 | 0x04 | 0x0D | 0x20..=0x22 | 0x41 => {
                                leb();
                            }
                            0x28 => {
                                leb();
                                leb();
                            }
                            _ => {}
                        }
                    }
                }
                assert_eq!(at.get(), end);
                read += 1;
            }
        }
    }
    println!("{read} functions, {} kinds of instruction", met.len());
    assert!(read > 5 && met.len() > 20);
}

#[test]
fn every_function_of_ours_has_help() {
    let ours: Vec<&str> = shader::maths().exports.iter().map(|e| e.0.as_str()).collect();
    for n in &ours {
        assert!(shader::MATHS_HELP.iter().any(|h| h.0 == *n), "{n}");
    }
    assert_eq!(ours.len(), shader::MATHS_HELP.len());
}
