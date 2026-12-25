//! Small files that ask for much work, one for each way we could think of. Each
//! has to be answered, either way, in moments and without running out of stack.

use shader::Shader;

fn leb(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            return out.push(b);
        }
        out.push(b | 0x80);
    }
}
fn section(id: u8, items: Vec<Vec<u8>>, out: &mut Vec<u8>) {
    let mut b = vec![];
    leb(items.len() as u32, &mut b);
    items.into_iter().for_each(|i| b.extend(i));
    out.push(id);
    leb(b.len() as u32, out);
    out.extend(b);
}
fn n(v: u32) -> Vec<u8> {
    let mut o = vec![];
    leb(v, &mut o);
    o
}
/// A file whose functions have these results and locals; the first is `eval`.
/// It may import `in_z` as function 0.
fn file(functions: &[(usize, u32, Vec<u8>)]) -> Vec<u8> {
    file_of("eval", "in_z", functions)
}
fn file_of(stage: &str, asks: &str, functions: &[(usize, u32, Vec<u8>)]) -> Vec<u8> {
    let mut o = b"\0asm\x01\0\0\0".to_vec();
    let mut types = vec![vec![0x60, 0, 1, 0x7D]];
    types.extend(functions.iter().map(|f| [vec![0x60, 0, f.0 as u8], vec![0x7F; f.0]].concat()));
    section(1, types, &mut o);
    section(
        2,
        vec![[&[6u8][..], b"render", &[asks.len() as u8], asks.as_bytes(), &[0, 0]].concat()],
        &mut o,
    );
    section(3, (0..functions.len()).map(|i| n(i as u32 + 1)).collect(), &mut o);
    section(7, vec![[&[stage.len() as u8][..], stage.as_bytes(), &[0, 1]].concat()], &mut o);
    section(
        10,
        functions
            .iter()
            .map(|(_, locals, code)| {
                let mut b = vec![1];
                leb(*locals, &mut b);
                b.push(0x7F);
                b.extend(code);
                b.push(0x0B);
                [n(b.len() as u32), b].concat()
            })
            .collect(),
        &mut o,
    );
    o
}
fn call(f: u32) -> Vec<u8> {
    [vec![0x10], n(f)].concat()
}
/// Something true or false that nobody can know ahead.
const UNSURE: [u8; 8] = [0x10, 0, 0x43, 0, 0, 0, 0x3F, 0x5D];

#[test]
fn nothing_small_is_slow_or_deep() {
    // Half of what small Wasm hosts have.
    let stack = if cfg!(debug_assertions) { 16 << 20 } else { 512 << 10 };
    std::thread::Builder::new().stack_size(stack).spawn(all).unwrap().join().unwrap();
}

fn all() {
    let br = |d: u8| [&UNSURE[..], &[0x0D, d]].concat();
    let nest = |depth: usize, open: &[u8], inside: Vec<u8>| {
        [open.repeat(depth), inside, vec![0x0B; depth]].concat()
    };
    let chain =
        |k: u32, locals: u32, body: &dyn Fn(u32) -> Vec<u8>| -> Vec<(usize, u32, Vec<u8>)> {
            (0..k).map(|i| (0, locals, body(i))).collect()
        };
    let last = 120;
    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "calls that double",
            file(&chain(20, 0, &|i| if i < 19 { call(i + 2).repeat(8) } else { vec![] })),
        ),
        (
            "calls that bring many locals",
            file(&chain(20, 500, &|i| if i < 19 { call(i + 2).repeat(8) } else { vec![] })),
        ),
        ("early ways out that are never taken", file(&[(0, 0, [0x41, 0, 0x0D, 0].repeat(4000))])),
        (
            "the same, through calls",
            file(&chain(8, 0, &|i| {
                if i < 7 {
                    call(i + 2).repeat(6)
                } else {
                    [0x41, 0, 0x0D, 0].repeat(1000)
                }
            })),
        ),
        ("early ways out that may be taken", file(&[(0, 500, br(0).repeat(3000))])),
        (
            "branches with much in hand",
            file(&chain(last, 500, &|i| {
                if i + 1 < last {
                    call(i + 2)
                } else {
                    [&UNSURE[..], &[0x04, 0x40, 0x01, 0x05, 0x0B]].concat().repeat(2500)
                }
            })),
        ),
        (
            "loops with much in hand",
            file(&chain(last, 500, &|i| {
                if i + 1 < last {
                    call(i + 2)
                } else {
                    [&[0x03, 0x40][..], &br(0), &[0x0B]].concat().repeat(3000)
                }
            })),
        ),
        ("loops inside one another", file(&[(0, 0, nest(45, &[0x03, 0x40], br(0)))])),
        (
            "loops inside one another, through calls",
            file(&chain(last, 0, &|i| {
                nest(45, &[0x03, 0x40], if i + 1 < last { call(i + 2) } else { vec![] })
            })),
        ),
        (
            "blocks inside one another, through calls",
            file(&chain(last, 0, &|i| {
                nest(45, &[0x02, 0x40], if i + 1 < last { call(i + 2) } else { vec![] })
            })),
        ),
        (
            "loops over long bodies",
            file(&[(0, 0, [&[0x03, 0x40][..], &br(0), &[0x0B]].concat().repeat(1000))]),
        ),
        (
            "loops that call long functions",
            file(&[
                (
                    0,
                    0,
                    [&[0x03, 0x40][..], &UNSURE, &[0x04, 0x40, 0x10, 2, 0x0B], &br(0), &[0x0B]]
                        .concat()
                        .repeat(400),
                ),
                (0, 4, [0x41, 1, 0x21, 0].repeat(4000)),
            ]),
        ),
        (
            "wide tables of jumps",
            file(&chain(6, 0, &|i| {
                if i < 5 {
                    call(i + 2).repeat(8)
                } else {
                    [vec![0x02, 0x40, 0x41, 3, 0x0E], n(255), vec![0; 256], vec![0x0B]]
                        .concat()
                        .repeat(30)
                }
            })),
        ),
        (
            "functions that leave many values",
            file(&[
                (
                    0,
                    0,
                    [
                        call(2).repeat(500),
                        [&UNSURE[..], &[0x04, 0x40, 0x0B]].concat().repeat(2000),
                        vec![0x0F],
                    ]
                    .concat(),
                ),
                (32, 0, [0x41, 1].repeat(32)),
            ]),
        ),
        (
            "counted loops inside one another",
            file(&[(
                0,
                4,
                (0..4u8).fold(vec![0x01], |inner, k| {
                    [
                        vec![0x41, 0, 0x21, k, 0x03, 0x40],
                        inner,
                        vec![0x20, k, 0x41, 1, 0x6A, 0x22, k, 0x41, 60, 0x49, 0x0D, 0, 0x0B],
                    ]
                    .concat()
                }),
            )]),
        ),
        ("a long sum", file(&[(0, 1, [0x20, 0, 0x41, 1, 0x6A, 0x21, 0].repeat(4000))])),
        (
            "many bits turned round",
            file(&[(0, 1, [&UNSURE[..], &[0x67, 0x1A]].concat().repeat(2500))]),
        ),
    ];
    let mut slow = vec![];
    for (name, f) in cases {
        assert!(f.len() <= 64 << 10, "{name}: {}", f.len());
        let t = std::time::Instant::now();
        let r = Shader::read(&f);
        let read = t.elapsed().as_secs_f64();
        let said = match &r {
            Ok(s) => {
                let t = std::time::Instant::now();
                let w = s.wasm(1000).len();
                format!("read; {w} bytes of ours in {:.0} ms", t.elapsed().as_secs_f64() * 1e3)
            }
            Err(e) => e.to_string(),
        };
        println!(
            "{name}: {} bytes, {:.0} ms: {}",
            f.len(),
            read * 1e3,
            said.chars().take(130).collect::<String>()
        );
        if read > if cfg!(debug_assertions) { 10.0 } else { 0.5 } {
            slow.push(name);
        }
    }
    assert!(slow.is_empty(), "slow: {slow:?}");
}

/// A loop as dear as they come, that takes every turn it may.
#[test]
fn trying_out_the_light_ends_in_time() {
    let body = [
        &[0x03, 0x40][..],
        &[&UNSURE[..], &[0x04, 0x40, 0x10, 0, 0x91, 0x1A, 0x0B]].concat().repeat(300),
        &[0x0C, 0, 0x0B],
    ]
    .concat();
    let s = Shader::read(&file(&[(0, 0, body)])).unwrap();
    let t = std::time::Instant::now();
    let f = shader::honest::check(&s, &s.row(&[]).unwrap());
    println!(
        "{:.0} ms, {} operations at most a ray: {:?}",
        t.elapsed().as_secs_f64() * 1e3,
        s.price(),
        f.faults
    );
    assert!(
        !f.faults.is_empty()
            && t.elapsed().as_secs_f64() < if cfg!(debug_assertions) { 60.0 } else { 3.0 }
    );
}

/// The same for light, and for the map of a sky: one whose loop never ends, one
/// that always takes `turns`, and one that is dear without any.
#[test]
fn trying_out_a_sky_ends_in_time() {
    let some = |ask: u8| {
        [&[0x10, 0, 0x43, 0, 0, 0, 0x3F, 0x5D][..], &[0x04, 0x40, 0x10, ask, 0x91, 0x1A, 0x0B]]
            .concat()
    };
    let endless = [&[0x03, 0x40][..], &some(0).repeat(300), &[0x0C, 0, 0x0B]].concat();
    let counted = |turns: u32| {
        [
            &[0x03, 0x40][..],
            &some(0).repeat(300),
            &[0x20, 0, 0x41, 1, 0x6A, 0x22, 0, 0x41],
            &n(turns | 0x40)[..],
            &[0x48, 0x0D, 0, 0x0B],
        ]
        .concat()
    };
    let long = some(0).repeat(1500);
    for (stage, asks) in [("sky", "way_z"), ("glow", "out_z")] {
        for (name, body) in
            [("endless", endless.clone()), ("counted", counted(3000)), ("long", long.clone())]
        {
            let s = match Shader::read(&file_of(stage, asks, &[(0, 1, body)])) {
                Ok(s) => s,
                Err(e) => panic!("{stage} {name}: {e}"),
            };
            let row = s.row(&[]).unwrap();
            let t = std::time::Instant::now();
            let f = shader::honest::check(&s, &row);
            let tried = t.elapsed().as_secs_f64();
            // Even if nobody tried it first.
            let ready = shader::material::Ready::new(std::sync::Arc::new(s.clone()), row).unwrap();
            if stage == "sky" {
                shader::sky::Sky::new(ready, 0.0).unwrap();
            }
            let took = t.elapsed().as_secs_f64();
            println!("{stage}, {name}: {:.0} ms, then {:.0} ms for a map, {} operations at most a ray: {:?}", tried * 1e3, (took - tried) * 1e3, s.price(), f.faults);
            assert!(
                (name != "endless") == f.faults.is_empty()
                    && took < if cfg!(debug_assertions) { 90.0 } else { 3.0 },
                "{stage} {name}"
            );
        }
    }
}
