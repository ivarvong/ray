//! `both_ways SCENE.json [camera samples] [both samples] [runs]`: the scene
//! with and without paths from the lamps, compared block by block.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.is_empty() {
        return eprintln!("both_ways SCENE.json [camera samples] [both samples] [runs]");
    }
    let n = |i: usize, d: u32| a.get(i).map_or(d, |x| x.parse().unwrap());
    let scene = std::fs::read_to_string(&a[0]).unwrap();
    for c in proof::pipeline::both_ways(
        "both ways",
        &a[0],
        &scene,
        [n(1, 2048), n(2, 512)],
        n(3, 12),
        |_| (),
    ) {
        println!("{} p={} {}", c.name, c.number(), c.note);
    }
}
