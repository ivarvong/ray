# Ray

![A lit Christmas tree and an astronaut in deep snow on the Moon, with the Earth behind a giant ring of machinery](docs/christmas-tree.jpg)

*Rendered by Ray from code alone: 240 samples a pixel, about 13 core hours, then graded. Light and Earth are not to scale. [More](docs/tree.md)*

Ray is a raytracer written from scratch in Rust. It simulates light to turn code into photorealistic pictures.

```sh
git clone https://github.com/ivarvong/ray && cd ray
cargo build --release
target/release/render image scenes/first.json --out out
```

That needs Rust 1.86 or newer and nothing else. On 4 cores the build takes about a minute, and 15 seconds later your first picture is in `out/first.png`.

![A cut flint gem in three turning metal rings](docs/gem.png)

**What it does**

- Follows light from bounce to bounce, as a spectral path tracer: by wavelength, so glass splits it into colors by itself.
- Takes scenes as JSON and says what is wrong with them, by line.
- Takes your own materials, lamps, skies, shapes and lenses, [written as Wasm](crates/shader/GUIDE.md).
- Makes the same picture to the last bit every time, on any number of threads.
- Comes with [872 checks](docs/checks.md) against known answers and Mitsuba 3.

**What it doesn't**

- It runs on the CPU, not on the GPU. It is tested on Linux on x86-64; on an Apple silicon Mac it builds, and nobody has run it there yet.
- No fog, skin or hair, and no import from Blender.
- Noise removal darkens some pictures, the gem by about 1.4% at 64 samples. `--raw` leaves it out.
- The scene format will change before a first numbered release. [All the limits](docs/limits.md).

The code was written with Claude, directed by Ivar Vong, in December 2026. [How to use it, and what is where](docs/using.md).

MIT, see [LICENSE](LICENSE) and [NOTICES.md](NOTICES.md).
