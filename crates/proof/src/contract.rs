//! `spectra` itself: wavelength sampling and random numbers.
use crate::{par, report::Check, stats::*};
use spectra::*;

pub fn check() -> Vec<Check> {
    const N: usize = 1_000_000;
    let s = "spectra";
    let bins = 94;
    let hist = |v: &mut dyn FnMut(usize, &mut Vec<f64>)| {
        let mut h = vec![0.0; bins];
        (0..N).for_each(|i| v(i, &mut h));
        h
    };
    // Lane 2 alone: each lane must follow the density by itself, or the hero
    // cannot stand for the rest after glass.
    let mut out: Vec<Check> = (0..N_LAMBDA)
        .map(|k| {
            let seen = hist(&mut |i, h| {
                let nm = Wavelengths::sample(Rng::new(5, 0, i as u64, 0).f64()).0[k];
                h[((nm - LAMBDA_MIN) / 5.0) as usize] += 1.0;
            });
            let want: Vec<f64> = (0..bins)
                .map(|b| {
                    (0..50)
                        .map(|j| {
                            Wavelengths::pdf(LAMBDA_MIN + 5.0 * b as f64 + 0.1 * (j as f64 + 0.5))
                                * 0.1
                        })
                        .sum::<f64>()
                        * N as f64
                })
                .collect();
            let (c, d, p) = histogram_p(&seen, &want);
            Check::p(
                s,
                format!("wavelength lane {k} follows its density"),
                p,
                format!("chi2 {c:.0} on {d:.0}, mass {:.6}", want.iter().sum::<f64>() / N as f64),
            )
        })
        .collect();
    for (what, make) in [
        ("independent", Rng::new as fn(u64, u32, u64, u32) -> Rng),
        ("stratified, across pixels", Rng::stratified),
    ] {
        // 50 x 50 cells over neighbouring draws: uniform and uncorrelated.
        let seen = par::sum(
            N,
            || vec![0.0; 2500],
            |a, b| a.iter().zip(&b).map(|(x, y)| x + y).collect(),
            |i, h| {
                let mut r = make(9, 0, i as u64, 3);
                let (a, [b, _]) = (r.f64(), r.pair());
                h[(a * 50.0) as usize * 50 + (b * 50.0) as usize] += 1.0;
            },
        );
        let (c, d, p) = histogram_p(&seen, &vec![N as f64 / 2500.0; 2500]);
        out.push(Check::p(
            s,
            format!("random numbers uniform, {what}"),
            p,
            format!("chi2 {c:.0} on {d:.0}"),
        ));
    }
    // Narrow lines through the film: the estimate must return the table.
    for nm in [450.0, 550.0, 610.0] {
        let a = par::sum(
            N,
            || [Acc::default(); 3],
            |a, b| std::array::from_fn(|k| a[k].merge(b[k])),
            |i, a| {
                let l = Wavelengths::sample(Rng::new(6, 0, i as u64, 0).f64());
                let x =
                    l.to_xyz(Spectrum(l.0.map(|w| if (w - nm).abs() < 5.0 { 0.1 } else { 0.0 })));
                (0..3).for_each(|k| a[k].push(x[k]));
            },
        );
        let want: [f64; 3] = std::array::from_fn(|k| {
            (0..1000).map(|j| cie::xyz(nm - 5.0 + 0.01 * (j as f64 + 0.5))[k]).sum::<f64>()
                / 1000.0
                / cie::Y_INTEGRAL
        });
        let p = (0..3).map(|k| mean_p(&a[k], want[k], 1e-9)).fold(1.0, f64::min) * 3.0;
        out.push(Check::p(
            s,
            format!("a line at {nm} nm lands on its colour"),
            p.min(1.0),
            format!("Y {:.6} ± {:.6}, table {:.6}", a[1].mean, a[1].sem(), want[1]),
        ));
    }
    out
}
