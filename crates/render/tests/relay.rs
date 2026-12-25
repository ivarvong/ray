//! One picture by many machines: sums kept in small files must add up to what one
//! machine alone would have made.
#[allow(dead_code)]
#[path = "../examples/relay.rs"]
mod relay;

use relay::{load, save, steady, Sum};
use spectra::Frame;

fn frame(samples: u32, light: impl Fn(usize) -> f32) -> Frame {
    let xyz: Vec<[f32; 3]> = (0..32 * 8).map(|i| [light(i), 2.0 * light(i), 0.0]).collect();
    Frame { width: 32, height: 8, variance_y: vec![0.01; xyz.len()], xyz, samples }
}

#[test]
fn sums_join_by_their_samples() {
    let (a, b) = (frame(2, |i| 1.0 + i as f32), frame(6, |i| 5.0 + i as f32));
    let mut sum = Sum::new(32, 8);
    sum.add(&a);
    sum.add(&b);
    let f = sum.frame();
    assert_eq!(f.samples, 8);
    for (i, p) in f.xyz.iter().enumerate() {
        assert!((p[0] - (4.0 + i as f32)).abs() < 1e-3, "{i}: {p:?}");
    }
    // Variance of a mean: a quarter of the samples counts for a sixteenth.
    let want = 0.01 * (1.0 / 16.0 + 9.0 / 16.0);
    assert!((f.variance_y[0] - want).abs() < 1e-6);
}

#[test]
fn files_keep_light_to_a_twentieth_of_a_percent() {
    let at = std::env::temp_dir().join(format!("relay-{}.bin", std::process::id()));
    let f = frame(7, |i| 1e-6 * 1.13f32.powi(i as i32));
    save(&f, &at).unwrap();
    let g = load(&at).unwrap();
    assert_eq!((g.width, g.height, g.samples), (32, 8, 7));
    for (a, b) in f.xyz.iter().flatten().zip(g.xyz.iter().flatten()) {
        assert!((a - b).abs() <= 5e-4 * a, "{a} {b}");
    }
    // Half a file is refused, not read as dark.
    let whole = std::fs::read(&at).unwrap();
    std::fs::write(&at, &whole[..whole.len() / 2]).unwrap();
    assert!(load(&at).is_err());
    std::fs::remove_file(&at).unwrap();
}

#[test]
fn what_one_sum_alone_found_is_left_out() {
    let mut all: Vec<Frame> =
        (0..8).map(|k| frame(4, |i| 1.0 + 0.1 * ((i + k) % 3) as f32)).collect();
    all[3].xyz[50] = [900.0, 1800.0, 0.0];
    let mut sum = Sum::new(32, 8);
    assert_eq!(steady(&all, &mut sum), 1);
    let f = sum.frame();
    assert_eq!(f.samples, 32);
    assert!((1.0..1.2).contains(&f.xyz[50][0]), "{:?}", f.xyz[50]);
}
