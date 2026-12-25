# How Ray is checked

A renderer can look right and be wrong. `crates/proof` has the answers. They are all for pictures before noise removal.

- **Mitsuba 3.** Both programs read the same three scene files on their own: a table, a cut gem, pictures on shapes, each 64 by 36 pixels with little noise. Brightness agrees within 0.05%, and a typical block of pixels within 0.05 to 0.12%.
- **Answers on paper.** White and glass balls vanish in an evenly lit room. Lamps light a floor as the formula says. A floor under a sky comes out right in nits.
- **Every material.** It never gives back more light than it gets, and picks directions in the proportion it claims. Glass bends each wavelength by Snell's law and reflects by Fresnel's.
- **Routes that light can take,** through twelve kinds of surface, against a slow tracer that aims at nothing. The routes that bring most of the light cannot go missing unnoticed. Faint ones could, and `cargo run --release -p proof --example routes gaps crates/proof/refs/routes` lists them.
- **Planted bugs.** 33 of them: 1% too much light in a scene, a route that light can no longer take, a material that keeps 1%. Some are planted in this renderer's own pictures and scenes, some in small stand-ins. Each has to be caught, because a check that cannot fail proves nothing.

```sh
cargo test --workspace --exclude gpu --exclude proof    # unit tests, about 10 minutes
cargo run --release -p proof                            # the known answers, 872 checks, about an hour and a quarter
cargo test -p proof                                     # the planted bugs, 7 minutes
```

Those times are for 4 cores. Some tests ask `python3`, `ffmpeg` or `node` for a second opinion and are skipped where it is missing; with `CI=1` they fail instead.
