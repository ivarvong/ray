//! Far lunar ground under metres of snow. Snow lies where it can; rock stands bare
//! where the ground is steeper than `cut`, a little sooner high up and in patches.
include!("render.rs");
params! { "\
snow curve 380:0.90 500:0.905 600:0.89 700:0.87 780:0.85   share of light that snow sends back
rock curve 380:0.105 500:0.118 600:0.127 700:0.136 780:0.140   and bare rock
bumps number 1 from 0 to 5         how strong the snow's own soft relief is
crags number 1 from 0 to 5         and the rock's
cut number 1.2 from 0 to 9         rise over run at which snow no longer holds
low number 0 from -9000 to 9000    height in metres where it starts to hold a little less
high number 2000 from -9000 to 9000   and where it holds least
ragged number 1 from 0 to 4        how broken the edge between them is
" }
const SNOW: i32 = 0; const ROCK: i32 = 1; const BUMPS: i32 = 2; const CRAGS: i32 = 3; const CUT: i32 = 4; const LOW: i32 = 5; const HIGH: i32 = 6; const RAGGED: i32 = 7;

#[no_mangle]
pub extern "C" fn surface() {
    let (p, n) = (place(), normal());
    let top = ((p.z - param(LOW)) / (param(HIGH) - param(LOW))).max(0.0).min(1.0);
    let steep = (n.x * n.x + n.y * n.y).sqrt() / n.z.max(0.05);
    let mut u = 0.0;
    if steep + 0.30 > param(CUT) - 0.35 {
        u = steep + 0.16 * top + 0.12 * noise(p.x / 190.0, p.y / 190.0, 1.5) + 0.08 * noise(p.x / 60.0, p.y / 60.0, 4.5);
        u = ((u - param(CUT)) / 0.5 + 0.5).max(0.0).min(1.0);
    }
    let wide = width().max(0.001);
    // Snow: three soft sizes of swell, each gone before it is as fine as a pixel.
    let mut g = v3(0.0, 0.0, 0.0);
    let (mut size, mut i, mut sum) = (2.2f32, 0, 0.0f32);
    while i < 4 {
        let see = (size / wide * 0.22 - 0.5).max(0.0).min(1.0);
        if see > 0.0 {
            let q = p * (1.0 / size);
            let h = noise(q.x, q.y, q.z + 5.0 * i as f32);
            g = g + v3(noise(q.x + 0.1, q.y, q.z + 5.0 * i as f32) - h, noise(q.x, q.y + 0.1, q.z + 5.0 * i as f32) - h, 0.0) * (see * 10.0);
        }
        size *= 2.7;
        i += 1;
    }
    let flat = g - n * g.dot(n);
    let soft = (n - flat * (0.022 * param(BUMPS))).unit();
    // Rock: where the mesh says so, its edge broken by noise that runs down the slope.
    let mut t = 0.0;
    let mut shade = 1.0;
    let mut face = soft;
    if u > 0.02 {
        let down = v3(n.x, n.y, 0.0);
        let l = down.dot(down).sqrt().max(1e-4);
        let (dx, dy) = (down.x / l, down.y / l);
        let along = p.x * dx + p.y * dy - p.z * 0.6;
        let across = p.y * dx - p.x * dy;
        let mut r = v3(0.0, 0.0, 0.0);
        let mut size = 46.0f32;
        let mut a = 1.0f32;
        let mut i = 0;
        while i < 6 {
            let see = (size / wide * 0.3 - 0.4).max(0.0).min(1.0);
            if see > 0.0 {
                let k = 1.0 / size;
                // Taller than wide where rock stands out, for it is the snow that runs down between.
                let (a1, a2, a3) = (across * k, along * k * 0.55, 7.3 * i as f32 + 0.0);
                let h = noise(a1, a2, a3);
                sum += h * a * see;
                let q = p * k;
                let c = noise(q.x, q.y, q.z);
                r = r + v3(noise(q.x + 0.15, q.y, q.z) - c, noise(q.x, q.y + 0.15, q.z) - c, noise(q.x, q.y, q.z + 0.15) - c) * (see * 6.7);
            }
            size *= 0.45;
            a *= 0.84;
            i += 1;
        }
        let edge = u - 0.5 + 0.50 * param(RAGGED) * sum * (4.0 * u * (1.0 - u)).max(0.15);
        t = (edge / 0.09 + 0.5).max(0.0).min(1.0);
        t = t * t * (3.0 - 2.0 * t);
        let flat = r - n * r.dot(n);
        let hard = (n - flat * (0.30 * param(CRAGS))).unit();
        face = soft + (hard - soft) * t;
        shade = (1.0 + 0.5 * sum).max(0.55).min(1.5);
    }
    keep(0, t);
    keep(1, shade);
    tilt(face.unit());
}
#[no_mangle]
pub extern "C" fn eval() {
    let z = into().z;
    let (t, d) = (kept(0), kept(1));
    for k in 0..4 { let s = curve(SNOW, k); value(k, (s + (curve(ROCK, k) * d - s) * t) * z / PI); }
    density(z / PI);
}
#[no_mangle]
pub extern "C" fn sample() { go(cosine(random(0), random(1))); }
