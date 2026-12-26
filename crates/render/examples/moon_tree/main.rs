//! The things in the scene of the Christmas tree on the Moon that are made from code alone.
//!
//! moon_tree fir|astronaut|rover|ground FOLDER   writes its meshes there
//! moon_tree carve ... and moon_tree obj ...     serve scenes/moon-tree/terrain.py
//!
//! `python3 scenes/moon-tree/make.py` calls all of them. Metres, z up, the foot of the tree at 0.
mod astronaut;
mod build;
mod carve;
mod cloth;
mod fir;
mod ground;
mod hard;
mod kit;
mod nets;
mod pose;
mod prints;
mod rover;
mod solids;
mod vector;

fn main() -> std::io::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let to = |i: usize| std::path::Path::new(&a[i]);
    match a.first().map(|a| a.as_str()) {
        Some("fir") => fir::write(to(1)),
        Some("astronaut") => astronaut::write(to(1)),
        Some("rover") => rover::write(to(1)),
        Some("ground") => ground::write(to(1))?,
        Some("carve") => carve::write(&a[1..]),
        Some("obj") => kit::obj(to(1), to(2), to(3))?,
        _ => eprintln!("moon_tree fir|astronaut|rover|ground FOLDER"),
    }
    Ok(())
}
