//! Paths that start at a lamp, aimed at something polished, and are joined to
//! the lens wherever they come to a surface the camera can see. Camera paths
//! find such light only by luck. The parent module says how the two share it.
//!
//! One item is one light path. It may be seen from several surfaces along the
//! way; one of them is kept, picked by what it would bring, and only that one
//! gets a ray to the lens. So an item writes one record.

use super::*;
use kernel::bundle;

pub const SPLATS: Output<F> = Output::new("splats");
/// Floats of one record: where on film, in pixels, the light it brings, and
/// the rays it took.
pub mod splat {
    pub const STRIDE: u32 = 6;
    pub const X: u32 = 0;
    pub const Y: u32 = 1;
    pub const VALUE: u32 = 2;
    pub const RAYS: u32 = 5;
}

bundle! {
    /// The surface kept so far: a clear way to `ray.o` brings `value` times `total`.
    struct Seen { total: F, ray: Ray, far: F, x: F, y: F, value: V3 }
}
bundle! {
    struct Beam {
        ray: Ray, rng: Rng, lanes: Lanes, beta: S4, depth: U, split: B, on: B, rays: U,
        /** what it was aimed at: the primitive, how far, and whose it is */ target: U, distance: F, caster: U,
        lamp: U, p: V3, n: V3, /** how likely light paths were to start this way */ sent: F, seen: Seen,
    }
}

/// An even point on a primitive, and the normal there.
fn point_on(prim: U, (x, y): (F, F)) -> (V3, V3) {
    call(
        "point_on",
        |(prim, x, y): (U, F, F)| {
            let at = prim * prim::STRIDE;
            let kind = PRIMS.at(at + prim::KIND);
            let (a, b, c) = (
                vec_u(&PRIMS, at + prim::DATA),
                vec_u(&PRIMS, at + (prim::DATA + 3)),
                vec_u(&PRIMS, at + (prim::DATA + 6)),
            );
            pick(
                kind.le(prim::QUAD),
                || {
                    let r = x.sqrt();
                    let triangle = kind.eq(prim::TRIANGLE);
                    let (u, v) = (select(triangle, 1.0 - r, x), select(triangle, y * r, y));
                    (a + b * u + c * v, b.cross(c).normalized())
                },
                || {
                    let (sin, cos) = sin_cos_turns(y);
                    pick(
                        kind.eq(prim::SPHERE),
                        || {
                            let z = 1.0 - 2.0 * x;
                            let r = (1.0 - z * z).max(0.0).sqrt();
                            let n = v3(r * cos, r * sin, z);
                            (a + n * b.x, n)
                        },
                        || {
                            let ((s, t), r) = (b.tangents(), c.x * x.sqrt());
                            (a + s * (r * cos) + t * (r * sin), b)
                        },
                    )
                },
            )
        },
        (prim, x, y),
    )
}

/// Walks along `n` things until their shares use up `left`.
fn choose(n: U, left: F, share: impl Fn(U) -> F) -> U {
    again((u(0), left), |(i, left)| {
        let left = left - share(i);
        let on = left.ge(0.0) & (i + 1).lt(n);
        (on, (select(on, i + 1, i), left))
    })
    .0
}

fn launch(path: U, landing: bool) -> Beam {
    // One long pattern over the whole picture, away from every pixel's key.
    let rng = Rng::new(
        ARGS.at(arg::SEED) ^ if landing { 0x4EA2_11E5 } else { 0xCA05_71C5 },
        u(NONE),
        path,
    );
    let lamp = choose(ARGS.at(arg::LIGHTS), rng.one(0) * ARGS.at(arg::PULL).float_bits(), |i| {
        let at = i * lamp::STRIDE;
        LIGHTS.at(at + lamp::BRIGHTNESS).float_bits() * LIGHTS.at(at + lamp::RADIUS2).float_bits()
    });
    // One of a few points, if some of the lamp is far brighter than the rest.
    let start = |k: U| {
        if !needs().spots {
            return (part_of(lamp, rng.other_bits(0), rng.pair(2).1), rng.pair(1));
        }
        (
            part_of(
                lamp,
                rng.other_bits(0) + k * (u32::MAX / glow::TRIES + 1),
                turned((rng.pair(2).1, f(0.0)), k).0,
            ),
            turned(rng.pair(1), k),
        )
    };
    let (k, more) = better(lamp, rng.one(7), |k| {
        let (prim, pair) = start(k);
        point_on(prim, pair).0
    });
    let (lamp_prim, pair) = start(k);
    let time = Time::new(|| rng.one(6));
    let place = |prim: U, at: (V3, V3)| moved(prim, time, at, |m| (m.out(at.0), m.turn_out(at.1)));
    let (p, n) = place(lamp_prim, point_on(lamp_prim, pair));
    let caster =
        choose(ARGS.at(arg::CASTERS), rng.one(2) * draw_all(p), |i| draw(i * caster::STRIDE, p));
    let at = caster * caster::STRIDE;
    let target = facet(
        CASTERS.at(at + caster::FIRST),
        CASTERS.at(at + caster::FACETS),
        rng.bits(3),
        rng.pair(3).1,
    );
    let (q, ng) = place(target, point_on(target, rng.pair(4)));
    let way = q - p;
    let distance = way.length();
    let d = way * (1.0 / distance);
    let lanes = lanes(rng.one(5));
    let m = Matter::read(
        (PRIMS.at(lamp_prim * prim::STRIDE + prim::MATERIAL) & ((1 << prim::WHAT) - 1))
            * mat::STRIDE,
    );
    let out = d.dot(n);
    let density = start_density(lamp, p, n, caster, q, ng);
    let ok = (m.both_sides | out.gt(0.0)) & density.gt(0.0) & density.lt(f32::INFINITY);
    let step = step(lamp_prim, p);
    let zero = v3(0.0, 0.0, 0.0);
    let ray = Ray { o: p + n * step.with_sign(out), d, time };
    let (e, _) = lamp_light(m, p, n, lamp_prim, time, d, lanes);
    let beta = map(e, |e| e / density);
    let beta = if needs().spots { map(beta, |e| e * more) } else { beta };
    Beam {
        ray,
        rng: Rng { at: u(8), ..rng },
        lanes,
        beta: parted(beta),
        depth: u(0),
        split: b(needs().fringes && !landing),
        on: ok,
        rays: u(0),
        target,
        distance,
        caster,
        lamp,
        p,
        n,
        sent: f(0.0),
        seen: Seen { total: f(0.0), ray, far: f(0.0), x: f(0.0), y: f(0.0), value: zero },
    }
}

/// How a shading normal bends what a surface sends from `i`, on the lamp's
/// side, to `o`, on the camera's, when followed from the lamp (Veach 1997, §5.3).
fn tilt(i: V3, o: V3, ns: V3, ng: V3) -> F {
    (i.dot(ns) * o.dot(ng) / (i.dot(ng) * o.dot(ns))).abs()
}

/// Joins the path to the lens from where it is, and picks between that and the
/// one kept so far.
#[allow(clippy::too_many_arguments)]
fn join(
    what: u32,
    b_: Beam,
    hit: Hit,
    m: Matter,
    wo: V3,
    focuses: B,
    outside: B,
    ns: V3,
    local: &dyn Fn(V3) -> V3,
    agree: &dyn Fn(V3, F) -> B,
    l: Lanes,
) -> Seen {
    let time = b_.ray.time;
    // A shader's lens says where a ray leaves it only once the point on film is known.
    let bent = needs().shader_lens.then(|| {
        let q = filmed(time, hit.p, |at| at.back(hit.p)) - vec_f(&CAMERA, cam::EYE);
        sees(
            v3(
                q.dot(vec_f(&CAMERA, cam::RIGHT)),
                q.dot(vec_f(&CAMERA, cam::UP)),
                q.dot(vec_f(&CAMERA, cam::FORWARD)),
            ),
            b_.rng.pair(1),
            b_.lanes,
        )
    });
    let (lens, weight) = match bent {
        Some((_, lens)) => (lens, f(1.0)),
        None => opening(b_.rng.pair(1)),
    };
    let from = place_of_camera(lens);
    let to = filmed(time, from, |at| at.out(from)) - hit.p;
    let distance = to.length();
    let d = to * (1.0 / distance);
    let film = match bent {
        Some((film, _)) => film,
        None => film_point(hit.p, lens, b_.lanes, time),
    };
    let film = if needs().blades { Imaged { weight: film.weight * weight, ..film } } else { film };
    let (w, h, half) =
        (ARGS.at(arg::WIDTH).to_f(), ARGS.at(arg::HEIGHT).to_f(), CAMERA.at(cam::FILTER));
    let (x, y) = (film.x * w, film.y * h);
    let (o, i) = (local(wo), local(d));
    // Within reach of a pixel's filter; a box ends at the frame.
    let edge = select(half.le(0.5), f(0.0), half);
    let shown = film.weight.gt(0.0) & x.gt(-edge) & x.lt(w + edge) & y.gt(-edge) & y.lt(h + edge);
    let hidden = if what == what::FROSTED { i.z.eq(0.0) } else { i.z.le(0.0) };
    pick(
        !shown | hidden | !agree(d, i.z),
        || b_.seen,
        || {
            let (v, _) = scatter(what, m, o, i, outside, l, b_.rng.bits(7));
            let v = loosen(what, m, outside, i.z.lt(0.0), l, v);
            let part = pick(
                focuses,
                || {
                    let seen = seen(hit.p, hit.ng, d, wo, density(what, m, i, o, outside, l), time);
                    let part = share(b_.sent, seen);
                    // `glint::search` has no need of this.
                    if needs().glints && what != what::CLEAR {
                        pick(
                            b_.depth.eq(1) & part.gt(0.0),
                            || {
                                select(
                                    finds(b_.caster, hit.p, b_.lamp, b_.p, b_.n, time),
                                    f(0.0),
                                    part,
                                )
                            },
                            || part,
                        )
                    } else {
                        part
                    }
                },
                || f(1.0),
            );
            let k = tilt(wo, d, ns, hit.ng) * film.weight / (distance * distance) * part;
            let [c] = b_.lanes.xyz([std::array::from_fn(|j| b_.beta[j] * v[j] * k)]);
            let size = c[0] + c[1] + c[2];
            let total = b_.seen.total + size;
            // Reservoir sampling: each stays with a chance of its share.
            pick(
                size.gt(0.0) & total.finite(),
                || {
                    let one = Seen {
                        total,
                        ray: leave(hit, d, time),
                        far: distance,
                        x,
                        y,
                        value: v3(c[0], c[1], c[2]) * (1.0 / size),
                    };
                    select((b_.rng.one(5) * total).lt(size), one, Seen { total, ..b_.seen })
                },
                || b_.seen,
            )
        },
    )
}

/// `v`, of light that leaves along `d`, without what a camera path is squeezed by.
/// Materials give what a path from the camera brings: less by the index squared on
/// the way into glass, more on the way out. A path from a lamp carries power, which
/// crossing leaves alone.
fn loosen(what: u32, m: Matter, outside: B, crosses: B, l: Lanes, v: [F; 4]) -> [F; 4] {
    if what != what::CLEAR && what != what::FROSTED {
        return v;
    }
    pick(
        crosses & m.kind.ne(mat::MIRROR),
        || zip(v, l.curve(m.first), |v, n| v * select(outside, n * n, 1.0 / (n * n))),
        || v,
    )
}

fn over(b_: Beam) -> Beam {
    Beam { on: b(false), ..b_ }
}

/// The path at a surface that is no lamp.
fn follow(what: u32, b_: Beam, r: Ray, n: Near, landing: Option<U>) -> Beam {
    if which(what).is_some_and(|k| !scatters(k)) {
        return over(b_);
    }
    let hit = surface(n, r);
    // The first thing it meets must be the point it was aimed at.
    let missed = b_.depth.eq(0)
        & (n.prim.ne(b_.target) | (hit.t - b_.distance).abs().gt(b_.distance * 1e-3));
    pick(
        missed | b_.depth.ge(ARGS.at(arg::DEPTH)),
        || over(b_),
        || {
            let m = Matter::read(hit.material);
            let (m, hit) = match which(what) {
                Some(k) => dress(k, m, hit, n.prim, r.time),
                None => (m, hit),
            };
            let wo = -r.d;
            let side = wo.dot(hit.ng);
            let outside = side.gt(0.0);
            let l = b_.lanes.hero(b_.split);
            let (m, _) = dyed(what, m, hit, n, r.time, l);
            let kept = pick(
                !outside & m.absorbs.ne(NONE),
                || map(l.curve(m.absorbs), |a| exp(-a * hit.t)),
                || all(1.0),
            );
            let b_ = Beam { beta: zip(b_.beta, kept, |a, b| a * b), ..b_ };
            let Sides { s, t, normal, true_side } = sides(hit, wo, outside);
            let local = |w: V3| v3(w.dot(s), w.dot(t), w.dot(normal));
            let agree = |w: V3, z: F| select(w.dot(true_side).gt(0.0), z.gt(0.0), z.le(0.0));
            let focuses = polished(what, m);
            if let Some(item) = landing {
                when(!focuses & near::keeps(hit), || {
                    near::land(item, what, n.prim, hit, r, (b_.lanes, b_.beta, b_.sent))
                });
            }
            let b_ = if what == what::CLEAR || landing.is_some() {
                b_
            } else {
                let seen = pick(
                    focuses & b_.depth.eq(0),
                    || b_.seen,
                    || join(what, b_, hit, m, wo, focuses, outside, normal, &local, &agree, l),
                );
                Beam { seen, ..b_ }
            };
            if never_polished(what) {
                return over(b_);
            }
            pick(
                !focuses | side.eq(0.0),
                || over(b_),
                || {
                    let o = local(wo);
                    let s1 = bounce(what, m, o, outside, l, b_.rng);
                    let d = (s * s1.i.x + t * s1.i.y + normal * s1.i.z).normalized();
                    pick(
                        !s1.ok | !agree(d, s1.i.z),
                        || over(b_),
                        || {
                            let bend = tilt(wo, d, normal, hit.ng);
                            let s1 = Bounce {
                                weight: loosen(what, m, outside, s1.i.z.lt(0.0), l, s1.weight),
                                ..s1
                            };
                            let beta = zip(b_.beta, s1.weight, |a, b| a * b * bend);
                            let once = s1.splits & !b_.split;
                            let beta = [
                                select(once, beta[0] * 4.0, beta[0]),
                                select(once, f(0.0), beta[1]),
                                select(once, f(0.0), beta[2]),
                                select(once, f(0.0), beta[3]),
                            ];
                            // Glass can only lose light, so what the last bounce kept is a fair guide.
                            let live = select(b_.depth.ge(4), largest(s1.weight).min(0.95), f(1.0));
                            let on = largest(beta).gt(0.0) & b_.rng.one(4).lt(live);
                            let back = match what {
                                what::CLEAR => f(-1.0),
                                what::FROSTED | what::LACQUER => pick(
                                    s1.pdf.gt(0.0),
                                    || density(what, m, o, s1.i, outside, l),
                                    || f(-1.0),
                                ),
                                _ => s1.pdf,
                            };
                            let first = || {
                                sent(
                                    Turned { caster: b_.caster, p: hit.p, ng: hit.ng, back },
                                    b_.lamp,
                                    b_.p,
                                    b_.n,
                                    r.time,
                                )
                            };
                            Beam {
                                ray: leave(hit, d, r.time),
                                on,
                                beta: map(beta, |b| b / live),
                                depth: b_.depth + 1,
                                split: b_.split | s1.splits,
                                rng: Rng { at: b_.rng.at + 8, ..b_.rng },
                                sent: pick(b_.depth.eq(0), first, || b_.sent),
                                ..b_
                            }
                        },
                    )
                },
            )
        },
    )
}

/// `landing` is for `near`: no joins to the lens, and what lands is kept.
pub(super) fn kernel(landing: bool) -> Program {
    program(if landing { "land" } else { "light" }, |item| {
        let stack = Stack::new();
        type State = (Walk, Beam);
        let begun = Walk::over;
        let beam = launch(item + ARGS.at(arg::PATH), landing);
        let follow = |what: u32, (w, b_): State| {
            let next = follow(
                what,
                Beam { rays: b_.rays + 1, ..b_ },
                w.ray,
                w.best,
                landing.then_some(item),
            );
            (u(TURN), (begun(w.ray, b(false)), next))
        };
        let worn: Vec<Box<dyn Fn(State) -> (U, State)>> = (0..how_many())
            .map(|k| {
                let follow = &follow;
                Box::new(move |v: State| follow(what::COUNT + k, v))
                    as Box<dyn Fn(State) -> (U, State)>
            })
            .collect();
        let (_, b_) = turns(
            (begun(beam.ray, b(false)), beam),
            &all_cases(
                needed(&[
                    &|(w, b_): State| {
                        // Was that the ray to the lens?
                        let b_ = Beam {
                            seen: Seen {
                                total: select(w.found(), f(0.0), b_.seen.total),
                                ..b_.seen
                            },
                            rays: b_.rays + select(w.any, u(1), u(0)),
                            ..b_
                        };
                        let join = !b_.on & b_.seen.total.gt(0.0) & !w.any;
                        pick(
                            b_.on | join,
                            || {
                                let w = Walk::new(
                                    select(join, b_.seen.ray, b_.ray),
                                    select(join, b_.seen.far, f(f32::INFINITY)),
                                    join,
                                );
                                (w.state(), (w, b_))
                            },
                            || (rest(), (w, b_)),
                        )
                    },
                    &|(w, b_): State| {
                        let w = w.by_hand().node(&stack);
                        (w.state(), (w, b_))
                    },
                    &|(w, b_): State| {
                        let w = w.leaf(&stack);
                        (w.state(), (w, b_))
                    },
                    &|(w, b_): State| {
                        (u(TURN), (begun(w.ray, b(false)), over(Beam { rays: b_.rays + 1, ..b_ })))
                    },
                    &|(w, b_): State| {
                        (u(TURN), (begun(w.ray, b(false)), over(Beam { rays: b_.rays + 1, ..b_ })))
                    },
                    &|v: State| follow(what::MATTE, v),
                    &|v: State| follow(what::METAL, v),
                    &|v: State| follow(what::CLEAR, v),
                    &|v: State| follow(what::PLASTIC, v),
                    &|v: State| {
                        if needs().frosted {
                            follow(what::FROSTED, v)
                        } else {
                            (rest(), v)
                        }
                    },
                    &|v: State| {
                        if needs().lacquer {
                            follow(what::LACQUER, v)
                        } else {
                            (rest(), v)
                        }
                    },
                ]),
                &worn,
            ),
        );
        if landing {
            return near::spent(item, b_.rays);
        }
        let at = item * splat::STRIDE;
        let v = b_.seen.value * b_.seen.total;
        for (i, v) in [b_.seen.x, b_.seen.y, v.x, v.y, v.z, b_.rays.to_f()].into_iter().enumerate()
        {
            SPLATS.set(at + i as u32, v);
        }
    })
}
