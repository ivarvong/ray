//! Materials and colours as words: curves of wavelength and loss tables go into
//! `tables`, and one row for each material says where. `shade::matter` reads them.

use crate::shade::{mat, what, CURVE, FOCUSES, KNOTS, MOST_SHADERS, NONE};
use look::worn::{grade, mirrors, Stuff};
use look::{
    ggx::{interface_loss, mirror_loss, Ggx, Loss},
    math::reflect,
    optics::{fresnel, fresnel_metal, ComplexIndex, Index, Table},
};
use render::{scene as s, stage::Stage};
use shader::Shader;
use spectra::*;
use std::sync::Arc;

#[derive(Default)]
pub struct Tables(pub Vec<f64>);
impl Tables {
    /// Where it starts.
    pub fn add(&mut self, curve: Vec<f64>) -> u32 {
        let at = self.len();
        self.0.extend(curve);
        at
    }
    fn len(&self) -> u32 {
        self.0.len() as u32
    }
}

/// Which code a ray that ends on this material needs.
pub fn kind(row: &[u32]) -> u32 {
    match row[mat::KIND as usize] {
        mat::LIGHT => what::LIGHT,
        mat::MATTE => what::MATTE,
        mat::METAL => what::METAL,
        mat::PLASTIC => what::PLASTIC,
        mat::FROSTED => what::FROSTED,
        mat::LACQUER => what::LACQUER,
        k if k >= mat::SHADER => what::COUNT + k - mat::SHADER,
        _ => what::CLEAR,
    }
}
/// Whether light paths are aimed at it; the same question as `shade::matter::polished`.
pub fn polished(row: &[u32]) -> bool {
    match kind(row) {
        what::CLEAR => true,
        what::METAL if row[mat::RUB as usize] != 0 => row[mat::SPREADS as usize] != 0,
        what::METAL | what::FROSTED => f32::from_bits(row[mat::ALPHA as usize]) <= FOCUSES,
        what::LACQUER => {
            f32::from_bits(row[mat::ALPHA as usize]).max(f32::from_bits(row[mat::INSIDE as usize]))
                <= FOCUSES
        }
        k if k >= what::COUNT => row[mat::SPREADS as usize] != 0,
        _ => false,
    }
}

/// A clear coat over an even base, the reflecting half of `look::interface`.
struct Coat {
    let_in: Vec<f64>,
    /** what it sends back down, of even light from below */
    inside: f64,
    /** the loss of one bounce by cosine, its mean, and the share of it that crosses */
    rough: Option<(Vec<f64>, f64, f64)>,
}
impl Coat {
    fn new(index: f64, alpha: f64) -> Coat {
        let mean = |f: &dyn Fn(f64) -> f64| {
            (0..1024).map(|i| (i as f64 + 0.5) / 1024.0).map(|mu| f(mu) * mu).sum::<f64>() / 512.0
        };
        let knots = |f: &dyn Fn(f64) -> f64| {
            (0..KNOTS).map(|i| f((i as f64 / (KNOTS - 1) as f64).powi(2))).collect::<Vec<f64>>()
        };
        let clear = |mu: f64| 1.0 - fresnel(mu, index).reflectance;
        // By reciprocity, even light from below gets out as light gets in, over the index squared.
        let inside = |let_in: &dyn Fn(f64) -> f64| 1.0 - mean(let_in) / (index * index);
        if alpha < 1e-3 {
            return Coat { let_in: knots(&clear), inside: inside(&clear), rough: None };
        }
        let g = Ggx { alpha };
        Coat::with(index, g, &interface_loss(g, index), &interface_loss(g, 1.0 / index))
    }
    fn with(index: f64, g: Ggx, above: &Loss, below: &Loss) -> Coat {
        let mean = |f: &dyn Fn(f64) -> f64| {
            (0..1024).map(|i| (i as f64 + 0.5) / 1024.0).map(|mu| f(mu) * mu).sum::<f64>() / 512.0
        };
        let knots = |f: &dyn Fn(f64) -> f64| {
            (0..KNOTS).map(|i| f((i as f64 / (KNOTS - 1) as f64).powi(2))).collect::<Vec<f64>>()
        };
        let clear = |mu: f64| 1.0 - fresnel(mu, index).reflectance;
        let inside = |let_in: &dyn Fn(f64) -> f64| 1.0 - mean(let_in) / (index * index);
        // What one bounce does not reflect.
        let single = Loss::tabulate(g, |o, m| {
            let r = reflect(o, m);
            if r.z > 0.0 {
                fresnel(o.dot(m), index).reflectance * g.g2(o, r) / g.g1(o)
            } else {
                0.0
            }
        });
        // The share of lost light that crosses, as `Boundary::crossing` has it.
        let crosses = if above.mean > 0.0 {
            mean(&clear) * above.mean.min(below.mean) / above.mean
        } else {
            0.0
        };
        let let_in = |mu: f64| single.at(mu) - (1.0 - crosses) * above.at(mu);
        Coat {
            let_in: knots(&let_in),
            inside: inside(&let_in),
            rough: Some((knots(&|mu| above.at(mu)), above.mean, crosses)),
        }
    }
}

/// Tint of light that bounced more than once on rough metal, as in `look::material`.
pub fn bounced_again(n: &[f64], k: &[f64], lost: f64) -> Vec<f64> {
    n.iter()
        .zip(k)
        .map(|(&n, &k)| {
            let f = (0..256)
                .map(|i| (i as f64 + 0.5) / 256.0)
                .map(|mu| fresnel_metal(mu, n, k) * mu)
                .sum::<f64>()
                / 128.0;
            f * f * (1.0 - lost) / (1.0 - f * lost)
        })
        .collect()
}
/// A loss as `shade::matter::by_cosine` reads it.
pub fn by_knot(l: &Loss) -> Vec<f64> {
    (0..KNOTS).map(|i| l.at((i as f64 / (KNOTS - 1) as f64).powi(2))).collect()
}
/// Share of even light from outside that crosses a clear face.
fn gets_in(n: f64) -> f64 {
    1.0 - (0..1024)
        .map(|i| (i as f64 + 0.5) / 1024.0)
        .map(|mu| fresnel(mu, n).reflectance * mu)
        .sum::<f64>()
        / 512.0
}

/// What `mat::LOSSES` describes, from the losses at two indices.
fn losses_by_index(g: Ggx, low: f64, high: f64) -> Vec<f64> {
    let at = |n: f64| {
        let (outside, inside) = (interface_loss(g, n), interface_loss(g, 1.0 / n));
        let knots = (0..KNOTS)
            .map(|i| (i as f64 / (KNOTS - 1) as f64).powi(2))
            .flat_map(|mu| [outside.at(mu), inside.at(mu)])
            .collect::<Vec<f64>>();
        [vec![outside.mean, inside.mean, gets_in(n)], knots].concat()
    };
    let slope = if high > low { 1.0 / (high - low) } else { 0.0 };
    at(low).into_iter().zip(at(high)).flat_map(|(a, b)| [0.5 * (a + b), (b - a) * slope]).collect()
}

/// One row for each material of the scene, in the order of their names.
/// What shaders ask for goes to `knobs`, and each file is listed once, those
/// that colour a material of ours in `patterns`.
pub fn rows(
    stage: &Stage,
    tables: &mut Tables,
    knobs: &mut Vec<u32>,
    shaders: &mut Vec<Arc<Shader>>,
    patterns: &mut Vec<Arc<Shader>>,
) -> Result<Vec<u32>, String> {
    let scene = &stage.scene;
    let mut materials: Vec<u32> = vec![];
    // Which pattern it is, plus one, and where its numbers start in `knobs`.
    let ask = |ready: &shader::material::Ready,
               patterns: &mut Vec<Arc<Shader>>,
               knobs: &mut Vec<u32>|
     -> Result<(u32, u32), String> {
        let k = patterns.iter().position(|s| Arc::ptr_eq(s, &ready.shader)).unwrap_or_else(|| {
            patterns.push(ready.shader.clone());
            patterns.len() - 1
        });
        if k >= MOST_SHADERS {
            return Err(format!("more than {MOST_SHADERS} pattern files in one scene"));
        }
        let at = knobs.len() as u32;
        knobs.extend(&ready.row);
        Ok((k as u32 + 1, at))
    };
    // Who gives a colour, and where: `ask`, or 0 for a curve in `tables`.
    let paint = |name: &String,
                 p: &s::Paint,
                 tables: &mut Tables,
                 patterns: &mut Vec<Arc<Shader>>,
                 knobs: &mut Vec<u32>|
     -> Result<(u32, u32), String> {
        match p {
            s::Paint::Even(c) => Ok((0, tables.add(curve(c)))),
            // Grey stands in for it; its rows are for each object, see `scene::paint`.
            s::Paint::Image(_) => Ok((0, tables.add(vec![0.5; CURVE as usize]))),
            s::Paint::Pattern(_) => ask(
                stage.dyes.get(name).ok_or("a checked scene has its patterns")?,
                patterns,
                knobs,
            ),
        }
    };
    // The same for how rough it is, and whether light paths go there.
    let rub = |name: &String,
               patterns: &mut Vec<Arc<Shader>>,
               knobs: &mut Vec<u32>|
     -> Result<Option<(u32, u32, bool)>, String> {
        let Some(ready) = stage.rubs.get(name) else { return Ok(None) };
        let (k, at) = ask(ready, patterns, knobs)?;
        Ok(Some((k, at, ready.middle() <= FOCUSES as f64)))
    };
    let mut losses: Vec<(usize, Vec<f64>)> = vec![];
    for (name, m) in &scene.materials {
        let mut w = [0u32; mat::STRIDE as usize];
        w[mat::ABSORBS as usize] = NONE;
        w[mat::PICTURE as usize] = NONE;
        let mut set = |k: u32, v: u32| w[k as usize] = v;
        match m {
            s::Material::Shader(_) => {
                let ready = stage.shaders.get(name).ok_or("a checked scene has its shaders")?;
                let k = shaders.iter().position(|s| Arc::ptr_eq(s, &ready.shader)).unwrap_or_else(
                    || {
                        shaders.push(ready.shader.clone());
                        shaders.len() - 1
                    },
                );
                if k >= MOST_SHADERS {
                    return Err(format!("more than {MOST_SHADERS} shader files in one scene"));
                }
                set(mat::KIND, mat::SHADER + k as u32);
                set(mat::FIRST, knobs.len() as u32);
                set(mat::SPREADS, ready.focuses() as u32);
                knobs.extend(&ready.row);
            }
            // `render` has put what they stand for in their place.
            s::Material::Plastic(_) | s::Material::Use(_) => {
                return Err("a material by name; resolve the scene first".into())
            }
            s::Material::Matte(m) => {
                let (k, at) = paint(name, &m.color, tables, patterns, knobs)?;
                set(mat::KIND, mat::MATTE);
                set(mat::PATTERN, k);
                set(mat::FIRST, at);
            }
            s::Material::Metal(m) => {
                let c = constants(m)?;
                let (n, k) = (per_nm(|nm| c.n.at(nm)), per_nm(|nm| c.k.at(nm)));
                if let Some((which, at, sharp)) = rub(name, patterns, knobs)? {
                    set(mat::KIND, mat::METAL);
                    set(mat::RUB, which);
                    set(mat::RUB_ASKED, at);
                    set(mat::SPREADS, sharp as u32);
                    let all = mirrors();
                    set(mat::LOSS, tables.add(all.iter().flat_map(by_knot).collect()));
                    set(
                        mat::LOSS_MEAN,
                        tables.add(all.iter().flat_map(|l| [l.mean, 0.0, 0.0]).collect()),
                    );
                    set(
                        mat::AGAIN,
                        tables
                            .add(all.iter().flat_map(|l| bounced_again(&n, &k, l.mean)).collect()),
                    );
                    set(mat::FIRST, tables.add(n));
                    set(mat::SECOND, tables.add(k));
                    materials.extend(w);
                    continue;
                }
                let roughness = m.roughness.even();
                let rough = roughness >= 1e-3;
                set(mat::KIND, if rough { mat::METAL } else { mat::MIRROR });
                if rough {
                    let loss = mirror_loss(Ggx { alpha: roughness });
                    set(mat::AGAIN, tables.add(bounced_again(&n, &k, loss.mean)));
                    set(mat::ALPHA, (roughness as f32).to_bits());
                    set(mat::LOSS_MEAN, (loss.mean as f32).to_bits());
                    losses.push((materials.len() + mat::LOSS as usize, by_knot(&loss)));
                }
                set(mat::FIRST, tables.add(n));
                set(mat::SECOND, tables.add(k));
            }
            s::Material::Glass(g) => {
                let index = g.index.as_ref().ok_or("a glass without an index")?.index()?;
                set(mat::KIND, mat::GLASS);
                set(mat::FIRST, tables.add(per_nm(|nm| index.at(nm))));
                set(mat::SPREADS, !matches!(index, Index::Constant(_)) as u32);
                if g.roughness >= 1e-3 {
                    let (blue, red) = (index.at(400.0), index.at(700.0));
                    set(mat::KIND, mat::FROSTED);
                    set(mat::ALPHA, (g.roughness as f32).to_bits());
                    set(mat::INDEX, ((0.5 * (blue + red)) as f32).to_bits());
                    set(
                        mat::SECOND,
                        tables.add(losses_by_index(Ggx { alpha: g.roughness }, red, blue)),
                    );
                    // The same question as in `look::material`.
                    set(
                        mat::SPREADS,
                        (g.roughness * (index.at(550.0) - 1.0).abs() < 2.0 * (blue - red).abs())
                            as u32,
                    );
                }
                if let Some(a) = &g.absorption {
                    set(mat::ABSORBS, tables.add(curve(a)));
                }
            }
            s::Material::Fog(_) => {
                return Err("fog, which the fast engine does not know yet".into())
            }
            s::Material::Snow(_) | s::Material::Flake(_) => {
                return Err("snow, which the fast engine does not know yet".into())
            }
            s::Material::Light(l) => {
                set(mat::KIND, mat::LIGHT);
                set(mat::FIRST, tables.add(light(&l.light)));
                set(mat::BOTH_SIDES, l.two_sided as u32);
            }
            s::Material::Glossy(g) => {
                let (k, at) = paint(name, &g.color, tables, patterns, knobs)?;
                set(mat::KIND, mat::PLASTIC);
                set(mat::PATTERN, k);
                set(mat::FIRST, at);
                set(mat::INDEX, (g.index as f32).to_bits());
                if let Some((which, at, _)) = rub(name, patterns, knobs)? {
                    let Some(Stuff::Coat { losses, .. }) = stage.worn(name) else {
                        return Err("a checked scene has its coats".into());
                    };
                    let all = spectra::host::map(losses.len(), |k| {
                        Coat::with(
                            g.index,
                            Ggx { alpha: grade(k) },
                            &losses[k].outside,
                            &losses[k].inside,
                        )
                    });
                    set(mat::RUB, which);
                    set(mat::RUB_ASKED, at);
                    set(
                        mat::SECOND,
                        tables.add(all.iter().flat_map(|c| c.let_in.clone()).collect()),
                    );
                    let rough = |c: &Coat| c.rough.clone().unwrap_or_default();
                    set(mat::LOSS, tables.add(all.iter().flat_map(|c| rough(c).0).collect()));
                    set(
                        mat::LOSS_MEAN,
                        tables.add(
                            all.iter().flat_map(|c| [rough(c).1, rough(c).2, c.inside]).collect(),
                        ),
                    );
                    materials.extend(w);
                    continue;
                }
                let roughness = g.roughness.even();
                let c = Coat::new(g.index, roughness);
                set(mat::SECOND, tables.add(c.let_in));
                set(mat::INSIDE, (c.inside as f32).to_bits());
                if let Some((lost, mean, crosses)) = c.rough {
                    let again = if mean > 1e-12 { (1.0 - crosses) / mean } else { 0.0 };
                    set(mat::ALPHA, (roughness as f32).to_bits());
                    set(mat::LOSS, tables.add(lost));
                    set(mat::LOSS_MEAN, (again as f32).to_bits());
                }
            }
            s::Material::Lacquered(x) => {
                let c = constants(&x.metal)?.under(x.index);
                let (n, k) = (per_nm(|nm| c.n.at(nm)), per_nm(|nm| c.k.at(nm)));
                let (metal_rough, coat_rough) =
                    (x.metal.roughness.even() >= 1e-3, x.roughness >= 1e-3);
                set(mat::KIND, mat::LACQUER);
                set(mat::INDEX, (x.index as f32).to_bits());
                let mut last = vec![0.0; CURVE as usize];
                if metal_rough {
                    let loss = mirror_loss(Ggx { alpha: x.metal.roughness.even() });
                    last = bounced_again(&n, &k, loss.mean);
                    set(mat::ALPHA, (x.metal.roughness.even() as f32).to_bits());
                    set(mat::LOSS_MEAN, (loss.mean as f32).to_bits());
                    set(mat::LOSS, tables.add(by_knot(&loss)));
                }
                if coat_rough {
                    let g = Ggx { alpha: x.roughness };
                    let (outside, inside) =
                        (interface_loss(g, x.index), interface_loss(g, 1.0 / x.index));
                    set(mat::INSIDE, (x.roughness as f32).to_bits());
                    last.extend([outside.mean, inside.mean, gets_in(x.index)]);
                    last.extend(by_knot(&outside));
                    last.extend(by_knot(&inside));
                }
                set(mat::AGAIN, tables.add(last));
                set(mat::FIRST, tables.add(n));
                set(mat::SECOND, tables.add(k));
            }
        }
        materials.extend(w);
    }
    for (at, l) in losses {
        materials[at] = tables.add(l);
    }

    Ok(materials)
}

pub fn per_nm(f: impl Fn(f64) -> f64) -> Vec<f64> {
    (0..CURVE).map(|i| f(LAMBDA_MIN + i as f64)).collect()
}

fn curve(c: &s::Curve) -> Vec<f64> {
    match c {
        s::Curve::Flat(v) => vec![*v; CURVE as usize],
        s::Curve::Rgb(v) => {
            let r = look::color::reflectance(*v);
            per_nm(|nm| r.at(nm))
        }
        s::Curve::Points(p) => {
            let t = Table::new(p.iter().map(|p| (p[0], p[1])));
            per_nm(|nm| t.at(nm))
        }
        s::Curve::Blackbody(kelvin) => {
            let b = look::color::Blackbody { kelvin: *kelvin };
            per_nm(|nm| b.at(nm))
        }
    }
}

/// Scaled to its luminance, as `render::stage` does.
pub fn light(l: &s::Light) -> Vec<f64> {
    let c = curve(&l.color);
    let luminance = c
        .iter()
        .enumerate()
        .map(|(i, v)| v * look::color::cmf(LAMBDA_MIN + i as f64)[1])
        .sum::<f64>()
        * look::color::K_M;
    c.iter().map(|v| v * l.nits / luminance).collect()
}

fn constants(m: &s::Metal) -> Result<ComplexIndex, String> {
    let of = |c: &Option<s::Curve>| match c {
        Some(s::Curve::Flat(v)) => Ok(Arc::new(*v) as Arc<dyn SpectralFn>),
        Some(s::Curve::Points(p)) => Ok(Arc::new(Table::new(p.iter().map(|p| (p[0], p[1])))) as _),
        _ => Err("a metal without its n and k".to_string()),
    };
    Ok(ComplexIndex { n: of(&m.n)?, k: of(&m.k)? })
}
