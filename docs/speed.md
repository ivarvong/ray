# How fast Ray is

`render` follows about 10 to 12 million rays a second in `first.json` on 4 cores of a 2.1 GHz cloud Xeon with AVX-512, and 6 to 8 million in the gem.

The experimental 32-bit engine in `gpu`, on the same cores, reaches the same noise 2.3 to 2.9 times as fast in `first.json` and 2.0 to 2.2 times in the gem, with vectors of 16. With vectors of 8, which is what AVX2 has, that is 1.9 to 2.4 and 1.6. The ranges span two days on a machine shared with others. `render` does not use that engine yet. `cargo run --release -p gpu -- race` measures it on your machine.
