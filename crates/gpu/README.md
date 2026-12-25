# gpu

The path tracer written as kernels in our own small language (`crates/kernel`), in 32 bits, and the machines that run them: CPU vectors, Wasm, Vulkan and Metal. `trace` is the reference; this is the fast one.

**It has hardly run on real GPUs.** CPU vectors and Wasm run; Vulkan has run only on Mesa's software driver. Metal has run on the virtual GPU of GitHub's Macs, where the test pictures match to the bit, and one check fails: products at the very edge of the smallest number become zero before they are rounded. If you have a GPU, `gpu all --on vulkan` or, on a Mac, `sh crates/gpu/mac.sh` runs everything and writes a report. We would like to see it, above all if it fails.

It needs `clang++` on the path, since CPU kernels are generated as C++ and compiled when they are first used. Wasm also needs `wasm-ld` and `node`.

## Three commands

    cargo test --release -p kernel -p gpu
    target/release/gpu agree SCENE --samples 1024         # same light as trace, block by block?
    target/release/gpu race [SCENE]                       # how many times as fast to the same noise, with ranges

`gpu check` compares every operation and five scenes with the interpreter, bit for bit. `--on` picks the machine: `simd16`, `simd8`, `simd4`, `wasm`, `wasm-exact`, `vulkan`, `metal`, `interpreter`. `gpu help` lists the rest.

## What it can render

| | Yes |
|---|---|
| Shapes | sphere, plane, disk, quad, box, lathe, tube, mesh, obj, and shapes from shader files |
| Materials | every one of the scene format, and shader files, up to 8 a scene |
| Light | lamps of any shape, even or gradient sky, skies from shader files, light paths from lamps |
| Camera | ideal lens, the double gauss with or without color fringes, lenses from shader files; round or bladed iris |
| Time | anything that moves or turns while the shutter is open. Not a size that changes meanwhile |
| Film | samples spread evenly or by noise, light kept where it lands (`film.gather`), the denoiser's guides |

What it cannot render it refuses by name.

## Files

| File | Holds |
|---|---|
| `shade` | what the kernels share, and which scenes need what |
| `shade/{path,light}` | the two kernels: paths from the camera, paths from the lamps |
| `shade/{walk,matter,lamps,lens,sky}` | traversal and shapes, materials, aiming at lamps, camera, sky |
| `shade/glass_lens`, `scene/lens` | the real lens, surface by surface, both ways |
| `shade/lacquer` | metal under a clear coat: a random walk between the two |
| `shade/near`, `near` | light kept where it lands |
| `shade/paint`, `scene/paint` | pictures on surfaces |
| `shade/moving`, `scene/moving` | poses, and what a ray does on its way into and out of what moves |
| `scene`, `scene/matter`, `tree` | a `render` scene as words, moved so the eye is the origin; its search tree |
| `far` | bodies in a frame of their own, for scenes as large as the Moon. Tested alone, not yet in `shade` |
| `picture` | frames, light paths and guides from the film |
| `standin`, `wasm`, `vulkan`, `metal` | the machines, behind `device` |
| `exact`, `agree` | bit-for-bit tests; light and noise against `trace` and Mitsuba 3 |

## Things that move
Everything is laid out as it stands in the middle of the exposure. Each thing that moves has 9 poses against that, one every eighth of the exposure, and is blended between two of them; the camera is the first. Things that move together have a search tree of their own, one leaf of the main tree, whose box holds them all the while. A scene where nothing moves gets a kernel without any of this.

## Where 32 bits run out
Numbers are finest at the eye, so everything goes by the distance to it. A bounced ray starts a hair off the surface, 2 millionths of the distance, and contact shadows are cut off below that. With very long lenses that hair comes near the width of a pixel. `trace` works in 64 bits and has no such limit.

## Wasm rounding
Our bits need a multiply-add that rounds once. Wasm's `relaxed_madd` may round once or twice, as the machine likes, and each instance keeps to one. The module tests itself at start-up (`fused()`), and `wasm_run.mjs` refuses to go on where it rounds twice. The other build, `wasm-exact`, works everywhere and is slower.

## Without a GPU
`apt install mesa-vulkan-drivers` gives a software Vulkan device. `tools/fake_metal.sh` runs the Metal host code against a pretend Mac, in a throwaway Linux machine only.
