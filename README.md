# Ray

![A lit Christmas tree, an astronaut and a rover on the snowy Moon, with a half Earth in a black sky](docs/moon-tree.jpg)

*Rendered by Ray, then graded. The mountains and the Earth use NASA data; the Earth is about three times its real size in the sky. [More](docs/tree.md), and [the scene](scenes/moon-tree/README.md)*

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
- Renders fog, smoke, deep snow, and terrain of any size from height maps.
- Takes scenes as JSON and says what is wrong with them, by line.
- Takes your own materials, lamps, skies, shapes and lenses, [written as Wasm](crates/shader/GUIDE.md).
- Makes the same picture to the last bit every time, on any number of threads.
- Comes with [872 checks](docs/checks.md) against known answers and Mitsuba 3.

**What it doesn't**

- It runs on the CPU, not on the GPU. It is tested on Linux, on x86-64 and ARM, and on Macs with Apple silicon.
- No skin or hair, and no import from Blender.
- Noise removal darkens some pictures, the gem by about 1.5% at 64 samples. `--raw` leaves it out.
- The scene format will change before a first numbered release. [All the limits](docs/limits.md).

The code was written with Claude, directed by Ivar Vong, in December 2026. [How to use it, and what is where](docs/using.md).

MIT, see [LICENSE](LICENSE) and [NOTICES.md](NOTICES.md).
