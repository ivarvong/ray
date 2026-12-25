//! real_lens: `lens::edges`, sharp edges of thrown light through the double Gauss lens.
use proof::report::Verdict::Err;
fn main() {
    for c in proof::lens::edges("trace", 540, &mut |text, crop, run| {
        proof::edge::part(text, 540, crop, 128, run)
    }) {
        let Err { got, allowed } = c.verdict else { continue };
        println!("{} {}: {}", if got <= allowed { "ok  " } else { "FAIL" }, c.name, c.note);
    }
}
