//! The suit's cloth: cut with the arms out and the legs straight, too long for the body as
//! real suits are, then worn: the body moves into its pose and the cloth settles on it.
use crate::kit::*;
use crate::pose::*;
use crate::solids::*;
use crate::vector::{vec3, Vec3};
use std::collections::HashMap;

pub struct Cloth {
    /// As cut, and as worn.
    pub cut: Vec<Vec3>,
    pub worn: Vec<Vec3>,
    pub t: Vec<[u32; 3]>,
    /// The bone each place is mostly on, and how far along its limb, 0 to 1.
    pub on: Vec<(usize, f64)>,
}
/// A round bar of the body: bone, from, to (in its axes from its joint), thick at each.
#[derive(Clone, Copy)]
struct Bar {
    bone: usize,
    a: Vec3,
    b: Vec3,
    ra: f64,
    rb: f64,
}
/// A rounded block of the body.
#[derive(Clone, Copy)]
struct Block {
    bone: usize,
    at: Vec3,
    half: Vec3,
    r: f64,
}

const SLACK: f64 = 0.021; // how far a place may wander before the lacing holds it
const PUFF: f64 = 0.010; // how much wider the cloth is cut than the body
fn bars() -> Vec<Bar> {
    let mut v = vec![];
    for s in 0..2 {
        let (l, a) = (leg_way(s), arm_way(s));
        let k = if s == 0 { -1.0 } else { 1.0 };
        let o = vec3(0.0, 0.0, 0.0);
        v.push(Bar {
            bone: thigh(s),
            a: vec3(k * 0.004, 0.0, 0.0),
            b: l * THIGH,
            ra: 0.112,
            rb: 0.092,
        });
        // The calf sits behind the shin's line.
        v.push(Bar { bone: shin(s), a: o, b: l * SHIN, ra: 0.090, rb: 0.086 });
        v.push(Bar {
            bone: shin(s),
            a: l * 0.10 + vec3(0.0, -0.014, 0.0),
            b: l * 0.21 + vec3(0.0, -0.012, 0.0),
            ra: 0.090,
            rb: 0.088,
        });
        v.push(Bar { bone: upper(s), a: o, b: a * UPPER, ra: 0.090, rb: 0.074 });
        v.push(Bar { bone: fore(s), a: o, b: a * FORE, ra: 0.075, rb: 0.056 });
    }
    v
}
fn blocks() -> Vec<Block> {
    vec![
        Block {
            bone: PELVIS,
            at: vec3(0.0, -0.006, 0.025),
            half: vec3(0.186, 0.138, 0.120),
            r: 0.112,
        },
        Block { bone: TORSO, at: vec3(0.0, 0.0, 0.02), half: vec3(0.160, 0.122, 0.13), r: 0.105 },
        Block {
            bone: TORSO,
            at: vec3(0.0, 0.004, 0.250),
            half: vec3(0.196, 0.142, 0.215),
            r: 0.118,
        },
        Block { bone: TORSO, at: vec3(0.0, 0.0, 0.40), half: vec3(0.150, 0.110, 0.10), r: 0.085 },
    ]
}
/// The bodice as cut, at places of the cut pose.
fn cut_shape(p: Vec3, b: &[Bone; BONES], bars: &[Bar], blocks: &[Block]) -> f64 {
    let mut trunk = 1e9f64;
    for k in blocks {
        let q = b[k.bone].local(p);
        trunk = cup(trunk, slab(q, k.at, k.half, k.r), if trunk > 1e8 { 1e-3 } else { 0.06 });
    }
    let mut d = trunk;
    for s in 0..2 {
        let (mut leg, mut arm) = (1e9f64, 1e9f64);
        for k in bars {
            let q = b[k.bone].local(p);
            let e = limb(q, k.a, k.b, k.ra, k.rb).0;
            if k.bone == thigh(s) || k.bone == shin(s) {
                leg = if leg > 1e8 { e } else { cup(leg, e, 0.04) };
            }
            if k.bone == upper(s) || k.bone == fore(s) {
                arm = if arm > 1e8 { e } else { cup(arm, e, 0.03) };
            }
        }
        d = cup(d, leg, 0.035);
        d = cup(d, arm, 0.055);
    }
    d - PUFF
}

struct Dist {
    i: u32,
    j: u32,
    rest: f32,
    soft: f32,
    l: f32,
}

/// How thick straps press: places that a strap or belt runs over are held to the body.
pub fn strapped(p: Vec3, on: (usize, f64)) -> f64 {
    strap(p, on).max(belt(p, on))
}
/// Where a sleeve goes into its gauntlet.
fn tucked(on: (usize, f64)) -> f64 {
    if on.0 == fore(0) || on.0 == fore(1) {
        ease(0.58, 0.68, on.1)
    } else {
        0.0
    }
}
/// Shoulder straps, over the shoulders from the pack to the belt in front. p as cut.
pub fn strap(p: Vec3, on: (usize, f64)) -> f64 {
    if !(on.0 == TORSO || on.0 == upper(0) || on.0 == upper(1)) {
        return 0.0;
    }
    if p.z < 1.12 {
        return 0.0;
    }
    let x = p.x.abs() - 0.128;
    ease(0.027, 0.021, x.abs())
}
/// The harness's belt round the hips.
pub fn belt(p: Vec3, on: (usize, f64)) -> f64 {
    if !(on.0 == PELVIS || on.0 == TORSO) {
        return 0.0;
    }
    ease(0.026, 0.021, (p.z - 1.105).abs())
}

pub fn wear(h: f64, beats: usize) -> Cloth {
    let (bars, blocks) = (bars(), blocks());
    let b0 = pose(0.0);
    let f = |p: Vec3| cut_shape(p, &b0, &bars, &blocks);
    let m = crate::nets::net(&f, vec3(-0.62, -0.20, 0.04), vec3(0.62, 0.20, 1.66), h);
    let (mut cut, t) = (m.p, m.t);
    let n = cut.len();
    // Neighbours; then an evener net.
    let mut near: Vec<Vec<u32>> = vec![vec![]; n];
    for q in &t {
        for k in 0..3 {
            let (a, c) = (q[k], q[(k + 1) % 3]);
            if !near[a as usize].contains(&c) {
                near[a as usize].push(c);
            }
            if !near[c as usize].contains(&a) {
                near[c as usize].push(a);
            }
        }
    }
    for _ in 0..6 {
        let old = cut.clone();
        for i in 0..n {
            let mut s = vec3(0.0, 0.0, 0.0);
            for j in &near[i] {
                s = s + old[*j as usize];
            }
            let mut p = old[i] * 0.4 + s * (0.6 / near[i].len() as f64);
            // Back to the surface.
            let e = 0.002;
            let g = vec3(
                f(p + vec3(e, 0.0, 0.0)) - f(p - vec3(e, 0.0, 0.0)),
                f(p + vec3(0.0, e, 0.0)) - f(p - vec3(0.0, e, 0.0)),
                f(p + vec3(0.0, 0.0, e)) - f(p - vec3(0.0, 0.0, e)),
            )
            .normalized();
            p = p - g * f(p);
            cut[i] = p;
        }
    }
    // Which bone, how far along; and how much each bone carries it.
    let mut on = vec![(0usize, 0.0f64); n];
    let mut w: Vec<Vec<(usize, f64)>> = vec![vec![]; n];
    for i in 0..n {
        let p = cut[i];
        let mut d = vec![(1e9f64, 0.0f64); BONES];
        for k in &bars {
            let (e, t) = limb(b0[k.bone].local(p), k.a, k.b, k.ra, k.rb);
            if e < d[k.bone].0 {
                d[k.bone] = (e, if k.b.length() > 0.25 { t } else { d[k.bone].1 });
            }
        }
        for k in &blocks {
            let e = slab(b0[k.bone].local(p), k.at, k.half, k.r);
            if e < d[k.bone].0 {
                d[k.bone] = (e, 0.0);
            }
        }
        let best = (0..BONES).min_by(|a, b| d[*a].0.total_cmp(&d[*b].0)).unwrap();
        let limb_t = {
            let mut t = d[best].1;
            for k in &bars {
                if k.bone == best && k.b.length() > 0.25 {
                    t = limb(b0[best].local(p), k.a, k.b, k.ra, k.rb).1;
                }
            }
            t
        };
        on[i] = (best, limb_t);
        let mut all = 0.0;
        for k in 0..BONES {
            let e = (d[k].0 - d[best].0) / 0.030;
            let v = (-e * e).exp();
            if v > 0.01 {
                w[i].push((k, v));
                all += v;
            }
        }
        for x in &mut w[i] {
            x.1 /= all;
        }
    }
    // Held fast: at the neck, inside the gloves and inside the boots.
    let hold: Vec<bool> = (0..n)
        .map(|i| {
            let (k, t) = on[i];
            (0..2).any(|s| (k == fore(s) && t > 0.955) || (k == shin(s) && t > 0.90))
                || (k == TORSO && cut[i].z > 1.565)
        })
        .collect();
    // How much too long the cloth is along the limb, and round it.
    let long = |i: usize| -> (Vec3, f64, f64) {
        let (k, t) = on[i];
        let p = cut[i];
        let side = |s: usize| {
            // A seam down the outside keeps its length, so the cloth puckers along it.
            let a = if k == upper(s) || k == fore(s) { arm_way(s) } else { leg_way(s) };
            let q = b0[k].local(p);
            let q = (q - a * q.dot(a)).normalized();
            let out = if s == 0 { -1.0 } else { 1.0 };
            let seam = q.dot(vec3(out, 0.0, 0.0) - a * (out * a.x));
            (a, 1.0 - 0.75 * ease(0.975, 0.995, seam) - 0.6 * ease(0.96, 0.99, -seam))
        };
        let patchy = (1.0 + 1.5 * noise(p.x * 6.5, p.y * 6.5 + 3.0, p.z * 5.0)).max(0.12);
        for s in 0..2 {
            if k == thigh(s) {
                let (a, m) = side(s);
                return (
                    a,
                    m * patchy * (0.03 + 0.21 * ease(0.62, 0.92, t) + 0.13 * ease(0.50, 0.15, t)),
                    0.02,
                );
            }
            if k == shin(s) {
                let (a, m) = side(s);
                return (
                    a,
                    m * patchy * (0.04 + 0.21 * ease(0.14, 0.34, t) + 0.16 * ease(0.12, 0.0, t)),
                    0.02,
                );
            }
            if k == upper(s) {
                let (a, m) = side(s);
                return (a, m * patchy * mix(0.07, 0.15, t), 0.02);
            }
            if k == fore(s) {
                let (a, m) = side(s);
                return (
                    a,
                    m * patchy * (0.11 + 0.05 * ease(0.3, 0.0, t)) * ease(0.72, 0.58, t),
                    0.02,
                );
            }
        }
        let z = vec3(0.0, 0.0, 1.0);
        if k == PELVIS {
            (z, patchy * 0.07, 0.015)
        } else {
            (z, patchy * (0.03 + 0.13 * ease(1.22, 1.06, p.z)), 0.015)
        }
    };
    let want: Vec<_> = (0..n)
        .map(|i| {
            let (a, l, r) = long(i);
            let p = cut[i];
            let c = b0[on[i].0].local(p);
            let round = (c - a * c.dot(a)).normalized();
            let lean = 1.1 * noise(p.x * 5.0 + 31.0, p.y * 5.0, p.z * 3.6)
                + 0.35 * noise(p.x * 13.0, p.y * 13.0 + 8.0, p.z * 9.0);
            let a = turned(a, round, lean);
            // High on the thigh the folds fan out from the crotch.
            let fan = if on[i].0 == thigh(0) || on[i].0 == thigh(1) {
                ease(0.60, 0.30, on[i].1)
            } else if on[i].0 == PELVIS {
                ease(1.03, 0.95, p.z)
            } else {
                0.0
            };
            let from = p - vec3(0.0, p.y * 0.8, 0.86);
            let q = round.cross(from).normalized();
            let q = if q.dot(a) < 0.0 { -q } else { q };
            ((a * (1.0 - fan) + q * fan).normalized(), l, r)
        })
        .collect();
    let mut links: Vec<Dist> = vec![];
    let mut seen: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    for q in &t {
        for k in 0..3 {
            let (a, c, o) = (q[k], q[(k + 1) % 3], q[(k + 2) % 3]);
            seen.entry((a.min(c), a.max(c))).or_default().push(o);
        }
    }
    let rest = |a: usize, c: usize| {
        let e = cut[c] - cut[a];
        let (x, y) = (want[a], want[c]);
        let (way, l, r) = ((x.0 + y.0).normalized(), 0.5 * (x.1 + y.1), 0.5 * (x.2 + y.2));
        let along = way * e.dot(way);
        (along * (1.0 + l) + (e - along) * (1.0 + r)).length()
    };
    let mut keys: Vec<_> = seen.iter().collect();
    keys.sort();
    // Bending: the far corners of two triangles, and places two steps apart, resist folding.
    for (k, o) in &keys {
        links.push(Dist {
            i: k.0,
            j: k.1,
            rest: rest(k.0 as usize, k.1 as usize) as f32,
            soft: 0.0,
            l: 0.0,
        });
        if let [a, c] = o[..] {
            links.push(Dist {
                i: a,
                j: c,
                rest: rest(a as usize, c as usize) as f32,
                soft: 2.0e-5,
                l: 0.0,
            });
        }
    }
    for i in 0..n {
        // Three steps on: thick cloth folds no tighter.
        for a in &near[i] {
            for c in &near[*a as usize] {
                let (u, v) = (cut[*a as usize] - cut[i], cut[*c as usize] - cut[*a as usize]);
                if (*c as usize) > i && u.normalized().dot(v.normalized()) > 0.94 {
                    links.push(Dist {
                        i: i as u32,
                        j: *c,
                        rest: rest(i, *c as usize) as f32,
                        soft: 4.0e-5,
                        l: 0.0,
                    });
                }
            }
        }
    }
    // Far stiffer over four steps, so that the folds are few and broad.
    for i in 0..n {
        for a in &near[i] {
            let way = (cut[*a as usize] - cut[i]).normalized();
            let mut at = *a as usize;
            for _ in 0..3 {
                at = *near[at]
                    .iter()
                    .max_by(|x, y| {
                        let g = |k: u32| (cut[k as usize] - cut[at]).normalized().dot(way);
                        g(**x).total_cmp(&g(**y))
                    })
                    .unwrap() as usize;
            }
            if at > i {
                links.push(Dist { i: i as u32, j: at as u32, rest: rest(i, at) as f32, soft: if matches!(on[i].0, k if k == thigh(0) || k == thigh(1) || k == shin(0) || k == shin(1)) { 4.0e-5 } else { 1.6e-4 }, l: 0.0 });
            }
        }
    }
    // Mix the order, so that none leads.
    let mut dice = Dice(7);
    for i in (1..links.len()).rev() {
        links.swap(i, dice.below(i + 1));
    }
    eprintln!("cloth: {n} places, {} links", links.len());

    let skin = |b: &[Bone; BONES], i: usize| {
        let mut p = vec3(0.0, 0.0, 0.0);
        for (k, v) in &w[i] {
            p = p + b[*k].world(b0[*k].local(cut[i])) * *v;
        }
        p
    };
    let press: Vec<f64> = (0..n).map(|i| strapped(cut[i], on[i]).max(tucked(on[i]))).collect();
    let mut x: Vec<Vec3> = cut.clone();
    let mut v = vec![vec3(0.0, 0.0, 0.0); n];
    let mut dice = Dice(11);
    for p in &mut x {
        let q = *p;
        *p = *p
            + dice.way() * 0.0006
            + vec3(
                noise(q.x * 21.0, q.y * 21.0, q.z * 27.0),
                noise(q.x * 21.0 + 9.0, q.y * 21.0, q.z * 27.0),
                0.0,
            ) * 0.005;
    }
    let mut last: Vec<Vec3> = (0..n).map(|i| skin(&b0, i)).collect();
    let dt = 1.0 / 400.0;
    let gravity = vec3(0.0, 0.0, -7.0);
    let mut fan: Vec<Vec3> = vec![];
    for beat in 0..beats {
        // It moves for the first six tenths, then the cloth settles.
        let q = ease(0.0, 1.0, beat as f64 / (0.6 * beats as f64));
        let b = pose(q);
        let now: Vec<Vec3> = (0..n).map(|i| skin(&b, i)).collect();
        // A little pressure inside, from the way each place faces.
        if beat % 4 == 0 {
            fan = vec![vec3(0.0, 0.0, 0.0); n];
            for t in &t {
                let [a, c, d] = t.map(|i| i as usize);
                let k = (x[c] - x[a]).cross(x[d] - x[a]);
                for i in [a, c, d] {
                    fan[i] = fan[i] + k;
                }
            }
            for k in &mut fan {
                *k = k.normalized();
            }
        }
        let air = 2.0;
        let old: Vec<Vec3> = (0..n)
            .map(|i| {
                x[i] = x[i] + (now[i] - last[i]);
                x[i]
            })
            .collect();
        for i in 0..n {
            v[i] = (v[i] + (gravity + fan[i] * air) * dt) * 0.985;
            x[i] = x[i] + v[i] * dt;
        }
        for l in &mut links {
            l.l = 0.0;
        }
        for _ in 0..2 {
            for l in &mut links {
                let (i, j) = (l.i as usize, l.j as usize);
                let e = x[j] - x[i];
                let d = e.length().max(1e-9);
                let c = d - l.rest as f64;
                // Slack cloth may be shorter than its rest between far places: only a little push back.
                let a = l.soft as f64 / (dt * dt);
                let s = (c - a * l.l as f64) / (2.0 + a);
                l.l += s as f32;
                let g = e * (s / d);
                x[i] = x[i] + g;
                x[j] = x[j] - g;
            }
        }
        // The body pushes out, and holds by friction.
        for i in 0..n {
            if hold[i] {
                x[i] = now[i];
                v[i] = vec3(0.0, 0.0, 0.0);
                continue;
            }
            let mut touch = 0.0f64;
            let mut far = 1e9f64;
            let mut way = vec3(0.0, 0.0, 0.0);
            for k in &bars {
                let q = b[k.bone].local(x[i]);
                let (dir, o) = (k.b - k.a, q - k.a);
                let t = (o.dot(dir) / dir.dot(dir)).clamp(0.0, 1.0);
                let out = o - dir * t;
                let l = out.length();
                let e = l - mix(k.ra, k.rb, t);
                if e < far {
                    far = e;
                    way = b[k.bone].turn.mul(out * (1.0 / l.max(1e-9)));
                }
                if e < 0.002 {
                    x[i] = x[i] + b[k.bone].turn.mul(out * ((0.002 - e) / l.max(1e-9)));
                    touch = touch.max(0.002 - e);
                }
            }
            for k in &blocks {
                let q = b[k.bone].local(x[i]) - k.at;
                let (ax, ay, az) = (
                    q.x.abs() - k.half.x + k.r,
                    q.y.abs() - k.half.y + k.r,
                    q.z.abs() - k.half.z + k.r,
                );
                let c = vec3(ax.max(0.0), ay.max(0.0), az.max(0.0));
                let l = c.length();
                let (e, g) = if l > 1e-9 {
                    (
                        l - k.r,
                        vec3(c.x.copysign(q.x), c.y.copysign(q.y), c.z.copysign(q.z)) * (1.0 / l),
                    )
                } else if ay > ax.max(az) {
                    (ay - k.r, vec3(0.0, 1f64.copysign(q.y), 0.0))
                } else if ax > az {
                    (ax - k.r, vec3(1f64.copysign(q.x), 0.0, 0.0))
                } else {
                    (az - k.r, vec3(0.0, 0.0, 1f64.copysign(q.z)))
                };
                if e < far {
                    far = e;
                    way = b[k.bone].turn.mul(g);
                }
                if e < 0.002 {
                    x[i] = x[i] + b[k.bone].turn.mul(g * (0.002 - e));
                    touch = touch.max(0.002 - e);
                }
            }
            // Under the cover the suit is laced to the body: no place wanders far.
            let off = now[i] - x[i];
            let l = off.length();
            if l > SLACK {
                x[i] = x[i] + off * (0.35 * (l - SLACK) / l);
            }
            if press[i] > 0.0 && far > 0.004 {
                x[i] = x[i] - way * ((far - 0.004) * 0.25 * press[i]);
                touch = 1.0;
            }
            let mut step = x[i] - old[i];
            if touch > 0.0 {
                step = step * 0.45;
                x[i] = old[i] + step;
            }
            let s = step * (1.0 / dt);
            let l = s.length();
            v[i] = if l > 1.2 { s * (1.2 / l) } else { s };
        }
        // Cloth does not pass through cloth.
        if beat % 3 == 2 {
            apart(&mut x, &cut, &hold, 0.0085);
        }
        last = now;
    }
    Cloth { cut, worn: x, t, on }
}
/// Pushes places apart that are closer than `gap` though they were cut well apart.
fn apart(x: &mut [Vec3], cut: &[Vec3], hold: &[bool], gap: f64) {
    let key = |p: Vec3| {
        ((p.x / gap).floor() as i32, (p.y / gap).floor() as i32, (p.z / gap).floor() as i32)
    };
    let mut at: Vec<(u64, u32)> = Vec::with_capacity(x.len());
    let pack = |k: (i32, i32, i32)| {
        ((k.0 + 4096) as u64) << 40 | ((k.1 + 4096) as u64) << 20 | (k.2 + 4096) as u64
    };
    for (i, p) in x.iter().enumerate() {
        at.push((pack(key(*p)), i as u32));
    }
    at.sort_unstable();
    let mut go: HashMap<u64, (u32, u32)> = HashMap::with_capacity(x.len());
    let mut s = 0;
    while s < at.len() {
        let mut e = s;
        while e < at.len() && at[e].0 == at[s].0 {
            e += 1;
        }
        go.insert(at[s].0, (s as u32, e as u32));
        s = e;
    }
    for i in 0..x.len() {
        let k = key(x[i]);
        for a in -1..=1 {
            for b in -1..=1 {
                for c in -1..=1 {
                    if let Some((s, e)) = go.get(&pack((k.0 + a, k.1 + b, k.2 + c))) {
                        for q in &at[*s as usize..*e as usize] {
                            let j = q.1 as usize;
                            if j <= i || (cut[i] - cut[j]).length() < 2.6 * gap {
                                continue;
                            }
                            let d = x[j] - x[i];
                            let l = d.length();
                            if l < gap && l > 1e-6 {
                                let g = d * (0.4 * (gap - l) / l);
                                if !hold[i] {
                                    x[i] = x[i] - g;
                                }
                                if !hold[j] {
                                    x[j] = x[j] + g;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
