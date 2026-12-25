//! Light routes, one at a time (`proof::routes`).
//! routes make DIR [samples] [runs] [only]   writes the stored answers
//! routes show FILE                           prints the scene behind a stored answer
//! routes gaps DIR [only] [times the samples]                    leaves each route out and says which nobody would miss
use proof::routes::*;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "show" {
        return println!(
            "{}",
            scenes(true)
                .into_iter()
                .chain(scenes(false))
                .find(|s| s.1 == a[1])
                .expect("a stored answer")
                .2
        );
    }
    let (dir, make) = (&a[1], a[0] == "make");
    let n = |i: usize, d: u32| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let only = a.get(if make { 4 } else { 2 });
    for all in [true, false] {
        for (what, file, text) in scenes(all) {
            if only.is_some_and(|o| !file.contains(o.as_str())) || (!all && !file.ends_with("-32"))
            {
                continue;
            }
            let (what, file) = (&what, format!("{dir}/{file}.txt"));
            let s = stage(&text);
            let t = std::time::Instant::now();
            if make {
                let reps = n(3, 24);
                let mut runs: Vec<Run> = (0..reps + 8)
                    .map(|k| plain(&s, n(2, 8192), 1 + n(5, 0) as u64 + k as u64))
                    .collect();
                let more = runs.split_off(reps as usize);
                std::fs::write(&file, write(&s, &runs, &more)).unwrap();
                println!("{file} {:.0?}", t.elapsed());
            } else {
                let stored = read(&std::fs::read_to_string(&file).unwrap());
                for (engine, gather, lamps) in [
                    ("gathered", true, true),
                    ("not gathered", false, true),
                    ("camera paths alone", false, false),
                ] {
                    let ours = rendered(&s, 512 * n(3, 1), 7000 + 100 * n(3, 0) as u64, 12, |s| {
                        enough(&file, s);
                        s.gather = gather;
                        if !lamps {
                            s.light_paths = 0.0
                        }
                    });
                    for c in check(engine, what, &ours, &stored) {
                        println!("{engine} {} {} {}", c.name, c.number(), c.note);
                    }
                    let mut found = find(&ours, &stored);
                    found.sort_by(|a, b| b.share.total_cmp(&a.share));
                    println!(
                        "  {} of {} routes would be missed; {:.0?}",
                        found.iter().filter(|f| f.guarded()).count(),
                        found.len(),
                        t.elapsed()
                    );
                    for f in found.iter().filter(|f| !f.guarded()).take(3) {
                        println!(
                            "  NOT GUARDED {:5.1}% of a block, {:.2} ± {:.2}: {}",
                            f.share * 100.0,
                            f.amount,
                            f.error,
                            f.route
                        );
                    }
                }
            }
        }
    }
}
