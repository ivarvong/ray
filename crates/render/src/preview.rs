//! Any material on the same scene, so that two can be compared.

use crate::json::Json;

/// The scene, for a material by name or the path of its file.
pub fn scene(name: &str) -> String {
    let name = Json::Text(name.into()).pretty();
    // Squares of 4 cm, for glass to bend and metal to mirror.
    let floor: String = (0..20 * 20).map(|i| {
        let (x, y) = (i % 20 - 10, i / 20 - 7);
        let shade = if (x + y) & 1 == 0 { "dark" } else { "light" };
        format!(r#"{{ "name": "floor {i}", "shape": {{ "quad": {{ "corner": [{}, {}, 0], "u": [0.04, 0, 0], "v": [0, 0.04, 0] }} }}, "material": "floor, {shade}" }}, "#, x as f64 * 0.04, y as f64 * 0.04)
    }).collect();
    include_str!("preview.json").replace("\"NAME\"", name.trim()).replacen(
        "\"objects\": [",
        &format!("\"objects\": [{floor}"),
        1,
    )
}
