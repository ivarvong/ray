//! The parameters a shader says it has: one line each in the custom section
//! `render.params`, and where their values lie in a material's row of numbers.
//!
//! ```text
//! thickness number 300 from 0 to 2000   film, in nanometres
//! base curve 0.5                        reflectance of what is underneath
//! loss table 0 0.1 0.4
//! sun light 1000                       colour and brightness, in cd/m²
//! ```
//! The line number, from 0, is what `param`, `curve` and `table` take.

use crate::wasm::{refuse, Read};

pub const MOST: usize = 32;
/// Numbers of one curve: 360 to 830 nm, one a nanometre.
pub const CURVE: usize = 471;
/// Knots a table is resampled to.
pub const KNOTS: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Number {
        usual: f32,
        low: f32,
        high: f32,
    },
    /** points by wavelength, straight lines between, level past the ends */
    Curve {
        usual: Vec<[f32; 2]>,
    },
    Table {
        usual: Vec<f32>,
    },
    /** a colour of light and how bright it is, in cd/m²; the same at all wavelengths unless the scene says otherwise */
    Light {
        usual: f32,
    },
}
/// What a light of 1 cd/m² sends that is the same at all wavelengths, in W/(m² sr nm).
pub const NIT: f64 = 1.0 / (683.0 * spectra::cie::Y_INTEGRAL);
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub kind: Kind,
    pub help: String,
}

pub fn read(text: &str) -> Read<Vec<Param>> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() > MOST {
        return refuse(format!("lists {} parameters; the most is {MOST}", lines.len()));
    }
    let mut out: Vec<Param> = vec![];
    for l in lines {
        let bad = |why: &str| refuse(format!("cannot read the parameter line {l:?}: {why}"));
        let mut w = l.split_whitespace().peekable();
        let name = w.next().unwrap_or_default().to_string();
        if name.len() > 40
            || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return bad("a name is made of a to z, 0 to 9 and _");
        }
        if out.iter().any(|p| p.name == name) {
            return bad("there are two of that name");
        }
        let kind = w.next();
        let numbers = |w: &mut std::iter::Peekable<std::str::SplitWhitespace>, most: usize| {
            let mut v = vec![];
            while v.len() < most {
                match w.peek().and_then(|x| x.parse::<f32>().ok()).filter(|x| x.is_finite()) {
                    Some(x) => {
                        v.push(x);
                        w.next();
                    }
                    None => break,
                }
            }
            v
        };
        let kind = match kind {
            Some("number") => {
                let Some(&usual) = numbers(&mut w, 1).first() else {
                    return bad("a number says its usual value, as in `thickness number 300 from 0 to 2000`");
                };
                let mut limits = [f32::MIN, f32::MAX];
                for (k, word) in ["from", "to"].into_iter().enumerate() {
                    if w.peek() == Some(&word) {
                        w.next();
                        match numbers(&mut w, 1).first() {
                            Some(&v) => limits[k] = v,
                            None => return bad("`from` and `to` take a number"),
                        }
                    }
                }
                let [low, high] = limits;
                if !(low <= usual && usual <= high) {
                    return bad("its usual value is outside its range");
                }
                Kind::Number { usual, low, high }
            }
            Some("curve") => {
                let mut usual: Vec<[f32; 2]> =
                    numbers(&mut w, 1).iter().map(|&v| [560.0, v]).collect();
                let point = |x: &str| {
                    let (nm, v) = x.split_once(':')?;
                    Some([nm.parse::<f32>().ok()?, v.parse::<f32>().ok()?])
                        .filter(|p| p[0].is_finite() && p[1].is_finite())
                };
                while usual.len() < KNOTS {
                    match w.peek().and_then(|x| point(x)) {
                        Some(p) => {
                            usual.push(p);
                            w.next();
                        }
                        None => break,
                    }
                }
                if usual.is_empty() || usual.windows(2).any(|p| p[1][0] <= p[0][0]) {
                    return bad("a curve says its usual height, as in `base curve 0.5`, or points of rising wavelength, as in `base curve 450:0.1 650:0.6`");
                }
                Kind::Curve { usual }
            }
            Some("table") => {
                let usual = numbers(&mut w, KNOTS);
                if usual.is_empty() {
                    return bad("a table says its usual numbers");
                }
                Kind::Table { usual }
            }
            Some("light") => {
                match numbers(&mut w, 1).first() {
                    Some(&usual) if usual >= 0.0 => Kind::Light { usual },
                    _ => return bad(
                        "a light says how bright it usually is, in cd/m², as in `sun light 1000`",
                    ),
                }
            }
            _ => return bad("after the name comes `number`, `curve`, `table` or `light`"),
        };
        out.push(Param { name, kind, help: w.collect::<Vec<_>>().join(" ") });
    }
    Ok(out)
}

/// Where things lie in a material's row: the file's constant data, then its
/// parameters in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub data: Vec<u32>,
    pub at: Vec<u32>,
    pub size: u32,
}
impl Layout {
    pub fn new(data: &[u8], params: &[Param]) -> Layout {
        let data: Vec<u32> =
            data.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let mut size = data.len() as u32;
        let at = params
            .iter()
            .map(|p| {
                let at = size;
                size += match p.kind {
                    Kind::Number { .. } => 1,
                    Kind::Curve { .. } | Kind::Light { .. } => CURVE as u32,
                    Kind::Table { .. } => KNOTS as u32,
                };
                at
            })
            .collect();
        // Never empty, so that there is always something to read.
        Layout { data, at, size: size.max(1) }
    }
}

/// What a scene gives for one parameter.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    /** 471 numbers, one a nanometre from 360 */
    Curve(Vec<f64>),
    Table(Vec<f64>),
    /** as a curve, in W/(m² sr nm) */
    Light(Vec<f64>),
}

/// A material's row, or what is wrong with a value. `with` goes by name.
pub fn row(
    params: &[Param],
    layout: &Layout,
    with: &[(String, Value)],
) -> Result<Vec<u32>, String> {
    if let Some((n, _)) = with.iter().find(|w| params.iter().all(|p| p.name != w.0)) {
        let names: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
        return Err(format!(
            "the shader has no parameter {n:?}; it has {}",
            if names.is_empty() { "none".into() } else { names.join(", ") }
        ));
    }
    let mut out = layout.data.clone();
    for p in params {
        let given = with.iter().find(|w| w.0 == p.name).map(|w| &w.1);
        let finite = |v: &[f64]| v.iter().all(|x| (*x as f32).is_finite());
        let values: Vec<f64> = match (&p.kind, given) {
            (Kind::Number { usual, .. }, None) => vec![*usual as f64],
            (Kind::Number { low, high, .. }, Some(Value::Number(v))) => {
                if !(*low as f64 <= *v && *v <= *high as f64) {
                    return Err(format!("{} must be from {low} to {high}, found {v}", p.name));
                }
                vec![*v]
            }
            (Kind::Number { .. }, _) => return Err(format!("{} is a single number", p.name)),
            (Kind::Curve { usual }, None) => {
                (0..CURVE).map(|i| along(usual, 360.0 + i as f64)).collect()
            }
            (Kind::Curve { .. }, Some(Value::Number(v))) => vec![*v; CURVE],
            (Kind::Curve { .. }, Some(Value::Curve(c))) if c.len() == CURVE => c.clone(),
            (Kind::Curve { .. }, _) => return Err(format!("{} is a curve of wavelength", p.name)),
            (Kind::Light { usual }, None) => vec![*usual as f64 * NIT; CURVE],
            (Kind::Light { .. }, Some(Value::Number(v))) if *v >= 0.0 => vec![*v * NIT; CURVE],
            (Kind::Light { .. }, Some(Value::Light(c))) if c.len() == CURVE => c.clone(),
            (Kind::Light { .. }, _) => {
                return Err(format!(
                    "{} is a light: {{ \"color\": .., \"nits\": .. }}, or just its nits",
                    p.name
                ))
            }
            (Kind::Table { usual }, None) => {
                knots(&usual.iter().map(|&v| v as f64).collect::<Vec<_>>())
            }
            (Kind::Table { .. }, Some(Value::Table(t))) if !t.is_empty() => knots(t),
            (Kind::Table { .. }, _) => return Err(format!("{} is a list of numbers", p.name)),
        };
        if !finite(&values) {
            return Err(format!("{} holds something that is not a number", p.name));
        }
        out.extend(values.iter().map(|&v| (v as f32).to_bits()));
    }
    out.resize(layout.size as usize, 0);
    Ok(out)
}

fn along(p: &[[f32; 2]], nm: f64) -> f64 {
    let p = |i: usize| p[i.min(p.len() - 1)].map(|v| v as f64);
    let mut i = 0;
    while p(i + 1)[0] < nm && p(i + 1) != p(i) {
        i += 1;
    }
    let ([a, x], [b, y]) = (p(i), p(i + 1));
    if b <= a {
        x
    } else {
        x + (y - x) * ((nm - a) / (b - a)).clamp(0.0, 1.0)
    }
}

fn knots(t: &[f64]) -> Vec<f64> {
    if t.len() == KNOTS {
        return t.to_vec();
    }
    (0..KNOTS)
        .map(|i| {
            let x = i as f64 / (KNOTS - 1) as f64 * (t.len() - 1) as f64;
            let j = (x as usize).min(t.len().saturating_sub(2));
            let k = (j + 1).min(t.len() - 1);
            t[j] + (t[k] - t[j]) * (x - j as f64)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_goes_through_its_points() {
        let one = |line: &str| {
            read(line).map(|p| {
                let l = Layout::new(&[], &p);
                row(&p, &l, &[]).unwrap().into_iter().map(f32::from_bits).collect::<Vec<_>>()
            })
        };
        let c = one("base curve 450:0.1 650:0.6  red").unwrap();
        for (nm, v) in [(360, 0.1), (450, 0.1), (550, 0.35), (650, 0.6), (830, 0.6)] {
            assert!((c[nm - 360] - v).abs() < 1e-6, "{nm}: {}", c[nm - 360]);
        }
        assert!(one("base curve 0.5").unwrap().iter().all(|v| *v == 0.5));
        for bad in [
            "base curve",
            "base curve 650:0.6 450:0.1",
            "base curve 450:0.1 450:0.2",
            "base curve 1e99:0.5",
            "base curve 450:",
        ] {
            assert!(one(bad).is_err(), "{bad}");
        }
    }
}
