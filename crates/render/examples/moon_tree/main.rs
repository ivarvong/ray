//! Writes moon-tree.json and its meshes: a lit fir in deep powder on the Moon, on
//! Christmas Eve, an astronaut before it and a great ring behind.
//!
//! cargo run --release -p render --example moon_tree
//! cargo run --release -p render -- image scenes/moon-tree/moon-tree.json --size 2560x1440
//!
//! The folder is 3 GB. `-- FOLDER [FINENESS]` puts it somewhere else, or makes the
//! ground coarser: 0.5 is quick to try things with. No picture or model comes from
//! elsewhere: snow, rock, tree, ring, astronaut and Earth are all worked
//! out here and in two shaders, `moonland.rs` and `moonsky.rs` in crates/shader/shaders.
mod astronaut;
mod canyon;
mod kit;
mod ring;
mod snow;
mod tree;

fn main() -> std::io::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let folder = std::path::Path::new(a.get(1).map_or("scenes/moon-tree", |f| f));
    let fine: f64 =
        a.get(2).map_or(1.0, |f| f.parse().expect("the fineness is a number, 1 as a rule"));
    std::fs::create_dir_all(folder)?;
    std::fs::write(
        folder.join("moonland.wasm"),
        include_bytes!("../../../shader/shaders/moonland.wasm"),
    )?;
    std::fs::write(
        folder.join("moonsky.wasm"),
        include_bytes!("../../../shader/shaders/moonsky.wasm"),
    )?;
    let mut made = tree::Made::new(folder)?;
    tree::plant(&mut made, spectra::vec3(0.0, 0.0, canyon::Ground::height(0.0, 0.0) - 0.21));
    made.objects.extend(canyon::write(folder, fine)?);
    made.objects.extend(ring::write(folder, fine)?);
    made.objects.extend(astronaut::write(folder, astronaut::AT, &canyon::Ground::height)?);
    let scene = format!(
        "{{\"note\":\"A lit fir at the bottom of a canyon on the Moon. The example moon_tree writes it.\",\n\"film\":{{\"width\":1920,\"height\":1080,\"samples\":256,\"keep_relief\":true,\"light_paths\":0,\"bounces\":16}},\n\"camera\":{},\n\"exposure\":{},\n\"sky\":{},\"sky_seen\":0.0003,\n\"materials\":{{{},\n{},\n{}}},\n\"objects\":[\n{}]}}",
        canyon::camera(),
        canyon::exposure(),
        canyon::sky(),
        canyon::materials(),
        tree::materials(),
        [snow::materials(), ring::materials(), astronaut::materials()].join(",\n"),
        made.objects.join(",\n")
    );
    std::fs::write(folder.join("moon-tree.json"), scene)?;
    eprintln!("{} objects in {}", made.objects.len(), folder.display());
    Ok(())
}
