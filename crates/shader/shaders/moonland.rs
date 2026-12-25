//! Ground of a canyon on the Moon: dark basalt in layers, and snow wherever it
//! is gentle enough for snow to lie.
include!("render.rs");

params! { "\
snow curve 380:0.90 500:0.90 600:0.88 700:0.84 780:0.80   share of light that snow sends back
rock curve 380:0.075 500:0.095 600:0.11 700:0.125 780:0.13    and bare rock
steep number 0.50 from 0 to 1        snow lies where the normal's upright part is above this
bumps number 1 from 0 to 5           how rough what is finer than the mesh is
clean number 25 from 0 to 1000000    metres from the origin within which all is snow
stuck number 0 from 0 to 3           how much snow sticks to steep rock, in patches
" }
const SNOW: i32 = 0; const ROCK: i32 = 1; const STEEP: i32 = 2; const BUMPS: i32 = 3; const CLEAN: i32 = 4; const STUCK: i32 = 5;

#[no_mangle]
pub extern "C" fn surface() {
    let (p, n) = (place(), normal());
    let wide = width().max(0.0004);
    // Four sizes of bumps, from twice a pixel up, that hand over as they grow.
    let l = ln(wide * 3.0) * 1.442695;
    let (base, part) = (l.floor(), l - l.floor());
    let far = (p.x * p.x + p.y * p.y).sqrt();
    let mut g = v3(0.0, 0.0, 0.0);
    let mut sum = 0.0;
    let mut i = 0;
    let mut size = exp(base * 0.6931472);
    while i < 5 {
        let w = if i == 0 { 1.0 - part } else if i == 4 { part } else { 1.0 };
        // Longer along the layers than across them, on a cliff.
        let long = 1.0 + 1.6 * (1.0 - n.z.abs());
        let q = v3(p.x / size / long + 0.37 * i as f32, p.y / size / long, p.z / size);
        let h = noise(q.x, q.y, q.z);
        let e = 0.12;
        g = g + v3(noise(q.x + e, q.y, q.z) - h, noise(q.x, q.y + e, q.z) - h, noise(q.x, q.y, q.z + e) - h) * (w / e);
        sum += h * w;
        size *= 2.0;
        i += 1;
    }
    let flat = g - n * g.dot(n);
    let rocky = (n - flat * (0.42 * param(BUMPS))).unit();
    // Ledges: layers of rock run level for kilometres, wavering a little.
    let wave = 60.0 * noise(p.x * 0.0011, p.y * 0.0011, 3.0) + 9.0 * noise(p.x * 0.011, p.y * 0.011, 7.0);
    let z = p.z + wave;
    let fine = 1.0 / (1.0 + wide * wide * 0.02);
    let layers = 0.55 * noise(p.x * 0.0023, p.y * 0.0023, z * 0.021) + 0.50 * noise(p.x * 0.006, p.y * 0.006, z * 0.075) + 0.42 * fine * noise(p.x * 0.017, p.y * 0.017, z * 0.24);
    let up = rocky.z * 0.2 + n.z * 0.8;
    let near = 1.0 - (far / param(CLEAN)).min(1.0);
    let lies = up - param(STEEP) + 0.05 * layers + 0.03 * sum + near;
    // Patches along the layers, with edges broken ever finer.
    let along = p.y + 0.4 * p.x;
    let mut patch = -0.10;
    let (mut a, mut b, mut much) = (along / 85.0 + 0.3 * p.z / 85.0, p.z / 26.0, 1.0);
    let mut i = 0;
    while i < 6 {
        patch += much * noise(a, b, 3.7 * i as f32 + p.x * 0.002);
        let turned = 1.7 * a + 1.05 * b;
        b = 1.7 * b - 1.05 * a;
        a = turned;
        much *= 0.52;
        i += 1;
    }
    let lies = lies + param(STUCK) * patch.max(-0.25).min(0.8);
    let t = (lies / (0.035 + 0.02 * wide.min(2.0)) + 0.5).max(0.0).min(1.0);
    keep(0, t);
    // Rock: some layers paler, some darker, stained in streaks.
    keep(1, (1.0 + 0.75 * layers + 0.18 * sum).max(0.3));
    // Snow is smoother, above all far off, where it fills what is small.
    let smooth = (n - flat * (0.085 * param(BUMPS) * (0.35 + 0.65 * (wide * 3.0).min(1.0)))).unit();
    tilt(rocky + (smooth - rocky) * t);
}
#[no_mangle]
pub extern "C" fn eval() {
    let z = into().z;
    let (t, d) = (kept(0), kept(1));
    for k in 0..4 { let r = (curve(ROCK, k) * d).min(0.5); value(k, (r + (curve(SNOW, k) - r) * t) * z / PI); }
    density(z / PI);
}
#[no_mangle]
pub extern "C" fn sample() { go(cosine(random(0), random(1))); }
