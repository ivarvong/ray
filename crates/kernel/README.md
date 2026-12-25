# kernel

A small language for programs that run on GPUs, CPU SIMD and Wasm alike, embedded in Rust, with no dependencies.

```rust
const IN: Input<F> = Input::new("a");
const OUT: Output<F> = Output::new("out");
let p = program("halve", |i| {
    let x = IN.at(i);
    OUT.set(i, pick(x.gt(1.0), || x * 0.5, || math::exp(x)));
});
```

| File | Holds |
|---|---|
| `ir` | programs as plain data: 32-bit words, structured loops and branches, local arrays, functions |
| `build` | writing them in Rust; `bundle!` makes structs of kernel values |
| `check` | accepts or rejects a program from anywhere |
| `interpret` | what a program means; stops where a chip's answer would be unspecified |
| `passes` | fuses multiply and add, drops what nobody reads |
| `math` | sine, cosine, exponential, logarithm, vectors, and pairs of floats for 48-bit work |
| `simd`, `simd.h` | C++ with vector types for 16, 8 or 4 lanes: AVX-512, AVX2, NEON, Wasm |
| `metal`, `spirv` | Metal source text, and Vulkan's SPIR-V words |
| `wgsl` | WGSL, for GPUs in a browser: the browser's way, or by steps it cannot simplify, for the interpreter's bits |

## Rules
- A backend is right when its output equals the interpreter's, bit for bit. Only NaN may differ in its bits.
- We decide where a multiply and add fuse, before any backend. Drivers are told to leave arithmetic alone.
- Results may depend on whether a chip keeps subnormal numbers (below about 1e-38). Metal promises neither and offers no switch, so `gpu` finds out by trying. Run a program under both `Tiny` settings to see whether it cares.
- `+ - * /`, square root and fused multiply-add must round once, to nearest. Metal 4.1 promises correct rounding with safe math but leaves "to nearest" open; `gpu check` settles it per chip.

## Turns
`turns(state, cases)` is a loop in which each item is in one of a few cases, and each case says which comes next. It means a loop of ifs, and that is what GPUs get. SIMD may let items wait: when a program is some setup, turns and an ending, each thread keeps 128 items, queues them by case and runs a case only with full lanes. Cases that share a local array stay together and go by majority. So write a long program as cases and let the compiler batch it.

Some cases may be said again in C++ for a number of lanes (`by_hand`), where one item at a time beats many side by side: with 4 lanes, a ray's way through a tree. The cases stay what the program means, every other machine runs them, and `gpu check` holds the two against each other. A function may be said again the same way, for any number of lanes (`call_by_hand`): where items need very different numbers of turns of a small loop, the lanes do better on one item's turns than on many items.

## Wasm
Same C++, four lanes. Fused multiply-add is Wasm's relaxed instruction where it rounds once, which `fused()` tests at start-up, or 64-bit floats rounded to odd, which is slower.

## Not here yet
Reads past the end of a buffer stop the interpreter but are unchecked on a GPU, so do not run a stranger's kernel on one. No 16-bit types, textures, atomics or threadgroup memory.
