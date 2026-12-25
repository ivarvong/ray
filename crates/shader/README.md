# shader: materials, lamps, patterns, skies, shapes and lenses that anyone can write, as Wasm

Reads a small Wasm file that says what a surface does with light, what light it
gives off, what a sky or a lens is like or where a shape is, refuses all it does not know, and makes our own code from the rest. **Not one byte of the file is
ever run.** To write a shader, read [GUIDE.md](GUIDE.md).

| File | Does |
|---|---|
| `wasm.rs` | reads the file. What is not on its list is refused |
| `door.rs` | all that a shader may ask and answer |
| `params.rs` | parameters, and a material's row of numbers |
| `lower.rs`, `weave.rs` | from Wasm to kernel functions: calls written out, loops on a shared allowance of turns, no trap, clean results |
| `plan.rs` | readies a stage for `run`: works out once what a material's own numbers settle, makes one step of those that often follow each other, and does the same work for four wavelengths side by side |
| `run.rs`, `material.rs` | works a stage out on the CPU, step by step: one place at a time for `trace` (`Runner`), or eight for `stream` (`Eight`). What has not changed since the last question at a place is not done again. No machine code is made |
| `sky.rs` | looks at a sky before the first ray and makes the map that rays are aimed by |
| `sculpt.rs` | finds a shape's surface before the first ray and makes triangles of it: cells that a distance rules out are never looked at, edges stay sharp (dual contouring) |
| `lens.rs` | a lens, and the way back through it for light paths, found from `ray` by Newton's steps and tried out before the first ray |
| `encode.rs` | our own Wasm, four rays at once: no imports, no stores, no calls |
| `material.rs` also | finds out whether a material bunches light like a mirror, by drawing from its sampler, so that both engines follow light from the lamps by way of it |
| `honest.rs` | tries whether the light adds up |
| `maths/` | sine, noise, Fresnel and the like, themselves a shader file |

`gpu` compiles the same functions into its loop (`gpu/src/shade/custom.rs`).
Arithmetic is Wasm's own, each step rounded, so every engine gives the bits that
the file itself would.

## Checked by
- `tests/engines.rs`: interpreter, runner, eight at a time, our Wasm and the original file in node agree on 6,000 questions a stage.
- `tests/fuzz.rs`: random programs mean the same on all of them; broken files are refused or sound. `SHADER_FUZZ=3000` for a long run.
- `tests/greedy.rs`: small files made to be slow or deep get an answer in moments.
- `tests/honest.rs`: twelve wrong materials are found and named, eleven right ones pass.
  So are nine wrong skies and lamps.
- `tests/shapes.rs`: volume, area, sharp edges and no holes; ten wrong shapes are named.
- `tests/lenses.rs`: seven wrong lenses are named, and the light a patch sends to the film is the same counted from either end, through five lenses.
- `render/tests/eights.rs`: pictures by eights are those by one, but for f32's last digits around the shader, for every kind of shader.
- `gpu/tests/shaders.rs`: the same bits on clang, SIMD 4, 8 and 16, Vulkan and Wasm, light paths too.

## Known limits
- Reading constant data across a word's edge, or past the data but inside Wasm's memory, loses the light; in Wasm it would read.
- A sky's light is followed from the camera only, so a sharp sun through glass is found by luck, as with our own skies.
- Lost light on light paths is not counted, only on camera paths.
- At most eight shader files a scene in the `gpu` crate's engine.
- A shape is found again for every scene that is read, and for each `detail`.
- A shape's cells are of one size, so a thin rim needs a fine `detail` all over.
- A lens says how much light gets through, not which colours: a filter is not possible yet.
- What textures and patterns count as a pixel's width is that of an ideal lens of the same focal length.

## Speed
[The guide](GUIDE.md#speed) says what a shader costs in a picture. In `render`, a
step for eight places costs about 4 ns, one for a single place 2 to 3. A stage
that needs more than 4,096 numbers at once goes one place at a time.
