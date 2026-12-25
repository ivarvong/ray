//! What one check found, and the one threshold all statistical checks share.

/// Chance that a whole run flags correct code. Split evenly over its checks.
pub const RUN_FALSE_ALARM: f64 = 1e-4;

#[derive(Clone, Debug)]
pub enum Verdict {
    /// Statistical: fails when `p` is under the run's per-check level.
    P(f64),
    /// Exact: largest relative error against the allowed one.
    Err { got: f64, allowed: f64 },
}

#[derive(Clone, Debug)]
pub struct Check {
    pub subject: String,
    pub name: String,
    pub verdict: Verdict,
    pub note: String,
}

impl Check {
    pub fn p(subject: &str, name: impl Into<String>, p: f64, note: impl Into<String>) -> Self {
        Self {
            subject: subject.into(),
            name: name.into(),
            verdict: Verdict::P(p),
            note: note.into(),
        }
    }
    pub fn err(
        subject: &str,
        name: impl Into<String>,
        got: f64,
        allowed: f64,
        note: impl Into<String>,
    ) -> Self {
        Self {
            subject: subject.into(),
            name: name.into(),
            verdict: Verdict::Err { got, allowed },
            note: note.into(),
        }
    }
    pub fn pass(&self, level: f64) -> bool {
        match self.verdict {
            Verdict::P(p) => p >= level,
            Verdict::Err { got, allowed } => got <= allowed,
        }
    }
    /// The p-value of a statistical check.
    pub fn chance(&self) -> f64 {
        match self.verdict {
            Verdict::P(p) => p,
            Verdict::Err { .. } => f64::NAN,
        }
    }
    pub fn number(&self) -> String {
        match self.verdict {
            Verdict::P(p) => format!("p={p:.2e}"),
            Verdict::Err { got, allowed } => format!("err {got:.1e} (max {allowed:.0e})"),
        }
    }
}

/// Per-check level: Bonferroni over the statistical checks of the run.
pub fn level(checks: &[Check]) -> f64 {
    RUN_FALSE_ALARM
        / checks.iter().filter(|c| matches!(c.verdict, Verdict::P(_))).count().max(1) as f64
}

pub fn json(checks: &[Check]) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let l = level(checks);
    let rows: Vec<String> = checks
        .iter()
        .map(|c| {
            format!(
        "{{\"subject\":\"{}\",\"name\":\"{}\",\"pass\":{},\"number\":\"{}\",\"note\":\"{}\"}}",
        esc(&c.subject), esc(&c.name), c.pass(l), esc(&c.number()), esc(&c.note))
        })
        .collect();
    format!("[\n{}\n]\n", rows.join(",\n"))
}
