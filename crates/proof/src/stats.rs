//! Tests with a stated false alarm rate. Everything returns a p-value: the
//! chance of a result at least this extreme if the code under test is right.

/// Running mean and variance (Welford).
#[derive(Clone, Copy, Debug, Default)]
pub struct Acc {
    pub n: f64,
    pub mean: f64,
    m2: f64,
}
impl Acc {
    pub fn push(&mut self, x: f64) {
        self.n += 1.0;
        let d = x - self.mean;
        self.mean += d / self.n;
        self.m2 += d * (x - self.mean);
    }
    pub fn merge(self, o: Acc) -> Acc {
        if self.n == 0.0 {
            return o;
        }
        if o.n == 0.0 {
            return self;
        }
        let n = self.n + o.n;
        let d = o.mean - self.mean;
        Acc { n, mean: self.mean + d * o.n / n, m2: self.m2 + o.m2 + d * d * self.n * o.n / n }
    }
    pub fn var(&self) -> f64 {
        if self.n > 1.0 {
            self.m2 / (self.n - 1.0)
        } else {
            0.0
        }
    }
    /// Standard error of the mean.
    pub fn sem(&self) -> f64 {
        (self.var() / self.n).sqrt()
    }
}

fn ln_gamma(x: f64) -> f64 {
    const C: [f64; 9] = [
        0.99999999999980993,
        676.5203681218851,
        -1259.1392167224028,
        771.32342877765313,
        -176.61502916214059,
        12.507343278686905,
        -0.13857109526572012,
        9.9843695780195716e-6,
        1.5056327351493116e-7,
    ];
    if x < 0.5 {
        return (std::f64::consts::PI / (std::f64::consts::PI * x).sin()).ln() - ln_gamma(1.0 - x);
    }
    let x = x - 1.0;
    let t = x + 7.5;
    let s = C.iter().enumerate().skip(1).fold(C[0], |s, (i, c)| s + c / (x + i as f64));
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + s.ln()
}

/// Upper regularised incomplete gamma Q(a, x).
pub fn gamma_q(a: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 1.0;
    }
    let front = (a * x.ln() - x - ln_gamma(a)).exp();
    if x < a + 1.0 {
        let (mut sum, mut term, mut n) = (1.0 / a, 1.0 / a, a);
        for _ in 0..10_000 {
            n += 1.0;
            term *= x / n;
            sum += term;
            if term < sum * 1e-16 {
                break;
            }
        }
        1.0 - front * sum
    } else {
        let mut b = x + 1.0 - a;
        let (mut c, mut d) = (1e300, 1.0 / b);
        let mut h = d;
        for i in 1..10_000 {
            let an = -(i as f64) * (i as f64 - a);
            b += 2.0;
            d = 1.0 / (an * d + b);
            c = b + an / c;
            let del = d * c;
            h *= del;
            if (del - 1.0).abs() < 1e-16 {
                break;
            }
        }
        front * h
    }
}

pub fn chi2_p(stat: f64, dof: f64) -> f64 {
    gamma_q(dof / 2.0, stat / 2.0)
}
/// Two-sided normal p-value.
pub fn z_p(z: f64) -> f64 {
    if z.is_finite() {
        gamma_q(0.5, z * z / 2.0)
    } else {
        0.0
    }
}

/// Two-sided Student t p-value: I_x(ν/2, 1/2) at x = ν/(ν+t²).
pub fn t_p(t: f64, nu: f64) -> f64 {
    let (a, b, x) = (nu / 2.0, 0.5, nu / (nu + t * t));
    if x >= 1.0 {
        return 1.0;
    }
    let front =
        (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln()).exp();
    // Lentz continued fraction, on the side where it converges fast.
    let cf = |a: f64, b: f64, x: f64| {
        let (mut c, mut d) = (1.0, 1.0 / (1.0 - (a + b) * x / (a + 1.0)));
        let mut h = d;
        for m in 1..10_000 {
            let m = m as f64;
            for k in [
                m * (b - m) * x / ((a + 2.0 * m - 1.0) * (a + 2.0 * m)),
                -(a + m) * (a + b + m) * x / ((a + 2.0 * m) * (a + 2.0 * m + 1.0)),
            ] {
                d = 1.0 / (1.0 + k * d);
                c = 1.0 + k / c;
                h *= d * c;
            }
            if (d * c - 1.0).abs() < 1e-15 {
                break;
            }
        }
        h
    };
    if x < (a + 1.0) / (a + b + 2.0) {
        front * cf(a, b, x) / a
    } else {
        1.0 - front * cf(b, a, 1.0 - x) / b
    }
}

/// p-value that `a` has true mean `want`. An estimator with no spread must be
/// exact to `tol` relative.
pub fn mean_p(a: &Acc, want: f64, tol: f64) -> f64 {
    let d = (a.mean - want).abs();
    if d.is_nan() {
        return 0.0;
    }
    if d <= tol * want.abs().max(1e-300) {
        return 1.0;
    }
    z_p(d / a.sem())
}
/// One-sided: p-value that the true mean is at most `cap`.
pub fn at_most_p(a: &Acc, cap: f64, tol: f64) -> f64 {
    let d = a.mean - cap;
    if d.is_nan() {
        return 0.0;
    }
    if d <= tol * cap {
        return 1.0;
    }
    0.5 * z_p(d / a.sem())
}

/// Pearson chi-square of counts against expected counts, pooling cells whose
/// expectation is under 10 so the approximation holds.
pub fn histogram_p(seen: &[f64], want: &[f64]) -> (f64, f64, f64) {
    let (mut stat, mut cells, mut ps, mut pw) = (0.0, 0.0, 0.0, 0.0);
    for (&s, &w) in seen.iter().zip(want) {
        if w >= 10.0 {
            stat += (s - w) * (s - w) / w;
            cells += 1.0;
        } else {
            ps += s;
            pw += w;
        }
    }
    if pw >= 10.0 {
        stat += (ps - pw) * (ps - pw) / pw;
        cells += 1.0;
    }
    // Mass where none can be: a hard failure the pooled cell would hide.
    else if ps > pw + 10.0 * (pw + 1.0).sqrt() + 10.0 {
        return (f64::INFINITY, cells, 0.0);
    }
    let dof = f64::max(cells - 1.0, 1.0);
    (stat, dof, chi2_p(stat, dof))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tails_match_tables() {
        assert!((z_p(1.959963984540054) - 0.05).abs() < 1e-12);
        assert!((z_p(4.891638475699) - 1e-6).abs() < 1e-11);
        assert!((t_p(2.228138851964939, 10.0) - 0.05).abs() < 1e-10);
        assert!((t_p(0.6998120613124317, 10.0) - 0.5).abs() < 1e-8);
        assert!((chi2_p(18.307038053275146, 10.0) - 0.05).abs() < 1e-10);
        assert!((chi2_p(123.2252214533618, 99.0) - 0.05).abs() < 1e-3);
    }
}
