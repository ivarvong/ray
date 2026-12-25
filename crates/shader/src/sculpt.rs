//! Shapes that a shader gives by distance: `distance` says how far a place is
//! from the surface, less than 0 inside, and `reach` within how many metres of
//! the origin all of it lies.
//!
//! The usual way is to walk each ray along by such distances. That puts the
//! shader into the busiest loop there is, slows every ray that comes near, and
//! lets light through wherever the distance is wrong. Here the surface is found
//! once, before the first ray, and becomes triangles with the true normals. So a
//! frame costs what any mesh does, lamps and light paths work as with any other
//! shape, and what the shape costs is known before it is used. What is lost is
//! detail finer than `detail`.
//!
//! How: cubes that the distance says are clear of the surface are dropped, the
//! rest halved, down to blocks of 8 x 8 x 8 cells. A cell with corners on both
//! sides gets one point (dual contouring, Ju et al. 2002): on the surface where
//! it is smooth, on the edge or the tip where faces meet, and there with a normal
//! for each face.

use crate::door::Stage;
use crate::run::{Runner, Scratch};
use crate::{Kind, Shader};
use spectra::{host, vec3, Rng, Vec3};
use std::collections::HashMap;

/// A closed surface, counter-clockwise seen from outside, a normal for each point.
#[derive(Clone, Debug, Default)]
pub struct Solid {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    pub made: Made,
}
/// How it came about.
#[derive(Clone, Debug, Default)]
pub struct Made {
    /** metres, from the origin */
    pub reach: f64,
    /** the edge of a cell, metres */
    pub detail: f64,
    /** how fast `distance` changes at most, 1 for a true one */
    pub slope: f64,
    /** places asked about, and operations it took */
    pub asks: u64,
    pub operations: u64,
    /** things to know that harm nobody */
    pub notes: Vec<String>,
}
/// What a shape may take.
#[derive(Clone, Copy, Debug)]
pub struct Most {
    pub triangles: usize,
    pub operations: u64,
}

/// Cells along the edge of a block, and corners.
const B: usize = 8;
const C: usize = B + 1;
/// What asking takes beside what the shape does there, in operations: about the
/// time of a call into a module of its own. Without it, one that does next to
/// nothing could be asked for far longer than its operations say.
const ASK: u64 = 500;
/// Cells from the middle to where it reaches, if nobody says otherwise.
pub const USUAL: f64 = 128.0;
/// Cells from the middle, at most: past that, 32-bit places are too coarse.
const FINEST: f64 = 65_536.0;
/// A distance that changes faster than this is none.
const STEEPEST: f64 = 16.0;
/// Cosine between normals from which two faces meet at an edge.
const CREASE: f64 = 0.9;

struct Field<'a> {
    run: &'a Runner,
    row: &'a [u32],
    reach: f64,
    detail: f64,
}
/// What asking cost: places, operations, places where nothing came out.
#[derive(Clone, Copy, Default)]
struct Bill {
    asks: u64,
    operations: u64,
    lost: u64,
    dry: u64,
}
impl Bill {
    fn and(self, o: Bill) -> Bill {
        Bill {
            asks: self.asks + o.asks,
            operations: self.operations + o.operations,
            lost: self.lost + o.lost,
            dry: self.dry + o.dry,
        }
    }
}
struct Asker<'a> {
    f: &'a Field<'a>,
    scratch: Scratch,
    bill: Bill,
}
impl Asker<'_> {
    /// The distance, cut off where the shape said it ends.
    fn at(&mut self, p: Vec3) -> f64 {
        let (f, mut out) = (self.f, [0u32; 3]);
        let bits = |v: f64| (v as f32).to_bits();
        f.run.run(
            f.row,
            &[0, bits(p.x), bits(p.y), bits(p.z), bits(f.detail)],
            &mut self.scratch,
            &mut out,
        );
        self.bill.asks += 1;
        self.bill.operations +=
            ASK + f.run.rates.0 + f.run.rates.1 * f.run.turns.saturating_sub(out[1]) as u64;
        if out[2] == 0 {
            self.bill.lost += 1;
            self.bill.dry += (out[1] == 0) as u64;
        }
        (f32::from_bits(out[0]) as f64).max(p.length() - f.reach)
    }
    /// Which way it grows, and how fast.
    fn slope(&mut self, p: Vec3) -> Vec3 {
        let h = 0.2 * self.f.detail;
        let corners = [
            vec3(1.0, -1.0, -1.0),
            vec3(-1.0, -1.0, 1.0),
            vec3(-1.0, 1.0, -1.0),
            vec3(1.0, 1.0, 1.0),
        ];
        corners.into_iter().fold(vec3(0.0, 0.0, 0.0), |s, e| s + e * self.at(p + e * h))
            * (0.25 / h)
    }
}

pub(crate) const NONE_HERE: &str = "this file is no shape: it exports no `distance`";
/// How far a shape reaches, or what is wrong with that.
pub fn reach(s: &Shader, row: &[u32]) -> Result<f64, String> {
    if s.kind != Kind::Shape {
        return Err(NONE_HERE.into());
    }
    let run = Runner::of(
        s.stage(Stage::Reach).expect("a shape has one"),
        Stage::Reach,
        s.turns,
        None,
        Some(row),
    );
    let mut out = [0u32; 3];
    run.run(row, &[0], &mut Scratch::default(), &mut out);
    let r = f32::from_bits(out[0]) as f64;
    if out[2] == 0 {
        return Err("`reach` comes to nothing: its loops ran out of turns, or it met what would stop a program".into());
    }
    if !(r > 1e-6) {
        return Err(
            "`reach` has to give a `radius` in metres within which all of the shape lies".into()
        );
    }
    Ok(r)
}

/// The surface, its cells `detail` wide, or why there is none.
pub fn sculpt(s: &Shader, row: &[u32], detail: Option<f64>, most: Most) -> Result<Solid, String> {
    by(
        s,
        row,
        &Runner::of(
            s.stage(Stage::Distance).ok_or(NONE_HERE)?,
            Stage::Distance,
            s.turns,
            None,
            Some(row),
        ),
        detail,
        most,
    )
}
/// The same with a runner for `distance`, which may be somewhere else.
pub(crate) fn by(
    s: &Shader,
    row: &[u32],
    run: &Runner,
    detail: Option<f64>,
    most: Most,
) -> Result<Solid, String> {
    let reach = reach(s, row)?;
    let detail = detail.unwrap_or(reach / USUAL);
    if !(detail > 0.0 && reach / detail >= 4.0) {
        return Err(format!("its cells are {detail} m wide and it reaches {reach} m; it takes at least 4 to see a shape"));
    }
    if reach / detail > FINEST {
        return Err(format!(
            "its cells are {detail} m wide and it reaches {reach} m; the finest is {:.1e} m",
            reach / FINEST
        ));
    }
    let field = Field { run, row, reach, detail };
    let ask = || Asker { f: &field, scratch: Scratch::default(), bill: Bill::default() };
    let mut bill = Bill::default();
    let slope = steepness(&field, &mut bill);
    if bill.lost > 0 {
        return Err(if bill.dry > 0 {
            format!("its loops ran out of their {} turns in {} of {} tries. Allow more turns, or do less", s.turns, bill.dry, bill.asks)
        } else {
            format!("nothing comes out in {} of {} tries: it reads outside its data, divides whole numbers by zero, or reaches `unreachable`, which is also where a panic ends", bill.lost, bill.asks)
        });
    }
    if slope > 1e6 {
        return Err("`distance` gives something that is no number, or none at all, in some places; `away` takes metres".into());
    }
    if slope > STEEPEST {
        return Err(format!("`distance` changes by {slope:.0} metres from one metre to the next, so it jumps; a distance never changes faster than places do"));
    }
    let steep = slope.max(1.0) * 1.05;

    // Cubes, by their lowest corner in cells from the middle, halved until they are blocks.
    let mut size = 2 * B as i32;
    while (size / 2) as f64 * detail < reach + detail {
        size *= 2;
    }
    let mut cubes = vec![[-size / 2; 3]];
    loop {
        // No more is spent than was allowed: the next step's cost is known.
        let each = bill.operations / bill.asks.max(1);
        if bill.operations + cubes.len() as u64 * each > most.operations {
            return Err(too_dear(&most, detail));
        }
        if cubes.len() * B * B / 2 > most.triangles.saturating_mul(4) {
            return Err(too_many(cubes.len() * B * B, most.triangles, detail));
        }
        let (half, wide) = (0.5 * size as f64 * detail, size);
        let kept: Vec<(bool, Bill)> = host::map(cubes.len(), |i| {
            let mut a = ask();
            let middle = Vec3::from(cubes[i].map(|c| c as f64 * detail + half));
            (a.at(middle).abs() <= steep * half * 3f64.sqrt() + 1e-3 * detail, a.bill)
        });
        for k in &kept {
            bill = bill.and(k.1);
        }
        cubes = cubes.into_iter().zip(&kept).filter(|(_, k)| k.0).map(|(c, _)| c).collect();
        if size as usize == B {
            break;
        }
        size /= 2;
        cubes = cubes
            .into_iter()
            .flat_map(|c| {
                (0..8).map(move |k| {
                    std::array::from_fn(|a| c[a] + if k >> a & 1 == 1 { wide / 2 } else { 0 })
                })
            })
            .collect();
    }

    let mut blocks: Vec<Block> = Vec::with_capacity(cubes.len());
    // Known early, before there are more than there is room for.
    let enough = |blocks: &[Block]| {
        let n = 2 * blocks.iter().map(|b| b.crossed.len()).sum::<usize>();
        if n > most.triangles {
            Err(format!("more than {n} triangles at a `detail` of {detail:.2e} m; the most is {}. A larger `detail` takes fewer, by its square", most.triangles))
        } else {
            Ok(())
        }
    };
    for some in cubes.chunks(1024) {
        for b in host::map(some.len(), |i| Block::new(some[i], &mut ask(), Some(steep))) {
            bill = bill.and(b.bill);
            blocks.push(b);
        }
        if bill.operations > most.operations {
            return Err(too_dear(&most, detail));
        }
        enough(&blocks)?;
    }
    let mut place: HashMap<[i32; 3], usize> =
        blocks.iter().enumerate().map(|(i, b)| (b.at, i)).collect();
    // Follow the surface into blocks that were passed over, by a guess about
    // the inside or by a distance that says too much.
    let mut late = 0;
    loop {
        let missing: Vec<Vec<[i32; 3]>> = host::map(blocks.len(), |i| {
            let b = &blocks[i];
            let lacks = |(at, local): &([i32; 3], [usize; 3])| {
                if *at == b.at {
                    b.cell(*local).is_none()
                } else {
                    place.get(at).and_then(|&j| blocks[j].cell(*local)).is_none()
                }
            };
            let faces = b
                .crossed
                .iter()
                .flat_map(|&(cell, axis, _)| around(b.at, cell, axis))
                .map(|(at, local, _)| (at, local));
            faces.chain(b.beyond()).filter(lacks).map(|m| m.0).collect()
        });
        let mut missing: Vec<[i32; 3]> = missing.into_iter().flatten().collect();
        missing.sort_unstable();
        missing.dedup();
        if missing.is_empty() {
            break;
        }
        for some in missing.chunks(1024) {
            for b in host::map(some.len(), |i| Block::new(some[i], &mut ask(), None)) {
                bill = bill.and(b.bill);
                match place.get(&b.at) {
                    Some(&j) => {
                        late += !blocks[j].guessed as usize;
                        blocks[j] = b;
                    }
                    None => {
                        late += 1;
                        place.insert(b.at, blocks.len());
                        blocks.push(b);
                    }
                }
            }
            if bill.operations > most.operations {
                return Err(too_dear(&most, detail));
            }
            enough(&blocks)?;
        }
    }
    let mut first = vec![0u32; blocks.len() + 1];
    for (i, b) in blocks.iter().enumerate() {
        first[i + 1] = first[i] + b.points.len() as u32;
    }

    // Four cells meet at an edge of the grid; where it crosses the surface, their points make a face.
    let made: Vec<Vec<[u32; 3]>> = host::map(blocks.len(), |i| {
        let (b, mut out) = (&blocks[i], Vec::with_capacity(blocks[i].crossed.len() * 2));
        for &(cell, axis, outward) in &b.crossed {
            let mut q = around(b.at, cell, axis).map(|(at, local, edge)| {
                let j = if at == b.at { i } else { place[&at] };
                let c = blocks[j].cell(local).expect("none are missing by now");
                let n = c.first + c.of[edge] as u32;
                let (p, normal) = blocks[j].points[n as usize];
                (first[j] + n, p, normal)
            });
            if !outward {
                q.reverse();
            }
            // Cut where the two halves look most like the surface they stand for.
            let fits = |t: [usize; 3]| {
                let n = (q[t[1]].1 - q[t[0]].1).cross(q[t[2]].1 - q[t[0]].1);
                let l = n.length();
                if l > 0.0 {
                    t.iter().map(|&k| n.dot(q[k].2) / l).fold(1.0, f64::min)
                } else {
                    1.0
                }
            };
            let cuts = [[[0, 1, 2], [0, 2, 3]], [[1, 2, 3], [1, 3, 0]]];
            let worth = cuts.map(|c| fits(c[0]).min(fits(c[1])));
            for t in cuts[(worth[1] > worth[0] + 1e-6) as usize] {
                let t = t.map(|k| q[k]);
                if t[0].1 != t[1].1 && t[1].1 != t[2].1 && t[2].1 != t[0].1 {
                    out.push(t.map(|c| c.0));
                }
            }
        }
        out
    });
    let mut solid = Solid {
        made: Made {
            reach,
            detail,
            slope,
            asks: bill.asks,
            operations: bill.operations,
            notes: vec![],
        },
        ..Solid::default()
    };
    if bill.lost > 0 {
        return Err(format!("nothing comes out in {} of {} places: its loops ran out of their {} turns, or it met what would stop a program", bill.lost, bill.asks, s.turns));
    }
    solid.triangles = made.into_iter().flatten().collect();
    if solid.triangles.is_empty() {
        return Err(format!("there is no surface within the {reach:.4} m it says it reaches: `distance` is below 0 nowhere, or only in places smaller than {detail:.1e} m"));
    }
    (solid.positions, solid.normals) = blocks.iter().flat_map(|b| b.points.iter().copied()).unzip();
    if slope > 1.1 {
        solid.made.notes.push(format!("`distance` grows up to {slope:.1} times as fast as places do; divided by that it would find its surface with less work"));
    }
    if late > 0 {
        solid.made.notes.push(format!("in {late} places `distance` says more than the true distance; the surface was followed there, but parts that touch nothing else may be missing. Less is safe, more is not"));
    }
    let cut = solid.positions.iter().filter(|p| p.length() > reach - 0.02 * detail).count();
    if cut > solid.positions.len() / 1000 {
        solid.made.notes.push(format!(
            "it goes on past the {reach:.4} m it says it reaches, and is cut off there"
        ));
    }
    Ok(solid)
}
fn too_dear(most: &Most, detail: f64) -> String {
    format!("it takes more than {:.0e} operations to find its surface {detail:.2e} m fine; give a larger `detail`, or do less in `distance`", most.operations as f64)
}
fn too_many(n: usize, most: usize, detail: f64) -> String {
    format!("about {n} triangles at a `detail` of {detail:.2e} m; the most is {most}. A larger `detail` takes fewer, by its square")
}

/// The four cells that meet at an edge of the grid, in turn around it, by block
/// and place in the block, with the number the edge has in each. The first is
/// the one it starts at.
fn around(at: [i32; 3], cell: u16, axis: u8) -> [([i32; 3], [usize; 3], usize); 4] {
    let (n, axis) = (cell as usize, axis as usize);
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(du, dv)| {
        let (mut at, mut local) = (at, [n % B, n / B % B, n / (B * B)]);
        for (x, d) in [(u, du), (v, dv)] {
            if d == 1 {
                if local[x] == 0 {
                    local[x] = B - 1;
                    at[x] -= B as i32;
                } else {
                    local[x] -= 1;
                }
            }
        }
        (at, local, axis * 4 + du + 2 * dv)
    })
}

/// How fast the distance changes at most, between places near and far apart.
fn steepness(f: &Field, bill: &mut Bill) -> f64 {
    const TRIES: usize = 4096;
    let found = host::map(64, |job| {
        let mut a = Asker { f, scratch: Scratch::default(), bill: Bill::default() };
        let mut steep = 0f64;
        for k in 0..TRIES / 64 {
            let mut r = Rng::new(0x5CA1, 0, job as u64, k as u32);
            let ball = |r: &mut Rng| loop {
                let p = vec3(r.f64(), r.f64(), r.f64()) * 2.0 - vec3(1.0, 1.0, 1.0);
                if p.dot(p) < 1.0 && p.dot(p) > 1e-6 {
                    break p;
                }
            };
            let p = ball(&mut r) * f.reach;
            // From half a cell to all of it.
            let far = 0.5 * f.detail * (2.0 * f.reach / f.detail).powf(r.f64());
            let q = p + ball(&mut r).normalized() * far;
            steep = steep.max((a.at(p) - a.at(q)).abs() / far);
        }
        (steep, a.bill)
    });
    found.into_iter().fold(0.0, |s, (v, b)| {
        *bill = bill.and(b);
        s.max(v)
    })
}

/// A cell the surface goes through: its points from `first` on, and which of
/// them each of its edges belongs to.
#[derive(Clone, Copy)]
struct Cell {
    first: u32,
    /** `NONE` where an edge does not cross */
    of: [u8; 12],
}
const NONE: u8 = 255;
struct Block {
    at: [i32; 3],
    /** by place in the block, one more than where it is in `cells`, or 0 */
    table: Vec<u16>,
    cells: Vec<Cell>,
    points: Vec<(Vec3, Vec3)>,
    /** edges that start at a cell's lowest corner and cross: the cell, the axis, and whether they lead out */
    crossed: Vec<(u16, u8, bool)>,
    /** taken for solid all through after a look at every second place */
    guessed: bool,
    bill: Bill,
}

impl Block {
    fn cell(&self, [i, j, k]: [usize; 3]) -> Option<Cell> {
        (*self.table.get(i + B * (j + B * k))? as usize).checked_sub(1).map(|n| self.cells[n])
    }
    /// Where edges that cross at the far sides of the block start: cells of the next ones.
    fn beyond(&self) -> impl Iterator<Item = ([i32; 3], [usize; 3])> + '_ {
        self.table
            .iter()
            .enumerate()
            .filter(|(n, t)| **t > 0 && [n % B, n / B % B, n / (B * B)].contains(&(B - 1)))
            .flat_map(move |(n, t)| {
                let of = self.cells[*t as usize - 1].of;
                (0..12).filter(move |&e| of[e] != NONE).filter_map(move |e| {
                    let (axis, mut at, mut local) =
                        (e / 4, self.at, [n % B, n / B % B, n / (B * B)]);
                    for (x, d) in [((axis + 1) % 3, e & 1), ((axis + 2) % 3, e >> 1 & 1)] {
                        if d == 1 {
                            local[x] += 1;
                            if local[x] == B {
                                local[x] = 0;
                                at[x] += B as i32;
                            }
                        }
                    }
                    (at != self.at).then_some((at, local))
                })
            })
    }
    /// With no `steep` every corner is asked about.
    fn new(at: [i32; 3], a: &mut Asker, steep: Option<f64>) -> Block {
        let detail = a.f.detail;
        let corner = |i: usize, j: usize, k: usize| {
            vec3(
                (at[0] + i as i32) as f64 * detail,
                (at[1] + j as i32) as f64 * detail,
                (at[2] + k as i32) as f64 * detail,
            )
        };
        let mut d = [f64::NAN; C * C * C];
        let know = |a: &mut Asker, d: &mut [f64; C * C * C], i: usize, j: usize, k: usize| {
            let n = i + C * (j + C * k);
            if d[n].is_nan() {
                d[n] = a.at(corner(i, j, k));
            }
            d[n]
        };
        // Eight cells at a time, by the corner in their middle.
        let eight = |m: usize| [m % 4, m / 4 % 4, m / 16].map(|c| 2 * c);
        let mut b = Block {
            at,
            table: vec![],
            cells: vec![],
            points: vec![],
            crossed: vec![],
            guessed: false,
            bill: Bill::default(),
        };
        if let Some(steep) = steep {
            let mut near = [0f64; 64];
            for (m, near) in near.iter_mut().enumerate() {
                let [i, j, k] = eight(m);
                *near = know(a, &mut d, i + 1, j + 1, k + 1);
            }
            // Many can say that a place is inside and not how deep.
            b.guessed = near.iter().all(|v| *v < 0.0 && *v > -0.5 * detail);
            if !b.guessed {
                for m in 0..64 {
                    if near[m].abs() <= steep * 3f64.sqrt() * detail * 1.001 {
                        let [i, j, k] = eight(m);
                        for c in 0..27 {
                            know(a, &mut d, i + c % 3, j + c / 3 % 3, k + c / 9);
                        }
                    }
                }
            }
        } else {
            for n in 0..C * C * C {
                know(a, &mut d, n % C, n / C % C, n / (C * C));
            }
        }
        let mut seen = Crossings(vec![0; 3 * C * C * C], vec![]);
        for n in 0..B * B * B {
            let [i, j, k] = [n % B, n / B % B, n / (B * B)];
            let v: [f64; 8] = std::array::from_fn(|c| {
                d[i + (c & 1) + C * (j + (c >> 1 & 1) + C * (k + (c >> 2)))]
            });
            if v.iter().any(|v| v.is_nan()) {
                continue;
            }
            let inside = v.map(|v| v < 0.0);
            if inside.iter().all(|s| *s == inside[0]) {
                continue;
            }
            for axis in 0..3 {
                if inside[0] != inside[1 << axis] {
                    b.crossed.push((n as u16, axis as u8, inside[0]));
                }
            }
            let of = points(
                a,
                corner(i, j, k),
                &v,
                n % B + C * (n / B % B + C * (n / (B * B))),
                &mut seen,
                &mut b.points,
            );
            b.cells.push(of);
            // Most blocks have none, and there can be very many.
            if b.table.is_empty() {
                b.table = vec![0; B * B * B];
            }
            b.table[n] = b.cells.len() as u16;
        }
        b.bill = a.bill;
        b
    }
}

/// The corners an edge of a cell joins: along `axis`, at `u` and `v` on the two after it.
fn ends(edge: usize) -> (usize, usize) {
    let (axis, u, v) = (edge / 4, edge & 1, edge >> 1 & 1);
    let from = u << ((axis + 1) % 3) | v << ((axis + 2) % 3);
    (from, from | 1 << axis)
}

/// Where edges of a block cross and which way the surface faces there, once for
/// the four cells that share one: by the corner it starts at and its axis.
struct Crossings(Vec<u16>, Vec<(Vec3, Vec3)>);

fn points(
    a: &mut Asker,
    low: Vec3,
    v: &[f64; 8],
    start: usize,
    seen: &mut Crossings,
    out: &mut Vec<(Vec3, Vec3)>,
) -> Cell {
    let detail = a.f.detail;
    let spot = |c: usize| low + vec3((c & 1) as f64, (c >> 1 & 1) as f64, (c >> 2) as f64) * detail;
    let hold = |p: Vec3| {
        let q = (p - low).to_array().map(|c| c.clamp(0.0, detail));
        low + Vec3::from(q)
    };
    let first = out.len() as u32;
    let crossing = |e: usize| {
        let (p, q) = ends(e);
        ((v[p] < 0.0) != (v[q] < 0.0)).then(|| (spot(p), spot(q), v[p], v[q]))
    };
    let edges: Vec<(usize, (Vec3, Vec3, f64, f64))> =
        (0..12).filter_map(|e| crossing(e).map(|c| (e, c))).collect();
    let middle = edges
        .iter()
        .fold(vec3(0.0, 0.0, 0.0), |s, (_, (p, q, x, y))| s + *p + (*q - *p) * (x / (x - y)))
        / edges.len() as f64;
    // Corners that lie on one slope belong to a smooth piece.
    let mean = v.iter().sum::<f64>() / 8.0;
    let tilt: [f64; 3] = std::array::from_fn(|x| {
        (0..8).map(|c| if c >> x & 1 == 1 { v[c] } else { -v[c] }).sum::<f64>() / 8.0
    });
    let off = (0..8)
        .map(|c| {
            (v[c]
                - mean
                - (0..3).map(|x| if c >> x & 1 == 1 { tilt[x] } else { -tilt[x] }).sum::<f64>())
            .abs()
        })
        .fold(0.0, f64::max);
    if off < 0.1 * detail {
        let (here, g) = (a.at(middle), a.slope(middle));
        let g2 = g.dot(g);
        if g2 > 0.04 {
            out.push((hold(middle - g * (here / g2)), g / g2.sqrt()));
            let mut of = [NONE; 12];
            for (e, _) in edges {
                of[e] = 0;
            }
            return Cell { first, of };
        }
    }
    // Where each edge crosses, and which way the surface faces there.
    let faces: Vec<(usize, Vec3, Vec3)> = edges
        .into_iter()
        .map(|(e, (mut p, mut q, mut x, mut y))| {
            let c = ends(e).0;
            let at = 3 * (start + (c & 1) + C * ((c >> 1 & 1) + C * (c >> 2))) + e / 4;
            if let Some(k) = (seen.0[at] as usize).checked_sub(1) {
                let (m, n) = seen.1[k];
                return (e, m, n);
            }
            let mut m = p + (q - p) * (x / (x - y));
            for _ in 0..3 {
                let z = a.at(m);
                if (z < 0.0) == (x < 0.0) {
                    (p, x) = (m, z);
                } else {
                    (q, y) = (m, z);
                }
                if z == 0.0 || x == y {
                    break;
                }
                m = p + (q - p) * (x / (x - y));
            }
            // From a little further out on either side, a step across an edge would mix two faces.
            let g = a.slope(m);
            let n = if g.dot(g) > 1e-12 { g.normalized() } else { vec3(0.0, 0.0, 1.0) };
            seen.1.push((m, n));
            seen.0[at] = seen.1.len() as u16;
            (e, m, n)
        })
        .collect();
    let mut kinds: Vec<Vec3> = vec![];
    let mut of = [NONE; 12];
    for (e, _, n) in &faces {
        let k = kinds.iter().position(|s| s.normalized().dot(*n) > CREASE).unwrap_or_else(|| {
            kinds.push(vec3(0.0, 0.0, 0.0));
            kinds.len() - 1
        });
        kinds[k] = kinds[k] + *n;
        of[*e] = k as u8;
    }
    let p = hold(middle + meet(faces.iter().map(|(_, p, n)| (*n, n.dot(*p - middle)))));
    out.extend(
        kinds
            .into_iter()
            .map(|n| (p, if n.dot(n) > 1e-12 { n.normalized() } else { vec3(0.0, 0.0, 1.0) })),
    );
    Cell { first, of }
}

/// The point nearest to where planes `n · x = d` meet, and to 0 along what they leave open.
fn meet(planes: impl Iterator<Item = (Vec3, f64)>) -> Vec3 {
    let (mut m, mut b, mut count) = ([[0.0; 3]; 3], [0.0; 3], 0.0);
    for (n, d) in planes {
        let n = n.to_array();
        for i in 0..3 {
            b[i] += n[i] * d;
            for j in 0..3 {
                m[i][j] += n[i] * n[j];
            }
        }
        count += 1.0;
    }
    // Jacobi: turns that take the matrix to its own axes.
    let mut axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0f64]];
    for _ in 0..8 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if m[p][q].abs() < 1e-14 * count {
                continue;
            }
            let t = {
                let h = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
                h.signum() / (h.abs() + (h * h + 1.0).sqrt())
            };
            let t = if m[q][q] == m[p][p] { 1.0 } else { t };
            let c = 1.0 / (t * t + 1.0f64).sqrt();
            let s = t * c;
            for k in 0..3 {
                let (x, y) = (m[k][p], m[k][q]);
                m[k][p] = c * x - s * y;
                m[k][q] = s * x + c * y;
            }
            for k in 0..3 {
                let (x, y) = (m[p][k], m[q][k]);
                m[p][k] = c * x - s * y;
                m[q][k] = s * x + c * y;
            }
            for a in &mut axes {
                let (x, y) = (a[p], a[q]);
                a[p] = c * x - s * y;
                a[q] = s * x + c * y;
            }
        }
    }
    let mut x = [0.0; 3];
    for k in 0..3 {
        // Along a direction that no plane minds, stay in the middle.
        if m[k][k] < 0.05 * count {
            continue;
        }
        let along = (0..3).map(|i| axes[i][k] * b[i]).sum::<f64>() / m[k][k];
        for i in 0..3 {
            x[i] += axes[i][k] * along;
        }
    }
    Vec3::from(x)
}
