//! cargo run --release -p proof --example compare -- busy|fringes [reference.txt|-] [samples] [first seed]
//! The Mitsuba comparison again with other samples, to tell a bias from a fluke.
use proof::{adapters::Traced, image, refs::*};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (_, s, kept) = image::mitsuba().into_iter().find(|m| m.0 == a[1]).expect("busy or fringes");
    let t = a
        .get(2)
        .filter(|p| *p != "-")
        .map_or(kept.to_string(), |p| std::fs::read_to_string(p).unwrap());
    let n = |i: usize, d: u64| a.get(i).map_or(d, |s| s.parse().unwrap());
    let rs: [&dyn Renderer; 3] = [
        &Traced { look: false, stratified: true, batches: false },
        &Traced { look: true, stratified: true, batches: false },
        &Traced { look: true, stratified: false, batches: false },
    ];
    for r in rs {
        for c in image::against_file(r, &t, &a[1], &s, n(3, 2048) as u32, n(4, 3000)) {
            println!("{:<13} {} {} {}", c.subject, c.name, c.number(), c.note);
        }
    }
}
