//! Pictures on surfaces, as `look::paint` puts them there: a stack of ever smaller
//! copies, one of four ways to lie on a shape, blurred over what a sample sees,
//! and a smooth reflectance for each colour.

use super::*;

/// The colour that a picture gives a place where the surface is shaded with `ns`;
/// `n` says where on which primitive that is.
pub(super) fn painted(row: U, at: (V3, V3), n: Near, time: Time, l: Lanes) -> S4 {
    uplift(rgb(row, at, n, time), l)
}

/// Linear Rec.709 there.
fn rgb(row: U, (p, ns): (V3, V3), n: Near, time: Time) -> [F; 3] {
    // Of twice a sample's share of a pixel, how many texels that is; straight from the eye, on whatever path.
    let wide =
        (p - vec_f(&CAMERA, cam::EYE)).length() * PICTURES.at(row + picture::FINE).float_bits();
    let (p, ns) = moved(n.prim, time, (p, ns), |at| (at.back(p), at.turn_back(ns)));
    let axis = |k: u32| vec_u(&PICTURES, row + (picture::ROWS + 4 * k));
    let place =
        |k: u32| axis(k).dot(p) + PICTURES.at(row + (picture::ROWS + 4 * k + 3)).float_bits();
    let lay = PICTURES.at(row + picture::LAY);
    let one = |x: F, y: F| sampled(row, x, y, wide);
    pick(
        lay.eq(picture::AROUND),
        || {
            let s = vec_u(&PICTURES, row + picture::SCALE);
            let m = v3(axis(0).dot(ns) * s.x, axis(1).dot(ns) * s.y, axis(2).dot(ns) * s.z);
            let m = m * (1.0 / m.largest().max(f32::MIN_POSITIVE));
            let weigh = |c: F| {
                let c = c * c;
                let c = c * c;
                c * c
            };
            let (a, b_, c) = (weigh(m.x), weigh(m.y), weigh(m.z));
            let least = (a + b_ + c) * 1e-4;
            let sign = |c: F| f(1.0).with_sign(c);
            // Right and up as seen from outside.
            let [x, y, z, y2] = [0, 1, 2, 3].map(place);
            let sides = [(y * sign(m.x), z, a), (-x * sign(m.y), z, b_), (x, y2 * sign(m.z), c)];
            let (sum, part) =
                sides.into_iter().fold(([f(0.0); 3], f(0.0)), |(sum, part), (right, up, k)| {
                    pick(
                        k.gt(least),
                        || {
                            let c = one(right + 0.5, 0.5 - up);
                            (std::array::from_fn(|i| sum[i] + c[i] * k), part + k)
                        },
                        || (sum, part),
                    )
                });
            sum.map(|s| s / part)
        },
        || {
            let (x, y) = pick(
                lay.eq(picture::LINEAR),
                || (place(0), place(1)),
                || {
                    pick(
                        lay.eq(picture::GLOBE),
                        || {
                            let q = v3(axis(0).dot(ns), axis(1).dot(ns), axis(2).dot(ns));
                            (
                                turns_of(q.x, q.y) + 0.5,
                                2.0 * turns_of(q.z, ((1.0 - q.z) * (1.0 + q.z)).max(0.0).sqrt()),
                            )
                        },
                        || {
                            // After its normals.
                            let at = PRIMS.at(n.prim * prim::STRIDE + prim::SMOOTH) + 9;
                            let mix = |k: u32| {
                                NORMALS.at(at + k) * (1.0 - n.u - n.v)
                                    + NORMALS.at(at + (k + 2)) * n.u
                                    + NORMALS.at(at + (k + 4)) * n.v
                            };
                            (mix(0), mix(1))
                        },
                    )
                },
            );
            one(x, y)
        },
    )
}

/// The picture at `x`, `y`, 0 to 1 from its top left, blurred over about `wide` texels.
fn sampled(row: U, x: F, y: F, wide: F) -> [F; 3] {
    call(
        "picture",
        |(row, x, y, wide): (U, F, F, F)| {
            let w = |k: u32| PICTURES.at(row + k);
            let top = w(picture::TOP);
            let level = (ln(wide.max(1.0)) * std::f32::consts::LOG2_E).min(top.to_f());
            let i = level.to_u();
            let part = level - i.to_f();
            let (hx, hy, coded) =
                (w(picture::HOLD).ne(0), w(picture::HOLD + 1).ne(0), w(picture::CODED).ne(0));
            let from = w(picture::LEVELS);
            let read = |i: U| {
                let at = from + i * picture::LEVEL;
                let (start, width, height) =
                    (PICTURES.at(at), PICTURES.at(at + 1), PICTURES.at(at + 2));
                let ((x0, x1, fx), (y0, y1, fy)) = (along(x, width, hx), along(y, height, hy));
                let one = |x: U, y: U| texel(start, y * width + x, coded & i.eq(0));
                let [a, b_, c, d] = [one(x0, y0), one(x1, y0), one(x0, y1), one(x1, y1)];
                std::array::from_fn::<F, 3, _>(|k| {
                    (a[k] * (1.0 - fx) + b_[k] * fx) * (1.0 - fy)
                        + (c[k] * (1.0 - fx) + d[k] * fx) * fy
                })
            };
            let near = read(i);
            pick(
                part.gt(0.0),
                || {
                    let far = read(i + 1);
                    std::array::from_fn(|k| near[k] + (far[k] - near[k]) * part)
                },
                || near,
            )
        },
        (row, x, y, wide),
    )
}
/// The two texels around a place, and how far it is from the first to the second.
fn along(x: F, n: U, hold: B) -> (U, U, F) {
    let at = select(hold, x.clamp(0.0, 1.0), x - x.floor()) * n.to_f() - 0.5;
    let i = at.floor();
    let next = (i + 1.0).to_u();
    let last = n - 1;
    (
        select(i.lt(0.0), select(hold, u(0), last), i.max(0.0).to_u().min(last)),
        select(next.ge(n), select(hold, last, u(0)), next),
        at - i,
    )
}
fn texel(start: U, i: U, coded: B) -> [F; 3] {
    pick(
        coded,
        || {
            let c = PICTURES.at(start + i);
            [c & 255, c >> 8 & 255, c >> 16].map(|c| PICTURES.at(c).float_bits())
        },
        || {
            // Roots, to keep the dark ones apart.
            let (a, c) = (PICTURES.at(start + i * 2), PICTURES.at(start + i * 2 + 1));
            [a & 0xFFFF, a >> 16, c].map(|c| {
                let v = c.to_f() * (1.0 / 65_535.0);
                v * v
            })
        },
    )
}

/// `look::color::Uplift`: the reflectances at the corners of the tetrahedron that
/// holds a colour, mixed.
fn uplift(c: [F; 3], l: Lanes) -> S4 {
    call(
        "uplift",
        |(c, l): ([F; 3], Lanes)| {
            let step = |i: U| {
                let i = i.to_f() * (1.0 / (picture::STEPS - 1) as f32);
                i * i
            };
            let found = c.map(|c| {
                let c = c.clamp(0.0, 1.0);
                let i = (c.sqrt() * (picture::STEPS - 1) as f32).to_u().min(picture::STEPS - 2);
                let i = select(step(i).gt(c), i - 1, select(step(i + 1).lt(c), i + 1, i));
                let (a, b_) = (step(i), step(i + 1));
                (i, ((c - a) / (b_ - a)).min(1.0))
            });
            let [(i, x), (j, y), (k, z)] = found;
            let strides = [1, picture::STEPS, picture::STEPS * picture::STEPS].map(|s| u(3 * s));
            let first =
                select(x.ge(y) & x.ge(z), strides[0], select(y.ge(z), strides[1], strides[2]));
            let last =
                select(z.le(x) & z.le(y), strides[2], select(y.le(x), strides[1], strides[0]));
            let (low, mid, high) =
                (x.min(y).min(z), x.min(y).max(x.max(y).min(z)), x.max(y).max(z));
            let base = picture::UPLIFT + (i + (j + k * picture::STEPS) * picture::STEPS) * 3;
            let end = base + 3 * (1 + picture::STEPS + picture::STEPS * picture::STEPS);
            let corners = [
                (base, 1.0 - high),
                (base + first, high - mid),
                (end - last, mid - low),
                (end, low),
            ];
            let t = map(l.past, |nm| nm * (1.0 / 470.0));
            corners.into_iter().fold(all(0.0), |sum, (at, weight)| {
                let [a, b_, c] = [0, 1, 2].map(|k| PICTURES.at(at + k).float_bits());
                std::array::from_fn(|k| {
                    let x = (a * t[k] + b_) * t[k] + c;
                    sum[k] + (0.5 + x / (2.0 * (1.0 + x * x).sqrt())) * weight
                })
            })
        },
        (c, l),
    )
}
