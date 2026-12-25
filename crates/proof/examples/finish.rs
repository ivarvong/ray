//! finish FILE...: lone pixels, negative values and values that are not numbers
//! in finished pictures and clips. `.exr` counts as light, all else as shown.
use proof::finish::*;
fn main() {
    let mut bad = false;
    for path in std::env::args().skip(1) {
        let linear = path.ends_with(".exr");
        let (mut all, mut worst): (Vec<Spot>, Broken) = (vec![], Broken::default());
        let n = read(&path, |i, p| {
            let b = broken(&p);
            worst = Broken {
                negative: worst.negative + b.negative,
                lowest: worst.lowest.min(b.lowest),
                not_numbers: worst.not_numbers + b.not_numbers,
            };
            all.extend(spots(&if linear { shown(&p) } else { p }, i));
        })
        .unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(2)
        });
        let mut frames: Vec<usize> = all.iter().map(|s| s.frame).collect();
        frames.dedup();
        println!("{path}: {n} frames, {} spots on {} of them; {} negative values (lowest {:.2e}), {} not numbers", all.len(), frames.len(), worst.negative, worst.lowest, worst.not_numbers);
        bad |= !all.is_empty() || worst.not_numbers > 0 || (linear && worst.negative > 0);
        all.sort_by(|a, b| b.by.total_cmp(&a.by));
        for s in all.iter().take(12) {
            println!(
                "  frame {:3} at {:4},{:4}: {:2} pixels, off by {:.2}",
                s.frame, s.x, s.y, s.size, s.by
            );
        }
    }
    std::process::exit(bad as i32);
}
