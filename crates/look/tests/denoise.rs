//! Denoising judged against the clean picture it never sees.
use look::denoise::{denoise, denoise_whole, Settings, Shot};
use spectra::{Frame, Guides, Rng};

const W: usize = 160;
const H: usize = 96;

/// Stripes, a bright disc and a dark ramp; everything slides by `shift` px.
fn truth(shift: f64) -> Vec<[f32; 3]> {
    (0..W * H)
        .map(|i| {
            let (x, y) = ((i % W) as f64 - shift, (i / W) as f64);
            let v = if (x - 60.0).hypot(y - 48.0) < 22.0 {
                8.0
            } else if y < 40.0 {
                if (x / 9.0).floor() as i64 % 2 == 0 {
                    0.4
                } else {
                    1.6
                }
            } else {
                0.05 + 0.01 * y
            };
            [(v * 1.1) as f32, v as f32, (v * 0.7) as f32]
        })
        .collect()
}
/// Monte Carlo-like noise: standard deviation grows with the root of the value.
fn noisy(clean: &[[f32; 3]], frame: u32, amount: f64) -> Frame {
    let mut variance = Vec::new();
    let xyz = clean
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut r = Rng::new(1, frame, i as u64, 0);
            let sd = amount * f64::from(p[1]).sqrt();
            variance.push((sd * sd) as f32);
            std::array::from_fn(|c| {
                let g = (0..12).map(|_| r.f64()).sum::<f64>() - 6.0;
                (f64::from(p[c]) + sd * f64::from(p[c] / p[1]) * g) as f32
            })
        })
        .collect();
    Frame { width: W, height: H, xyz, variance_y: variance, samples: 16 }
}
fn rms(a: &[[f32; 3]], b: &[[f32; 3]]) -> f64 {
    (a.iter()
        .zip(b)
        .map(|(p, q)| f64::from((p[1] - q[1]) / (0.1 + q[1].max(0.0))).powi(2))
        .sum::<f64>()
        / a.len() as f64)
        .sqrt()
}
fn clean(frames: &[Frame], at: usize, reach: usize) -> Frame {
    let (a, b) = (at.saturating_sub(reach), (at + reach + 1).min(frames.len()));
    let shots: Vec<Shot> = frames[a..b].iter().map(|frame| Shot { frame, guides: None }).collect();
    denoise(&shots, at - a, &Settings::default())
}

#[test]
fn still_gets_closer_to_the_truth_without_shifting_brightness() {
    let t = truth(0.0);
    let f = vec![noisy(&t, 0, 0.3)];
    let c = clean(&f, 0, 0);
    let (before, after) = (rms(&f[0].xyz, &t), rms(&c.xyz, &t));
    println!("one frame: {before:.4} to {after:.4}");
    assert!(after < 0.45 * before, "{before} -> {after}");
    let sum = |v: &[[f32; 3]]| v.iter().map(|p| f64::from(p[1])).sum::<f64>();
    assert!((sum(&c.xyz) / sum(&t) - 1.0).abs() < 0.005);
}

#[test]
fn a_clean_frame_passes_untouched() {
    let t = truth(0.0);
    let c = clean(&[noisy(&t, 0, 0.0)], 0, 0);
    assert!(rms(&c.xyz, &t) < 2e-3, "{}", rms(&c.xyz, &t));
}

#[test]
fn film_flickers_far_less_and_motion_leaves_no_ghost() {
    // 0 px and 7 px per frame, beyond the plain search radius.
    for speed in [0.0, 7.0] {
        let truths: Vec<_> = (0..8).map(|i| truth(speed * i as f64)).collect();
        let raw: Vec<_> = truths.iter().enumerate().map(|(i, t)| noisy(t, i as u32, 0.3)).collect();
        let film: Vec<_> = (0..8).map(|i| clean(&raw, i, 2)).collect();
        let still: Vec<_> = (0..8).map(|i| clean(&raw, i, 0)).collect();
        // Flicker is error that changes from one frame to the next.
        let flicker = |v: &[Frame]| {
            let e: Vec<f64> = (3..5)
                .map(|i| {
                    (0..W * H)
                        .map(|p| {
                            let d = |j: usize| {
                                f64::from(
                                    (v[j].xyz[p][1] - truths[j][p][1]) / (0.1 + truths[j][p][1]),
                                )
                            };
                            (d(i + 1) - d(i)).powi(2)
                        })
                        .sum::<f64>()
                        / (W * H) as f64
                })
                .collect();
            (e.iter().sum::<f64>() / 2.0).sqrt()
        };
        let (r, s, f) = (flicker(&raw), flicker(&still), flicker(&film));
        println!("speed {speed}: flicker raw {r:.4}, single-frame {s:.4}, film {f:.4}; error raw {:.4} film {:.4}", rms(&raw[4].xyz, &truths[4]), rms(&film[4].xyz, &truths[4]));
        // What moves shows each pixel new content, so less of the error cancels.
        assert!(
            f < if speed == 0.0 { 0.1 } else { 0.2 } * r && f < 0.6 * s,
            "speed {speed}: {r} {s} {f}"
        );
        assert!(rms(&film[4].xyz, &truths[4]) < 0.2 * rms(&raw[4].xyz, &truths[4]));
    }
}

#[test]
fn a_single_hot_pixel_goes_away() {
    let t = truth(0.0);
    let mut f = noisy(&t, 0, 0.1);
    let i = 80 * W + 120;
    f.xyz[i] = [500.0; 3];
    f.variance_y[i] = 500.0 * 500.0;
    let c = clean(&[f], 0, 0);
    let worst = (76..85)
        .flat_map(|y| (116..125).map(move |x| y * W + x))
        .map(|j| c.xyz[j][1] / t[j][1])
        .fold(0.0, f32::max);
    assert!(worst < 1.6, "{worst}");
}

#[test]
#[ignore = "prints a table for choosing the default strength"]
fn strengths() {
    let t = truth(0.0);
    for amount in [0.1, 0.3, 0.8] {
        for strength in [0.3, 0.45, 0.6, 0.8, 1.0, 1.4] {
            let f = noisy(&t, 0, amount);
            let c = denoise(
                &[Shot { frame: &f, guides: None }],
                0,
                &Settings { strength, ..Settings::default() },
            );
            println!(
                "noise {amount} strength {strength}: {:.4} -> {:.4}",
                rms(&f.xyz, &t),
                rms(&c.xyz, &t)
            );
        }
    }
}

/// A glow that swells from frame to frame under heavy noise once showed the
/// denoiser's own square tiles. No column or row may stand out.
#[test]
fn no_tile_edges_show() {
    let glow = |f: f64| -> Vec<[f32; 3]> {
        (0..W * H)
            .map(|i| {
                let d = ((i % W) as f64 - 80.0).hypot((i / W) as f64 - 48.0);
                [(0.3 + (1.0 + 2.0 * f) * (-(d / (14.0 + 9.0 * f)).powi(2)).exp()) as f32; 3]
            })
            .collect()
    };
    let frames: Vec<_> = (0..5).map(|f| noisy(&glow(f64::from(f)), f, 0.9)).collect();
    let (c, t) = (clean(&frames, 2, 2), glow(2.0));
    let error = |x: usize, y: usize| f64::from(c.xyz[y * W + x][1] - t[y * W + x][1]);
    // Step in error from column to column, averaged down the glow. Noise
    // cancels there; the edge of a tile adds up.
    let step: Vec<f64> = (0..W - 1)
        .map(|x| (24..72).map(|y| error(x + 1, y) - error(x, y)).sum::<f64>().abs() / 48.0)
        .collect();
    let worst = step.iter().copied().fold(0.0, f64::max);
    println!("largest step {worst:.4}");
    assert!(worst < 0.1, "{worst}");
}

/// Pixels far from every one of their neighbours, as a share of the brightness
/// there. Noise removal must not leave any on a smooth surface.
fn lone(f: &Frame, share: f32) -> Vec<(usize, usize)> {
    let (w, h) = (f.width, f.height);
    (0..w * h)
        .map(|i| (i % w, i / w))
        .filter(|&(x, y)| {
            let me = f.xyz[y * w + x];
            let far = |q: [f32; 3]| {
                (0..3).map(|c| (me[c] - q[c]).abs()).fold(0.0, f32::max) > share * (me[1] + q[1])
            };
            (y.saturating_sub(1)..(y + 2).min(h))
                .flat_map(|b| (x.saturating_sub(1)..(x + 2).min(w)).map(move |a| (a, b)))
                .filter(|&q| q != (x, y))
                .all(|(a, b)| far(f.xyz[b * w + a]))
        })
        .collect()
}

/// Two kinds once came through, both seen in a finished clip: a pixel none of
/// whose few paths found a surface, so that it had no guides and too little
/// noise to its name, and one with a single path of violet light.
#[test]
fn no_pixel_stands_alone_on_a_smooth_floor() {
    let floor = vec![[1.0f32, 1.0, 1.1]; W * H];
    let frames: Vec<Frame> = (0..5)
        .map(|k| {
            let mut f = noisy(&floor, k, 0.3);
            for i in 0..20 {
                let at = |k: usize| ((i * 7 + 5) % 90 + 2) * W + (i * 31 + k * 13) % 150 + 4;
                f.xyz[at(0)] = [0.5, 0.45, 0.6];
                f.variance_y[at(0)] = 0.005;
                f.xyz[at(3)] = [4.1, 1.4, 17.0];
                f.variance_y[at(3)] = 0.14;
            }
            f
        })
        .collect();
    let guides: Vec<Guides> = frames
        .iter()
        .map(|f| {
            let found = |i: usize| f.variance_y[i] != 0.005;
            let n = |v: [f32; 3]| (0..W * H).map(|i| if found(i) { v } else { [0.0; 3] }).collect();
            Guides {
                rare: vec![],
                albedo: n([0.6; 3]),
                normal: n([0.0, 0.0, 1.0]),
                depth: (0..W * H).map(|i| if found(i) { 1.0 } else { 0.0 }).collect(),
            }
        })
        .collect();
    assert!(lone(&frames[2], 0.2).len() >= 40);
    let shots: Vec<Shot> =
        frames.iter().zip(&guides).map(|(frame, g)| Shot { frame, guides: Some(g) }).collect();
    let left = lone(&denoise(&shots, 2, &Settings::default()), 0.08);
    assert!(left.is_empty(), "{left:?}");
}

/// Stars a pixel or two wide on a dark sky, and threads a pixel wide and
/// a third brighter than what is between them. A second, bolder pass must not
/// take them for noise.
#[test]
fn stars_and_fine_threads_stay() {
    let star = |i: usize| (12 + 23 * (i % 6), 8 + 13 * (i / 6));
    let mut t: Vec<[f32; 3]> = (0..W * H)
        .map(|i| {
            [if (i / W) < 48 {
                0.1
            } else if (i % W + i / W) % 6 == 0 {
                1.33
            } else {
                1.0
            }; 3]
        })
        .collect();
    for i in 0..18 {
        let (x, y) = star(i);
        for (dx, dy, v) in [(0, 0, 4.0), (1, 0, 1.2), (0, 1, 1.0), (1, 1, 0.3)] {
            for c in 0..3 {
                t[(y + dy) * W + x + dx][c] += v * [1.0, 1.0, 1.3][c] * [1.0, 0.5, 0.25][i / 6]
            }
        }
    }
    for noise in [0.05, 0.1] {
        let c = clean(&[noisy(&t, 0, noise)], 0, 0);
        let sum = |f: &[[f32; 3]], i: usize| {
            let (x, y) = star(i);
            (y - 1..y + 3)
                .flat_map(|b| (x - 1..x + 3).map(move |a| b * W + a))
                .map(|p| f[p][1] - 0.1)
                .sum::<f32>()
        };
        for i in 0..18 {
            let kept = sum(&c.xyz, i) / sum(&t, i);
            assert!(
                (0.85..1.15).contains(&kept),
                "noise {noise}: star {i} came out {kept} times as bright"
            );
        }
        // How much of the threads' own pattern is left.
        let own = |f: &[[f32; 3]]| {
            (52..92)
                .flat_map(|y| (4..W - 4).map(move |x| (x, y)))
                .map(|(x, y)| f[y * W + x][1] * if (x + y) % 6 == 0 { 5.0 } else { -1.0 })
                .sum::<f32>()
        };
        let kept = own(&c.xyz) / own(&t);
        println!("noise {noise}: threads keep {kept:.3}");
        assert!(kept > 0.85, "noise {noise}: threads keep {kept}");
    }
}

/// Behind glass that splits colours each path carries one wavelength. Of a few
/// such paths blue ones are rare and strong, and were once taken for mistakes:
/// quick pictures of glass came out yellow.
#[test]
fn light_of_one_wavelength_at_a_time_keeps_its_colour() {
    for n in [1u32, 2, 4] {
        let mut variance_y = Vec::new();
        let xyz: Vec<[f32; 3]> = (0..W * H)
            .map(|i| {
                let mut r = Rng::new(9, 0, i as u64, 0);
                // White light, as every wavelength in equal parts.
                let all: Vec<[f64; 3]> = (0..n)
                    .map(|_| look::color::cmf(360.0 + 470.0 * r.f64()).map(|v| v * 470.0 / 106.857))
                    .collect();
                let mean: [f64; 3] =
                    std::array::from_fn(|c| all.iter().map(|v| v[c]).sum::<f64>() / f64::from(n));
                variance_y.push(if n == 1 {
                    f32::INFINITY
                } else {
                    (all.iter().map(|v| (v[1] - mean[1]).powi(2)).sum::<f64>()
                        / f64::from(n * (n - 1))) as f32
                });
                mean.map(|v| v as f32)
            })
            .collect();
        let f = Frame { width: W, height: H, xyz, variance_y, samples: n };
        let c = clean(std::slice::from_ref(&f), 0, 0);
        let mean = |f: &Frame| {
            [0, 1, 2]
                .map(|c| f.xyz.iter().map(|p| f64::from(p[c])).sum::<f64>() / f.xyz.len() as f64)
        };
        let spread = |f: &Frame| {
            let m = mean(f);
            (f.xyz
                .iter()
                .map(|p| (0..3).map(|c| (f64::from(p[c]) - m[c]).powi(2)).sum::<f64>())
                .sum::<f64>()
                / f.xyz.len() as f64)
                .sqrt()
        };
        let (was, now) = (mean(&f), mean(&c));
        println!(
            "{n} a pixel: {was:.3?} came out as {now:.3?}, spread {:.3} as {:.3}",
            spread(&f),
            spread(&c)
        );
        assert!(
            (0..3).all(|k| (now[k] / was[k] - 1.0).abs() < 0.05),
            "{n} a pixel: {was:.3?} came out as {now:.3?}"
        );
        assert!(
            spread(&c) < 0.4 * spread(&f),
            "{n} a pixel: spread {:.3} came out as {:.3}",
            spread(&f),
            spread(&c)
        );
    }
}

/// A lamp mirrored in a glass ball: a spot a few pixels wide, 500 times as
/// bright as what is around it, that few paths find. It was once averaged with
/// the dark around it and came out as a dull square with half of its light.
#[test]
fn a_small_mirrored_lamp_keeps_its_light_and_stays_small() {
    let dark = 0.01f32;
    let (mut was, mut now, mut far) = (0.0, 0.0, 0.0f32);
    for turn in 0..12 {
        let mut f = Frame {
            width: 64,
            height: 64,
            xyz: vec![[0.0; 3]; 64 * 64],
            variance_y: vec![0.0; 64 * 64],
            samples: 64,
        };
        for i in 0..64 * 64 {
            let mut r = Rng::new(5, turn, i as u64, 0);
            let (x, y) = ((i % 64) as f64 - 31.3, (i / 64) as f64 - 31.6);
            // Of 64 paths, how many find the lamp.
            let hits = if (x / 2.4).hypot(y / 1.8) < 1.0 {
                (0..64).filter(|_| r.f64() < 0.05).count() as f32
            } else {
                0.0
            };
            let grey = dark * (1.0 + 0.04 * (r.f64() - 0.5) as f32);
            f.xyz[i] = [grey + 1.5 * hits; 3];
            f.variance_y[i] = 1.5 * 1.5 * hits + (0.012 * dark).powi(2);
        }
        let c = clean(std::slice::from_ref(&f), 0, 0);
        let sum = |f: &Frame| f.xyz.iter().map(|p| f64::from(p[1] - dark)).sum::<f64>();
        was += sum(&f);
        now += sum(&c);
        far = far.max(
            (0..64 * 64)
                .filter(|i| ((i % 64) as f64 - 31.3).hypot((i / 64) as f64 - 31.6) > 6.0)
                .map(|i| c.xyz[i][1] / dark)
                .fold(0.0, f32::max),
        );
    }
    println!("the lamp keeps {:.3} of its light; the glass beside it is at most {far:.3} times as bright", now / was);
    assert!((now / was - 1.0).abs() < 0.2, "{}", now / was);
    assert!(far < 1.05, "{far}");
}

/// Light that single strokes of luck bring is left out before cleaning, and
/// must come back as a shade more light all over, not as spots. A gem was once
/// 5% too dark for want of it.
#[test]
fn light_that_many_paths_agree_on_comes_back_and_one_stroke_does_not() {
    // The left half three times as bright as the right.
    let t: Vec<[f32; 3]> = (0..W * H).map(|i| [if i % W < W / 2 { 3.0 } else { 1.0 }; 3]).collect();
    let sure: Vec<Frame> = (0..3).map(|k| noisy(&t, k, 0.1)).collect();
    let with = |often: f64, light: f32| -> Vec<Frame> {
        sure.iter()
            .enumerate()
            .map(|(k, f)| {
                let mut f = f.clone();
                for i in 0..W * H {
                    let mut r = Rng::new(6, k as u32, i as u64, 0);
                    if r.f64() < often {
                        for c in 0..3 {
                            f.xyz[i][c] += light * t[i][c] * [0.8, 1.0, 1.2][c];
                        }
                        f.variance_y[i] += (light * t[i][1]).powi(2);
                    }
                }
                f
            })
            .collect()
    };
    let sum = |f: &Frame, c: usize| f.xyz.iter().map(|p| f64::from(p[c])).sum::<f64>();
    for reach in [0, 1] {
        let shots: Vec<Shot> =
            sure[1 - reach..2 + reach].iter().map(|frame| Shot { frame, guides: None }).collect();
        let dim = denoise(&shots, reach, &Settings::default());
        // One pixel in five has half as much again: a tenth of the light in all.
        let whole = with(0.2, 0.5);
        let all: Vec<&Frame> = whole[1 - reach..2 + reach].iter().collect();
        let c = denoise_whole(&shots, &all, reach, &Settings::default());
        for k in 0..3 {
            let (want, had) =
                (all.iter().map(|f| sum(f, k)).sum::<f64>() / all.len() as f64, sum(&dim, k));
            let part = (sum(&c, k) - had) / (want - had);
            println!("{} frames, channel {k}: {part:.3} of what was missing", 2 * reach + 1);
            assert!((0.5..1.05).contains(&part), "channel {k}: {part} of what was missing");
        }
        // Between neighbours hardly anything changes but the shade, away from the edge.
        let step = (0..W * H)
            .filter(|i| i % W < W - 1 && (i % W).abs_diff(W / 2) > 6)
            .map(|i| {
                let r = |f: &Frame| f.xyz[i + 1][1] / f.xyz[i][1];
                (r(&c) / r(&dim) - 1.0).abs()
            })
            .fold(0.0, f32::max);
        println!("largest step {step}");
        assert!(step < 0.02, "{step}");
        // One pixel in 2,000, each with 200 times its light: no patch around it.
        let whole = with(1.0 / 2000.0, 200.0);
        let c = denoise_whole(
            &shots,
            &whole[1 - reach..2 + reach].iter().collect::<Vec<_>>(),
            reach,
            &Settings::default(),
        );
        let shade =
            (0..W * H).map(|i| (c.xyz[i][1] / dim.xyz[i][1] - 1.0).abs()).fold(0.0, f32::max);
        println!("one stroke moves a pixel by {shade}");
        assert!(shade < 0.02, "{shade}");
    }
}

/// A calm dark spot in a place with rare bright paths took on some of their
/// light, though its own pixels were right.
#[test]
fn a_calm_dark_spot_stays_dark_beside_rare_bright_paths() {
    let (mut most, mut raw) = (0.0f32, 0.0f32);
    for turn in 0..8 {
        let mut f = Frame {
            width: 64,
            height: 64,
            xyz: vec![[0.0; 3]; 64 * 64],
            variance_y: vec![0.0; 64 * 64],
            samples: 32,
        };
        let spot = |i: usize| ((i % 64) as f64 - 31.5).hypot((i / 64) as f64 - 31.5) < 5.5;
        for i in 0..64 * 64 {
            let mut r = Rng::new(9, turn, i as u64, 0);
            // Of 32 paths a few find a lamp; in the spot none can.
            let hits =
                if spot(i) { 0.0 } else { (0..32).filter(|_| r.f64() < 0.01).count() as f32 };
            f.xyz[i] = [1e-3 * (1.0 + 0.02 * (r.f64() - 0.5) as f32) + 0.05 * hits; 3];
            f.variance_y[i] = 0.05 * 0.05 * hits + 1e-5f32.powi(2);
        }
        let c = clean(std::slice::from_ref(&f), 0, 0);
        // The middle, whose neighbours are all calm too.
        for i in
            (0..64 * 64).filter(|&i| ((i % 64) as f64 - 31.5).hypot((i / 64) as f64 - 31.5) < 2.0)
        {
            most = most.max(c.xyz[i][1]);
            raw = raw.max(f.xyz[i][1]);
        }
    }
    println!(
        "the middle of the spot is at most {:.3} times as bright as it should be",
        most / 1e-3
    );
    assert!(raw < 1.02e-3 && most < 1.1e-3, "{most}");
}

/// Thin round rods side by side, each a few pixels wide: only their normals
/// tell bright side from dark under this much noise. A plain mean smears them.
#[test]
fn round_rods_keep_their_shading() {
    let turn = |i: usize| ((i % W) as f64 * 1.9).sin() * 0.8;
    let t: Vec<[f32; 3]> = (0..W * H).map(|i| [(0.5 + 0.4 * turn(i)) as f32; 3]).collect();
    let f = noisy(&t, 0, 0.5);
    let guides = |normal: &dyn Fn(usize) -> [f32; 3]| Guides {
        albedo: vec![[0.5; 3]; W * H],
        normal: (0..W * H).map(normal).collect(),
        depth: vec![1.0; W * H],
        rare: vec![],
    };
    let (told, untold) = (
        guides(&|i| {
            let x = turn(i);
            [x as f32, 0.0, (1.0 - x * x).sqrt() as f32]
        }),
        guides(&|_| [0.0, 0.0, 1.0]),
    );
    let [with, without] = [&told, &untold].map(|g| {
        rms(&denoise(&[Shot { frame: &f, guides: Some(g) }], 0, &Settings::default()).xyz, &t)
    });
    println!(
        "error raw {:.4}, by the normals {with:.4}, without them {without:.4}",
        rms(&f.xyz, &t)
    );
    assert!(with < 0.6 * without, "{with} {without}");
}

/// A small lamp before a wall with noise: no square around it.
#[test]
fn a_lamp_draws_no_square() {
    let lamp = |i: usize| (63..65).contains(&(i % W)) && (47..49).contains(&(i / W));
    let t: Vec<[f32; 3]> = (0..W * H).map(|i| [if lamp(i) { 5000.0 } else { 0.5 }; 3]).collect();
    let mut f = noisy(&t, 0, 0.5);
    for i in (0..W * H).filter(|&i| lamp(i)) {
        (f.xyz[i], f.variance_y[i]) = (t[i], 1e-3);
    }
    let guides = Guides {
        albedo: vec![[0.5; 3]; W * H],
        normal: vec![[0.0, 0.0, 1.0]; W * H],
        depth: vec![1.0; W * H],
        rare: vec![],
    };
    let clean = denoise(&[Shot { frame: &f, guides: Some(&guides) }], 0, &Settings::default());
    // Pixels whose 9x9 has the lamp in it, but whose own patch has not.
    let error = |from: i32, to: i32| {
        let far =
            |i: usize| ((i % W) as i32 * 2 - 127).abs().max(((i / W) as i32 * 2 - 95).abs()) / 2;
        let at: Vec<usize> = (0..W * H).filter(|&i| (from..=to).contains(&far(i))).collect();
        (at.iter().map(|&i| f64::from(clean.xyz[i][1] - 0.5).powi(2)).sum::<f64>()
            / at.len() as f64)
            .sqrt()
    };
    let (near, beyond) = (error(3, 4), error(8, 16));
    println!("error beside the lamp {near:.4}, further off {beyond:.4}");
    assert!(near < 1.6 * beyond, "{near} {beyond}");
}

/// One stroke of luck on a calm wall: no square around it, however bright.
#[test]
fn a_lucky_path_draws_no_square() {
    let guides = Guides {
        albedo: vec![[0.5; 3]; W * H],
        normal: vec![[0.0, 0.0, 1.0]; W * H],
        depth: vec![1.0; W * H],
        rare: vec![],
    };
    for times in [4.0f32, 8.0, 12.0, 25.0] {
        let mut f = noisy(&vec![[0.5; 3]; W * H], 0, 0.03);
        let (at, y) = (48 * W + 64, 0.5 * times);
        (f.xyz[at], f.variance_y[at]) = ([1.2 * y, y, 0.2 * y], (0.7 * (y - 0.5)).powi(2));
        let clean = denoise(&[Shot { frame: &f, guides: Some(&guides) }], 0, &Settings::default());
        let near: Vec<f32> = (0..W * H)
            .filter(|&i| (i % W).abs_diff(64).max((i / W).abs_diff(48)) <= 3)
            .map(|i| clean.xyz[i][1] / 0.5 - 1.0)
            .collect();
        let most = near.iter().fold(0.0, |a: f32, b| a.max(b.abs()));
        println!("{times} times as bright: off by up to {most:.3} around it");
        assert!(most < 0.05, "{times}: {most}");
    }
}
