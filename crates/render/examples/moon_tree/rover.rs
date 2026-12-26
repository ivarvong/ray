//! The rover that brought the tree. Metres; here +x is ahead, +y its left, z up, wheels on z = 0.
//! Written out facing -x.
use crate::build::*;
use crate::kit::*;
use crate::vector::{vec3, Vec3};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::io::Write;
use std::path::Path;

const R: f64 = 0.46; // of a wheel, over its treads
const AXLES: [f64; 2] = [1.25, -1.22];
const TRACK: f64 = 0.81;
const WIDE: f64 = 0.18 / 0.132; // the wheel's cross section is drawn 0.264 wide and worn 0.36      // from the middle line to a wheel's
const PLATES: usize = 28; // treads round a wheel
const PLUG: Vec3 = vec3(-0.02, 0.985, 0.66); // the socket for the cable, on the left box
fn v(x: f64, y: f64, z: f64) -> Vec3 {
    vec3(x, y, z)
}

type Kit = BTreeMap<&'static str, Mesh>;
fn of<'a>(k: &'a mut Kit, n: &'static str) -> &'a mut Mesh {
    k.entry(n).or_default()
}

/// A wheel about y, its middle at 0; `s` is 1 where its outside looks to +y.
fn wheel(k: &mut Kit, a: At, s: f64, turn: f64) {
    // Half of its cross section: [radius, across].
    let half = [
        [0.262, 0.088],
        [0.318, 0.124],
        [0.375, 0.132],
        [0.420, 0.118],
        [0.446, 0.080],
        [0.453, 0.030],
    ];
    let mut line: Vec<Vec3> = half.iter().map(|q| v(q[0], q[1], 0.0)).collect();
    line.extend(half.iter().rev().map(|q| v(q[0], -q[1], 0.0)));
    let line = flow(&line, 3);
    let put = |r: f64, y: f64, an: f64| a.at(v(r * an.cos(), y * WIDE, r * an.sin()));
    let m = of(k, "wheel");
    let wires = 46;
    for d in [-1.0, 1.0] {
        for i in 0..wires {
            let a0 = TAU * (i as f64 + 0.25 * (d + 1.0)) / wires as f64 + turn;
            let n = line.len();
            let at: Vec<Vec3> = line
                .iter()
                .enumerate()
                .map(|(j, q)| {
                    put(
                        q.x + 0.0022 * d * if j % 2 == 0 { 1.0 } else { -1.0 },
                        q.y,
                        a0 + d * 0.62 * (j as f64 / (n - 1) as f64 - 0.5),
                    )
                })
                .collect();
            m.bar(&at, 0.0034, 5);
        }
    }
    // Hoops that hold the net, and the rim.
    for (r, y) in [(0.262, 0.088), (0.262, -0.088), (0.375, 0.134), (0.375, -0.134)] {
        let at: Vec<Vec3> = (0..=72).map(|i| put(r, y, TAU * i as f64 / 72.0)).collect();
        m.bar(&at, if r < 0.3 { 0.010 } else { 0.005 }, 8);
    }
    // Treads: a chevron of two bent plates, half a turn's pitch apart at the middle.
    for i in 0..PLATES {
        let a0 = TAU * i as f64 / PLATES as f64 + turn;
        for side in [-1.0, 1.0] {
            let first = m.p.len() as u32;
            let n = 7;
            for j in 0..=n {
                let t = j as f64 / n as f64;
                let y = side * (0.008 + 0.108 * t);
                let sag = 0.030 * t * t * t;
                for (e, up) in [(-0.021, 0.0), (0.021, 0.0), (0.021, 0.0075), (-0.021, 0.0075)] {
                    let an = a0 + (e + 0.060 * t) / R;
                    let r = R - 0.0075 - sag + up;
                    let o = a.way(v(an.cos(), 0.25 * side * t, an.sin())).normalized();
                    m.point(put(r, y, an), if up > 0.0 { o } else { -o });
                }
            }
            for j in 0..n as u32 {
                for e in 0..4u32 {
                    let (p, q) = (first + 4 * j + e, first + 4 * j + (e + 1) % 4);
                    m.t.push([p, q, q + 4]);
                    m.t.push([p, q + 4, p + 4]);
                }
            }
        }
    }
    // Spokes: springy blades from hub to rim.
    for i in 0..10 {
        let a0 = TAU * i as f64 / 10.0 + turn;
        let at: Vec<Vec3> = (0..=8)
            .map(|j| {
                let t = j as f64 / 8.0;
                put(mix(0.095, 0.258, t), s * (0.050 - 0.030 * t), a0 + 0.34 * t * t)
            })
            .collect();
        let ax = a.y;
        m.ribbon(
            &at,
            |j| {
                let w = (at[(j + 1).min(8)] - at[j.saturating_sub(1)]).normalized();
                w.cross(ax)
            },
            0.040,
            0.008,
        );
    }
    let d = of(k, "frame");
    d.lathe(
        At { y: a.y * WIDE, ..a },
        &[
            [0.0, s * 0.075],
            [0.050, s * 0.075],
            [0.062, s * 0.066],
            [0.098, s * 0.062],
            [0.108, s * 0.050],
            [0.108, -s * 0.10],
            [0.085, -s * 0.13],
            [0.0, -s * 0.13],
        ],
        40,
    );
    let w = of(k, "metal");
    for i in 0..8 {
        let q = TAU * i as f64 / 8.0 + turn;
        let c = put(0.080, s * 0.065, q);
        w.rod(c, c + a.y * (s * 0.007), 0.0065);
    }
}
/// A guard over a wheel: a curved sheet with a lip.
fn guard(k: &mut Kit, a: At, from: f64, to: f64) {
    let m = of(k, "panel");
    let (r, half, n) = (0.555, 0.208, 26);
    let sec = [
        (0.026, 1.0),
        (0.0, 0.985),
        (-0.010, 0.86),
        (-0.012, 0.0),
        (-0.010, -0.86),
        (0.0, -0.985),
        (0.026, -1.0),
    ];
    for (thick, sign) in [(0.0, 1.0), (0.007, -1.0)] {
        let first = m.p.len() as u32;
        for i in 0..=n {
            let an = mix(from, to, i as f64 / n as f64).to_radians();
            for (d, y) in sec {
                let r = r - d - thick;
                let o = a
                    .way(v(an.cos(), if (y as f64).abs() > 0.9 { 1.2 * y } else { 0.0 }, an.sin()))
                    .normalized();
                m.point(a.at(v(r * an.cos(), y * half, r * an.sin())), o * sign);
            }
        }
        for i in 0..n as u32 {
            for j in 0..6u32 {
                let q = first + 7 * i + j;
                m.t.push([q, q + 1, q + 8]);
                m.t.push([q, q + 8, q + 7]);
            }
        }
    }
    let f = of(k, "frame");
    for y in [-0.5, 0.5] {
        let at: Vec<Vec3> = (0..=20)
            .map(|i| {
                let an = mix(from + 2.0, to - 2.0, i as f64 / 20.0).to_radians();
                a.at(v((r - 0.014) * an.cos(), y * half, (r - 0.014) * an.sin()))
            })
            .collect();
        f.bar(&at, 0.008, 6);
    }
}
fn build() -> Kit {
    let mut kit = Kit::new();
    let k = &mut kit;
    // ---- chassis: two long rails, cross members, a bed.
    {
        let m = of(k, "frame");
        for y in [-0.40, 0.40] {
            m.block(At::new(-0.06, y, 0.625), v(3.42, 0.055, 0.095), 0.012);
        }
        for x in [1.62, 1.25, 0.86, 0.10, -0.50, -1.22, -1.74] {
            m.block(At::new(x, 0.0, 0.625), v(0.055, 0.80, 0.075), 0.010);
        }
        // Bars under the rails, as in a bridge.
        for y in [-0.40, 0.40] {
            m.bent(
                &[v(0.95, y, 0.58), v(0.55, y, 0.43), v(-0.62, y, 0.43), v(-0.95, y, 0.58)],
                0.08,
                0.016,
            );
            for x in [0.55, 0.15, -0.25, -0.62] {
                m.rod(v(x, y, 0.43), v(x + 0.10, y, 0.60), 0.010);
            }
        }
        // Nose and tail bars.
        m.bent(
            &[v(1.66, -0.40, 0.66), v(1.86, -0.52, 0.74), v(1.86, 0.52, 0.74), v(1.66, 0.40, 0.66)],
            0.10,
            0.021,
        );
        m.bent(
            &[v(1.70, -0.30, 0.60), v(1.88, -0.36, 0.50), v(1.88, 0.36, 0.50), v(1.70, 0.30, 0.60)],
            0.08,
            0.017,
        );
        m.bent(
            &[
                v(-1.72, -0.46, 0.66),
                v(-1.93, -0.50, 0.70),
                v(-1.93, 0.50, 0.70),
                v(-1.72, 0.46, 0.66),
            ],
            0.08,
            0.019,
        );
        m.block(At::new(-1.88, 0.0, 0.60), v(0.12, 0.10, 0.10), 0.015);
    }
    // The bed: planks of light metal with gaps, and a foot plate.
    {
        let m = of(k, "metal");
        for i in 0..7 {
            let y = (i as f64 - 3.0) * 0.148;
            m.block(At::new(-0.88, y, 0.690), v(1.72, 0.134, 0.024), 0.005);
        }
        for (x, l) in [(1.14, 0.76)] {
            for y in [-0.315, 0.315] {
                m.block(At::new(x, y, 0.560), v(l, 0.40, 0.020), 0.006);
                for i in 0..7 {
                    m.block(
                        At::new(x - 0.33 + 0.11 * i as f64, y, 0.574),
                        v(0.016, 0.34, 0.010),
                        0.004,
                    );
                }
            }
        }
    }
    // ---- wheels, their arms and guards.
    for (i, x) in AXLES.iter().enumerate() {
        for s in [-1.0, 1.0] {
            let steer = if i == 0 { 11.0 } else { 0.0 };
            let c = At::new(*x, s * TRACK, R).turned(Z, steer);
            wheel(k, c, s, 0.37 * i as f64 + 0.11 * s);
            let m = of(k, "frame");
            let hub = |dx: f64, dz: f64| c.at(v(dx, -s * 0.165, dz));
            for (dz, z) in [(0.075, 0.655), (-0.075, 0.50)] {
                for dx in [-0.17, 0.17] {
                    m.rod(hub(dx * 0.2, dz), v(x + dx, s * 0.40, z), 0.013);
                }
            }
            m.block(At { o: hub(0.0, 0.0), ..c }, v(0.07, 0.05, 0.22), 0.012);
            let (p, q) = (hub(0.05, -0.05), v(x + 0.05, s * 0.415, 0.80));
            of(k, "metal").rod(p, p + (q - p) * 0.62, 0.012);
            of(k, "frame").rod(p + (q - p) * 0.50, q, 0.021);
            let coil: Vec<Vec3> = {
                let w = (q - p).normalized();
                let e = w.cross(X).normalized();
                let f = w.cross(e);
                (0..=150)
                    .map(|j| {
                        let t = j as f64 / 150.0;
                        let (sn, cs) = (t * TAU * 8.0).sin_cos();
                        p + (q - p) * mix(0.22, 0.72, t) + (e * cs + f * sn) * 0.030
                    })
                    .collect()
            };
            of(k, "strap").bar(&coil, 0.0055, 6);
            let (f, t) = if i == 0 { (32.0, 152.0) } else { (28.0, 148.0) };
            guard(k, c, f, t);
            let m = of(k, "frame");
            for an in [70.0f64, 112.0] {
                let (sn, cs) = an.to_radians().sin_cos();
                m.rod(
                    c.at(v(0.54 * cs, -s * 0.06, 0.54 * sn)),
                    c.at(v(0.10 * cs, -s * 0.150, 0.12)),
                    0.008,
                );
            }
        }
    }
    // ---- two seats, a gap between them for the trunk's foot.
    for s in [-1.0, 1.0] {
        let base = At::new(0.60, s * 0.385, 0.0);
        let f = of(k, "frame");
        for dx in [-0.17, 0.17] {
            for dy in [-0.17, 0.17] {
                f.rod(base.at(v(dx, dy, 0.66)), base.at(v(dx * 1.1, dy, 0.855)), 0.012);
            }
        }
        let back = At::new(0.385, s * 0.385, 0.885).turned(Y, -13.0);
        f.bent(
            &[
                base.at(v(0.215, -0.215, 0.868)),
                base.at(v(-0.20, -0.215, 0.860)),
                back.at(v(-0.030, -0.215, 0.60)),
                back.at(v(-0.030, 0.215, 0.60)),
                base.at(v(-0.20, 0.215, 0.860)),
                base.at(v(0.215, 0.215, 0.868)),
            ],
            0.07,
            0.0135,
        );
        let m = of(k, "seat");
        // Webbing with a pad on it.
        m.block(
            At { o: base.at(v(0.01, 0.0, 0.888)), ..At::new(0.0, 0.0, 0.0).turned(Y, -4.0) },
            v(0.40, 0.385, 0.055),
            0.026,
        );
        for z in [0.115, 0.255, 0.395, 0.525] {
            m.block(At { o: back.at(v(-0.008, 0.0, z)), ..back }, v(0.046, 0.395, 0.118), 0.022);
        }
        of(k, "strap").ribbon(
            &flow(
                &[
                    back.at(v(0.020, 0.12, 0.56)),
                    back.at(v(0.024, 0.10, 0.35)),
                    back.at(v(0.028, 0.06, 0.12)),
                    base.at(v(0.02, 0.10, 0.924)),
                    base.at(v(0.16, 0.19, 0.905)),
                    base.at(v(0.12, 0.235, 0.78)),
                ],
                8,
            ),
            |i| if i < 18 { back.x } else { Z },
            0.040,
            0.004,
        );
    }
    // The controls: a stalk before the left seat, with a screen and a stick.
    {
        let f = of(k, "frame");
        f.bent(&[v(1.52, 0.10, 0.62), v(1.45, 0.14, 1.00), v(1.30, 0.30, 1.06)], 0.08, 0.016);
        let a = At::new(1.30, 0.34, 1.10).turned(Y, 28.0);
        f.block(a, v(0.045, 0.30, 0.17), 0.014);
        f.rod(v(0.98, 0.135, 0.80), v(0.98, 0.135, 0.98), 0.012);
        f.block(At::new(0.98, 0.135, 1.00), v(0.05, 0.05, 0.08), 0.02);
        let g = of(k, "screen");
        g.block(At { o: a.at(v(-0.024, 0.0, 0.005)), ..a }, v(0.004, 0.235, 0.115), 0.0018);
    }
    // ---- boxes slung between the wheels: the battery left, tools right.
    for s in [-1.0, 1.0] {
        let c = v(-0.02, s * 0.70, 0.645);
        of(k, "panel").block(At::new(c.x, c.y, 0.790), v(0.78, 0.52, 0.090), 0.022);
        let m = of(k, if s > 0.0 { "foil" } else { "frame" });
        if s > 0.0 {
            // Crumpled gold blanket.
            let f = |p: Vec3| {
                crate::solids::slab(p, vec3(0.0, 0.0, 0.0), vec3(0.365, 0.235, 0.150), 0.020)
                    - 0.010 * (1.0 - 2.6 * noise(p.x * 9.0, p.y * 9.0, p.z * 9.0).abs()).max(0.0)
                    - 0.006
                        * (1.0 - 2.6 * noise(p.x * 21.0 + 3.0, p.y * 21.0, p.z * 21.0).abs())
                            .max(0.0)
            };
            m.add(&{
                let mut q =
                    crate::nets::net(&f, vec3(-0.40, -0.27, -0.18), vec3(0.40, 0.27, 0.18), 0.006);
                for p in &mut q.p {
                    *p = *p + v(c.x, c.y, 0.595);
                }
                q
            });
        } else {
            m.block(At::new(c.x, c.y, 0.595), v(0.73, 0.47, 0.300), 0.020);
            let w = of(k, "metal");
            for x in [-0.22, 0.20] {
                w.block(At::new(x, -0.938, 0.725), v(0.06, 0.012, 0.08), 0.004);
            }
            w.bent(
                &[
                    v(-0.12, -0.935, 0.60),
                    v(-0.12, -0.975, 0.60),
                    v(0.08, -0.975, 0.60),
                    v(0.08, -0.935, 0.60),
                ],
                0.02,
                0.008,
            );
        }
        let f = of(k, "frame");
        for x in [-0.28, 0.24] {
            f.block(At::new(x, s * 0.66, 0.425), v(0.045, 0.56, 0.022), 0.006);
            f.block(At::new(x, s * 0.945, 0.60), v(0.045, 0.014, 0.37), 0.005);
        }
    }
    {
        let f = of(k, "frame");
        f.block(At::new(PLUG.x, 0.945, PLUG.z), v(0.15, 0.035, 0.12), 0.012);
        f.rod(v(PLUG.x, 0.95, PLUG.z), PLUG, 0.030);
        of(k, "metal").rod(v(PLUG.x, 0.965, PLUG.z), v(PLUG.x, 0.972, PLUG.z), 0.038);
        of(k, "ready").rod(
            v(PLUG.x + 0.055, 0.960, PLUG.z + 0.035),
            v(PLUG.x + 0.055, 0.968, PLUG.z + 0.035),
            0.007,
        );
    }
    // ---- the cradle where the tree lay: a saddle between the seats and two open yokes.
    let tips: Vec<Vec3> = {
        let m = of(k, "panel");
        let mut t = vec![];
        for x in [-0.42, -1.62] {
            m.block(At::new(x, 0.0, 0.745), v(0.080, 1.16, 0.070), 0.012);
            for s in [-1.0, 1.0] {
                m.bent(
                    &[
                        v(x, s * 0.16, 0.790),
                        v(x, s * 0.36, 0.86),
                        v(x, s * 0.60, 1.20),
                        v(x, s * 0.63, 1.50),
                    ],
                    0.14,
                    0.032,
                );
                m.rod(v(x, s * 0.50, 0.77), v(x, s * 0.565, 1.13), 0.014);
                m.rod(
                    v(x + if x < -1.0 { 0.36 } else { -0.36 }, s * 0.50, 0.715),
                    v(x, s * 0.60, 1.21),
                    0.014,
                );
                t.push(v(x, s * 0.63, 1.50));
            }
        }
        let m = of(k, "frame");
        m.rod(v(0.60, 0.0, 0.66), v(0.60, 0.0, 0.80), 0.022);
        m.bent(
            &[
                v(0.60, -0.105, 0.96),
                v(0.60, -0.07, 0.82),
                v(0.60, 0.07, 0.82),
                v(0.60, 0.105, 0.96),
            ],
            0.06,
            0.016,
        );
        m.block(At::new(1.40, 0.0, 0.80), v(0.030, 0.26, 0.30), 0.010);
        m.rod(v(1.55, 0.0, 0.66), v(1.41, 0.0, 0.84), 0.014);
        t
    };
    // Pads on the yokes.
    for x in [-0.42, -1.62] {
        for s in [-1.0, 1.0] {
            let at = rounded(
                &[v(x, s * 0.20, 0.835), v(x, s * 0.335, 0.885), v(x, s * 0.545, 1.185)],
                0.10,
            );
            of(k, "seat").bar(&at, 0.052, 16);
        }
    }
    // Straps: loose, one still across, others thrown over the side.
    {
        let m = of(k, "strap");
        let wave = |p: Vec<Vec3>, much: f64, seed: f64| -> Vec<Vec3> {
            p.into_iter()
                .enumerate()
                .map(|(i, q)| {
                    q + v(noise(i as f64 * 0.16, seed, 0.0), noise(i as f64 * 0.13, seed, 7.0), 0.0)
                        * much
                })
                .collect()
        };
        // Across the front yoke, slack, down on the bed.
        let a = wave(
            flow(
                &[
                    tips[1],
                    v(-0.44, 0.52, 1.18),
                    v(-0.50, 0.30, 0.83),
                    v(-0.62, 0.08, 0.722),
                    v(-0.70, -0.14, 0.724),
                    v(-0.58, -0.32, 0.86),
                    v(-0.46, -0.52, 1.17),
                    tips[0],
                ],
                9,
            ),
            0.012,
            1.0,
        );
        m.ribbon(
            &a,
            |i| {
                let w = (a[(i + 1).min(a.len() - 1)] - a[i.saturating_sub(1)]).normalized();
                v(0.12, 0.0, 1.0) - w * w.z
            },
            0.048,
            0.005,
        );
        // Down the left side from the front yoke, its hook over the box.
        let hang = |m: &mut Mesh, top: Vec3, keys: &[Vec3], seed: f64, face: Vec3| {
            let mut q = vec![top + v(0.0, 0.0, 0.028)];
            q.extend(keys);
            let a = wave(flow(&q, 9), 0.010, seed);
            let tw = seed;
            m.ribbon(
                &a,
                |i| {
                    let t = i as f64 / a.len() as f64;
                    turned(face, Z, 0.9 * (3.0 * t + tw).sin())
                        + v(0.0, 0.0, if i < 4 { 2.0 } else { 0.0 })
                        + if a[i].z < 0.085 { v(0.0, 0.0, 9.0) } else { v(0.0, 0.0, 0.0) }
                },
                0.048,
                0.005,
            );
        };
        hang(
            m,
            tips[1],
            &[
                v(-0.43, 0.672, 1.44),
                v(-0.44, 0.690, 1.15),
                v(-0.41, 0.715, 0.90),
                v(-0.36, 0.82, 0.848),
                v(-0.27, 0.93, 0.842),
                v(-0.25, 0.975, 0.76),
                v(-0.26, 0.98, 0.50),
                v(-0.24, 0.985, 0.36),
            ],
            2.0,
            Y,
        );
        // From the rear yoke to the snow, and along it.
        hang(
            m,
            tips[3],
            &[
                v(-1.655, 0.672, 1.44),
                v(-1.66, 0.690, 1.10),
                v(-1.655, 0.715, 0.875),
                v(-1.70, 0.760, 0.800),
                v(-1.785, 0.785, 0.60),
                v(-1.80, 0.790, 0.22),
                v(-1.815, 0.81, 0.105),
                v(-1.90, 0.88, 0.068),
                v(-2.05, 0.93, 0.069),
                v(-2.16, 1.06, 0.066),
                v(-2.40, 1.09, 0.067),
            ],
            3.3,
            v(0.25, 1.0, 0.0),
        );
        hang(
            m,
            tips[2],
            &[v(-1.63, -0.672, 1.44), v(-1.65, -0.685, 1.25), v(-1.655, -0.69, 0.96)],
            4.1,
            Y,
        );
        hang(
            m,
            tips[0],
            &[v(-0.43, -0.672, 1.44), v(-0.42, -0.685, 1.25), v(-0.41, -0.69, 1.04)],
            5.2,
            Y,
        );
        let b = of(k, "metal");
        for (p, d) in [
            (v(-0.24, 0.985, 0.33), 6.0),
            (v(-1.655, -0.692, 0.93), 4.0),
            (v(-0.41, -0.692, 1.01), -4.0),
        ] {
            let a = At::new(p.x, p.y, p.z).turned(Y, d);
            b.block(a, v(0.060, 0.022, 0.085), 0.006);
            b.bent(
                &[
                    a.at(v(-0.018, 0.0, -0.035)),
                    a.at(v(-0.020, 0.0, -0.085)),
                    a.at(v(0.018, 0.0, -0.095)),
                    a.at(v(0.022, 0.0, -0.065)),
                ],
                0.015,
                0.0055,
            );
        }
    }
    // ---- the reel that the cable came off, at the tail; a mast with a flat dish; a shovel; a rail.
    {
        let c = At::new(-1.90, -0.18, 0.99);
        let m = of(k, "metal");
        for y in [-0.15, 0.15] {
            m.lathe(
                At { o: c.at(v(0.0, y, 0.0)), ..c },
                &[[0.0, 0.006], [0.205, 0.006], [0.205, -0.006], [0.0, -0.006]],
                48,
            );
        }
        let mut q = vec![];
        for i in 0..=1100 {
            let t = i as f64 / 40.0;
            q.push(c.at(v(
                0.118 * (TAU * t).cos(),
                -0.135 + 0.27 * (t / 27.5),
                0.118 * (TAU * t).sin(),
            )));
        }
        of(k, "cable-reel").bar(&q, 0.0085, 6);
        let f = of(k, "frame");
        f.lathe(c, &[[0.108, 0.145], [0.108, -0.145]], 24);
        f.rod(c.at(v(0.0, -0.20, 0.0)), c.at(v(0.0, 0.20, 0.0)), 0.014);
        for y in [-0.19, 0.19] {
            f.rod(c.at(v(0.0, y, 0.0)), v(-1.76, -0.18 + y, 0.68), 0.013);
            f.rod(c.at(v(0.0, y, 0.0)), v(-1.93, -0.18 + y, 0.70), 0.013);
        }
    }
    {
        let f = of(k, "frame");
        f.rod(v(1.60, -0.46, 0.64), v(1.60, -0.46, 1.86), 0.014);
        f.rod(v(1.60, -0.46, 1.86), v(1.60, -0.46, 2.45), 0.0035);
        let a = At::new(1.60, -0.46, 1.80).turned(Y, 58.0).turned(Z, -20.0);
        of(k, "panel").block(At { o: a.at(v(0.05, 0.0, 0.0)), ..a }, v(0.022, 0.36, 0.36), 0.010);
        let f = of(k, "frame");
        f.rod(a.at(v(0.0, 0.0, 0.0)), a.at(v(0.045, 0.0, 0.0)), 0.022);
        f.rod(v(-0.70, -0.985, 0.70), v(0.42, -0.985, 0.72), 0.013);
        of(k, "metal").block(
            At::new(0.55, -0.985, 0.722).turned(X, 8.0),
            v(0.28, 0.022, 0.20),
            0.009,
        );
        of(k, "strap").rod(v(-0.70, -0.985, 0.70), v(-0.80, -0.985, 0.698), 0.017);
    }
    // ---- two lights at the nose.
    for y in [-0.44, 0.44] {
        let a = At::new(1.90, y, 0.84).turned(Y, 5.0);
        let q = At { o: a.o, x: a.y, y: a.x, z: -a.z };
        of(k, "frame").lathe(
            q,
            &[[0.0, -0.075], [0.040, -0.075], [0.066, -0.030], [0.066, 0.022], [0.056, 0.022]],
            32,
        );
        of(k, "frame").rod(v(1.86, y, 0.74), v(1.88, y, 0.80), 0.012);
        of(k, "lamp").lathe(q, &[[0.056, 0.016], [0.050, 0.028], [0.034, 0.036], [0.0, 0.040]], 32);
    }
    // ---- what the tree left behind: sprigs and needles on the bed.
    {
        let m = of(k, "fir");
        let mut d = Dice(21);
        for i in 0..34 {
            let (x, y) = if i < 26 {
                (d.within(-1.75, 0.0), d.within(-0.48, 0.48))
            } else {
                (d.within(-2.9, -1.9), d.within(-0.9, 0.9))
            };
            let z = if i < 26 { 0.712 } else { 0.067 };
            let an = d.within(0.0, TAU);
            let l = d.within(0.05, 0.17);
            let w = v(an.cos(), an.sin(), 0.08);
            let p = v(x, y, z);
            m.bar(&[p, p + w * l], 0.0022, 5);
            for _ in 0..(l * 380.0) as usize {
                let q = p + w * (l * d.unit());
                let o = d.way();
                let o = (o - w * o.dot(w)).normalized() * 0.85 + w * 0.5;
                let o = v(o.x, o.y, o.z.max(-0.1));
                m.bar(&[q, q + o * d.within(0.016, 0.026)], 0.0011, 3);
            }
        }
    }
    kit
}
/// Snow that lies on whatever looks up: seen from above on a fine grid, thick in the middle of
/// a surface and none at its edge.
fn snow(k: &Kit) -> Mesh {
    let h = 0.0065;
    let (x0, y0, x1, y1) = (-2.05, -1.12, 1.98, 1.12);
    let (nx, ny) = (((x1 - x0) / h) as usize, ((y1 - y0) / h) as usize);
    let mut top = vec![-1.0f32; nx * ny];
    let mut up = vec![0.0f32; nx * ny];
    for (name, m) in k {
        if ["cable-reel", "fir", "lamp", "wheel"].contains(name) {
            continue;
        }
        for t in &m.t {
            let [a, b, c] = t.map(|i| m.p[i as usize]);
            let n = (b - a).cross(c - a).normalized().z.abs() as f32;
            let (lx, hx) = (a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x));
            let (ly, hy) = (a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y));
            let den = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
            if den.abs() < 1e-12 {
                continue;
            }
            for j in (((ly - y0) / h).ceil().max(0.0) as usize)
                ..=(((hy - y0) / h).floor().max(0.0) as usize).min(ny - 1)
            {
                for i in (((lx - x0) / h).ceil().max(0.0) as usize)
                    ..=(((hx - x0) / h).floor().max(0.0) as usize).min(nx - 1)
                {
                    let (x, y) = (x0 + i as f64 * h, y0 + j as f64 * h);
                    let u = ((b.y - c.y) * (x - c.x) + (c.x - b.x) * (y - c.y)) / den;
                    let w = ((c.y - a.y) * (x - c.x) + (a.x - c.x) * (y - c.y)) / den;
                    if u < -1e-6 || w < -1e-6 || u + w > 1.0 + 1e-6 {
                        continue;
                    }
                    let z = (u * a.z + w * b.z + (1.0 - u - w) * c.z) as f32;
                    let q = j * nx + i;
                    if z > top[q] {
                        top[q] = z;
                        up[q] = n;
                    }
                }
            }
        }
    }
    // How far each place is from an edge or a slope.
    let mut far = vec![0.0f32; nx * ny];
    for j in 1..ny - 1 {
        for i in 1..nx - 1 {
            let q = j * nx + i;
            if top[q] > 0.0 && up[q] > 0.72 {
                far[q] = 1e3;
            }
        }
    }
    let step = |far: &mut Vec<f32>, q: usize, o: usize, l: f32| {
        if far[q] > 0.0 {
            let e = if (top[q] - top[o]).abs() > 0.012 * l + 0.002 && top[o] < top[q] {
                l * 0.5
            } else if (top[q] - top[o]).abs() > 0.03 {
                1e3
            } else {
                far[o] + l
            };
            if e < far[q] {
                far[q] = e;
            }
        }
    };
    for _ in 0..3 {
        for j in 1..ny - 1 {
            for i in 1..nx - 1 {
                let q = j * nx + i;
                for (o, l) in [(q - 1, 1.0), (q - nx, 1.0), (q - nx - 1, 1.4), (q - nx + 1, 1.4)] {
                    step(&mut far, q, o, l);
                }
            }
        }
        for j in (1..ny - 1).rev() {
            for i in (1..nx - 1).rev() {
                let q = j * nx + i;
                for (o, l) in [(q + 1, 1.0), (q + nx, 1.0), (q + nx + 1, 1.4), (q + nx - 1, 1.4)] {
                    step(&mut far, q, o, l);
                }
            }
        }
    }
    let mut deep = vec![0.0f64; nx * ny];
    for j in 0..ny {
        for i in 0..nx {
            let q = j * nx + i;
            if far[q] <= 0.0 || far[q] > 900.0 {
                continue;
            }
            let (x, y) = (x0 + i as f64 * h, y0 + j as f64 * h);
            let z = top[q] as f64;
            let d = far[q] as f64 * h;
            // Trodden and brushed off where someone climbed in and sat, and where the tree slid.
            let sat = ease(0.30, 0.0, (x - 0.58).hypot((y - 0.385) * 1.2));
            let feet = ease(0.42, 0.1, (x - 1.15).hypot(y - 0.36));
            let slid = if z < 0.80 && x < 0.1 {
                ease(0.34, 0.10, (y + 0.05 * noise(x * 3.0, 0.0, 4.0)).abs())
            } else {
                0.0
            };
            let full = 0.052
                * (1.0
                    + 0.45 * noise(x * 4.0, y * 4.0, 1.0)
                    + 0.18 * noise(x * 13.0, y * 13.0, 2.0))
                - 0.075 * (sat.max(feet * 0.8).max(slid * 0.62))
                - 0.040 * (noise(x * 2.6, y * 3.1, 11.0) - 0.18).max(0.0) / 0.5;
            deep[q] = full.max(0.0) * (1.0 - (-d / 0.024).exp());
        }
    }
    for _ in 0..2 {
        let old = deep.clone();
        for j in 1..ny - 1 {
            for i in 1..nx - 1 {
                let q = j * nx + i;
                if old[q] > 0.0 {
                    deep[q] =
                        0.4 * old[q] + 0.15 * (old[q - 1] + old[q + 1] + old[q - nx] + old[q + nx]);
                }
            }
        }
    }
    let mut m = Mesh::default();
    let mut id = vec![u32::MAX; nx * ny];
    let on = |q: usize| deep[q] > 0.0022;
    for j in 1..ny - 2 {
        for i in 1..nx - 2 {
            let c = [j * nx + i, j * nx + i + 1, (j + 1) * nx + i + 1, (j + 1) * nx + i];
            if !c.iter().any(|q| on(*q)) {
                continue;
            }
            let hi = c.iter().filter(|q| on(**q)).map(|q| top[*q]).fold(-9.0f32, f32::max);
            // Where the ground under a corner falls away, the cap's own rim turns down to it.
            let ids = c.map(|q| {
                if (top[q] - hi).abs() < 0.02 {
                    if id[q] == u32::MAX {
                        let z = top[q] as f64 + if on(q) { deep[q] } else { -0.002 };
                        id[q] =
                            m.point(vec3(x0 + (q % nx) as f64 * h, y0 + (q / nx) as f64 * h, z), Z);
                    }
                    id[q]
                } else {
                    m.point(
                        vec3(x0 + (q % nx) as f64 * h, y0 + (q / nx) as f64 * h, hi as f64 - 0.004),
                        Z,
                    )
                }
            });
            m.t.push([ids[0], ids[1], ids[2]]);
            m.t.push([ids[0], ids[2], ids[3]]);
        }
    }
    m.n = vec![vec3(0.0, 0.0, 0.0); m.p.len()];
    for t in &m.t {
        let [a, b, c] = t.map(|i| i as usize);
        let g = (m.p[b] - m.p[a]).cross(m.p[c] - m.p[a]);
        for i in [a, b, c] {
            m.n[i] = m.n[i] + g;
        }
    }
    for n in &mut m.n {
        *n = n.normalized();
    }
    m
}
fn save(m: &Mesh, path: &Path) {
    let mut f = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(path).unwrap());
    for p in &m.p {
        writeln!(f, "v {:.5} {:.5} {:.5}", -p.x, -p.y, p.z).unwrap();
    }
    // Dust: how far down, and in blots; bottom row of the picture is white, as for the suit's cloth.
    for (p, n) in m.p.iter().zip(&m.n) {
        let blot = 0.5 + 0.9 * rough(p.x * 4.0, p.y * 4.0, p.z * 4.0, 4);
        writeln!(
            f,
            "vt {:.3} 0.02",
            (0.10 + 0.55 * blot * ease(1.25, 0.45, p.z) + 0.10 * n.z).clamp(0.02, 0.98)
        )
        .unwrap();
    }
    for n in &m.n {
        writeln!(f, "vn {:.3} {:.3} {:.3}", -n.x, -n.y, n.z).unwrap();
    }
    for t in &m.t {
        let [a, b, c] = t.map(|i| i as usize);
        let g = (m.p[b] - m.p[a]).cross(m.p[c] - m.p[a]);
        let [a, b, c] = if g.dot(m.n[a] + m.n[b] + m.n[c]) < 0.0 { [a, c, b] } else { [a, b, c] }
            .map(|i| i + 1);
        writeln!(f, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}").unwrap();
    }
}
pub fn write(to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    let mut k = build();
    let s = snow(&k);
    k.insert("snow", s);
    // What is left on the reel is the same stuff as the cable.
    let r = k.remove("cable-reel").unwrap();
    k.insert("reel", r);
    let (mut lo, mut hi) = (v(9.0, 9.0, 9.0), v(-9.0, -9.0, -9.0));
    std::thread::scope(|sc| {
        for (n, m) in &k {
            sc.spawn(move || save(m, &to.join(format!("{n}.obj"))));
        }
    });
    for (n, m) in &k {
        for p in &m.p {
            lo = v(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
            hi = v(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
        }
        eprintln!("{n}: {}", m.t.len());
    }
    eprintln!("from {:.2} {:.2} {:.2} to {:.2} {:.2} {:.2}", lo.x, lo.y, lo.z, hi.x, hi.y, hi.z);
    let wheels: Vec<String> = AXLES
        .iter()
        .flat_map(|x| [-1.0, 1.0].map(|s| format!("[{:.3},{:.3}]", -x, -s * TRACK)))
        .collect();
    std::fs::write(to.join("rover.json"), format!(r#"{{"wheels":[{}],"wheel_radius":{R},"wheel_width":0.36,"tread_half_width":0.158,"tread_pitch":{:.4},"socket":[{:.3},{:.3},{:.3}],"steer_degrees":11}}"#, wheels.join(","), TAU * R / PLATES as f64, -PLUG.x, -PLUG.y, PLUG.z)).unwrap();
}
