//! Materials that came in as shader files. `shader` made them into functions
//! of this language; here they get what they ask for and take their place
//! beside our own. Each file is one more of `what`, so its code is compiled
//! into the loop and rays that meet it are shaded together.

use super::*;
use kernel::{ir, Value};
use shader::door::{Stage, KEPT};
use std::sync::Arc;

/// Numbers of the shaders' materials.
const KNOBS: &str = "knobs";
/// Shaders one scene can hold: what fits beside `what` in a primitive's word.
pub const MOST: usize = (16 - what::COUNT) as usize;

std::thread_local! { static SHADERS: std::cell::RefCell<Vec<Arc<shader::Shader>>> = const { std::cell::RefCell::new(vec![]) }; }
pub(super) fn wear(s: &[Arc<shader::Shader>]) {
    SHADERS.with(|x| *x.borrow_mut() = s.to_vec());
}
/// Those that are materials. Patterns come after them, then the sky's, then the lens.
pub(super) fn how_many() -> u32 {
    all_of_them() - needs().patterns - needs().shader_sky as u32 - needs().shader_lens as u32
}
fn all_of_them() -> u32 {
    SHADERS.with(|s| s.borrow().len() as u32)
}
fn has(k: u32, s: Stage) -> bool {
    SHADERS.with(|x| x.borrow()[k as usize].stage(s).is_some())
}
/// Which shader a kind of matter is, if it is one.
pub(super) fn which(what: u32) -> Option<u32> {
    what.checked_sub(what::COUNT)
}

/// What a stage gives, and whether it came through.
fn stage<A: Value, R: Value>(k: u32, s: Stage, a: A) -> Option<(R, B)> {
    let shader = SHADERS.with(|x| x.borrow()[k as usize].clone());
    let f = shader.stage(s)?;
    // The turns its loops had left are for whoever counts work, not for this one.
    let (r, _, good): (R, U, B) =
        kernel::call_made(&format!("{}_{k}", f.name), f, &[(KNOBS, ir::Ty::U32)], a);
    Some((r, good))
}

bundle! {
    /// What a shader's `surface` found at a place, for `eval` and `sample`.
    pub(super) struct Skin { kept: [F; KEPT as usize], /** no trap so far */ good: B }
}
impl Skin {
    fn bare() -> Skin {
        Skin { kept: [f(0.0); KEPT as usize], good: b(true) }
    }
}
/// Words that exist only in kernels for scenes with shaders.
#[derive(Clone, Copy)]
pub(super) struct Worn(Option<Skin>);
impl Value for Worn {
    fn types(out: &mut Vec<ir::Ty>) {
        if how_many() > 0 {
            Skin::types(out);
        }
    }
    fn put(&self, out: &mut Vec<ir::Id>) {
        if how_many() > 0 {
            self.get().put(out);
        }
    }
    fn take(from: &mut dyn Iterator<Item = ir::Id>) -> Self {
        Worn((how_many() > 0).then(|| Skin::take(from)))
    }
}
impl Worn {
    pub(super) fn none() -> Worn {
        Worn((how_many() > 0).then(Skin::bare))
    }
    fn get(self) -> Skin {
        self.0.expect("only asked for where there are shaders")
    }
}

/// Whether a surface of ours may have another colour elsewhere.
fn dyes() -> bool {
    needs().patterns > 0 || needs().pictures
}
/// A colour that exists only in kernels for scenes with patterns or pictures.
#[derive(Clone, Copy)]
pub(super) struct Dye(Option<S4>);
impl Value for Dye {
    fn types(out: &mut Vec<ir::Ty>) {
        if dyes() {
            S4::types(out);
        }
    }
    fn put(&self, out: &mut Vec<ir::Id>) {
        if let Some(c) = &self.0 {
            c.put(out);
        }
    }
    fn take(from: &mut dyn Iterator<Item = ir::Id>) -> Self {
        Dye(dyes().then(|| S4::take(from)))
    }
}
impl Dye {
    pub(super) fn none() -> Dye {
        Dye(dyes().then(|| all(0.0)))
    }
    pub(super) fn get(self) -> Option<S4> {
        self.0
    }
}
/// Matte or plastic with its colour at this place, and whether a pattern failed
/// to say. A pattern sees the normal the surface is shaded with.
pub(super) fn dyed(
    what: u32,
    m: Matter,
    hit: Hit,
    n: Near,
    time: Time,
    l: Lanes,
) -> (Matter, Lost) {
    let (m, dull) = rubbed(what, m, hit, n.prim, time);
    if !dyes() || what != what::MATTE && what != what::PLASTIC {
        return (m, dull);
    }
    let (color, lost) = call(
        "dyed",
        |((m, at, n, time), (p, ns), l): ((Matter, U, Near, Time), (V3, V3), Lanes)| {
            let plain = || l.curve(m.first);
            let ours = || {
                (
                    if needs().pictures {
                        let row = MATERIALS.at(at + mat::PICTURE);
                        pick(row.eq(NONE), plain, || painted(row, (p, ns), n, time, l))
                    } else {
                        plain()
                    },
                    Lost::none(),
                )
            };
            if needs().patterns == 0 {
                return ours();
            }
            let which = MATERIALS.at(at + mat::PATTERN);
            let mut out = pick(which.eq(0), ours, || (all(0.0), Lost::none()));
            for k in (0..needs().patterns).filter(|k| has(how_many() + k, Stage::Color)) {
                out = pick(
                    which.eq(k + 1),
                    || {
                        let own = own(m.again, p, ns, n.prim, time);
                        let k = how_many() + k;
                        let (c, good) = stage(
                            k,
                            Stage::Color,
                            (
                                (m.first, own.p, own.n),
                                (f(0.0), f(0.0)),
                                (own.wide, time.seconds()),
                                nm(l),
                            ),
                        )
                        .expect("a pattern that colours has one");
                        (c, Lost::none().by(k, !good))
                    },
                    || out,
                );
            }
            out
        },
        ((m, hit.material, n, time), (hit.p, hit.ns), l),
    );
    (Matter { dye: Dye(Some(color)), ..m }, dull.or(lost))
}

/// Between which of the roughnesses that were worked out a place is. Exists only
/// in kernels for scenes with patterns that say how rough something is.
#[derive(Clone, Copy)]
pub(super) struct Rub(Option<(B, F)>);
impl Value for Rub {
    fn types(out: &mut Vec<ir::Ty>) {
        if needs().rubs {
            <(B, F)>::types(out);
        }
    }
    fn put(&self, out: &mut Vec<ir::Id>) {
        if let Some(r) = &self.0 {
            r.put(out);
        }
    }
    fn take(from: &mut dyn Iterator<Item = ir::Id>) -> Self {
        Rub(needs().rubs.then(|| <(B, F)>::take(from)))
    }
}
impl Rub {
    pub(super) fn none() -> Rub {
        Rub(needs().rubs.then(|| (b(false), f(0.0))))
    }
    /// Whether a pattern says how rough this is.
    pub(super) fn on(self) -> B {
        self.0.map_or(b(false), |r| r.0)
    }
    /// What `read` finds at the grade below, blended with the grade above, which
    /// is `step` further on.
    pub(super) fn between<T: Mix>(self, step: u32, read: impl Fn(U) -> T) -> T {
        let low = read(u(0));
        let Some((on, x)) = self.0 else { return low };
        pick(on, || low.clone().mix(read(u(step)), x), || low.clone())
    }
}
pub(super) trait Mix: Value + Clone {
    fn mix(self, to: Self, x: F) -> Self;
}
impl Mix for F {
    fn mix(self, to: F, x: F) -> F {
        self + (to - self) * x
    }
}
impl Mix for S4 {
    fn mix(self, to: S4, x: F) -> S4 {
        zip(self, to, |a, b| a + (b - a) * x)
    }
}

/// Metal or plastic as rough as a pattern says it is here, and whether that failed.
fn rubbed(what: u32, m: Matter, hit: Hit, prim: U, time: Time) -> (Matter, Lost) {
    if !needs().rubs || what != what::METAL && what != what::PLASTIC {
        return (m, Lost::none());
    }
    let at = ((m, hit.material), (prim, time), (hit.p, hit.ns));
    if what == what::METAL {
        call("rubbed_metal", rub_at::<true>, at)
    } else {
        call("rubbed_coat", rub_at::<false>, at)
    }
}
fn rub_at<const METAL: bool>(
    ((m, at), (prim, time), (p, n)): ((Matter, U), (U, Time), (V3, V3)),
) -> (Matter, Lost) {
    let which = MATERIALS.at(at + mat::RUB);
    pick(
        which.eq(0),
        || (m, Lost::none()),
        || {
            let own = own(MATERIALS.at(at + mat::RUB_HOME), p, n, prim, time);
            let mut out = (f(0.0), Lost::none());
            for k in (0..needs().patterns).filter(|k| has(how_many() + k, Stage::Number)) {
                out = pick(
                    which.eq(k + 1),
                    || {
                        let k = how_many() + k;
                        let (v, good) = stage(
                            k,
                            Stage::Number,
                            (
                                (MATERIALS.at(at + mat::RUB_ASKED), own.p, own.n),
                                (f(0.0), f(0.0)),
                                (own.wide, time.seconds()),
                            ),
                        )
                        .expect("a pattern with a number has one");
                        (v, Lost::none().by(k, !good))
                    },
                    || out,
                );
            }
            let (v, lost): (F, Lost) = out;
            // As in `look::worn`: held in bounds, then the grade below and how far to the next.
            let smoothest = look::worn::SMOOTHEST as f32;
            let alpha = select(v.gt(smoothest), v.min(1.0), f(smoothest));
            let x = alpha.sqrt() * (GRADES - 1) as f32;
            let k = x.to_u().min(GRADES - 2);
            let x = x - k.to_f();
            let row = m.loss_mean.bits() + k * mat::GRADED;
            let graded = |i: u32| {
                let a = TABLES.at(row + i);
                a + (TABLES.at(row + (i + mat::GRADED)) - a) * x
            };
            let m = Matter { alpha, loss: m.loss + k * KNOTS, rub: Rub(Some((b(true), x))), ..m };
            let mean = graded(0);
            (
                if METAL {
                    Matter { loss_mean: mean, again: m.again + k * CURVE, ..m }
                } else {
                    Matter {
                        second: m.second + k * KNOTS,
                        loss_mean: select(
                            mean.gt(1e-12),
                            (1.0 - graded(1)) / mean.max(1e-12),
                            f(0.0),
                        ),
                        inside: graded(2),
                        ..m
                    }
                },
                lost,
            )
        },
    )
}

/// Which shader last lost a path's light, plus one; 0 for none. Exists only in
/// kernels for scenes with shaders, the sky's included.
#[derive(Clone, Copy)]
pub(super) struct Lost(Option<U>);
impl Value for Lost {
    fn types(out: &mut Vec<ir::Ty>) {
        if all_of_them() > 0 {
            U::types(out);
        }
    }
    fn put(&self, out: &mut Vec<ir::Id>) {
        if let Some(u) = self.0 {
            u.put(out);
        }
    }
    fn take(from: &mut dyn Iterator<Item = ir::Id>) -> Self {
        Lost((all_of_them() > 0).then(|| U::take(from)))
    }
}
impl Lost {
    pub(super) fn none() -> Lost {
        Lost((all_of_them() > 0).then(|| u(0)))
    }
    pub(super) fn by(self, k: u32, lost: B) -> Lost {
        Lost(self.0.map(|was| select(lost, u(k + 1), was)))
    }
    /// The later of two.
    pub(super) fn or(self, last: Lost) -> Lost {
        Lost(self.0.zip(last.0).map(|(a, b)| select(b.eq(0), a, b)))
    }
}

/// How many samples of a pixel lost light to a shader, and to which last, plus
/// one. Exists only in kernels for scenes with shaders, as it costs others 2%.
#[derive(Clone, Copy)]
pub(super) struct Losses(Option<(F, F)>);
impl Value for Losses {
    fn types(out: &mut Vec<ir::Ty>) {
        if all_of_them() > 0 {
            <(F, F)>::types(out);
        }
    }
    fn put(&self, out: &mut Vec<ir::Id>) {
        if let Some(v) = self.0 {
            v.put(out);
        }
    }
    fn take(from: &mut dyn Iterator<Item = ir::Id>) -> Self {
        Losses((all_of_them() > 0).then(|| <(F, F)>::take(from)))
    }
}
impl Losses {
    pub(super) fn none() -> Losses {
        Losses((all_of_them() > 0).then(|| (f(0.0), f(0.0))))
    }
    /// None in kernels for scenes without shaders.
    pub(super) fn get(self) -> Option<(F, F)> {
        self.0
    }
    pub(super) fn and(self, p: Lost) -> Losses {
        Losses(self.0.zip(p.0).map(|((n, who), k)| {
            (n + select(k.ne(0), f(1.0), f(0.0)), select(k.ne(0), k.to_f(), who))
        }))
    }
}

/// `m` and the normal as the shader makes them at this place. In the space of
/// the shape itself, where it stays put however the shape moves.
pub(super) fn dress(k: u32, m: Matter, hit: Hit, prim: U, time: Time) -> (Matter, Hit) {
    let Own { p: own, n: ns, wide, rows: [x, y, z], size } =
        own(m.second, hit.p, hit.ns, prim, time);
    type Out = ([F; KEPT as usize], V3);
    let Some(((kept, t), good)) = stage::<_, Out>(
        k,
        Stage::Surface,
        ((m.first, own, ns), (f(0.0), f(0.0)), (wide, time.seconds())),
    ) else {
        return (Matter { skin: Worn(Some(Skin::bare())), ..m }, hit);
    };
    let t = (x * t.x + y * t.y + z * t.z) * size;
    let t = moved(prim, time, t, |at| at.turn_out(t)).normalized();
    // Never past the horizon of the true surface.
    let ns = select(t.dot(hit.ng).gt(0.05), t, hit.ns);
    (Matter { skin: Worn(Some(Skin { kept, good })), ..m }, Hit { ns, ..hit })
}

/// A place and a direction there, as the shape itself has them.
struct Own {
    p: V3,
    n: V3,
    /** as wide as a pixel is at this distance from the eye, on whatever path */
    wide: F,
    /** what turns places so */
    rows: [V3; 3],
    /** the shape's scale */
    size: F,
}
/// `home` is where the rows are that turn places so.
fn own(home: U, p: V3, n: V3, prim: U, time: Time) -> Own {
    let far = p.length();
    let (p, n) = moved(prim, time, (p, n), |at| (at.back(p), at.turn_back(n)));
    let w = |k: u32| TABLES.at(home + k);
    let row = |k: u32| (v3(w(k * 4), w(k * 4 + 1), w(k * 4 + 2)), w(k * 4 + 3));
    let [(x, a), (y, b_), (z, c)] = [0, 1, 2].map(row);
    // The rows are turned, and as long as one over the shape's scale.
    let size = 1.0 / x.dot(x).sqrt();
    let wide =
        far * CAMERA.at(cam::WIDTH) / (CAMERA.at(cam::BACK) * ARGS.at(arg::WIDTH).to_f()) * size;
    Own {
        p: v3(x.dot(p) + a, y.dot(p) + b_, z.dot(p) + c),
        n: v3(x.dot(n), y.dot(n), z.dot(n)) * size,
        wide,
        rows: [x, y, z],
        size,
    }
}

/// Whether any material gives off light of its own.
pub(super) fn any_glow() -> bool {
    (0..how_many()).any(|k| has(k, Stage::Glow))
}
pub(super) fn glows(k: u32) -> bool {
    has(k, Stage::Glow)
}
/// Whether it does anything with light that comes to it.
pub(super) fn scatters(k: u32) -> bool {
    has(k, Stage::Eval)
}
/// Light that shader `k` gives off at `p`, where the shape faces `n`, towards
/// `d`, and whether it came through. Its normal is the true one: light paths
/// start at places that know no other.
#[allow(clippy::too_many_arguments)]
pub(super) fn glow_of(
    k: u32,
    m: Matter,
    p: V3,
    n: V3,
    prim: U,
    time: Time,
    d: V3,
    l: Lanes,
) -> (S4, B) {
    let own = own(m.second, p, n, prim, time);
    let (s, t) = n.tangents();
    stage(
        k,
        Stage::Glow,
        (
            (m.first, own.p, own.n),
            (f(0.0), f(0.0)),
            (own.wide, time.seconds()),
            (nm(l), v3(d.dot(s), d.dot(t), d.dot(n))),
        ),
    )
    .expect("asked of those that glow")
}
/// Light that a lamp gives off, whichever kind it is.
pub(super) fn lamp_light(
    m: Matter,
    p: V3,
    n: V3,
    prim: U,
    time: Time,
    d: V3,
    l: Lanes,
) -> (S4, Lost) {
    let ours = || (l.curve(m.first), Lost::none());
    if !any_glow() {
        return ours();
    }
    call(
        "lamp_light",
        |((m, prim, time), (p, n, d), l): ((Matter, U, Time), (V3, V3, V3), Lanes)| {
            let mut out = pick(
                m.kind.eq(mat::LIGHT),
                || (l.curve(m.first), Lost::none()),
                || (all(0.0), Lost::none()),
            );
            for k in (0..how_many()).filter(|&k| glows(k)) {
                out = pick(
                    m.kind.eq(mat::SHADER + k),
                    || {
                        let (e, good) = glow_of(k, m, p, n, prim, time, d, l);
                        (e, Lost::none().by(k, !good))
                    },
                    || out,
                );
            }
            out
        },
        ((m, prim, time), (p, n, d), l),
    )
}
/// Light of the shader's sky along `d`.
pub(super) fn sky_light(d: V3, time: Time, l: Lanes) -> (S4, Lost) {
    let k = how_many() + needs().patterns;
    let (e, good) =
        stage(k, Stage::Sky, (ARGS.at(arg::SKY), d, time.seconds(), nm(l))).expect("a sky has one");
    (e, Lost::none().by(k, !good))
}

/// The shader's lens at a point of the film, in metres right and up, and
/// whether it came through.
pub(super) fn leaves((x, y): (F, F), uv: (F, F), l: Lanes) -> (Sent, B) {
    let c = |k: u32| CAMERA.at(k);
    let asked = ((c(cam::WIDTH), c(cam::HEIGHT)), v3(c(cam::FOCAL), c(cam::RADIUS), c(cam::FOCUS)));
    let ((o, d, weight), good): ((V3, V3, F), B) = stage(
        all_of_them() - 1,
        Stage::Ray,
        ((LENS.at(shader::lens::map::KNOBS).bits(), (x, y), asked), nm(l), uv),
    )
    .expect("a lens has one");
    // Of length one, or none where it is blocked.
    (Sent { ok: good & (d.x.abs() + d.y.abs() + d.z.abs()).gt(0.0), o, d, weight }, good)
}
pub(super) fn lens_lost(good: B) -> Lost {
    Lost::none().by(all_of_them() - 1, !good)
}

bundle! { /** `shader::lens`'s `bend`. */ struct Bend { ok: B, r: Sent, far: F, off: (F, F), u: (F, F), v: (F, F) } }
fn bend(q: V3, film: (F, F), uv: (F, F), l: Lanes) -> Bend {
    call(
        "bend",
        |(q, (x, y), uv, l): (V3, (F, F), (F, F), Lanes)| {
            let (r, _) = leaves((x, y), uv, l);
            let (s, t) = r.d.tangents();
            let h = CAMERA.at(cam::WIDTH) * shader::lens::APART;
            let mut ok = r.ok;
            let mut way = |a: (F, F), b_: (F, F)| {
                let mut meets = |f: (F, F)| {
                    let (m, _) = leaves(f, uv, l);
                    let down = m.d.dot(r.d);
                    ok = ok & m.ok & down.gt(0.0);
                    m.o + m.d * ((q - m.o).dot(r.d) / down) - q
                };
                let d = (meets(a) - meets(b_)) * (0.5 / h);
                (d.dot(s), d.dot(t))
            };
            let u = way((x + h, y), (x - h, y));
            let v = way((x, y + h), (x, y - h));
            let far = (q - r.o).dot(r.d);
            let off = q - r.o - r.d * far;
            Bend { ok: ok & far.gt(0.0), r, far, off: (off.dot(s), off.dot(t)), u, v }
        },
        (q, film, uv, l),
    )
}
/// What sees `q`, in the camera's axes, through the point `uv` of the shader's
/// lens, and where that ray leaves: `shader::lens::Lens::connect`, step by step.
pub(super) fn sees(q: V3, uv: (F, F), l: Lanes) -> (Imaged, V3) {
    call(
        "sees",
        |(q, uv, l): (V3, (F, F), Lanes)| {
            use shader::lens::{map, DONE, STEPS};
            let k = 1.0 / (q.x.abs() + q.y.abs() + q.z.abs());
            let (x, y) = (q.x * k, q.y * k);
            let under = q.z.lt(0.0);
            let (x, y) = (
                select(under, (1.0 - y.abs()).with_sign(x), x),
                select(under, (1.0 - x.abs()).with_sign(y), y),
            );
            let cell =
                |x: F| ((x + 1.0) * 0.5 * map::SIDE as f32).max(0.0).to_u().min(map::SIDE - 1);
            let at = (cell(y) * map::SIDE + cell(x)) * 2 + map::FILM;
            let (w, h) = (CAMERA.at(cam::WIDTH), CAMERA.at(cam::HEIGHT));
            let none = (Imaged { x: f(0.0), y: f(0.0), weight: f(0.0) }, v3(0.0, 0.0, 0.0));
            type State = (U, (F, F), (Imaged, V3));
            let (_, _, found) =
                again((u(0), (LENS.at(at), LENS.at(at + 1)), none), |(n, film, found): State| {
                    let b_ = bend(q, film, uv, l);
                    let (more, next) = pick(
                        !b_.ok,
                        || (b(true), (n + 1, (film.0 * 0.5, film.1 * 0.5), found)),
                        || {
                            let det = b_.u.0 * b_.v.1 - b_.u.1 * b_.v.0;
                            let step = (
                                (b_.off.0 * b_.v.1 - b_.off.1 * b_.v.0) / det,
                                (b_.off.1 * b_.u.0 - b_.off.0 * b_.u.1) / det,
                            );
                            pick(
                                step.0.abs().lt(w * DONE) & step.1.abs().lt(w * DONE),
                                || {
                                    let weight =
                                        b_.r.weight * b_.far * b_.far / (det.abs() * w * h);
                                    (
                                        b(false),
                                        (
                                            n,
                                            film,
                                            (
                                                Imaged {
                                                    x: film.0 / w + 0.5,
                                                    y: 0.5 - film.1 / h,
                                                    weight,
                                                },
                                                b_.r.o,
                                            ),
                                        ),
                                    )
                                },
                                || {
                                    let hold = |v: F| v.max(-w).min(w);
                                    (
                                        det.ne(0.0),
                                        (
                                            n + 1,
                                            (
                                                hold(film.0 + hold(step.0)),
                                                hold(film.1 + hold(step.1)),
                                            ),
                                            found,
                                        ),
                                    )
                                },
                            )
                        },
                    );
                    (more & (n + 1).lt(STEPS), next)
                });
            found
        },
        (q, uv, l),
    )
}

fn nm(l: Lanes) -> S4 {
    l.past.map(|x| x + 360.0)
}

/// Value and density, and whether `eval` came through.
pub(super) fn shaded(k: u32, m: Matter, o: V3, i: V3, l: Lanes) -> (S4, F, B) {
    let skin = m.skin.get();
    pick(
        i.z.le(0.0) | o.z.le(0.0) | !skin.good,
        || (all(0.0), f(0.0), b(true)),
        || {
            let ((v, density), good) = stage(k, Stage::Eval, ((m.first, skin.kept), nm(l), o, i))
                .expect("a material has an eval");
            (v, density, good)
        },
    )
}

/// A direction from the shader's own `sample`, or an even spread by the cosine
/// where it has none; the value and density are always `eval`'s.
pub(super) fn drawn(k: u32, m: Matter, o: V3, l: Lanes, rng: Rng) -> (Bounce, B) {
    let skin = m.skin.get();
    let ((x, y), (z, w)) = (rng.pair(2), rng.pair(3));
    let (i, good) = stage::<_, V3>(k, Stage::Sample, ((m.first, skin.kept), o, (x, y, z, w)))
        .unwrap_or_else(|| (cosine((x, y)), b(true)));
    let (v, own, fine) = shaded(k, m, o, i, l);
    // Without a sampler, what counts is how we drew it.
    let pdf = if has(k, Stage::Sample) { own } else { i.z.max(0.0) * (1.0 / PI) };
    let came = skin.good & good & fine;
    (
        Bounce {
            ok: pdf.gt(0.0) & i.z.gt(0.0) & came,
            i,
            weight: map(v, |v| v / pdf),
            pdf,
            splits: b(false),
        },
        !came,
    )
}
/// Density of `drawn`.
pub(super) fn drawn_density(k: u32, m: Matter, o: V3, i: V3, l: Lanes) -> F {
    if has(k, Stage::Sample) {
        return shaded(k, m, o, i, l).1;
    }
    select(i.z.gt(0.0) & o.z.gt(0.0), i.z * (1.0 / PI), f(0.0))
}
