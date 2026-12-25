# How to write a shader

A shader is a small Wasm file that says what a surface does with light, or gives
off light itself: a lamp, or a whole sky. It can also be a shape, or the lens. We check it and turn it into our own
operations; not one byte of the file is run. `render` works those out for eight
rays at once (see "Speed" below); the experimental `gpu` crate compiles them into its loop.
Write it in anything that makes plain Wasm; Rust and WAT are shown here.

There are six kinds:

| | Exports | Use it for |
|---|---|---|
| **Material** | `eval`, and usually `sample` and `surface` | light of your own: metal, velvet, film, dust |
| **Lamp** | `glow`; with `eval` beside it, a surface that glows | screens, embers, neon, lava |
| **Sky** | `sky`, and `aim` if there is a sun in it | light from outside the scene |
| **Pattern** | `color` | a colour inside one of our materials: wood, rust, print |
| **Shape** | `distance` and `reach` | anything you can say how far away it is: mazes, fractals, blends |
| **Lens** | `ray` | fisheyes, old glass, tilted focus, views no lens gives |

A stage takes nothing and returns nothing. It asks and answers through functions
it imports from `render`; `shader functions` lists them all.

## The smallest material
A colour that goes everywhere evenly, 195 bytes:
```wat
(module
  (import "render" "in_z" (func $in_z (result f32)))
  (import "render" "curve" (func $curve (param i32 i32) (result f32)))
  (import "render" "value" (func $value (param i32 f32)))
  (func (export "eval") (local $k i32)
    (loop $next
      (call $value (local.get $k)
        (f32.mul (call $curve (i32.const 0) (local.get $k))
                 (f32.mul (call $in_z) (f32.const 0.31830987))))
      (br_if $next (i32.lt_u
        (local.tee $k (i32.add (local.get $k) (i32.const 1)))
        (i32.const 4)))))
  (@custom "render.params" "colour curve 0.5   share of light it sends back"))
```
```
wat2wasm --enable-annotations matte.wat -o matte.wasm
shader check matte.wasm
shader preview matte.wasm matte.png --with 'colour={ "rgb": [0.8, 0.2, 0.1] }'
```
`wat2wasm` comes with [WABT](https://github.com/WebAssembly/wabt). `shader` is
`target/release/shader`, built along with `render`. In a scene:
```json
"materials": { "wall": { "shader": { "file": "matte.wasm", "with": { "colour": 0.7 } } } }
```

## In Rust
Put `shaders/render.rs` beside your file. It holds the imports, a vector, and
GGX, the usual model of a rough surface. A rough mirror, whole:
```rust
include!("render.rs");

params! { "\
roughness number 0.2 from 0.02 to 1   0.05 is satin, 0.3 is dull
colour curve 0.9
" }

#[no_mangle]
pub extern "C" fn eval() {
    let (o, i, a) = (out(), into(), param(0));
    let h = (o + i).unit();
    let (lo, li, d) = (ggx::hidden(a, o), ggx::hidden(a, i), ggx::facing(a, h));
    for k in 0..4 { value(k, curve(1, k) * d / ((1.0 + lo + li) * 4.0 * o.z)); }
    density(d / ((1.0 + lo) * 4.0 * o.z));
}

#[no_mangle]
pub extern "C" fn sample() {
    let o = out();
    go(ggx::mirror(o, ggx::sample(param(0), o, random(0), random(1))));
}
```
`shader build mirror.rs mirror.wasm` compiles and checks it. It needs
`rustup target add wasm32-unknown-unknown` once.

## The stages of a material
Directions are in the surface's own frame: z is the normal, on the side the ray
came from. `out` points to where the path came from, `in` to where light comes
from. Both z are above 0 when you are asked.

**`surface`** runs once where a ray lands. It knows the place, the normal, the
shape's own coordinates and how wide a patch the ray stands for. Do what is dear
here, and `keep` up to 8 numbers for the other two. `tilt` gives another normal,
for bumps. It is not told any direction, so that everyone sees the same surface.

**`eval`** says for four wavelengths how much light goes from `in` to `out`, per
steradian, **times `in_z`**. Its `density` says how likely `sample` is to pick
that `in`.

**`sample`** turns four random numbers into the direction to follow next. This is
what makes a picture clean: pick where the light goes. Leave it out and directions
are spread by the cosine, which is right for anything matte and slow for
anything shiny; then `density` is ours too.

Four rules, and `shader check` tries them all:
1. **No more light out than in.** The sum of `value` over all `in` stays below 1.
2. **`density` is the truth about `sample`.** If not, places get too bright or too dark.
3. **The same both ways.** `value / in_z` does not change when `in` and `out` trade places, since we follow light from the camera and from the lamps.
4. **Each wavelength on its own.** Work out `value(k)` from `nm(k)` and `curve(i, k)` only.

## A lamp
**`glow`** says how much light leaves a place towards `out`, for four
wavelengths. It is told the place as `surface` is; the normal is the shape's
true one. This one is hot where noise says so:
```rust
#[no_mangle]
pub extern "C" fn glow() {
    let p = place() * 40.0;
    let kelvin = 1000.0 + 600.0 * noise(p.x, p.y, p.z);
    for k in 0..4 { shine(k, black(nm(k), kelvin)); }
}
```
It shines from the outside of a shape only. Export `eval` as well, and light that
falls on it is sent on too, as `lava.rs` does.

There is nothing to do for sampling. When the scene is read, the renderer looks at
the lamp, to see how much it counts beside others and where on it the light is. Then
it aims at the bright places more often. Light that bunches up still has more
noise: beside a lamp that glows evenly, one half covered in bright cracks takes
1.4 times the samples, and one with a few fine cracks 3 times. If only one corner of
a thing glows, make that corner a shape of its own. A lamp is looked at 65,000
times, or not at all if its file is so slow that this would take seconds.

## A pattern
**`color`** gives the share of light that a place reflects, for four wavelengths,
and one of our own materials does the rest: matte, or varnish with `glossy`. It is
told the place as `surface` is. Rings, half in one colour and half in the other:
```rust
#[no_mangle]
pub extern "C" fn color() {
    let r = (place().x * place().x + place().y * place().y).sqrt() / 0.01;
    let (first, wide) = (r - r.floor() < 0.5, width() / 0.01);
    for k in 0..4 {
        let (a, b) = (curve(0, k), curve(1, k));
        // Finer than a pixel, it would only flicker.
        tint(k, if wide > 0.5 { 0.5 * (a + b) } else if first { a } else { b });
    }
}
```
```json
"table": { "glossy": { "color": { "shader": { "file": "wood.wasm", "with": { "ring": 0.004 } } }, "roughness": 0.1 } }
```
Nothing to do for light or for sampling: a colour is cut to 0..1, so it cannot make
light, and our material picks the directions. This is the kind to start with. A
pattern as such costs nothing we could measure; `wood.rs`, with four layers of
noise, takes about 1.5 times as long as one colour. In Rust, call `tint` to give a
colour; the name `color` is the stage's.

**`number`** gives one number for the place, and is for how rough a surface is:
hand marks on metal, a varnish worn dull where it is used.
```rust
#[no_mangle]
pub extern "C" fn number() { let n = noise(place().x * 40.0, place().y * 40.0, place().z * 40.0); amount(0.1 + 0.2 * n * n); }
```
```json
"steel": { "metal": { "kind": "aluminium", "roughness": { "shader": { "file": "smudge.wasm" } } } }
```
It works on `metal` and on `glossy`, whose colour may come from another pattern. It
is cut to 0.001..1, where 0.001 is a mirror to the eye. No light is made or lost by
it: what a bounce loses to roughness is worked out for a row of roughnesses at load
and blended in between, within 0.09% of a surface as rough all over. A file that
gives both a `color` and a `number` may be named in both places.

## Moving pictures
`time()` is in seconds from the start of the scene, for `surface`, `glow`,
`color`, `number` and `sky`. It runs on while the shutter is open, so what moves is blurred
as a camera blurs it, and a frame drawn twice, or on another machine, is the same
to the bit. Waves that travel as fast as real ones of their length do:
```rust
let k = 6.2832 / long;            // long: from crest to crest, in metres
let turn = (9.81 * k).sqrt();     // deep water, by gravity alone
let height = tall * sin(k * place().x - turn * time());
```
`eval` and `sample` have no `time()`: read it in `surface` and hand on what comes of
it with `keep`. A sky's `aim` is told the middle of the frame, for the light is
mapped once a frame; a sky that never asks for the time is mapped once a clip. A
shape and a lens are made ready once, for all of the scene, and refuse it by name:
to move a shape, move the object.

## A sky
**`sky`** says how much light comes from the direction `way`, whose z is up:
```rust
#[no_mangle]
pub extern "C" fn sky() {
    let up = way().z.max(0.0);
    for k in 0..4 { shine(k, curve(0, k) * (1.0 - up) + curve(1, k) * up); }
}
```
```json
"sky": { "shader": { "file": "sky.wasm", "with": { "zenith": { "color": { "blackbody": 9000 }, "nits": 800 } } } }
```
Again there is nothing to do for sampling. Before the first ray the renderer looks
at the sky in all directions, and aims at what stands out. A plain sky is not
aimed at and costs what a built-in one does.

**`aim`** is for what such a look can miss: anything smaller than about a degree,
or a few in a slow sky; `shader check` says how many. It is asked for place 0, 1
and so on up to 7, and answers with a direction and a radius:
```rust
#[no_mangle]
pub extern "C" fn aim() { if which() == 0.0 { go(sun()); radius(0.0047); } }
```
Here `sun()` is a function of your own that gives its direction, as in `dome.rs`.
With it, the Sun in a shader is as clean and as quick as one of our own lamps.
Without it, the same Sun had 7 to 11 times the noise in our tests, and the light
was still right on average. A radius that is too small makes noise as well, and
the check says so. One a little too large costs next to nothing.

A shader is not told who asks, so a sky cannot be dimmer to the camera than its
light is. Real ones never are. Where a picture wants it all the same, the scene
says it, for any sky: `"sky_seen": 0.1` beside `"sky"`.

## A shape
**`distance`** says how far a place is from the surface, in metres, below 0 inside.
**`reach`** says, once, how far the shape goes from its origin. A ball with a hole:
```rust
#[no_mangle]
pub extern "C" fn reach() { radius(0.05); }
#[no_mangle]
pub extern "C" fn distance() {
    let p = place();
    let ball = p.dot(p).sqrt() - 0.05;
    let hole = 0.02 - (p.x * p.x + p.y * p.y).sqrt();
    away(ball.max(hole));
}
```
```json
"shape": { "shader": { "file": "ball.wasm", "with": {}, "detail": 0.0004 } }
```
The renderer finds the surface once, before the first ray, and makes triangles of
it, so a frame is as fast as with any mesh and light treats it as one: it can be
glass, it can glow, it can throw light. Edges stay sharp. `detail` is how wide the
cells are it is found on, and what is finer is lost; half as much takes four times
the triangles. Look at thin rims up close before you call it done.
- Any shape will do, not only round sums: move the place first to bend, twist or
  roughen it.
- **Less is safe, more is not.** A distance that is too small costs time. One that is
  too large hides things: parts that touch nothing else may be missing. If yours
  grows faster than places do, divide it by how much; `shader check` says so.
- `width()` is the size of a cell here: leave out detail finer than that.

## A lens
**`ray`** gets a point of the film, right and up as the picture shows it, and says
where its ray leaves the camera (`from`), which way (`go`: right, up, ahead) and how
much it counts (`weight`). `random(0)` and `random(1)` pick a point of the opening,
so that blur comes out by itself. A pinhole camera, in full:
```rust
#[no_mangle]
pub extern "C" fn ray() {
    go(v3(film_x() / focal(), film_y() / focal(), 1.0));
}
```
```json
"camera": { "focal_mm": 35, "f_number": 2, "lens": { "shader": { "file": "cinema.wasm", "with": { "squeeze": 2 } } }, "views": [ .. ] }
```
What the scene asks for comes as `focal()`, `aperture()` (the radius of the opening)
and `focus()`; what you do with it is up to you. For blur, start the ray at
`opening() * aperture()` and send it to where the ray through the middle is at `focus()`.
- **Weight 1 is as bright as the middle of an ideal lens** at that f-number, and
  exposure goes by that. 0 blocks the ray, which is how a rim or a fisheye's circle
  is made. Give `go` there too.
- **Noise.** Points of the opening should count about the same. If most rays are
  blocked, or a few count for much more than others, that is noise in all of the
  picture; `shader check` says how much. The barrel of `cinema` hides part of the
  opening. Written so that hidden rays were thrown away, it took 4.3 times the
  samples of an ideal lens; picking points only from what is left open, and giving
  each the weight that belongs to it, takes 1.07 times.
- **Go smoothly.** With the same random numbers, a ray should move a little when the
  point of the film does. A lens that jumps cannot be run backwards.
- **Light that mirrors and glass throw** is followed from the lamps, back through your
  lens. You need not write that way back: the renderer finds it, by trying `ray`
  close by. It cannot for a lens that shows a place twice, like a kaleidoscope;
  then such light is only looked for from the camera, as bright and with more noise.
- **Colours.** Ask for `nm(0)` and each wavelength can go its own way, as in `loupe`.
  A path then carries one instead of four: `loupe` takes 7.5 times the samples of an
  ideal lens in a clean scene. So ask only if you need it.

## How bright
`shine` takes watts per square metre, steradian and nanometre. Nobody thinks in
those, so let a `light` parameter do it: `curve(i, k)` of one is already in them,
and the scene gives a colour and nits. `black(nm, kelvin)` in `render.rs` is in
them too. For scale: a screen has 300 nits, a cloudy sky 3,000, a bulb 50,000 and
the Sun 1.6 billion. `shader check` says how bright yours came out. There is no
limit on energy here, only one that catches wrong units, 1e7, about 500 Suns.

## Parameters
A custom section `render.params`, one line each, in the order that `param(0)`,
`curve(1, k)` and `table(2, x)` count them. What follows is help for the user.
```
thickness number 300 from 0 to 2000   film, in nanometres
base curve 0.5                        by wavelength; a scene may give a number, a colour or measured points
pale curve 420:0.1 580:0.4 660:0.5    the same, with points of its own to start from
wear table 0 0.1 0.4                  a row of numbers, read at x from 0 to 1
sun light 1000                        so many nits; a scene may give { "color": .., "nits": .. } or just nits
```
Which parameter is asked for has to be a plain number in your code: `curve(1, k)`, not
`curve(i, k)` with an `i` that is worked out as it runs. `k`, the wavelength, may be
anything from 0 to 3. Changing a parameter compiles nothing.

## Speed
`render` works a shader out for eight rays at once. In `scenes/first.json`, with the floor or the metal ball a shader, or both, the picture took 1.1 to 1.2 times as long as with our own materials. Loops and noise cost more: with `lava` on that ball it took 3.6 times as long. Measured on 4 cores at 64 samples, the middle of three runs each.

## What it cannot do
There is no clock but the scene's, no file, no network and no memory to write: a shader is a
function. It is worked out with plain 32-bit arithmetic in a fixed order, so the same
place, time and directions give the same bits on every machine.

- Numbers are `i32` and `f32`. No 64-bit, no SIMD (we put 4 to 16 rays side by side ourselves), no `memory.grow`, no tables, no recursion.
- Constant data is fine, up to 16 KB, and can only be read.
- Loops are fine. Those of a stage share 4,096 turns a ray; a scene may ask for more with `"turns"`. When they run out, or something would trap, that ray's light is lost, and the result says how often.
- In Rust, mark your own functions that take or return a `V3` `#[inline(always)]`, and use them in place of closures. Others may be handed over through memory, which there is none of.
- In Rust, call `sin(x)`, `cos(x)`, `exp(x)`, `ln(x)` and `pow(x, y)` from `render.rs`. The methods, as in `x.cos()`, work in 64 bits inside and are refused.
- In Rust, `xs[i]` with an unknown `i` brings in the text of a panic, which needs a table. Write `xs[i.min(3)]` or `xs.get(i)`.
- What is not a number, or below zero, counts as 0.

What a file costs to compile matters to whoever runs shaders from strangers. It
grows with the length of the code, and with loops and ifs times the values in use
around them. `shader check` says so when it gets high.

## When it is refused
Each message says what is wrong and where; `--json` gives the same to a program.
```
problem: `sample` and `density` disagree: of all directions, `density` is about 0.81 times what it should be, with `out` 76° above the surface
problem: gives back 1.25 times the light it gets (at least 1.24), seen from 6° above the surface, at place (-0.018, -0.028, -0.046)
```
The check tries about 400,000 directions from 4 heights at 8 places, with the
parameters you gave, in a tenth of a second. It cannot see a spike narrower than
about a degree far from the mirror direction, a rare spot between its places, or
an excess below about 2%. Nothing worse than a wrong-looking surface comes of
those.

## Examples in `shaders/`
| | Shows |
|---|---|
| `matte.wat` | the smallest |
| `tempered.rs` | titanium under a clear film: colours from interference alone, its own sampling |
| `stone.rs` | heavy: eight layers of noise, cells and seams, no sampler needed |
| `lava.rs` | glows and scatters: how hot it is decides colour and brightness; bumps, and a sampler of two halves |
| `dome.rs` | a simple sky with a sun, and `aim` |
| `air.rs` | heavy: sunlight scattered in air, haze and ozone, at any hour |
| `smudge.rs` | hand marks and wipes, as a roughness |
| `water.rs` | open water that moves: waves by the clock, no two alike |
| `wood.rs` | a pattern: rings, grain and pores under our varnish |
| `gyroid.rs`, `bulb.rs` | shapes: a maze in a ball, and a fractal |
| `fisheye.rs` | half the world on one frame, with blur |
| `cinema.rs` | an anamorphic lens: tall ovals, a barrel that cuts them, bowed lines |
| `tilt.rs` | a lens that tilts, so that sharpness lies on a leaning plane |
| `loupe.rs` | one old piece of glass, whose colours part |
| `metal.rs` | our built-in rough metal, the same light |
