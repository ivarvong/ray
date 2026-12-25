//! luck [runs] [totals|kept]: `proof luck` alone; `totals`: all light with spreading on against off;
//! `kept`: only that light is spread and not lost. `answers`: prints what goes in `refs/luck.txt`.
use proof::luck::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let runs = a.get(1).and_then(|v| v.parse().ok()).unwrap_or(48);
    if a.iter().any(|a| a == "answers") {
        print!("{}", answers());
    } else if a.iter().any(|a| a == "kept") {
        for c in kept("", 1600) {
            println!(
                "{} {}: {} {}",
                if c.pass(1e-4 / 900.0) { "ok  " } else { "FAIL" },
                c.name,
                c.number(),
                c.note
            );
        }
    } else if a.iter().any(|a| a == "totals") {
        for (what, text) in scenes() {
            let ((on, noisy), (off, noisy2)) =
                (total(&text, 64, 1_000, runs, true), total(&text, 64, 500_000, runs, false));
            println!("{what:<34} on over off {:.4} ± {:.4}; ninth of ten blocks varies {:.1}% on, {:.1}% off", on.mean / off.mean, ((on.sem() / on.mean).powi(2) + (off.sem() / off.mean).powi(2)).sqrt(), noisy * 100.0, noisy2 * 100.0);
        }
    } else {
        for c in check("", runs, |_| ()) {
            println!(
                "{} {:<60} {:<12} {}",
                if c.pass(1e-4 / 900.0) { "ok  " } else { "FAIL" },
                c.name,
                c.number(),
                c.note
            );
        }
    }
}
