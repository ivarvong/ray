//! Many copies of one mesh must take little time and room to set up, and every
//! copy must still be hit where it stands.

use spectra::*;
use std::sync::Arc;
use trace::basic::*;
use trace::*;

/// A sheet a metre wide in `n` by `n` squares, at height 0.
fn sheet(n: u32) -> Mesh {
    let at = |i: u32| i as f64 / n as f64 - 0.5;
    let w = n + 1;
    Mesh::new(MeshData {
        positions: (0..w * w).map(|i| vec3(at(i % w), at(i / w), 0.0)).collect(),
        triangles: (0..n * n)
            .flat_map(|i| {
                let a = i / n * w + i % n;
                [[a, a + 1, a + w + 1], [a, a + w + 1, a + w]]
            })
            .collect(),
        ..MeshData::default()
    })
    .unwrap()
}

fn down(origin: Vec3) -> Ray {
    Ray { origin, dir: vec3(0.0, 0.0, -1.0), t_max: f64::INFINITY, time: 0.0 }
}

/// 100,000 of them took minutes when each was compared with all others, and
/// held by 128 branches of its own.
#[test]
fn a_hundred_thousand_copies_stand_where_they_should() {
    let (across, all) = (500, 100_000);
    let one: Arc<dyn Shape> = Arc::new(sheet(16));
    let height = |i: usize| (i % 7) as f64;
    let matte: Arc<dyn Material> = Arc::new(Matte(Arc::new(0.5)));
    let objects = (0..all)
        .map(|i| {
            let pose = Pose {
                translate: vec3((i % across) as f64 * 1.5, (i / across) as f64 * 1.5, height(i)),
                rotate: Quat::turn(vec3(0.0, 0.0, 1.0), i as f64),
                scale: vec3(1.0, 1.0, 1.0),
            };
            Object {
                shape: Arc::new(Instance::still(one.clone(), pose).unwrap()),
                material: matte.clone(),
            }
        })
        .collect();
    let world = World::new(objects, Arc::new(EvenSky(Arc::new(0.0))));
    for i in (0..all).step_by(37) {
        let (x, y) = ((i % across) as f64 * 1.5, (i / across) as f64 * 1.5);
        let ray = down(vec3(x + 0.2, y - 0.1, 50.0));
        let (hit, object) = world.hit(&ray).expect("a copy is there");
        assert_eq!(object as usize, i);
        assert!((hit.p.z - height(i)).abs() < 1e-9);
        // And nothing between them.
        let ray = down(vec3(x + 0.75, y + 0.75, 50.0));
        assert!(!world.occluded(&ray));
    }
}
