//! What surfaces do with light. Directions `o` and `i` point away from the
//! surface; z is the normal on the side of `o`.
//!
//! Each of `what` gets code of its own, so `what` is known while a kernel is
//! built. To add a kind: its words in `words::mat` and `scene`, `Matter::read`,
//! `scatter` (if it can be aimed from), `bounce`, and `polished`.

use super::*;
use kernel::bundle;

pub(super) fn cosine((x, y): (F, F)) -> V3 {
    let ((s, c), r) = (sin_cos_turns(y), x.sqrt());
    v3(r * c, r * s, (1.0 - x).max(0.0).sqrt())
}
pub(super) fn mirror(w: V3, m: V3) -> V3 {
    m * (2.0 * w.dot(m)) - w
}

/// Unpolarised, two clear media; `eta` is far over near.
pub(super) fn fresnel(c: F, eta: F) -> F {
    let c = c.clamp(0.0, 1.0);
    let c2t = 1.0 - (1.0 - c) * (1.0 + c) / (eta * eta);
    let ct = c2t.max(0.0).sqrt();
    let (s, p) = ((c - eta * ct) / (c + eta * ct), (eta * c - ct) / (eta * c + ct));
    select(c2t.le(0.0), f(1.0), 0.5 * (s * s + p * p))
}
/// A metal with index n + ik (Born & Wolf §14.2).
pub(super) fn fresnel_metal(c: F, n: F, k: F) -> F {
    let c = c.clamp(0.0, 1.0);
    let (c2, s2) = (c * c, (1.0 - c) * (1.0 + c));
    let t = n * n - k * k - s2;
    let nk = 2.0 * n * k;
    let r = (t * t + nk * nk).sqrt();
    let a = (0.5 * (r + t)).max(0.0).sqrt();
    let x = 2.0 * a * c;
    let rs = (r + c2 - x) / (r + c2 + x);
    let (q, y) = (c2 * r + s2 * s2, x * s2);
    0.5 * rs * (1.0 + (q - y) / (q + y))
}

pub(super) fn ggx_lambda(a: F, w: V3) -> F {
    0.5 * ((1.0 + a * a * (w.x * w.x + w.y * w.y) / (w.z * w.z)).sqrt() - 1.0)
}
pub(super) fn ggx_d(a: F, m: V3) -> F {
    let a2 = a * a;
    let t = (m.x * m.x + m.y * m.y) / a2 + m.z * m.z;
    1.0 / (PI * a2 * t * t)
}
/// Visible normals by spherical caps (Dupuy & Benyoub 2023).
pub(super) fn ggx_sample(a: F, o: V3, (x, y): (F, F)) -> V3 {
    let s = v3(a * o.x, a * o.y, o.z).normalized();
    let (sin, cos) = sin_cos_turns(x);
    let z = (1.0 - y) * (1.0 + s.z) - s.z;
    let r = ((1.0 - z) * (1.0 + z)).max(0.0).sqrt();
    let h = v3(r * cos, r * sin, z) + s;
    v3(a * h.x, a * h.y, h.z.max(1e-12)).normalized()
}

bundle! {
    /// A material's words, read once per hit.
    pub(super) struct Matter { kind: U, first: U, second: U, alpha: F, loss: U, loss_mean: F, again: U, spreads: B, both_sides: B, absorbs: U, index: F, inside: F, skin: Worn, /** its colour here, where a pattern or a picture may have a say */ dye: Dye, /** between which roughnesses it is here, where a pattern says so */ rub: Rub }
}
impl Matter {
    pub(super) fn read(at: U) -> Matter {
        let w = |k: u32| MATERIALS.at(at + k);
        Matter {
            kind: w(mat::KIND),
            first: w(mat::FIRST),
            second: w(mat::SECOND),
            alpha: w(mat::ALPHA).float_bits(),
            loss: w(mat::LOSS),
            loss_mean: w(mat::LOSS_MEAN).float_bits(),
            again: w(mat::AGAIN),
            spreads: w(mat::SPREADS).ne(0),
            both_sides: w(mat::BOTH_SIDES).ne(0),
            absorbs: w(mat::ABSORBS),
            index: w(mat::INDEX).float_bits(),
            inside: w(mat::INSIDE).float_bits(),
            skin: Worn::none(),
            dye: Dye::none(),
            rub: Rub::none(),
        }
    }
    /// What it reflects evenly, of matte and plastic.
    fn color(self, l: Lanes) -> S4 {
        self.dye.get().unwrap_or_else(|| l.curve(self.first))
    }
    /// Light one bounce drops, by cosine.
    pub(super) fn lost(self, mu: F) -> F {
        self.rub.between(KNOTS, |k| by_cosine(self.loss + k, mu))
    }
    /// Light a clear coat lets in, or out again, by cosine.
    fn let_in(self, mu: F) -> F {
        self.rub.between(KNOTS, |k| by_cosine(self.second + k, mu))
    }
}
/// A number for each wavelength, from a value in the middle and a slope.
fn on_line((at, slope): (F, F), x: S4) -> S4 {
    x.map(|x| at + slope * x)
}
/// Reads a table whose knots crowd towards grazing.
pub(super) fn by_cosine(table: U, mu: F) -> F {
    let x = mu.clamp(0.0, 1.0).sqrt() * (KNOTS - 1) as f32;
    let i = x.to_u().min(KNOTS - 2);
    let a = TABLES.at(table + i);
    a + (TABLES.at(table + i + 1) - a) * (x - i.to_f())
}

/// f·cos and density of what scatters: all but mirrors and clear glass.
/// `outside` says whether the normal points out of the glass. Under a coat
/// light goes by chance, from `seed`.
pub(super) fn scatter(
    what: u32,
    m: Matter,
    o: V3,
    i: V3,
    outside: B,
    l: Lanes,
    seed: U,
) -> (S4, F) {
    if let Some(k) = which(what) {
        let (v, _, _) = shaded(k, m, o, i, l);
        return (v, drawn_density(k, m, o, i, l));
    }
    if what == what::LACQUER {
        return lacquer(m, o, i, l, seed);
    }
    if what == what::FROSTED {
        return frosted(m, o, i, outside, l);
    }
    if what == what::MATTE {
        let up = i.z.gt(0.0) & o.z.gt(0.0);
        let c = select(up, i.z * (1.0 / PI), f(0.0));
        return (map(m.color(l), |r| r * c), c);
    }
    if what == what::PLASTIC {
        return plastic(m, o, i, l);
    }
    call(
        "scatter",
        |(m, o, i, l): (Matter, V3, V3, Lanes)| {
            pick(
                i.z.le(0.0) | o.z.le(0.0),
                || (all(0.0), f(0.0)),
                || {
                    let h = (o + i).normalized();
                    let (a, q, cos) = (m.alpha, m.lost(o.z), o.dot(h));
                    let (lo, li, d) = (ggx_lambda(a, o), ggx_lambda(a, i), ggx_d(a, h));
                    let single = d / ((1.0 + lo + li) * 4.0 * o.z);
                    let again = select(
                        m.loss_mean.gt(1e-12),
                        q * m.lost(i.z) / (PI * m.loss_mean) * i.z,
                        f(0.0),
                    );
                    let (n, k, tint) = (
                        l.curve(m.first),
                        l.curve(m.second),
                        m.rub.between(CURVE, |k| l.curve(m.again + k)),
                    );
                    let value = std::array::from_fn(|j| {
                        fresnel_metal(cos, n[j], k[j]) * single + tint[j] * again
                    });
                    // Visible normals: G1·D·(o·h)/o.z over 4(o·h).
                    (value, (1.0 - q) * d / ((1.0 + lo) * 4.0 * o.z) + q * i.z * (1.0 / PI))
                },
            )
        },
        (m, o, i, l),
    )
}

/// Colour under a clear coat. What the coat reflects, and what it lets in,
/// which the base scatters evenly, the coat sending some back each time. The
/// base forgets where light came from, so the sum of all trips is a product of
/// what gets in on one way and out on the other, exactly, polished or not.
fn plastic(m: Matter, o: V3, i: V3, l: Lanes) -> (S4, F) {
    call(
        "plastic",
        |(m, o, i, l): (Matter, V3, V3, Lanes)| {
            pick(
                i.z.le(0.0) | o.z.le(0.0),
                || (all(0.0), f(0.0)),
                || {
                    let (into, out) = (m.let_in(i.z), m.let_in(o.z));
                    let even = i.z * (1.0 / PI);
                    let base = even * into * out / (m.index * m.index);
                    let (coat, density) = pick(
                        m.alpha.eq(0.0),
                        || (f(0.0), f(0.0)),
                        || {
                            let h = (o + i).normalized();
                            let (a, q, cos) = (m.alpha, m.lost(o.z), o.dot(h));
                            let (lo, li, d) = (ggx_lambda(a, o), ggx_lambda(a, i), ggx_d(a, h));
                            (
                                fresnel(cos, m.index) * d / ((1.0 + lo + li) * 4.0 * o.z)
                                    + q * m.lost(i.z) * m.loss_mean * even,
                                d / ((1.0 + lo) * 4.0 * o.z),
                            )
                        },
                    );
                    let color = m.color(l);
                    (
                        color.map(|c| coat + c * base / (1.0 - c * m.inside)),
                        (1.0 - out) * density + out * even,
                    )
                },
            )
        },
        (m, o, i, l),
    )
}

/// Density of `i` as both sides of a route work it out: one path may have split
/// its colours where the other has not, so by the first alone.
pub(super) fn density(what: u32, m: Matter, o: V3, i: V3, outside: B, l: Lanes) -> F {
    match what {
        k if k >= what::COUNT => drawn_density(k - what::COUNT, m, o, i, l),
        what::LACQUER => lacquer_density(m, o, i),
        what::FROSTED => frosted(m, o, i, outside, l.hero(b(true))).1,
        _ => scatter(what, m, o, i, outside, l, u(0)).1,
    }
}

bundle! {
    /// Rough glass as a direction meets it, for four wavelengths.
    struct Face { /** index beyond over index here */ eta: S4, /** by how far the index is from the middle */ x: S4, /** the loss, which is the chance to put light back */ lost: S4, near: S4, far: S4, /** share of what is put back that crosses */ crosses: S4 }
}
/// Loss by cosine on one side of rough glass, as value and slope.
fn face_loss(m: Matter, outside: B, mu: F) -> (F, F) {
    let x = mu.clamp(0.0, 1.0).sqrt() * (KNOTS - 1) as f32;
    let i = x.to_u().min(KNOTS - 2);
    let at = m.second + mat::LOSSES + i * 4 + select(outside, u(0), u(2));
    let read = |k: u32| {
        let a = TABLES.at(at + k);
        a + (TABLES.at(at + (4 + k)) - a) * (x - i.to_f())
    };
    (read(0), read(1))
}
impl Face {
    fn new(m: Matter, mu: F, outside: B, l: Lanes) -> Face {
        let n = l.curve(m.first);
        let x = map(n, |n| n - m.index);
        let mean =
            |k: u32| on_line((TABLES.at(m.second + 2 * k), TABLES.at(m.second + (2 * k + 1))), x);
        let (out, inn, pass) = (mean(0), mean(1), mean(2));
        let pick4 = |a: S4, b: S4| zip(a, b, |a, b| select(outside, a, b));
        let (eta, near, far) =
            (map(n, |n| select(outside, n, 1.0 / n)), pick4(out, inn), pick4(inn, out));
        let pass = zip(pass, eta, |p, e| select(outside, p, p * e * e));
        let crosses = std::array::from_fn(|k| {
            select(near[k].gt(1e-12), pass[k] * near[k].min(far[k]) / near[k].max(1e-12), f(0.0))
        });
        Face { eta, x, lost: on_line(face_loss(m, outside, mu), x), near, far, crosses }
    }
}

/// Rough glass, `look::interface` for four wavelengths. Every one of them could
/// have chosen this direction, so all share the mean density. Where colours part
/// at once, refraction is not in it: `bounce` follows that as if it were clear.
fn frosted(m: Matter, o: V3, i: V3, outside: B, l: Lanes) -> (S4, F) {
    call(
        "frosted",
        |(m, o, i, outside, l): (Matter, V3, V3, B, Lanes)| {
            // Turned over where `o` is below, so that it is on the normal's side.
            let under = o.z.lt(0.0);
            let (o, i, outside) =
                (select(under, -o, o), select(under, -i, i), select(under, !outside, outside));
            pick(
                o.z.eq(0.0) | i.z.eq(0.0),
                || (all(0.0), f(0.0)),
                || {
                    let t = Face::new(m, o.z, outside, l);
                    let a = m.alpha;
                    let (lo, li) = (ggx_lambda(a, o), ggx_lambda(a, i));
                    let cos = i.z.abs() * (1.0 / PI);
                    let back = i.z.gt(0.0);
                    let put =
                        on_line(face_loss(m, select(back, outside, !outside), i.z.abs()), t.x);
                    let (v, p) = pick(
                        back,
                        || {
                            let h = (o + i).normalized();
                            let d = ggx_d(a, h) / (4.0 * o.z);
                            let r = map(t.eta, |e| fresnel(o.dot(h), e));
                            let v: S4 = std::array::from_fn(|k| {
                                r[k] * d / (1.0 + lo + li)
                                    + (1.0 - t.crosses[k]) * t.lost[k] * put[k]
                                        / t.near[k].max(1e-12)
                                        * cos
                            });
                            let p: S4 = std::array::from_fn(|k| {
                                (1.0 - t.lost[k]) * r[k] * d / (1.0 + lo)
                                    + t.lost[k] * (1.0 - t.crosses[k]) * cos
                            });
                            (v, p)
                        },
                        || {
                            let v: S4 = std::array::from_fn(|k| {
                                t.crosses[k] * t.lost[k] * put[k]
                                    / (t.far[k].max(1e-12) * t.eta[k] * t.eta[k])
                                    * cos
                            });
                            let p: S4 = std::array::from_fn(|k| t.lost[k] * t.crosses[k] * cos);
                            pick(
                                m.spreads,
                                || (v, p),
                                || {
                                    let one = |k: usize| {
                                        let e = t.eta[k];
                                        let h = (o + i * e).normalized();
                                        let h = h * f(1.0).with_sign(h.z);
                                        let (om, im) = (o.dot(h), -i.dot(h));
                                        let j = (1.0 - fresnel(om, e)) * ggx_d(a, h) * om * im
                                            / (o.z * (om - e * im) * (om - e * im));
                                        let j = select(om.gt(0.0) & im.gt(0.0), j, f(0.0));
                                        (
                                            v[k] + j / (1.0 + lo + li),
                                            p[k] + (1.0 - t.lost[k]) * j * e * e / (1.0 + lo),
                                        )
                                    };
                                    let all = [one(0), one(1), one(2), one(3)];
                                    (all.map(|a| a.0), all.map(|a| a.1))
                                },
                            )
                        },
                    );
                    (v, mean(p))
                },
            )
        },
        (m, o, i, outside, l),
    )
}

/// A direction from rough glass: put back, reflected or refracted, as one of the
/// wavelengths likes it.
fn through_frosted(m: Matter, o: V3, outside: B, l: Lanes, rng: Rng) -> Bounce {
    let t = Face::new(m, o.z, outside, l);
    let choice = rng.one(3) * 4.0;
    let j = choice.to_u().min(3);
    let own = |v: S4| select(j.eq(0), v[0], select(j.eq(1), v[1], select(j.eq(2), v[2], v[3])));
    let (eta, side) = (own(t.eta), rng.one(6));
    let (i, bent, h) = pick(
        (choice - j.to_f()).lt(own(t.lost)),
        || {
            let d = cosine(rng.pair(2));
            (select(side.lt(own(t.crosses)), v3(d.x, d.y, -d.z), d), b(false), d)
        },
        || {
            let h = ggx_sample(m.alpha, o, rng.pair(2));
            let c = o.dot(h);
            let bent = side.ge(fresnel(c, eta));
            // Where colours part, it is the first that goes on.
            let e = select(m.spreads, t.eta[0], eta);
            let c2t = 1.0 - (1.0 - c) * (1.0 + c) / (e * e);
            let through = (h * (c / e - c2t.max(0.0).sqrt()) - o * (1.0 / e)).normalized();
            let i = select(bent, through, mirror(o, h));
            // On the wrong side, or nowhere to go: the loss puts that light back.
            let good = select(bent, i.z.lt(0.0) & c2t.gt(0.0), i.z.gt(0.0));
            (select(good, i, v3(0.0, 0.0, 0.0)), bent, h)
        },
    );
    pick(
        i.z.eq(0.0),
        || Bounce { ok: b(false), i: o, weight: all(0.0), pdf: f(0.0), splits: b(false) },
        || {
            pick(
                bent & m.spreads,
                || {
                    let r = map(t.eta, |e| fresnel(o.dot(h), e));
                    let chance = mean(zip(t.lost, r, |q, r| (1.0 - q) * (1.0 - r)));
                    let (lo, li) = (ggx_lambda(m.alpha, o), ggx_lambda(m.alpha, i));
                    let w = (1.0 - r[0]) * (1.0 + lo)
                        / ((1.0 + lo + li) * chance * t.eta[0] * t.eta[0]);
                    Bounce { ok: b(true), i, weight: all(w), pdf: f(0.0), splits: b(true) }
                },
                || {
                    let (v, pdf) = frosted(m, o, i, outside, l);
                    Bounce {
                        ok: pdf.gt(0.0),
                        i,
                        weight: map(v, |v| v / pdf),
                        pdf,
                        splits: b(false),
                    }
                },
            )
        },
    )
}

bundle! {
    /// `pdf` is 0 for a mirror direction, and `ok` false when light is absorbed.
    pub(super) struct Bounce { ok: B, i: V3, weight: S4, pdf: F, splits: B }
}

pub(super) fn bounce(what: u32, m: Matter, o: V3, outside: B, l: Lanes, rng: Rng) -> Bounce {
    let no = b(false);
    match what {
        k if k >= what::COUNT => drawn(k - what::COUNT, m, o, l, rng).0,
        what::MATTE => {
            let i = cosine(rng.pair(2));
            Bounce { ok: i.z.gt(0.0), i, weight: m.color(l), pdf: i.z * (1.0 / PI), splits: no }
        }
        what::METAL => {
            let i = pick(
                rng.one(3).lt(m.lost(o.z)),
                || cosine(rng.pair(2)),
                || mirror(o, ggx_sample(m.alpha, o, rng.pair(2))),
            );
            let (v, pdf) = scatter(what, m, o, i, outside, l, u(0));
            Bounce { ok: pdf.gt(0.0), i, weight: map(v, |v| v / pdf), pdf, splits: no }
        }
        what::FROSTED => through_frosted(m, o, outside, l, rng),
        what::LACQUER => lacquer_bounce(m, o, l, rng),
        what::PLASTIC => {
            // The coat as often as it reflects, else the base.
            let coat = !rng.one(3).lt(m.let_in(o.z));
            let polished = m.alpha.eq(0.0);
            let i = pick(
                coat & !polished,
                || mirror(o, ggx_sample(m.alpha, o, rng.pair(2))),
                || cosine(rng.pair(2)),
            );
            pick(
                coat & polished,
                || Bounce {
                    ok: b(true),
                    i: v3(-o.x, -o.y, o.z),
                    weight: all(fresnel(o.z, m.index) / (1.0 - m.let_in(o.z))),
                    pdf: f(0.0),
                    splits: no,
                },
                || {
                    let (v, pdf) = plastic(m, o, i, l);
                    Bounce { ok: pdf.gt(0.0), i, weight: map(v, |v| v / pdf), pdf, splits: no }
                },
            )
        }
        _ => pick(
            m.kind.eq(mat::MIRROR),
            || {
                let (n, k) = (l.curve(m.first), l.curve(m.second));
                Bounce {
                    ok: b(true),
                    i: v3(-o.x, -o.y, o.z),
                    weight: zip(n, k, |n, k| fresnel_metal(o.z, n, k)),
                    pdf: f(0.0),
                    splits: no,
                }
            },
            || {
                let eta = map(l.curve(m.first), |n| select(outside, n, 1.0 / n));
                let r = map(eta, |e| fresnel(o.z, e));
                let r_mean = mean(r);
                pick(
                    rng.one(3).lt(r_mean),
                    || Bounce {
                        ok: b(true),
                        i: v3(-o.x, -o.y, o.z),
                        weight: map(r, |r| r / r_mean),
                        pdf: f(0.0),
                        splits: no,
                    },
                    || {
                        let e = eta[0];
                        let c2t = 1.0 - (1.0 - o.z) * (1.0 + o.z) / (e * e);
                        let i = v3(-o.x / e, -o.y / e, -c2t.max(0.0).sqrt()).normalized();
                        // Radiance is squeezed by the index squared on the way in, and back on the way out.
                        let w = (1.0 - r[0]) / ((1.0 - r_mean) * e * e);
                        Bounce {
                            ok: c2t.gt(0.0),
                            i,
                            weight: all(w),
                            pdf: f(0.0),
                            splits: m.spreads,
                        }
                    },
                )
            },
        ),
    }
}

/// Kinds that never do, known while a kernel is built.
pub(super) fn never_polished(what: u32) -> bool {
    what == what::MATTE || what == what::PLASTIC || what >= what::COUNT && !needs().sharp_shaders
}
/// Whether light paths come by way of it.
pub(super) fn polished(what: u32, m: Matter) -> B {
    match what {
        k if k >= what::COUNT => {
            if needs().sharp_shaders {
                m.spreads
            } else {
                b(false)
            }
        }
        what::MATTE | what::PLASTIC => b(false),
        what::CLEAR => b(true),
        what::LACQUER => m.alpha.le(FOCUSES) & m.inside.le(FOCUSES),
        what::METAL if needs().rubs => select(m.rub.on(), m.spreads, m.alpha.le(FOCUSES)),
        _ => m.alpha.le(FOCUSES),
    }
}
