//! Runs Wasm in node.
#![allow(dead_code)]

use shader::{door::Stage, Shader, MATHS};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

const RUNNER: &str = r#"
import { readFileSync, writeFileSync } from 'node:fs';
const dir = process.argv[2], job = JSON.parse(readFileSync(`${dir}/job.json`));
const words = (n) => { const b = readFileSync(`${dir}/${n}`); return new Uint32Array(b.buffer, b.byteOffset, b.length / 4); };
const asks = words('asks'), knobs = words('knobs'), file = readFileSync(`${dir}/shader.wasm`);
const { width, outs, kind, name, takes, gives, params } = job;
const n = asks.length / width, out = new Uint32Array(n * outs);
if (kind === 'ours') {
  // A second module, which only this test has, moves vectors between memory and the shader.
  const s = new WebAssembly.Instance(new WebAssembly.Module(file)).exports;
  new Uint32Array(s.memory.buffer).set(knobs);
  const memory = new WebAssembly.Memory({ initial: Math.ceil((n + 4) * (width + outs) * 4 / 65536) + 1 });
  const g = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(`${dir}/glue.wasm`)), { shader: { [name]: s[name] }, engine: { memory } }).exports;
  const m = new Uint32Array(memory.buffer), lanes = 4, at = (n + 4) * width;
  for (let i = 0; i < n; i++) for (let k = 0; k < width; k++) m[(i - i % 4) * width + k * 4 + i % 4] = asks[i * width + k];
  const t = performance.now();
  g.all(0, at * 4, Math.ceil(n / 4));
  if (process.env.TIMES) console.error(name, ((performance.now() - t) / n * 1e6).toFixed(1), 'ns a ray');
  for (let i = 0; i < n; i++) for (let k = 0; k < outs; k++) out[i * outs + k] = m[at + (i - i % 4) * outs + k * 4 + i % 4];
} else {
  const maths = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(`${dir}/maths.wasm`))).exports;
  const f = new Float32Array(1), u = new Uint32Array(f.buffer), float = (w) => { u[0] = w; return f[0]; }, bits = (v) => { f[0] = v; return u[0]; };
  let row, res;
  const look = (at, n, x) => { x = Math.fround(x); x = x > 0 ? x : 0; x = x < n - 1 ? x : n - 1; const i = Math.min(Math.trunc(x), n - 2), t = Math.fround(x - i), a = float(knobs[at + i]), b = float(knobs[at + i + 1]); return Math.fround(a + Math.fround(Math.fround(b - a) * t)); };
  const input = (k) => float(asks[row * width + takes[k]]);
  const own = {
    param: (i) => float(knobs[params[i]]),
    curve: (i, k) => look(params[i], 471, Math.fround(input(`nm${k}`) - 360)),
    table: (i, x) => look(params[i], 64, Math.fround(x * 63)),
    nm: (k) => input(`nm${k}`), kept: (k) => input(`kept${k}`), random: (k) => input(`random${k}`),
  };
  for (const k of ['place_x', 'place_y', 'place_z', 'normal_x', 'normal_y', 'normal_z', 'u', 'v', 'width', 'out_x', 'out_y', 'out_z', 'in_x', 'in_y', 'in_z', 'way_x', 'way_y', 'way_z', 'which', 'film_x', 'film_y', 'film_width', 'film_height', 'focal', 'aperture', 'focus', 'time']) own[k] = () => input(k);
  const put = (k, v) => { out[res + gives[k]] = bits(v); };
  for (const k of ['keep', 'value', 'color', 'shine']) own[k] = (i, v) => put(`${k}${i}`, v);
  own.density = (v) => put('density', v); own.number = (v) => put('number', v); own.radius = (v) => put('radius', v);
  own.tilt = (x, y, z) => { put('tilt0', x); put('tilt1', y); put('tilt2', z); };
  own.weight = (v) => put('weight', v); own.away = (v) => put('away', v);
  own.from = (x, y, z) => { put('from0', x); put('from1', y); put('from2', z); };
  own.go = (x, y, z) => { put('go0', x); put('go1', y); put('go2', z); };
  const s = new WebAssembly.Instance(new WebAssembly.Module(file), { render: { ...maths, ...own } }).exports;
  for (row = 0; row < n; row++) {
    res = row * outs;
    if ('tilt0' in gives) { put('tilt0', input('normal_x')); put('tilt1', input('normal_y')); put('tilt2', input('normal_z')); }
    if ('weight' in gives) put('weight', 1);
    let ok = true;
    try { s[name](); } catch (e) { if (!(e instanceof WebAssembly.RuntimeError)) throw e; ok = false; out.fill(0, res, res + outs); }
    if ('good' in gives) out[res + gives.good] = ok ? 1 : 0;
    // `go` and `tilt` are made one long.
    for (const k of ['go', 'tilt']) if (`${k}0` in gives) {
      const v = [0, 1, 2].map((j) => float(out[res + gives[k + j]]));
      const s2 = Math.fround(Math.fround(Math.fround(v[0] * v[0]) + Math.fround(v[1] * v[1])) + Math.fround(v[2] * v[2])), l = Math.fround(1 / Math.fround(Math.sqrt(s2)));
      const fine = ok && s2 > Math.fround(1e-20) && s2 < Math.fround(1e20);
      v.forEach((c, j) => put(k + j, fine ? Math.fround(c * l) : k === 'go' ? 0 : input(['normal_x', 'normal_y', 'normal_z'][j])));
    }
  }
}
writeFileSync(`${dir}/out`, out);
"#;

fn run(
    kind: &str,
    file: &[u8],
    glue: Option<Vec<u8>>,
    s: &Shader,
    stage: Stage,
    row: &[u32],
    asks: &[u32],
) -> Vec<u32> {
    static RUNS: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "shader-{}-{}",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let bytes = |w: &[u32]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    let f = s.stage(stage).unwrap();
    use shader::door::{Give::*, In::*};
    let axis = |k: u8| ["x", "y", "z"][k as usize];
    let takes: Vec<String> = stage
        .takes()
        .iter()
        .enumerate()
        .map(|(i, t)| {
            format!(
                "\"{}\":{i}",
                match t {
                    Base => "base".into(),
                    Place(k) => format!("place_{}", axis(*k)),
                    Normal(k) => format!("normal_{}", axis(*k)),
                    Uv(k) => ["u", "v"][*k as usize].into(),
                    Width => "width".into(),
                    Time => "time".into(),
                    Nm(k) => format!("nm{k}"),
                    Kept(k) => format!("kept{k}"),
                    Out(k) => format!("out_{}", axis(*k)),
                    Into(k) => format!("in_{}", axis(*k)),
                    Random(k) => format!("random{k}"),
                    Way(k) => format!("way_{}", axis(*k)),
                    Which => "which".into(),
                    Film(k) =>
                        ["film_x", "film_y", "film_width", "film_height"][*k as usize].into(),
                    Asked(k) => ["focal", "aperture", "focus"][*k as usize].into(),
                }
            )
        })
        .collect();
    let mut gives: Vec<String> = stage
        .gives()
        .iter()
        .enumerate()
        .map(|(i, t)| {
            format!(
                "\"{}\":{i}",
                match t {
                    Keep(k) => format!("keep{k}"),
                    Tilt(k) => format!("tilt{k}"),
                    Value(k) => format!("value{k}"),
                    Density => "density".into(),
                    Go(k) => format!("go{k}"),
                    Color(k) => format!("color{k}"),
                    Number => "number".into(),
                    Shine(k) => format!("shine{k}"),
                    Radius => "radius".into(),
                    Away => "away".into(),
                    From(k) => format!("from{k}"),
                    Weight => "weight".into(),
                }
            )
        })
        .collect();
    gives.push(format!("\"good\":{}", gives.len() + 1));
    let name = if kind == "ours" { f.name.clone() } else { stage.name().to_string() };
    let job = format!("{{\"width\":{},\"outs\":{},\"kind\":\"{kind}\",\"name\":\"{name}\",\"takes\":{{{}}},\"gives\":{{{}}},\"params\":{:?}}}", f.params.len(), f.body.yields.len(), takes.join(","), gives.join(","), s.layout.at);
    for (n, b) in [
        ("job.json", job.into_bytes()),
        ("asks", bytes(asks)),
        ("knobs", bytes(row)),
        ("shader.wasm", file.to_vec()),
        ("maths.wasm", MATHS.to_vec()),
        ("run.mjs", RUNNER.into()),
        ("glue.wasm", glue.unwrap_or_default()),
    ] {
        std::fs::write(dir.join(n), b).unwrap();
    }
    let o = Command::new("node").arg(dir.join("run.mjs")).arg(&dir).output().unwrap();
    assert!(
        o.status.success(),
        "node: {}\nfiles are in {dir:?}",
        String::from_utf8_lossy(&o.stderr)
    );
    eprint!("{}", String::from_utf8_lossy(&o.stderr));
    let mut out: Vec<u32> = std::fs::read(dir.join("out"))
        .unwrap()
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    // Our Wasm says true as all ones.
    if kind == "ours" {
        let m = f.body.yields.len();
        out.iter_mut().skip(m - 1).step_by(m).for_each(|v| *v &= 1);
    }
    std::fs::remove_dir_all(&dir).unwrap();
    out
}

/// Without node a test is skipped and says so; a build server (`CI` is set) has to have it.
pub fn here() -> bool {
    let here = Command::new("node").arg("--version").output().is_ok_and(|o| o.status.success());
    assert!(here || std::env::var_os("CI").is_none(), "node is not here");
    if !here {
        eprintln!("skipped: this test needs node");
    }
    here
}

/// The Wasm we write, four rays at once.
pub fn ours(s: &Shader, stage: Stage, row: &[u32], asks: &[u32]) -> Vec<u32> {
    let f = s.stage(stage).unwrap();
    run("ours", &s.wasm(row.len() as u32), Some(shader::encode::over(f)), s, stage, row, asks)
}
/// The file as it came, unread by us, one ray at a time.
pub fn theirs(file: &[u8], s: &Shader, stage: Stage, row: &[u32], asks: &[u32]) -> Vec<u32> {
    run("theirs", file, None, s, stage, row, asks)
}

/// Half of the arguments of each eight places are those of the eight before:
/// what a runner need not do again it must not get wrong.
#[allow(dead_code)]
pub fn repeat(asks: &mut [u32], w: usize) {
    for i in 8 * w..asks.len() {
        let (group, arg) = (i / w / 8, i % w);
        if (group * 31 + arg * 17 + (group ^ arg) / 3) % 2 == 1 {
            asks[i] = asks[i - 8 * w];
        }
    }
}
/// The item that some way of running a stage natively gets wrong, if any: for
/// any row, for this one, and for eight places at a time.
#[allow(dead_code)]
pub fn wrong(
    s: &Shader,
    stage: Stage,
    row: &[u32],
    asks: &[u32],
    want: &[u32],
    same: fn(u32, u32) -> bool,
) -> Option<String> {
    use shader::run::{Desk, Eight, Row, Runner, Scratch, LANES};
    let f = s.stage(stage).unwrap();
    let (w, m) = (f.params.len(), f.body.yields.len());
    let n = asks.len() / w;
    let (mut scratch, mut got) = (Scratch::default(), vec![0; m]);
    for (name, r) in [
        ("any row", Runner::new(f, stage, s.turns, None)),
        ("one row", Runner::of(f, stage, s.turns, None, Some(row))),
    ] {
        for i in (0..LANES).flat_map(|k| (k..n).step_by(LANES)) {
            r.run(row, &asks[i * w..][..w], &mut scratch, &mut got);
            if !got.iter().zip(&want[i * m..]).all(|(a, b)| same(*a, *b)) {
                return Some(format!("{name}, item {i}: {got:x?}, not {:x?}", &want[i * m..][..m]));
            }
        }
    }
    let Some(e) = Eight::of(f, stage, s.turns, row) else {
        println!("{stage:?} is too long for eight at a time");
        return None;
    };
    let (mut desk, mut out) = (Desk::default(), vec![Row::default(); m]);
    for g in 0..n / LANES {
        let args: Vec<Row> =
            (1..w).map(|a| Row(std::array::from_fn(|k| asks[(g * LANES + k) * w + a]))).collect();
        e.run(row, &args, &mut desk, &mut out);
        for k in 0..LANES {
            for (j, o) in out.iter().enumerate() {
                let v = want[(g * LANES + k) * m + j];
                if !same(o.0[k], v) {
                    return Some(format!(
                        "eight at a time, item {}, result {j}: {:x}, not {v:x}",
                        g * LANES + k,
                        o.0[k]
                    ));
                }
            }
        }
    }
    None
}
