# look

What makes a frame look photographed. Depends only on `spectra`; no outside crates. ffmpeg is needed for clips only.

```rust
// Materials (all `spectra::Material`)
Dielectric::polished(Index::N_SF11)                     // also rough(index, alpha), .absorbing(per_metre)
Conductor::new(Metal::Gold, 0.15)                       // alpha 0 is a mirror
Diffuse::new(color::reflectance([0.6, 0.06, 0.04]))     // spectrum from linear Rec.709
Coated::metal(1.5, 0.0, Metal::Copper, 0.2)             // coat index, coat alpha, base
Coated::over(1.5, 0.0, ComplexIndex { n, k }, 0.2)      // any metal by its measured numbers
Coated::matte(1.5, 0.1, reflectance).tinted(depth)      // plastic, varnish, glaze

// Colour that changes over a surface: anything that is a `Pattern`, such as a
// picture, on one object in one frame. Scenes get their materials from files:
// crates/render/materials/README.md
let oak = Picture { texture: Arc::new(Texture::new(read_png(&bytes)?)), lay: Lay::Around { size: 1.6 } };
Painted { paint: Paint { pattern: Arc::new(oak), uv_per_metre: [0.0; 2], eye, own }, under: Under::Matte }

// Camera (`spectra::Camera`, works with light tracing)
Body::full_frame(rig, 16.0 / 9.0, Shutter::angle(frame, 24.0, 180.0), optics)
Optics::Thin { focal, f_stop, focus, iris: Iris::new(9, 0.3, 0.0) }
Optics::Elements(Arc::new(Elements::new(&DOUBLE_GAUSS, 0.05, 2.8, focus_from_film, iris, reach)))

// Light to picture
let grade = Grade::new(Exposure::new(400.0, 1.0 / 48.0, 2.8));   // steps listed in sensor.rs
write_master(&frame, "a.exr")?;                                  // ACEScg, 32-bit, untouched
write_png(&grade.develop(&frame), Depth::Sixteen, "a.png")?;
Clip::create(w, h, 24, &[(Codec::ProRes, mov), (Codec::H264, mp4)])?;  // grade for Display::Rec709

// Sensor and noise, each a separate output
Response::canon_5d_mark_iv()                            // a `spectra::Sensor`; .develop(&raw) gives XYZ
Grain::FULL_FRAME.expose(&frame, response, &exposure, seed, frame_number)
denoise(&[Shot { frame, guides }, ..], which, &denoise::Settings::default())
```

Light nearly as pure as one wavelength, from a prism say, keeps its hue and drifts to white as it gets brighter (`Hue::Kept`, or `"exposure": { "hue": "kept" }` in a scene; the default). `"bent"` lets the hue go: strong violet turns magenta and strong green yellow. Light whose smallest Rec.2020 channel is a quarter of the largest or more, and anything as warm as fire or a lamp, comes out alike either way.

`cargo run --release -p look --example stage` shows every material; `--example film` makes a still through the real lens and a graded clip.

## How each part is checked
| Part | Test |
|---|---|
| Materials | sampled and evaluated integrals agree; lossless versions reflect 100 % within about 1 %; paths reverse; dispersion equals one-wavelength-at-a-time |
| Pictures | every PNG depth and colour type, damage; upright on every shape, also moving; no reflectance over 1; the same from both ends; against Mitsuba (`proof`, `render/tests/textures.rs`) |
| Coat | equals the closed form for a smooth coat on matte; same laws as above |
| Materials + tracer | camera paths alone and camera + light paths give the same picture |
| Lens | thin-lens geometry; the double Gauss has its published focal length, back focus and colour correction |
| Files | read back by ffmpeg and Python's zlib, bit for bit where the format allows |
| Denoiser | against a clean picture it never sees: error, flicker, ghosting, hot pixels, tile edges, the colour of light that comes one wavelength at a time |

## Known gaps
- A real lens bends every colour alike unless built with `Elements::chromatic()`, which shows its fringes at the price of more colour noise.
- Lens glass is assumed perfectly coated: no flare, no ghosts.
- Metals are uniform: no brushed grain, no scratches. Pictures colour matte bases, alone or under a coat; not yet roughness, bumps or lamps.
- Pictures are PNG without transparency or interlacing. A texel close up is a straight-line blend, so a picture smaller than the pixels it fills looks soft.
- The first textured scene takes about half a second of one core to work out its spectra.
- Noise removal takes some light from quick pictures: 1.5% of the gem at 64 samples and 480 x 270, 0.84% over a wider set of scenes. `Settings::keep_light` (on for stills, off for frames of a clip) about halves the loss, for 14% more stray pixels. `cargo run --release -p proof -- cleaned` measures it.
- Satin metal that reflects dispersive glass shows faint colour blotches after denoising. More samples shrink them.
- The denoiser follows sliding motion of whole areas, not rotation or what is seen inside moving glass.
