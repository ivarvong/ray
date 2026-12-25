//! cargo run --release -p proof --example picture -- busy|fringes|scene.json out.f32 [size] [samples] [mitsuba.json]
//! One comparison scene through our renderer, as raw little-endian f32 XYZ.
use proof::{adapters::Traced, image, refs::Renderer};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize, d| a.get(i).map_or(d, |v| v.parse().unwrap());
    let f = if a[1].ends_with(".json") {
        let s = render::stage::Stage::read(
            &std::fs::read_to_string(&a[1]).unwrap(),
            std::path::Path::new("."),
        )
        .ok()
        .expect("a good scene");
        trace::render(
            &s.world(0),
            &s.camera(0),
            &trace::Settings { filter: 0.5, samples: n(4, 1024) as u32, ..s.settings(0) },
        )
        .frame
    } else {
        let s = if a[1] == "busy" { image::busy() } else { image::fringes() };
        let size = n(3, 480);
        if let Some(p) = a.get(5) {
            std::fs::write(p, s.json(size)).unwrap();
        }
        Traced { look: true, stratified: true, batches: false }.render(
            &s,
            size,
            n(4, 512) as u32,
            77,
        )
    };
    std::fs::write(
        &a[2],
        f.xyz.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>(),
    )
    .unwrap();
}
