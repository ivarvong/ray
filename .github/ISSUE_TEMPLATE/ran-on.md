---
name: I ran it on a Mac, a GPU or another processor
about: Pass or fail, both help
---

**Machine:** processor, GPU if you used it, system, and the output of `rustc -vV`

**What I ran**, for example `cargo test --workspace --exclude gpu --exclude proof`, `cargo run --release -p proof`, `sh crates/gpu/mac.sh` or `cargo run --release -p gpu -- all --on vulkan`

**How it ended:** the last lines, or `out/gpu/report.txt`
