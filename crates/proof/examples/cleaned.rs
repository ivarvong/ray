//! Where noise removal puts a picture's light, 480 x 270 (`proof cleaned` asks only for all of it).
//! cleaned light SCENE.json [runs] [samples]  all light cleaned over raw, `spread` on and off
//! cleaned truth SCENE.json FILE [runs] [samples]  a long raw picture, seeds of its own
//! cleaned map SCENE.json FILE [runs] [samples]  against that: error, bias by 16 x 16 blocks, light in highlights and in the dark
use proof::stats::Acc;
use render::{
    output::{finish, Shot},
    stage::Stage,
};
use trace::Settings;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let path = std::path::Path::new(&a[2]);
    let mut s = Stage::read(&std::fs::read_to_string(path).unwrap(), path.parent().unwrap())
        .unwrap_or_else(|p| panic!("{}", p[0]));
    (s.scene.film.width, s.scene.film.height, s.scene.film.denoise) = (480, 270, true);
    let (w, c) = (s.world(0), s.camera(0));
    let last = if a[1] == "light" { 3 } else { 4 };
    let n = |i: usize, d: u64| a.get(last + i).map_or(d, |v| v.parse().unwrap());
    // Raw and cleaned, one seed.
    let draw = |seed: u64, samples: u64, spread: Option<bool>| {
        let set = s.settings(0);
        let shot = trace::render(
            &w,
            &c,
            &Settings {
                samples: samples as u32,
                seed,
                spread: spread.unwrap_or(set.spread),
                ..set
            },
        );
        let raw = shot.frame.xyz.clone();
        (raw, finish(&s, &[&Shot { frame: shot.frame, guides: shot.guides }], 0, 0).xyz)
    };
    match a[1].as_str() {
        "light" => {
            for spread in [true, false] {
                let mut t = [Acc::default(); 3];
                for k in 0..n(0, 6) {
                    let (raw, clean) = draw(40 + k, n(1, 64), Some(spread));
                    let sum = |f: &[[f32; 3]], k: usize| f.iter().map(|p| p[k] as f64).sum::<f64>();
                    for k in 0..3 {
                        t[k].push(sum(&clean, k) / sum(&raw, k) - 1.0);
                    }
                }
                println!(
                    "spread {spread}: cleaned over raw {}",
                    t.map(|t| format!("{:+.3} \u{b1} {:.3}%", t.mean * 100.0, t.sem() * 100.0))
                        .join(", ")
                );
            }
        }
        "truth" => {
            let mut sum = vec![0f64; 480 * 270];
            for k in 0..n(0, 12) {
                for (t, p) in sum.iter_mut().zip(draw(9000 + k, n(1, 256), None).0) {
                    *t += p[1] as f64 / n(0, 12) as f64;
                }
            }
            std::fs::write(&a[3], sum.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>())
                .unwrap();
        }
        "map" => {
            let truth: Vec<f64> = std::fs::read(&a[3])
                .unwrap()
                .chunks(8)
                .map(|b| f64::from_le_bytes(b.try_into().unwrap()))
                .collect();
            let mut order: Vec<usize> = (0..truth.len()).collect();
            order.sort_by(|&i, &j| truth[i].total_cmp(&truth[j]));
            let grey = truth[order[order.len() / 2]];
            let eye = |v: f64| {
                let v = (v / grey).max(0.0);
                (v / (1.0 + v)).sqrt()
            };
            let block = |i: usize| i / 480 / 16 * 30 + i % 480 / 16;
            for (what, which) in [("raw", 0), ("cleaned", 1)] {
                let (mut error, mut mean) = (Acc::default(), vec![0f64; truth.len()]);
                for k in 0..n(0, 6) {
                    let f = draw(40 + k, n(1, 64), None);
                    let f = if which == 0 { f.0 } else { f.1 };
                    error.push(
                        (f.iter()
                            .zip(&truth)
                            .map(|(p, t)| (eye(p[1] as f64) - eye(*t)).powi(2))
                            .sum::<f64>()
                            / truth.len() as f64)
                            .sqrt(),
                    );
                    for (m, p) in mean.iter_mut().zip(&f) {
                        *m += p[1] as f64 / n(0, 6) as f64;
                    }
                }
                let share = |of: &[usize]| {
                    of.iter().map(|&i| mean[i]).sum::<f64>()
                        / of.iter().map(|&i| truth[i]).sum::<f64>()
                        * 100.0
                };
                let mut by = vec![(0.0, 0.0); 30 * 17];
                for i in 0..truth.len() {
                    by[block(i)].0 += mean[i];
                    by[block(i)].1 += truth[i];
                }
                let mut off: Vec<(f64, usize)> =
                    by.iter().enumerate().map(|(b, (m, t))| (m / t - 1.0, b)).collect();
                let size = off.iter().map(|o| o.0.abs()).sum::<f64>() / off.len() as f64;
                off.sort_by(|a, b| a.0.total_cmp(&b.0));
                let at = |o: (f64, usize)| {
                    format!("{:+.0}% at {},{}", o.0 * 100.0, o.1 % 30 * 16, o.1 / 30 * 16)
                };
                let l = order.len();
                println!("{what:<8} error {:.4} \u{b1} {:.4}; light: all {:.2}%, brightest 1% of pixels {:.2}%, darkest quarter {:.2}%; blocks off by {:.2}% on average, darkest {}, brightest {}", error.mean, error.sem(),
                    share(&order), share(&order[l - l / 100..]), share(&order[..l / 4]), size * 100.0, at(off[0]), at(off[off.len() - 1]));
            }
        }
        _ => panic!("light, truth or map"),
    }
}
