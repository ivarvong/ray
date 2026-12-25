//! The path from the camera: one item is one pixel.

use super::*;
use kernel::bundle;

bundle! {
    pub(super) struct Path {
        /** to follow next */ ray: Ray, rng: Rng, lanes: Lanes, beta: S4, light: S4, depth: U, split: B,
        /** light that arrives if nothing is in the way */ gain: S4, /** the path has another ray to follow */ on: B,
        /** density of the last bounce; 0 after a mirror */ pdf: F,
        /** density of camera paths on this route if light paths may find it too: 0
            leaves it to them, negative means they cannot */ seen: F,
        /** the last surface, if light paths may come to it first */ turned: Turned,
        /** what the path took off light on its way, how long that is and the normal at
            its end, up to the surface that the denoiser is to go by, once that is `guided` */
        clear: S4, length: F, normal: V3, guided: B, lost: Lost,
        /** for lamps in balls */ left: Sought<Left>, due: Sought<Due>,
    }
}
bundle! { pub(super) struct Sums { xyz: [F; 3], y2: F, color2: F, kept: F, rays: U, albedo: [F; 3], normal: V3, depth: F, surfaces: F, losses: Losses } }

/// Light that a lens which parts colours lets through: the first, for all four.
pub(super) fn parted(v: S4) -> S4 {
    if needs().fringes {
        [v[0] * 4.0, f(0.0), f(0.0), f(0.0)]
    } else {
        v
    }
}

pub(super) fn start(pixel: U, sample: U) -> Path {
    call(
        "start",
        |(pixel, sample): (U, U)| {
            let c = |k: u32| CAMERA.at(k);
            let rng = Rng::new(ARGS.at(arg::SEED), pixel, sample);
            let width = ARGS.at(arg::WIDTH);
            let (x, y) = rng.pair(0);
            let half = c(cam::FILTER);
            let x = ((pixel % width).to_f() + offset(x, half)) / width.to_f();
            let y = ((pixel / width).to_f() + offset(y, half)) / ARGS.at(arg::HEIGHT).to_f();
            let (x, y) = ((x - 0.5) * c(cam::WIDTH), (0.5 - y) * c(cam::HEIGHT));
            let lanes = lanes(rng.one(2));
            let (sent, good) = if needs().shader_lens {
                leaves((x, y), rng.pair(1), lanes)
            } else {
                (
                    Sent {
                        ok: b(true),
                        o: v3(0.0, 0.0, 0.0),
                        d: v3(0.0, 0.0, 1.0),
                        weight: f(1.0),
                    },
                    b(true),
                )
            };
            let Sent { ok, o: p, d, weight } = if needs().shader_lens {
                sent
            } else if needs().glass_lens {
                from_film(x, y, rng.pair(1), lanes)
            } else {
                let (back, focus) = (c(cam::BACK), c(cam::FOCUS));
                let (p, w) = iris(rng.pair(1));
                let d = (v3(x / back, y / back, 1.0) - p * (1.0 / focus)).normalized();
                let weight = falloff(x, y, p);
                Sent {
                    ok: b(true),
                    o: p,
                    d,
                    weight: if needs().blades { weight * w } else { weight },
                }
            };
            let world = out_of_camera;
            let time = Time::new(|| rng.one(3));
            let ray = Ray { o: place_of_camera(p), d: world(d).normalized(), time };
            let zero = v3(0.0, 0.0, 0.0);
            Path {
                ray: filmed(time, ray, |at| Ray { o: at.out(ray.o), d: at.turn_out(ray.d), time }),
                rng: Rng { at: u(8), ..rng },
                lanes,
                beta: parted(all(weight)),
                light: all(0.0),
                depth: u(0),
                split: b(needs().fringes),
                gain: all(0.0),
                on: ok,
                pdf: f(0.0),
                seen: f(-1.0),
                turned: Turned { caster: u(NONE), p: zero, ng: zero, back: f(0.0) },
                clear: all(1.0),
                length: f(0.0),
                guided: kernel::b(false),
                normal: zero,
                lost: if needs().shader_lens { lens_lost(good) } else { Lost::none() },
                left: Sought::new(Left::new),
                due: Sought::new(Due::none),
            }
        },
        (pixel, sample),
    )
}

bundle! { /** A ray that tells whether light arrives. */ pub(super) struct Aimed { ok: B, ray: Ray, far: F, gain: S4, lost: Lost } }

pub(super) fn end(p: Path) -> Path {
    Path { on: b(false), ..p }
}

/// Only a shader's sky is aimed at; nothing else could have found any other.
pub(super) fn meet_sky(p: Path, r: Ray) -> Path {
    let (e, lost) = sky(r.d, r.time, p.lanes.hero(p.split));
    let e = if aims() {
        let w = pick(p.pdf.gt(0.0), || power(p.pdf, sky_pdf(r.d)), || f(1.0));
        map(e, |e| e * w)
    } else {
        e
    };
    let e = if needs().sky_seen {
        let seen = select(p.depth.eq(0), ARGS.at(arg::SKY_SEEN).float_bits(), f(1.0));
        map(e, |e| e * seen)
    } else {
        e
    };
    end(Path {
        light: std::array::from_fn(|k| p.light[k] + p.beta[k] * e[k]),
        lost: p.lost.or(lost),
        ..p
    })
}

bundle! { pub(super) struct Place { hit: Hit, m: Matter, /** back along the ray */ wo: V3, side: F, outside: B } }
impl Path {
    /// `clear` once the way took so much more.
    fn took(self, kept: S4) -> S4 {
        zip(self.clear, kept, |a, b| select(self.guided, a, a * b))
    }
}
/// The surface at the end of ray `r`, and what the way there took from the path.
pub(super) fn arrive(p: Path, r: Ray, n: Near) -> (Path, Place) {
    let hit = surface(n, r);
    let m = Matter::read(hit.material);
    let wo = -r.d;
    let side = wo.dot(hit.ng);
    let outside = side.gt(0.0);
    let l = p.lanes.hero(p.split);
    let kept = pick(
        !outside & m.absorbs.ne(NONE),
        || map(l.curve(m.absorbs), |a| exp(-a * hit.t)),
        || all(1.0),
    );
    let beta = zip(p.beta, kept, |a, b| a * b);
    (
        Path {
            beta,
            clear: p.took(kept),
            length: select(p.guided, p.length, p.length + hit.t),
            ..p
        },
        Place { hit, m, wo, side, outside },
    )
}

pub(super) fn meet_light(p: Path, r: Ray, n: Near) -> Path {
    let (p, Place { hit, m, side, outside, .. }) = arrive(p, r, n);
    let e = || p.lanes.hero(p.split).curve(m.first);
    end(Path {
        light: pick(outside | m.both_sides, || caught(p, r, hit, side, e()), || p.light),
        ..p
    })
}
/// The path's light with `e` more from a lamp it came to, as far as that is not
/// found by aiming at it, or by light paths.
fn caught(p: Path, r: Ray, hit: Hit, side: F, e: S4) -> S4 {
    let w = pick(
        p.pdf.gt(0.0) & hit.lamp.ne(NONE),
        || power(p.pdf, lamp_pdf(hit.lamp, r.o, hit.t, side.abs(), r.time)),
        || f(1.0),
    );
    let mine = || ours(p, p.turned, hit.lamp, hit.p, hit.ng, r.time);
    let w = w * pick(
        hit.lamp.eq(NONE),
        || f(1.0),
        || {
            if needs().glints {
                left_to(p.left.get(), hit.lamp, hit.p, hit.ng, r.time, mine)
            } else {
                mine()
            }
        },
    );
    std::array::from_fn(|k| p.light[k] + p.beta[k] * e[k] * w)
}

bundle! { /** The frame directions are given in, and the true normal on `wo`'s side. */ pub(super) struct Sides { s: V3, t: V3, normal: V3, true_side: V3 } }
pub(super) fn sides(hit: Hit, wo: V3, outside: B) -> Sides {
    // Where the shading normal faces away from the eye, use the true one.
    let bent = wo.dot(hit.ns);
    let normal = select(select(outside, bent.gt(0.0), bent.lt(0.0)), hit.ns, hit.ng);
    let normal = select(outside, normal, -normal);
    let (s, t) = normal.tangents();
    Sides { s, t, normal, true_side: select(outside, hit.ng, -hit.ng) }
}

/// At a surface that sends light on: a shadow ray to a lamp, if that may bring
/// some, and the ray to follow after. `what` is known while this is built, so
/// each kind gets code of its own.
pub(super) fn meet_matter(what: u32, p: Path, r: Ray, n: Near) -> (Path, Aimed) {
    let l = p.lanes.hero(p.split);
    let quiet = || Aimed { ok: b(false), ray: r, far: f(0.0), gain: all(0.0), lost: Lost::none() };
    let (p, Place { hit, m, wo, side, outside }) = arrive(p, r, n);
    let p = match which(what) {
        Some(k) if glows(k) => pick(
            outside,
            || {
                let (e, good) = glow_of(k, m, hit.p, hit.ng, n.prim, r.time, wo, l);
                Path { light: caught(p, r, hit, side, e), lost: p.lost.by(k, !good), ..p }
            },
            || p,
        ),
        _ => p,
    };
    if which(what).is_some_and(|k| !scatters(k)) {
        return (end(p), quiet());
    }
    let (m, hit) = match which(what) {
        Some(k) => dress(k, m, hit, n.prim, r.time),
        None => (m, hit),
    };
    let (m, undyed) = dyed(what, m, hit, n, r.time, l);
    let p = Path { lost: p.lost.or(undyed), ..p };
    pick(
        p.depth.ge(ARGS.at(arg::DEPTH)) | side.eq(0.0),
        || (end(p), quiet()),
        || {
            let Sides { s, t, normal, true_side } = sides(hit, wo, outside);
            let local = |w: V3| v3(w.dot(s), w.dot(t), w.dot(normal));
            // Shading and true geometry must agree which side a direction is on.
            let agree = |w: V3, z: F| select(w.dot(true_side).gt(0.0), z.gt(0.0), z.le(0.0));
            let o = local(wo);

            let focuses = polished(what, m);
            let to_sky = || {
                let d = aim_at_sky(p.rng);
                let i = local(d);
                // Rough glass also sends on what comes from its far side.
                let (out, hidden) = if what == what::FROSTED {
                    (leave(hit, d, r.time), i.z.eq(0.0))
                } else {
                    (leave(hit, true_side, r.time), i.z.le(0.0))
                };
                pick(hidden | !agree(d, i.z), quiet, || {
                    let (v, pdf) = scatter(what, m, o, i, outside, l, p.rng.bits(5));
                    let ours = sky_pdf(d);
                    let ((e, lost), w) = (sky(d, r.time, l), power(ours, pdf) / ours);
                    Aimed {
                        ok: ours.gt(0.0),
                        ray: Ray { d, ..out },
                        far: f(f32::INFINITY),
                        gain: std::array::from_fn(|k| p.beta[k] * v[k] * e[k] * w),
                        lost,
                    }
                })
            };
            let to_lamp = || {
                // From where the ray will start: aimed from the surface itself, rays
                // would miss the rim of small or slanted lamps by the step off it.
                let out = leave(hit, true_side, r.time);
                let a = aim(out.o, p.rng, r.time);
                // A lamp on the far side of rough glass is aimed at from that side.
                let (out, a) = if what == what::FROSTED {
                    pick(
                        a.d.dot(true_side).lt(0.0),
                        || {
                            let out = leave(hit, -true_side, r.time);
                            (out, aim(out.o, p.rng, r.time))
                        },
                        || (out, a),
                    )
                } else {
                    (out, a)
                };
                let i = local(a.d);
                let hidden = if what == what::FROSTED { i.z.eq(0.0) } else { i.z.le(0.0) };
                pick(!a.ok | hidden | !agree(a.d, i.z), quiet, || {
                    let out = Ray { d: a.d, ..out };
                    let seen = meet(a.prim, out, f(f32::INFINITY));
                    pick(!seen.t.finite(), quiet, || {
                        let there = surface(seen, out);
                        let glow = Matter::read(there.material);
                        let cos = a.d.dot(there.ng);
                        let (v, pdf) = scatter(what, m, o, i, outside, l, p.rng.bits(5));
                        let ours = lamp_pdf(there.lamp, out.o, seen.t, cos.abs(), r.time);
                        let plain = never_polished(what);
                        let turned = if plain {
                            p.turned
                        } else {
                            Turned {
                                caster: select(focuses & p.depth.gt(0), hit.caster, u(NONE)),
                                p: hit.p,
                                ng: hit.ng,
                                back: density(what, m, i, o, outside, l),
                            }
                        };
                        let part = if plain {
                            f(1.0)
                        } else {
                            self::ours(p, turned, there.lamp, there.p, there.ng, r.time)
                        };
                        let (e, lost) =
                            lamp_light(glow, there.p, there.ng, a.prim, r.time, -a.d, l);
                        let w = power(ours, pdf) / ours * part;
                        let w = if needs().mesh_lamps || needs().spots { w * a.more } else { w };
                        // Stop short of the lamp by more than rounding.
                        let far = seen.t * (1.0 - 1.0 / 65_536.0) - there.step;
                        Aimed {
                            ok: (glow.both_sides | cos.lt(0.0)) & ours.gt(0.0),
                            ray: out,
                            far,
                            gain: std::array::from_fn(|k| p.beta[k] * v[k] * e[k] * w),
                            lost,
                        }
                    })
                })
            };
            let aimed = if what == what::CLEAR {
                quiet()
            } else if aims() {
                pick(p.rng.pair(6).0.lt(sky_share()), to_sky, to_lamp)
            } else {
                to_lamp()
            };

            // Lamp light that landed close by, thrown there by polished things.
            let kept = if needs().gather && what != what::CLEAR {
                !focuses
                    & p.depth.gt(0)
                    & near::keeps(hit)
                    & near::known(near::at_rest(n.prim, hit.p, r.time))
            } else {
                b(false)
            };
            let p = pick(
                kept,
                || {
                    let sum = near::gather(
                        n.prim,
                        hit,
                        r.time,
                        ARGS.at(arg::DEPTH) - p.depth - 1,
                        l,
                        &|d| {
                            let i = local(d);
                            let hidden =
                                if what == what::FROSTED { i.z.eq(0.0) } else { i.z.le(0.0) };
                            pick(
                                hidden | !agree(d, i.z),
                                || (all(0.0), f(0.0)),
                                || scatter(what, m, o, i, outside, l, p.rng.bits(5)),
                            )
                        },
                    );
                    Path { light: std::array::from_fn(|k| p.light[k] + p.beta[k] * sum[k]), ..p }
                },
                || p,
            );

            // Small lamps in polished balls, where light paths don't bring them.
            let looks = if needs().glints && what != what::CLEAR {
                p.left.get().plain & !kept & (focuses | p.depth.gt(0) | ARGS.at(arg::RATE).eq(0))
            } else {
                b(false)
            };
            let p = if needs().glints && what != what::CLEAR {
                let due = pick(
                    looks & (p.depth + 2).le(ARGS.at(arg::DEPTH)),
                    || {
                        search(hit, wo, normal, p.beta, l, p.rng, r.time, &|d| {
                            let i = local(d);
                            let hidden =
                                if what == what::FROSTED { i.z.eq(0.0) } else { i.z.le(0.0) };
                            pick(
                                hidden | !agree(d, i.z),
                                || (all(0.0), f(0.0)),
                                || scatter(what, m, o, i, outside, l, p.rng.bits(5)),
                            )
                        })
                    },
                    Due::none,
                );
                Path { due: Sought::new(|| due), ..p }
            } else {
                p
            };

            let p = Path { lost: p.lost.or(aimed.lost), ..p };
            let (s1, p) = match which(what) {
                Some(k) => {
                    let (s1, lost) = drawn(k, m, o, l, p.rng);
                    (s1, Path { lost: p.lost.by(k, lost), ..p })
                }
                None => (bounce(what, m, o, outside, l, p.rng), p),
            };
            let d = (s * s1.i.x + t * s1.i.y + normal * s1.i.z).normalized();
            pick(
                !s1.ok | !agree(d, s1.i.z),
                || (end(p), aimed),
                || {
                    // Lobes sharper than this count as mirrors for the denoiser.
                    let mark = !p.guided & s1.pdf.gt(0.0) & s1.pdf.lt(60.0);
                    let beta = zip(p.beta, s1.weight, |a, b| a * b);
                    let once = s1.splits & !p.split;
                    // Colours part: only the first goes on, for all four.
                    let beta = [
                        select(once, beta[0] * 4.0, beta[0]),
                        select(once, f(0.0), beta[1]),
                        select(once, f(0.0), beta[2]),
                        select(once, f(0.0), beta[3]),
                    ];
                    let top = largest(beta);
                    // Twice the throughput: light inside glass is carried at 1/n².
                    let live = select(p.depth.ge(3), (2.0 * top).min(0.98), f(1.0));
                    let on = top.gt(0.0) & p.rng.one(4).lt(live);
                    // What light paths may do from here on; see `ours`.
                    let first = match what {
                        what::CLEAR => f(-1.0),
                        what::MATTE => f(0.0),
                        k if k >= what::COUNT && never_polished(k) => f(0.0),
                        // Light paths have nothing to join where the coat acts as a mirror.
                        what::PLASTIC => select(s1.pdf.gt(0.0), f(0.0), f(-1.0)),
                        // Nor in light that is refracted as if the glass were clear.
                        what::FROSTED | what::LACQUER => pick(
                            s1.pdf.gt(0.0),
                            || {
                                pick(
                                    focuses,
                                    || {
                                        seen(
                                            hit.p,
                                            hit.ng,
                                            wo,
                                            d,
                                            density(what, m, o, s1.i, outside, l),
                                            r.time,
                                        )
                                    },
                                    || f(0.0),
                                )
                            },
                            || f(-1.0),
                        ),
                        _ => select(focuses, seen(hit.p, hit.ng, wo, d, s1.pdf, r.time), f(0.0)),
                    };
                    let first = select(ARGS.at(arg::RATE).float_bits().gt(0.0), first, f(-1.0));
                    let going = pick(
                        kept & s1.pdf.gt(0.0),
                        || near::seen(hit.ng, near::at_rest(n.prim, hit.p, r.time), d, s1.pdf),
                        || f(-1.0),
                    );
                    let seen = select(p.depth.eq(0), first, select(focuses, p.seen, going));
                    let back = match what {
                        what::CLEAR => f(-1.0),
                        what::MATTE | what::PLASTIC => f(0.0),
                        k if k >= what::COUNT && never_polished(k) => f(0.0),
                        what::FROSTED | what::LACQUER => pick(
                            s1.pdf.gt(0.0),
                            || density(what, m, s1.i, o, outside, l),
                            || f(-1.0),
                        ),
                        _ => density(what, m, s1.i, o, outside, l),
                    };
                    let turned = Turned {
                        caster: select(focuses & p.depth.gt(0), hit.caster, u(NONE)),
                        p: hit.p,
                        ng: hit.ng,
                        back,
                    };
                    let ray = leave(hit, d, r.time);
                    let left = Sought::new(|| {
                        let left = p.left.get();
                        if what == what::CLEAR {
                            left.mirrored(hit.caster, shine(m, o.z, l).1, outside & s1.i.z.gt(0.0))
                        } else {
                            left.scattered(hit.p, s1.pdf, looks)
                        }
                    });
                    let next = Path {
                        seen,
                        turned,
                        left,
                        on,
                        ray,
                        beta: map(beta, |b| b / live),
                        depth: p.depth + 1,
                        split: p.split | s1.splits,
                        pdf: s1.pdf,
                        rng: Rng { at: p.rng.at + 8, ..p.rng },
                        clear: p.took(s1.weight),
                        guided: p.guided | mark,
                        normal: select(mark, normal, p.normal),
                        ..p
                    };
                    (next, aimed)
                },
            )
        },
    )
}

/// Adds a finished path. A sample that is not a number is left out and counted.
pub(super) fn finish(s: Sums, p: Path) -> Sums {
    call(
        "finish",
        |(s, p): (Sums, Path)| {
            let [c, a] = p.lanes.xyz([p.light, map(p.clear, |v| select(p.guided, v, f(0.0)))]);
            let good = (c[0] + c[1] + c[2]).finite();
            let one = select(p.guided, f(1.0), f(0.0));
            let sum = Sums {
                xyz: std::array::from_fn(|k| s.xyz[k] + c[k]),
                y2: s.y2 + c[1] * c[1],
                color2: s.color2 + c[0] * c[0] + c[2] * c[2],
                kept: s.kept + 1.0,
                albedo: std::array::from_fn(|k| s.albedo[k] + a[k]),
                normal: s.normal + p.normal,
                depth: s.depth + select(p.guided, p.length, f(0.0)),
                surfaces: s.surfaces + one,
                ..s
            };
            let s = select(good, sum, s);
            Sums { losses: s.losses.and(p.lost), ..s }
        },
        (s, p),
    )
}

/// What a lane may be doing. Each is a case of the kernel's one loop, so that
/// on a CPU, lanes in different places wait for each other instead of idling.
pub(super) const TURN: u32 = 0;
pub(super) const BOXES: u32 = 1;
pub(super) const LEAVES: u32 = 2;
/// From here on, one for each of `what`.
pub(super) const SKY: u32 = 3;
/// Past the last of the cases: nothing left to do.
pub(super) fn rest() -> U {
    u(SKY + cases())
}
/// How many of `what` the scene has a use for.
fn cases() -> u32 {
    if how_many() > 0 {
        what::COUNT + how_many()
    } else if needs().lacquer {
        what::COUNT
    } else if needs().frosted {
        what::LACQUER
    } else {
        what::FROSTED
    }
}

/// Those of a kernel's cases that the scene has a use for.
pub(super) fn needed<'a, T>(cases: &'a [&'a dyn Fn(T) -> (U, T)]) -> &'a [&'a dyn Fn(T) -> (U, T)] {
    &cases[..cases.len().min((SKY + self::cases()) as usize)]
}
/// Those, then one for each shader.
pub(super) fn all_cases<'a, T>(
    ours: &[&'a dyn Fn(T) -> (U, T)],
    theirs: &'a [Box<dyn Fn(T) -> (U, T) + 'a>],
) -> Vec<&'a dyn Fn(T) -> (U, T)> {
    ours.iter().copied().chain(theirs.iter().map(|c| &**c)).collect()
}

/// One item is some samples of one pixel. A path that ends makes way for the next sample at
/// once, so neighbours keep working together.
pub(super) fn kernel() -> Program {
    program("shade", |item| {
        let task = |k: u32| TASKS.at(item * task::STRIDE + k);
        let (pixel, first) = (task(task::PIXEL), task(task::FIRST));
        let end = first + task(task::COUNT);
        let z = f(0.0);
        let none = Sums {
            xyz: [z; 3],
            y2: z,
            color2: z,
            kept: z,
            rays: u(0),
            albedo: [z; 3],
            normal: v3(0.0, 0.0, 0.0),
            depth: z,
            surfaces: z,
            losses: Losses::none(),
        };
        let stack = Stack::new();
        type State = (Walk, Path, Sums, U);
        let path = start(pixel, first);
        // As if a shadow ray had just found nothing in its way.
        let begun = Walk::over(path.ray, b(true));
        // The end of a ray that needs no shadow ray after it.
        let still = |w: Walk, p: Path, s: Sums, k: U, rays: u32| {
            (
                Walk { best: Near { prim: u(NONE), ..w.best }, ..w },
                p,
                Sums { rays: s.rays + rays, ..s },
                k,
            )
        };
        let matter = |what: u32, (w, p, s, k): State| {
            let (p, a) = meet_matter(what, p, w.ray, w.best);
            pick(
                a.ok,
                || {
                    let w = Walk::new(a.ray, a.far, b(true));
                    (w.state(), (w, Path { gain: a.gain, ..p }, Sums { rays: s.rays + 2, ..s }, k))
                },
                || (u(TURN), still(w, p, s, k, 1)),
            )
        };
        let worn: Vec<Box<dyn Fn(State) -> (U, State)>> = (0..how_many())
            .map(|k| {
                let matter = &matter;
                Box::new(move |v: State| matter(what::COUNT + k, v))
                    as Box<dyn Fn(State) -> (U, State)>
            })
            .collect();
        let (_, _, s, _) = turns(
            (begun, path, none, first),
            &all_cases(
                needed(&[
                    // A shadow ray is done, or there was none.
                    &|(w, p, s, k): State| {
                        let light = zip(p.light, p.gain, |a, g| select(w.found(), a, a + g));
                        let p = Path { light, gain: all(0.0), ..p };
                        // A find waits for two rays more: to the ball, and from there to the lamp.
                        let due = p.due.0.map(|d| {
                            let second = d.turn.eq(2) & !w.found();
                            let turn = select(d.turn.eq(1), u(2), u(0));
                            (
                                d.turn.eq(1) | second,
                                second,
                                Path {
                                    gain: select(second, d.gain, p.gain),
                                    due: Sought(Some(Due { turn, ..d })),
                                    ..p
                                },
                                d,
                            )
                        });
                        let go_on = |p: Path| {
                            let (p, s, k) = pick(
                                p.on,
                                || (p, s, k),
                                || {
                                    (
                                        pick((k + 1).lt(end), || start(pixel, k + 1), || p),
                                        finish(s, p),
                                        k + 1,
                                    )
                                },
                            );
                            let go = |p: Path, s: Sums| {
                                let w = Walk::new(p.ray, f(f32::INFINITY), b(false));
                                (w.state(), (w, p, s, k))
                            };
                            pick(
                                k.lt(end),
                                || {
                                    if needs().glass_lens {
                                        // One that the lens stops is over before it begins.
                                        pick(p.on, || go(p, s), || (u(TURN), still(w, p, s, k, 0)))
                                    } else {
                                        go(p, s)
                                    }
                                },
                                || (rest(), (w, p, s, k)),
                            )
                        };
                        match due {
                            None => go_on(p),
                            Some((more, second, p, d)) => pick(
                                more,
                                || {
                                    let (ray, t) = pick(
                                        second,
                                        || (between(d.spot, d.lamp, p.ray.time).0, d.far),
                                        || between(d.from, d.spot, p.ray.time),
                                    );
                                    let w = Walk::new(ray, t, b(true));
                                    (w.state(), (w, p, Sums { rays: s.rays + 1, ..s }, k))
                                },
                                || go_on(p),
                            ),
                        }
                    },
                    &|(w, p, s, k): State| {
                        let w = w.by_hand().node(&stack);
                        (w.state(), (w, p, s, k))
                    },
                    &|(w, p, s, k): State| {
                        let w = w.leaf(&stack);
                        (w.state(), (w, p, s, k))
                    },
                    &|(w, p, s, k): State| (u(TURN), still(w, meet_sky(p, w.ray), s, k, 1)),
                    &|(w, p, s, k): State| {
                        (u(TURN), still(w, meet_light(p, w.ray, w.best), s, k, 1))
                    },
                    &|v: State| matter(what::MATTE, v),
                    &|v: State| matter(what::METAL, v),
                    &|(w, p, s, k): State| {
                        (u(TURN), still(w, meet_matter(what::CLEAR, p, w.ray, w.best).0, s, k, 1))
                    },
                    &|v: State| matter(what::PLASTIC, v),
                    &|v: State| {
                        if needs().frosted {
                            matter(what::FROSTED, v)
                        } else {
                            (rest(), v)
                        }
                    },
                    &|v: State| {
                        if needs().lacquer {
                            matter(what::LACQUER, v)
                        } else {
                            (rest(), v)
                        }
                    },
                ]),
                &worn,
            ),
        );
        let at = item * film::STRIDE;
        let n = s.normal;
        let all = [
            s.xyz[0],
            s.xyz[1],
            s.xyz[2],
            s.y2,
            s.kept,
            s.rays.to_f(),
            s.albedo[0],
            s.albedo[1],
            s.albedo[2],
            n.x,
            n.y,
            n.z,
            s.depth,
            s.surfaces,
            s.color2,
        ];
        for (i, v) in all.into_iter().enumerate() {
            FILM.set(at + i as u32, v);
        }
        if let Some((n, who)) = s.losses.get() {
            FILM.set(at + film::LOST, n);
            FILM.set(at + film::WHO, who);
        }
    })
}
