//! Surface nets: a mesh where a function is 0.
use crate::kit::*;
use crate::vector::{vec3, Vec3};
fn mix3(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    a * (1.0 - t) + b * t
}
/// The surface where f is 0, in cells `h` wide: one place in each cell it runs through.
pub fn net(f: &(dyn Fn(Vec3) -> f64 + Sync), lo: Vec3, hi: Vec3, h: f64) -> Mesh {
    let n = |a: f64, b: f64| ((b - a) / h).ceil() as usize + 1;
    let (nx, ny, nz) = (n(lo.x, hi.x), n(lo.y, hi.y), n(lo.z, hi.z));
    let mut v = vec![0f32; nx * ny * nz];
    let deep = nz.div_ceil(4);
    std::thread::scope(|s| {
        for (c, part) in v.chunks_mut(deep * nx * ny).enumerate() {
            s.spawn(move || {
                for (i, o) in part.iter_mut().enumerate() {
                    let i = i + c * deep * nx * ny;
                    *o =
                        f(lo + vec3((i % nx) as f64, (i / nx % ny) as f64, (i / nx / ny) as f64)
                            * h) as f32;
                }
            });
        }
    });
    let mut m = net_grid(&v, [nx, ny, nz], lo, h);
    let e = 0.6 * h;
    for (p, n) in m.p.iter().zip(&mut m.n) {
        let d = |a: Vec3| f(*p + a * e) - f(*p - a * e);
        *n = vec3(d(vec3(1.0, 0.0, 0.0)), d(vec3(0.0, 1.0, 0.0)), d(vec3(0.0, 0.0, 1.0)))
            .normalized();
    }
    m
}
/// The same for values on a grid.
pub fn net_grid(v: &[f32], n: [usize; 3], lo: Vec3, h: f64) -> Mesh {
    let [nx, ny, nz] = n;
    let at = |x: usize, y: usize, z: usize| lo + vec3(x as f64, y as f64, z as f64) * h;
    let g = |x: usize, y: usize, z: usize| v[(z * ny + y) * nx + x] as f64;
    let mut m = Mesh::default();
    let mut id = vec![u32::MAX; nx * ny * nz];
    for z in 0..nz - 1 {
        for y in 0..ny - 1 {
            for x in 0..nx - 1 {
                let (mut sum, mut many) = (vec3(0.0, 0.0, 0.0), 0.0);
                for (a, b) in [
                    (0, 1),
                    (2, 3),
                    (4, 5),
                    (6, 7),
                    (0, 2),
                    (1, 3),
                    (4, 6),
                    (5, 7),
                    (0, 4),
                    (1, 5),
                    (2, 6),
                    (3, 7),
                ] {
                    let c = |i: usize| (x + (i & 1), y + (i >> 1 & 1), z + (i >> 2));
                    let ((x0, y0, z0), (x1, y1, z1)) = (c(a), c(b));
                    let (p, q) = (g(x0, y0, z0), g(x1, y1, z1));
                    if (p < 0.0) != (q < 0.0) {
                        sum = sum + mix3(at(x0, y0, z0), at(x1, y1, z1), p / (p - q));
                        many += 1.0;
                    }
                }
                if many > 0.0 {
                    let p = sum * (1.0 / many);
                    // The way the values rise, over the cell and those beside it.
                    let (x0, x1, y0, y1, z0, z1) = (
                        x.saturating_sub(1),
                        (x + 2).min(nx - 1),
                        y.saturating_sub(1),
                        (y + 2).min(ny - 1),
                        z.saturating_sub(1),
                        (z + 2).min(nz - 1),
                    );
                    let mut n = vec3(0.0, 0.0, 0.0);
                    for i in 0..2 {
                        for j in 0..2 {
                            n = n + vec3(
                                g(x1, y + i, z + j) - g(x0, y + i, z + j),
                                g(x + i, y1, z + j) - g(x + i, y0, z + j),
                                g(x + i, y + j, z1) - g(x + i, y + j, z0),
                            );
                        }
                    }
                    id[(z * ny + y) * nx + x] = m.point(p, n.normalized());
                }
            }
        }
    }
    let cell = |x: usize, y: usize, z: usize| id[(z * ny + y) * nx + x];
    for z in 1..nz - 1 {
        for y in 1..ny - 1 {
            for x in 1..nx - 1 {
                let a = g(x, y, z) < 0.0;
                let four = [
                    (
                        g(x + 1, y, z) < 0.0,
                        [
                            cell(x, y - 1, z - 1),
                            cell(x, y, z - 1),
                            cell(x, y, z),
                            cell(x, y - 1, z),
                        ],
                    ),
                    (
                        g(x, y + 1, z) < 0.0,
                        [
                            cell(x - 1, y, z - 1),
                            cell(x - 1, y, z),
                            cell(x, y, z),
                            cell(x, y, z - 1),
                        ],
                    ),
                    (
                        g(x, y, z + 1) < 0.0,
                        [
                            cell(x - 1, y - 1, z),
                            cell(x, y - 1, z),
                            cell(x, y, z),
                            cell(x - 1, y, z),
                        ],
                    ),
                ];
                for (b, [i, j, k, l]) in four {
                    if a != b {
                        let (j, l) = if a { (j, l) } else { (l, j) };
                        m.t.push([i, j, k]);
                        m.t.push([i, k, l]);
                    }
                }
            }
        }
    }
    m
}
