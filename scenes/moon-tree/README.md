# A Christmas tree on the Moon, with a ring

An earlier picture than the one on the front page, whose scene comes with Ray's next version.

A lit fir in deep powder on the floor of a canyon. An astronaut looks up at it. Behind them
stands a ring a thousand times as tall as the tree, a machine that throws cargo off the Moon,
with the Earth inside it.

```sh
cargo run --release -p render --example moon_tree
cargo run --release -p render -- image scenes/moon-tree/moon-tree.json --size 960x540 --samples 32 --out out
```

The first line writes the scene: `moon-tree.json`, its meshes (about 3 GB, not in the
repository) and two shaders. It takes a minute or two. The second makes a small picture, in
less than ten minutes on 4 cores with 16 GB of memory.

## The large one

The large picture was 2560x1440 with 240 samples a pixel. That is about 13
core hours, so ten machines shared it. Each takes the whole picture again and again with
luck of its own and keeps the sum in one file of 30 MB:

```sh
cargo run --release -p render --example relay -- trace scenes/moon-tree/moon-tree.json 1.bin 1 2560x1440 2
```

`1` is the seed: give every machine another. Stop them when you like, then add what there is:

```sh
cargo run --release -p render --example relay -- join scenes/moon-tree/moon-tree.json final.png --grain 0.4 --guides 1.guides *.bin
python3 scenes/moon-tree/grade.py final.png graded.png
```

`grade.py` is the last step of the large picture. It treats every pixel by its own color
and place alone: more contrast, gold a little more golden, blue a little cleaner, the wall on the
right and the corners darker.

## What is where

All of it in `crates/render/examples/moon_tree`:

| | |
|---|---|
| `tree.rs` | the fir: every needle, its bark, the snow on it grain by grain, lamps, wires, blown glass and the star |
| `snow.rs` | the powder: swells, lobes on lobes down to tufts, and near by 32,000 patches of loose grains |
| `ring.rs` | the ring: its body, seams, rails and masts, a thousand lit windows, the snow heaped on it |
| `astronaut.rs` | the astronaut, one smooth shape worked out from a formula, and the boot prints |
| `canyon.rs` | the walls, the peaks, the floor, the camera and the light |
| `kit.rs` | meshes and noise that the others share |

The shaders are `moonland.rs`, how snow and rock share a surface, and `moonsky.rs`, the Sun,
the Earth and the light of the stars, both in `crates/shader/shaders`. `relay.rs`, beside the
scene's folder, makes one picture on many machines.

No model, picture or texture comes from elsewhere. The Earth's land, sea and clouds are noise
too: its continents are not the real ones.

## What is not as in life

- **Light.** No film could hold sunlit snow and Christmas lamps at once. The Sun has about a
  tenth of its brightness. Earthlight and starlight are far too strong, so that snow in the
  shade shows. The Earth itself is shown darker again.
- **The Earth** is drawn 2.2 times as wide as it looks from the Moon.
- **Size.** The tree is 1.4 m tall and the astronaut 42 cm, so beside the figure the tree looks more
  than 6 m tall.
- **Shade.** Mountains out of the picture keep the Sun off the tree, and gaps in them let it in
  where it lies on the snow.
- **Snow.** There is no snow like this on the Moon.
- **Glow.** The glow round the lamps is added after tracing: `glare` in the camera, the share
  of light that a lens scatters.
