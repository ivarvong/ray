# A Christmas tree on the Moon

The scene of the picture on the front page. [docs/tree.md](../../docs/tree.md) tells what in it is real.

```sh
pip install numpy scipy pillow
python3 scenes/moon-tree/make.py
cargo run --release -p render -- image scenes/moon-tree/moon-tree.json --size 960x540 --samples 32 --out out
```

The last line makes a small picture in about two minutes, with 3 GB of memory. Its tree is darker than
on the front page, since the large one was graded afterwards and has thirty times the samples.

`make.py` fetches 530 MB from NASA, builds everything else from code and writes `moon-tree.json`.
That takes six minutes on 4 cores, and 2 GB of disk. Two of its files, for the mountains and the Earth,
depend in their last digits on the versions of numpy and scipy, and avalanches make much of a last digit:
with others the spurs may fall a little differently.

## What is where

| | |
|---|---|
| `make.py` | the materials, the light, the camera, and all the pieces in one scene |
| `terrain.py` | the mountains: Apollo 17's valley as NASA measured it, then avalanches, ribs, craters and boulders |
| `earth.py` | the Earth: NASA's pictures of September 7, 2017, with sunlight, air, cloud shadows and a glint on the sea worked out |
| `fir.py` | the last touches to the fir: boughs of uneven length, and the lamps deep inside |
| `cable.py` | the cable from the rover to the tree |
| `crates/render/examples/moon_tree` | the fir needle by needle, the astronaut, the rover, and the snow with its craters, stones, ruts and boot prints |
| `crates/shader/shaders` | `snowland.rs`, how snow and rock share a slope; `globe.rs`, the bulbs; `spacesky.rs`, the Sun in a black sky |

The astronaut's suit is cut as flat cloth and settles on the body. The boot prints are those of the
astronaut's own soles, and the ruts those of the rover's treads.

## The large one

The picture had 944 samples a pixel at 3840 by 2160: 28 core hours, on 17 machines. Each takes the whole
picture again and again with luck of its own, and keeps the sum in one file:

```sh
cargo run --release -p render --example relay -- trace scenes/moon-tree/moon-tree.json 1.bin 1 3840x2160 2
```

`1` is the seed: give every machine another. Stop them when you like, then add what there is:

```sh
cargo run --release -p render --example relay -- join scenes/moon-tree/moon-tree.json final.png --raw *.bin
```

What was done to the picture after that is in [docs/tree.md](../../docs/tree.md).

NASA's files are free to use with credit; [NOTICES](../../NOTICES.md) has the sources.
