# proof

`cargo run --release -p proof` runs every check, prints numbers and exits 1 on failure. `-- NAME ...` runs only those subjects, and `--json FILE` saves the numbers.

- **Exact answers** (`src/image.rs`): white and closed furnaces, a sphere light, glass in a furnace, motion blur, error against samples, reported variance.
- **Any `Material`** (`src/material.rs`) and **any `Environment`** (`src/env.rs`): energy, agreement of sample, pdf and eval, reciprocity, Snell and Fresnel at each wavelength.
- **Mitsuba 3** (`mitsuba/`, results kept in `refs/*.txt`): glass, a moving ball, a small light, a floor, a sky and dispersion fringes, compared in X, Y and Z.
- **Scene file to film** (`src/pipeline.rs`, `mitsuba/scene.py`): both renderers read `scenes/table.json`, `gem.json` and `pictures.json` on their own.
- **Both ways** (`pipeline::both_ways`): the same scene with and without paths from the lamps, block by block. It needs no other renderer, so it works on any scene: `cargo run --release -p proof --example both_ways SCENE.json`.
- **Planted bugs** (`tests/notices.rs`): each has to be caught. A check that cannot fail proves nothing.

False alarms: 1 in 10,000 for a whole run of correct code, split evenly over its statistical checks. Implement `refs::Renderer` to have a renderer of your own checked.

| Subject | What it answers |
|---|---|
| `render`, `render-reference` | Whole pictures against Mitsuba 3 and exact answers, default engine and `--reference` |
| `routes`, `routes-reference` | Is any route light can take missing or wrong? Twelve surfaces, and lamps, things and the eye in glass. The answers in `refs/routes` come from a slow tracer here that aims at nothing |
| `size` | How wide a sharp edge of thrown light comes out at 4K, 1080p and 540 lines |
| `lean` | Does adaptive sampling darken the picture? |
| `glass` | Does `film.gather` lose light of large lamps through clear glass, or make it noisier? |
| `luck` | The settings a scene gets if it says nothing, with samples by noise and luck spread, against plain paths |
| `cleaned` | Does noise removal keep the light? Only when asked for by name; the gem fails it |
| `glints` | Lamps seen in polished things beside mirrors, against luck alone |
| `lamps` | Up to 96 lamps of very different brightness beside polished things, against the sum of pictures with one lamp lit |
| `exact` | the exact answers alone, with both engines; only when asked for by name |
| `lens` | Balls, blocks, colors and lenses from shader files, against ours |

Each of these runs with `cargo run --release -p proof --example NAME ARGUMENTS`:

| Example | What it does |
|---|---|
| `routes gaps crates/proof/refs/routes [NAME]` | which routes would be missed if they went |
| `routes make DIR` | works the stored answers out again, slowly |
| `both_ways SCENE.json` | see above |
| `same` | a fingerprint of whole pictures: two builds that print the same draw the same |
| `finish FILE...` | lone bad pixels, negative values and values that are not numbers in finished pictures and clips (needs `ffmpeg`) |
| `real_lens`, `blocked` | sharp edges of thrown light through the double Gauss lens; where the lens itself stops the rays that ask how wide a pixel is |
| `picture`, `compare` | one comparison scene as raw numbers; the Mitsuba comparison with other samples |
