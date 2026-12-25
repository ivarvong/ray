//! Meshes made from a few numbers: turned profiles, tubes and bevelled boxes.
//! Normals come from the formula, not from the triangles, so glass and metal
//! stay smooth.

use crate::limits::short;
use spectra::{vec3, Vec3};
use std::collections::HashMap;
use std::f64::consts::TAU;
use trace::MeshData;

/// A grid of points that wraps around `u` and perhaps `v`.
fn grid(
    nu: usize,
    nv: usize,
    wrap_v: bool,
    at: impl Fn(usize, usize) -> (Vec3, Vec3, [f64; 2]),
) -> MeshData {
    let mut m = MeshData::default();
    for v in 0..=nv {
        for u in 0..=nu {
            let (p, n, uv) = at(u % nu, if wrap_v { v % nv } else { v });
            m.positions.push(p);
            m.normals.push(n);
            m.uvs.push([
                if u == nu { 1.0 } else { uv[0] },
                if wrap_v && v == nv { 1.0 } else { uv[1] },
            ]);
        }
    }
    let id = |u: usize, v: usize| (v * (nu + 1) + u) as u32;
    for v in 0..nv {
        for u in 0..nu {
            m.triangles.push([id(u, v), id(u + 1, v), id(u + 1, v + 1)]);
            m.triangles.push([id(u, v), id(u + 1, v + 1), id(u, v + 1)]);
        }
    }
    m
}

fn append(a: &mut MeshData, b: MeshData) {
    let base = a.positions.len() as u32;
    a.positions.extend(b.positions);
    a.normals.extend(b.normals);
    a.uvs.extend(b.uvs);
    a.triangles.extend(b.triangles.into_iter().map(|t| t.map(|i| i + base)));
}

/// Winds every triangle to agree with its normals, then turns the whole
/// surface inside out if it encloses negative volume.
fn outward(mut m: MeshData) -> MeshData {
    let corners = |m: &MeshData, t: &[u32; 3]| t.map(|i| m.positions[i as usize]);
    for i in 0..m.triangles.len() {
        let t = m.triangles[i];
        let [a, b, c] = corners(&m, &t);
        let n = t.iter().fold(vec3(0.0, 0.0, 0.0), |s, &i| s + m.normals[i as usize]);
        if (b - a).cross(c - a).dot(n) < 0.0 {
            m.triangles[i].swap(1, 2);
        }
    }
    let volume: f64 = m
        .triangles
        .iter()
        .map(|t| {
            let [a, b, c] = corners(&m, t);
            a.dot(b.cross(c))
        })
        .sum();
    if volume < 0.0 {
        m.triangles.iter_mut().for_each(|t| t.swap(1, 2));
        m.normals.iter_mut().for_each(|n| *n = -*n);
    }
    m
}

/// Catmull-Rom through `points`, `steps` pieces between each pair.
fn curve<const N: usize>(points: &[[f64; N]], closed: bool, steps: usize) -> Vec<[f64; N]> {
    let n = points.len() as isize;
    let get = |i: isize| -> [f64; N] {
        if closed {
            return points[i.rem_euclid(n) as usize];
        }
        if i < 0 {
            std::array::from_fn(|k| 2.0 * points[0][k] - points[1][k])
        } else if i >= n {
            std::array::from_fn(|k| 2.0 * points[n as usize - 1][k] - points[n as usize - 2][k])
        } else {
            points[i as usize]
        }
    };
    let spans = if closed { n } else { n - 1 };
    let mut out: Vec<[f64; N]> = (0..spans)
        .flat_map(|i| (0..steps).map(move |s| (i, s as f64 / steps as f64)))
        .map(|(i, t)| {
            let [a, b, c, d] = [get(i - 1), get(i), get(i + 1), get(i + 2)];
            std::array::from_fn(|k| {
                0.5 * (2.0 * b[k]
                    + t * (c[k] - a[k]
                        + t * (2.0 * a[k] - 5.0 * b[k] + 4.0 * c[k] - d[k]
                            + t * (3.0 * (b[k] - c[k]) + d[k] - a[k]))))
            })
        })
        .collect();
    if !closed {
        out.push(points[n as usize - 1]);
    }
    out
}

/// How far along a line each of its points is, from 0 to 1.
fn lengths(line: impl Iterator<Item = Vec3>) -> Vec<f64> {
    let mut last = None;
    let mut sum = 0.0;
    let along: Vec<f64> = line
        .map(|p| {
            sum += last.replace(p).map_or(0.0, |q| (p - q).length());
            sum
        })
        .collect();
    along.into_iter().map(|a| a / sum).collect()
}

/// Pieces between two points of a smooth profile.
const CURVE: usize = 24;
/// Rings in the round end of a tube.
const CAP: usize = 12;
/// Pieces between two points of a tube.
fn pieces(points: usize) -> usize {
    (600 / points.max(1)).clamp(8, 64)
}

/// Spins `[radius, height]` points about z. With `smooth`, a rounded curve runs
/// through the points; without, each point is a sharp ring.
pub fn lathe(profile: &[[f64; 2]], closed: bool, smooth: bool, around: usize) -> MeshData {
    let line = if smooth { curve(profile, closed, CURVE) } else { profile.to_vec() };
    let line: Vec<[f64; 2]> = line.into_iter().map(|[r, z]| [r.max(0.0), z]).collect();
    let n = line.len();
    let spans = if closed { n } else { n - 1 };
    // How far along the profile each point is, 0 to 1, so that a picture wrapped
    // around keeps its proportions.
    let along = lengths((0..=spans).map(|i| {
        let [r, z] = line[i % n];
        vec3(r, 0.0, z)
    }));
    let turn = |u: usize| {
        let (s, c) = (TAU * u as f64 / around as f64).sin_cos();
        (c, s)
    };
    let slope = |a: [f64; 2], b: [f64; 2]| {
        let d = [b[0] - a[0], b[1] - a[1]];
        let l = d[0].hypot(d[1]);
        [d[1] / l, -d[0] / l]
    };
    let place = |[r, z]: [f64; 2], [nr, nz]: [f64; 2], u: usize, v: f64| {
        let (c, s) = turn(u);
        (vec3(r * c, r * s, z), vec3(nr * c, nr * s, nz), [u as f64 / around as f64, v])
    };
    let mesh = if smooth {
        let normal = |i: usize| {
            let (a, b) = if closed {
                (line[(i + n - 1) % n], line[(i + 1) % n])
            } else {
                (line[i.saturating_sub(1)], line[(i + 1).min(n - 1)])
            };
            // On the axis a smooth surface is level.
            let k = slope(a, b);
            if !closed && line[i][0] < 1e-12 {
                [0.0, 1f64.copysign(k[1])]
            } else {
                k
            }
        };
        grid(around, spans, closed, |u, v| place(line[v], normal(v), u, along[v]))
    } else {
        let mut m = MeshData::default();
        for i in 0..spans {
            let (a, b) = (line[i], line[(i + 1) % n]);
            if (b[0] - a[0]).hypot(b[1] - a[1]) < 1e-15 {
                continue;
            }
            let k = slope(a, b);
            append(
                &mut m,
                grid(around, 1, false, |u, v| {
                    place(if v == 0 { a } else { b }, k, u, along[i + v])
                }),
            );
        }
        m
    };
    outward(mesh)
}

/// A round tube along a smooth curve through `points`.
pub fn tube(points: &[[f64; 3]], closed: bool, radius: f64, around: usize) -> MeshData {
    let steps = pieces(points.len());
    let line: Vec<Vec3> = curve(points, closed, steps).into_iter().map(Vec3::from).collect();
    let n = line.len();
    let ahead = |i: usize| {
        let (a, b) = if closed {
            (line[(i + n - 1) % n], line[(i + 1) % n])
        } else {
            (line[i.saturating_sub(1)], line[(i + 1).min(n - 1)])
        };
        (b - a).normalized()
    };
    // Carry one side vector along the curve, turning it as little as possible.
    let mut sides = vec![ahead(0).tangents().0];
    for i in 1..n {
        let (t, s): (Vec3, Vec3) = (ahead(i), sides[i - 1]);
        sides.push((s - t * s.dot(t)).normalized());
    }
    // A closed curve comes back twisted; spread that twist over its length.
    let twist = if closed {
        let t = ahead(0);
        let s = (sides[n - 1] - t * sides[n - 1].dot(t)).normalized();
        s.cross(sides[0]).dot(t).atan2(s.dot(sides[0]))
    } else {
        0.0
    };
    let spans = if closed { n } else { n - 1 };
    let ring = |u: usize, i: usize| {
        let (t, a) = (ahead(i), sides[i]);
        let angle = TAU * u as f64 / around as f64 + twist * i as f64 / n as f64;
        a * angle.cos() + t.cross(a) * angle.sin()
    };
    let along = lengths((0..=spans).map(|i| line[i % n]));
    let mut m = grid(around, spans, closed, |u, i| {
        let d = ring(u, i);
        (line[i] + d * radius, d, [u as f64 / around as f64, along[i]])
    });
    if !closed {
        // Round ends: half a ball each.
        for (i, sign) in [(0, -1.0), (n - 1, 1.0)] {
            let t = ahead(i) * sign;
            append(
                &mut m,
                grid(around, CAP, false, |u, v| {
                    let (s, c) = (TAU * 0.25 * v as f64 / CAP as f64).sin_cos();
                    let d = ring(u, i) * c + t * s;
                    (line[i] + d * radius, d, [u as f64 / around as f64, v as f64 / CAP as f64])
                }),
            );
        }
    }
    outward(m)
}

/// A box centred on the origin whose edges are rounded by `bevel`.
pub fn bevelled_box(size: Vec3, bevel: f64) -> MeshData {
    let half = (size * 0.5).to_array();
    let r = bevel.min(half.iter().copied().fold(f64::INFINITY, f64::min));
    let n = if r > 0.0 { 12 } else { 0 };
    // Offsets beyond the flat part, in units of the bevel, at equal angles.
    let steps = |h: f64| -> Vec<(f64, f64)> {
        let inner = h - r;
        let arc = |i: usize| (TAU / 8.0 * i as f64 / n.max(1) as f64).tan();
        if n == 0 {
            return vec![(-h, 0.0), (h, 0.0)];
        }
        (0..=n).rev().map(|i| (-inner, -arc(i))).chain((0..=n).map(|i| (inner, arc(i)))).collect()
    };
    let mut m = MeshData::default();
    for axis in 0..3 {
        for sign in [-1.0, 1.0] {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            let (us, vs) = (steps(half[a]), steps(half[b]));
            let base = m.positions.len() as u32;
            for &(vc, vo) in &vs {
                for &(uc, uo) in &us {
                    let (mut c, mut d) = ([0.0; 3], [0.0; 3]);
                    c[axis] = sign * (half[axis] - r);
                    d[axis] = sign;
                    c[a] = uc;
                    d[a] = uo;
                    c[b] = vc;
                    d[b] = vo;
                    let d = Vec3::from(d).normalized();
                    m.positions.push(Vec3::from(c) + d * r);
                    m.normals.push(d);
                    m.uvs.push([
                        (uc + uo * r) / size.to_array()[a] + 0.5,
                        (vc + vo * r) / size.to_array()[b] + 0.5,
                    ]);
                }
            }
            let w = us.len() as u32;
            for v in 0..vs.len() as u32 - 1 {
                for u in 0..w - 1 {
                    let i = base + v * w + u;
                    let quad = if sign > 0.0 {
                        [[i, i + 1, i + w + 1], [i, i + w + 1, i + w]]
                    } else {
                        [[i, i + w + 1, i + 1], [i, i + w, i + w + 1]]
                    };
                    m.triangles.extend(quad);
                }
            }
        }
    }
    m
}

/// How many triangles `lathe` makes, before it does.
pub fn lathe_size(points: usize, closed: bool, smooth: bool, around: usize) -> usize {
    let spans = if closed { points } else { points.saturating_sub(1) };
    spans.saturating_mul(if smooth { CURVE } else { 1 }).saturating_mul(2 * around)
}
/// How many triangles `tube` makes, before it does.
pub fn tube_size(points: usize, closed: bool, around: usize) -> usize {
    let spans = if closed { points } else { points.saturating_sub(1) };
    spans
        .saturating_mul(pieces(points))
        .saturating_add(if closed { 0 } else { 2 * CAP })
        .saturating_mul(2 * around)
}

/// Reads the parts of Wavefront OBJ that describe polygons.
pub fn read_obj(text: &str) -> Result<MeshData, String> {
    read_obj_within(text, usize::MAX)
}

/// As `read_obj`, for at most `most` triangles: two characters can name another.
pub fn read_obj_within(text: &str, most: usize) -> Result<MeshData, String> {
    let (mut v, mut vt, mut vn) = (Vec::<Vec3>::new(), Vec::<[f64; 2]>::new(), Vec::<Vec3>::new());
    let mut m = MeshData::default();
    let mut ids: HashMap<(usize, Option<usize>, Option<usize>), u32> = HashMap::new();
    let (mut all_uv, mut all_n) = (true, true);
    for (line, text) in text.lines().enumerate() {
        let line = line + 1;
        let mut words = text.split_whitespace();
        let Some(tag) = words.next() else { continue };
        if !matches!(tag, "v" | "vt" | "vn" | "f") {
            continue;
        }
        if tag != "f" {
            let x: Vec<f64> = words.map_while(|w| w.parse().ok()).collect();
            let need = if tag == "vt" { 2 } else { 3 };
            if x.len() < need {
                return Err(format!("line {line} needs {need} numbers after {tag:?}"));
            }
            match tag {
                "v" => v.push(vec3(x[0], x[1], x[2])),
                "vn" => vn.push(vec3(x[0], x[1], x[2])),
                _ => vt.push([x[0], x[1]]),
            }
            continue;
        }
        let mut face = Vec::new();
        for w in words {
            let mut parts = w.split('/');
            let mut index = |len: usize| -> Result<Option<usize>, String> {
                let Some(s) = parts.next().filter(|s| !s.is_empty()) else { return Ok(None) };
                let i: i64 = s
                    .parse()
                    .map_err(|_| format!("line {line}: {:?} is not a corner", short(w, 60)))?;
                let i = if i < 0 { len as i64 + i } else { i - 1 };
                if (0..len as i64).contains(&i) {
                    Ok(Some(i as usize))
                } else {
                    Err(format!(
                        "line {line}: {:?} points outside the {len} entries read so far",
                        short(w, 60)
                    ))
                }
            };
            let Some(a) = index(v.len())? else {
                return Err(format!("line {line}: {:?} has no position", short(w, 60)));
            };
            let (t, n) = (index(vt.len())?, index(vn.len())?);
            all_uv &= t.is_some();
            all_n &= n.is_some();
            face.push(*ids.entry((a, t, n)).or_insert_with(|| {
                m.positions.push(v[a]);
                m.uvs.push(t.map_or([0.0; 2], |i| vt[i]));
                m.normals.push(n.map_or(vec3(0.0, 0.0, 0.0), |i| vn[i]));
                m.positions.len() as u32 - 1
            }));
        }
        if m.triangles.len() + face.len() > most.saturating_add(2) {
            return Err(format!("line {line}: there are more than {most} triangles by here"));
        }
        for i in 2..face.len() {
            m.triangles.push([face[0], face[i - 1], face[i]]);
        }
    }
    if !all_uv {
        m.uvs.clear();
    }
    if !all_n {
        m.normals.clear();
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(m: &MeshData) -> f64 {
        m.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| m.positions[i as usize]);
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }
    /// Every normal agrees with its triangles, and every edge is shared twice.
    fn sound(m: &MeshData) {
        let key = |p: Vec3| p.to_array().map(|c| (c * 1e8).round() as i64);
        let mut edges: HashMap<_, i32> = HashMap::new();
        for t in &m.triangles {
            let p = t.map(|i| m.positions[i as usize]);
            let face = (p[1] - p[0]).cross(p[2] - p[0]);
            if face.length() < 1e-13 {
                continue;
            }
            for &i in t {
                assert!(
                    m.normals[i as usize].dot(face.normalized()) > 0.5,
                    "normal {:?} against face {:?}",
                    m.normals[i as usize],
                    face
                );
            }
            for k in 0..3 {
                let (a, b) = (key(p[k]), key(p[(k + 1) % 3]));
                if a != b {
                    *edges.entry((a, b)).or_default() += 1;
                    *edges.entry((b, a)).or_default() -= 1;
                }
            }
        }
        let open: Vec<_> = edges.iter().filter(|e| *e.1 != 0).collect();
        assert!(
            open.is_empty(),
            "the surface has {} open edges, such as {:?}",
            open.len(),
            open[0]
        );
    }

    #[test]
    fn shapes_are_closed_and_have_the_right_volume() {
        let ball: Vec<[f64; 2]> = (0..=40)
            .map(|i| {
                let a = TAU / 2.0 * i as f64 / 40.0;
                [a.sin(), -a.cos()]
            })
            .collect();
        let can = [[0.0, 0.0], [1.0, 0.0], [1.0, 2.0], [0.0, 2.0]];
        let ring: Vec<[f64; 2]> = (0..32)
            .map(|i| {
                let a = TAU * i as f64 / 32.0;
                [2.0 + 0.5 * a.cos(), 0.5 * a.sin()]
            })
            .collect();
        let hoop: Vec<[f64; 3]> = (0..32)
            .map(|i| {
                let a = TAU * i as f64 / 32.0;
                [2.0 * a.cos(), 2.0 * a.sin(), 0.0]
            })
            .collect();
        let pi = TAU / 2.0;
        let torus = 2.0 * pi * pi * 2.0 * 0.25;
        let (r, e) = (0.1, vec3(1.0, 2.0, 3.0) - vec3(0.2, 0.2, 0.2));
        let rounded = e.x * e.y * e.z
            + 2.0 * r * (e.x * e.y + e.y * e.z + e.z * e.x)
            + pi * r * r * (e.x + e.y + e.z)
            + 4.0 / 3.0 * pi * r * r * r;
        for (name, m, want) in [
            ("ball", lathe(&ball, false, true, 256), 4.0 / 3.0 * pi),
            ("can", lathe(&can, false, false, 256), 2.0 * pi),
            ("ring", lathe(&ring, true, true, 256), torus),
            ("hoop", tube(&hoop, true, 0.5, 256), torus),
            (
                "rod",
                tube(&[[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]], false, 0.5, 256),
                pi * 0.25 + 4.0 / 3.0 * pi * 0.125,
            ),
            ("box", bevelled_box(vec3(1.0, 2.0, 3.0), 0.0), 6.0),
            ("rounded box", bevelled_box(vec3(1.0, 2.0, 3.0), 0.1), rounded),
        ] {
            println!("{name}");
            sound(&m);
            let v = volume(&m);
            assert!((v - want).abs() < 0.005 * want, "{name}: volume {v}, want {want}");
        }
    }

    #[test]
    fn obj_reads_polygons_and_reports_the_line() {
        let m = read_obj("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n").unwrap();
        assert_eq!((m.positions.len(), m.triangles.len(), m.normals.len()), (4, 2, 0));
        assert!(read_obj("v 0 0 0\nf 1 2 9\n").unwrap_err().starts_with("line 2"));
    }
}
