//! same: a fingerprint of whole pictures at default settings. Two builds that print the
//! same lines draw the same pictures to the last bit, so scores of one hold for the other.
use proof::{
    edge, glass, glints,
    routes::{self, stage},
};
fn main() {
    let mut all: Vec<(String, String)> =
        edge::VIEWS.iter().map(|v| (format!("edge {}", v.0), v.1.to_string())).collect();
    all.extend(
        glass::LAMPS
            .iter()
            .map(|(n, r, g)| (format!("{n} lamp"), glass::scene(*r, glass::FLOOR, g))),
    );
    all.extend(glints::scenes().into_iter().map(|(n, t)| (n.to_string(), t)));
    all.extend(routes::scenes(true).into_iter().map(|(n, _, t)| (n.to_string(), t)));
    for (name, text) in all {
        let mut s = stage(&text);
        (s.scene.film.width, s.scene.film.height) = (96, 56);
        let (world, camera) = (s.world(0), s.camera(0));
        let print = |alone: bool| {
            let mut set = trace::Settings { samples: 128, ..s.settings(0) };
            if alone {
                set.tracer = None
            }
            trace::render(&world, &camera, &set)
                .frame
                .xyz
                .iter()
                .flatten()
                .fold(0xcbf29ce484222325u64, |h, v| {
                    (h ^ v.to_bits() as u64).wrapping_mul(0x100000001b3)
                })
        };
        println!("{name:<28} {:016x} {:016x}", print(false), print(true));
    }
}
