//! An old anamorphic cinema lens: lights out of focus are tall ovals, cut to
//! almonds and turned about the middle near the edge, straight lines bow, and
//! corners fall off. What is in focus stays sharp.
include!("render.rs");

params! { "\
squeeze number 2 from 0.25 to 4      how much taller than wide its blur is
swirl number 0.7 from 0 to 1.5       how much of the opening the barrel hides at the edge
bow number 0.05 from -0.3 to 0.3     how much further out the corners look, as a share: barrel above 0, pincushion below
falloff number 0.5 from 0 to 1       how dark the corners get
" }
const SQUEEZE: i32 = 0; const SWIRL: i32 = 1; const BOW: i32 = 2; const FALLOFF: i32 = 3;

#[no_mangle]
pub extern "C" fn ray() {
    let half = 0.5 * film_width();
    let (u, v) = (film_x() / half, film_y() / half);
    let r2 = u * u + v * v;
    // From film to lens: as a thin lens has it, sharp at `focus`.
    let back = 1.0 / (1.0 / focal() - 1.0 / focus());
    let k = (1.0 + param(BOW) * r2) / back;
    let d = v3(film_x() * k, film_y() * k, 1.0);
    // What the barrel leaves open: where the opening and the barrel's rim, a circle
    // that slides over it, overlap. To pick all over it and nowhere else keeps the
    // picture clean: from the middle of the overlap a way, then how far along it
    // as in a circle, and each way counts by the square of how far it goes.
    let (a, b) = (0.5 * param(SWIRL) * u, 0.5 * param(SWIRL) * v);
    let r = random(1).sqrt();
    let (x, y) = (cos_turns(random(0)), sin_turns(random(0)));
    let along = (a * x + b * y).abs();
    let left = 1.0 - a * a - b * b;
    let rim = if left > 0.0 { (along * along + left).sqrt() - along } else { 0.0 };
    // As large an opening as a round one, only stretched.
    let s = param(SQUEEZE).sqrt();
    let p = v3((x * r * rim - a) / s, (y * r * rim - b) * s, 0.0) * aperture();
    from(p);
    go(d * focus() - p);
    let c = 1.0 + (film_x() * film_x() + film_y() * film_y()) / (back * back);
    let fall = 1.0 / (c * c);
    weight(rim * rim * (1.0 + param(FALLOFF) * (fall - 1.0)));
}
