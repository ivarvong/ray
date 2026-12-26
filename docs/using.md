# Using Ray

```sh
target/release/render image scenes/gimbal.json --size 480x270 --out out    # the gem, small
target/release/render explain scenes/first.json --pixel 540,470            # what lit the blue ball, by route, in nits
target/release/render materials                                            # what a scene can use by name
target/release/render check scenes/first.json                              # mistakes, each with its line
target/release/render manual                                               # every type and field of a scene
```

To make something of your own, start from the first scene. It is 40 lines: a camera, a sky, five materials and five objects. Lengths are in meters and z is up. An object can also name a material from the library, such as `"material": "copper"`, which is polished; `{ "metal": { "kind": "copper", "roughness": 0.05 } }` is satin.

```sh
mkdir -p out && cp scenes/first.json out/mine.json
target/release/render image out/mine.json --out out    # out/mine.png, and out/mine.exr with the light before grading
```

![Lava in a cage of flamed titanium, at dusk](lava-core.png)

*`scenes/core.json`: as it is, 960 by 720, 3 minutes on 4 cores. The cage, the titanium, the lava and the sky are four Wasm files of 1.5 to 5 KB.*

## What it does

- **Light by wavelength.** Four wavelengths a path, 360 to 830 nm, from lamp to sensor, and one of them once glass has bent them apart. Glass has its catalogue's dispersion, metals their measured indices. Brightness is in nits, so exposure works like a camera's.
- **Paths from both ends.** Camera paths and lamp paths, each weighed by what the other could have found, so caustics through glass come out. Small lamps seen in curved mirrors are searched for.
- **Cameras.** An ideal lens, or a double Gauss traced glass by glass. Motion blur for anything that moves or turns.
- **Fog, smoke, snow and terrain.** Fog that is even, or takes its thickness from a grid of numbers or a shader. Deep snow by its density and grains. Land from height maps, on a plane or a ball as large as the Moon, with bumps and craters down to millimeters. `render manual` lists them as `fog`, `snow` and `ground`.
- **From light to picture.** Noise removal across frames, grading, PNG, EXR, and clips through `ffmpeg`.
- **Shaders without trust.** A shader is a Wasm file. It is read, checked and turned into operations that `render` works out for eight rays at once; not one byte of it is run. A simple shader costs little more time than a built-in material. `shader check` tells you if it makes light from nothing. See the [guide](../crates/shader/GUIDE.md).
- **Made for programs to use.** Scenes are data, mistakes come back with a path, a line and often a fix, and `explain` answers why a pixel looks as it does.
- **The same picture every time.** Same scene and seed: the same bits, whatever the number of threads. So far that also holds for every Rust version we tried, every width of vectors, and x86-64 against ARM and Apple silicon. A test keeps fingerprints of nine pictures to see that it stays so.

## What is where

| Crate | Holds |
|---|---|
| `spectra` | what all crates share: vectors, wavelengths, random numbers, the traits for shapes, materials and cameras |
| `trace` | the reference: light transport in 64 bits, one path at a time |
| `stream` | the same paths many at a time, with vectors; what `render` uses |
| `look` | glass, metal, coats, lenses, film, noise removal, PNG and EXR |
| `shader` | reads Wasm shaders, checks them and turns them into our own operations. [Guide](../crates/shader/GUIDE.md) |
| `render` | the scene format, and the `render` and `shader` commands |
| `proof` | the known answers. [What each check is](../crates/proof/README.md) |
| `kernel`, `gpu` | experimental: a small language for GPUs, CPU vectors and Wasm, and the path tracer written in it. Needs `clang++` |
| `scope` | OpenTelemetry traces and profiles, for `render --profile` |
| `maths` | sine, logarithm and the like, the same bits on every machine |

`trace` works without the rest: see `crates/trace/examples/first.rs`. Materials are [files too](../crates/render/materials/README.md).

## Help wanted

- **On a Mac:** `sh crates/gpu/mac.sh` tries the experimental engine on its GPU (needs Xcode's command line tools). It writes `out/gpu/report.txt`. Please open an issue with that report, pass or fail.
- **With a GPU on Linux:** `cargo run --release -p gpu -- all --on vulkan`.

## The other Ray

This is not the Ray that runs Python across many machines. This one is on GitHub only, not on crates.io, npm or PyPI, and its commands are called `render` and `shader`, so both can live on one machine.
