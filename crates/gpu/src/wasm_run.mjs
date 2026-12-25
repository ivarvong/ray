// node run.mjs DIR BUFFERS ITEMS SPARE: runs kernel.wasm on N.words, writes them back, prints seconds.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
const [dir, count, items, spare] = [process.argv[2], ...process.argv.slice(3).map(Number)];
const files = Array.from({ length: count }, (_, i) => readFileSync(`${dir}/${i}.words`));
const module = new WebAssembly.Module(readFileSync(`${dir}/kernel.wasm`));
const memory = new WebAssembly.Memory({ initial: 64, maximum: 65536 });
// Shaders in a module of their own: its memory gets their numbers, and a
// small one of ours for each function hands values across.
const outside = {};
if (existsSync(`${dir}/outside`)) {
  const [knobs, ...names] = readFileSync(`${dir}/outside`, 'utf8').split(' ');
  const shader = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(`${dir}/shader.wasm`))).exports;
  new Uint8Array(shader.memory.buffer).set(files[Number(knobs)]);
  for (const name of names) outside[name] = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(`${dir}/${name}.glue`)), { shader, engine: { memory } }).exports.one;
}
const { exports } = new WebAssembly.Instance(module, { env: { memory }, outside });
if (!exports.fused() && !existsSync(`${dir}/inexact`)) throw new Error('this machine rounds multiply-add twice; use the module built without it');
let end = exports.__heap_base.value;
const place = (bytes) => { const at = (end + 63) & ~63; end = at + bytes; return at; };
const table = place(4 * count + 8), at = files.map((f) => place(f.length + spare));
memory.grow(Math.max(0, Math.ceil(end / 65536) + 1 - memory.buffer.byteLength / 65536));
const bytes = new Uint8Array(memory.buffer), words = new Uint32Array(memory.buffer);
files.forEach((f, i) => { bytes.set(f, at[i]); words[table / 4 + i] = at[i]; });
const next = table + 4 * count;
// In short calls: a call that is under way stays in the code it began in, and
// node's first code for a module, which it makes at once, is half as fast as
// what it has after a tenth of a second. Each call finishes its own items.
const go = (most) => { let slice = 64; for (let from = 0; from < most;) { const to = Math.min(from + slice, most), s = performance.now(); words[next / 4] = from; exports.run(table, next, to); from = to; if (performance.now() - s < 10) slice *= 2; } };
// Outputs are written over with the same words.
if (process.env.KERNEL_WARM) { go(Math.min(items, 2048)); await new Promise((r) => setTimeout(r, 1500)); }
const start = performance.now();
go(items);
console.log((performance.now() - start) / 1000);
files.forEach((f, i) => writeFileSync(`${dir}/${i}.words`, bytes.subarray(at[i], at[i] + f.length)));
