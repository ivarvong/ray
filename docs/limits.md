# What Ray cannot do

- **No GPU in practice.** `crates/gpu` writes the path tracer as Vulkan and Metal code, and on a software Vulkan driver each of its kernels gives the same bits as on the CPU. Its pictures agree with the 64-bit reference within the noise. Neither has run on a real GPU. As WGSL, for browsers, the same kernels ran on one iPhone's GPU, four scenes right; the page that did it is not in this repository.
- **Linux on x86-64 is all that it has truly run on.** On an Apple silicon Mac of GitHub's it built, in 28 seconds, and nothing was run. A build for ARM Linux, in an emulator, drew all nine of our test pictures with the same bits as x86-64, so we expect a Mac to do the same. Windows does not build.
- **No fog, smoke, skin or hair.** Light changes only at surfaces, and is absorbed inside glass.
- **No Blender, USD or glTF.** Scenes are its own JSON, with meshes from OBJ files.
- **No pictures as skies**, and no maps for roughness, bumps or displacement. PNG pictures color surfaces; roughness and shape can come from a shader.
- **The default is not unbiased.** Three things lean it, each for less noise. Light that glass or metal throws, seen in a mirror or through glass, is blurred by about a pixel, and up to 0.3% of it was lost in our tests. A small lamp's rare glints are shared out among pixels alike. And noisy pixels get more paths, which leans them by far less than the noise. `--reference` turns all three off. Either way a path ends after 16 bounces.
- **Noise removal takes light.** It is on by default, and what it takes for noise is partly rare, bright light. At 64 samples the gem comes out 1.4% darker for it, `first.json` 0.03%; more samples make it less, and clips, which are cleaned another way, lose more. `cargo run --release -p proof -- cleaned` allows 0.5%, which the gem does not meet yet. `--raw` leaves noise removal out.
- **Binaries are for the machine that built them.** `.cargo/config.toml` asks for all the vector instructions your CPU has.
- **The scene format will change** without warning until a first numbered release.
