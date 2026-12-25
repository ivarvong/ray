//! A sky with the Sun and the Earth in it: from where a mountain hides the Sun, the
//! Earth must still be found.

use shader::{material::Ready, sky::Sky, Shader};
use spectra::{vec3, Environment, Rng, Vec3};
use std::sync::Arc;

#[test]
fn the_faint_one_of_two_lights_is_aimed_at_too() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/shaders/moonsky.wasm");
    let sky = Arc::new(Shader::read(&std::fs::read(file).unwrap()).unwrap());
    let row = sky.row(&[]).unwrap();
    let sky = Sky::new(Ready::new(sky, row).unwrap(), 0.0).unwrap();
    // Where the shader has the Earth as a rule: 20 degrees up, 80 from x towards y.
    let (up, way) = (20f64.to_radians(), 80f64.to_radians());
    let earth = vec3(up.cos() * way.cos(), up.cos() * way.sin(), up.sin());
    let (mut rng, mut there) = (Rng::new(1, 2, 3, 4), 0);
    const N: usize = 20_000;
    for _ in 0..N {
        let (d, density) = sky.sample(Vec3::default(), 0.0, &mut rng).unwrap();
        assert!(density > 0.0);
        assert!((sky.pdf(Vec3::default(), d, 0.0) / density - 1.0).abs() < 1e-9);
        there += (d.dot(earth) > 0.999) as usize;
    }
    // By brightness alone the Sun would get all but one in ten thousand.
    assert!(there > N / 5, "{there} of {N}");
}
