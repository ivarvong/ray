//! Values over time from a few keys.

use crate::scene::{Ease, Place, View};
use spectra::{vec3, Vec3};
use trace::{Pose, Quat};

/// The value at `t`; held before the first key and after the last.
fn track(times: &[f64], values: &[Vec<f64>], ease: Ease, t: f64) -> Vec<f64> {
    let n = times.len();
    let i = times.partition_point(|&k| k <= t);
    if i == 0 {
        return values[0].clone();
    }
    if i == n {
        return values[n - 1].clone();
    }
    let (a, b) = (i - 1, i);
    let h = times[b] - times[a];
    let f = (t - times[a]) / h;
    let mix = |f: f64| values[a].iter().zip(&values[b]).map(|(x, y)| x + (y - x) * f).collect();
    match ease {
        Ease::Linear => mix(f),
        Ease::Settle => mix(f * f * (3.0 - 2.0 * f)),
        Ease::Smooth => {
            // Cubic Hermite; the slope at a key is that between its neighbours.
            let slope = |k: usize, j: usize| {
                let (p, q) = (k.saturating_sub(1), (k + 1).min(n - 1));
                (values[q][j] - values[p][j]) / (times[q] - times[p])
            };
            let (f2, f3) = (f * f, f * f * f);
            (0..values[a].len())
                .map(|j| {
                    (2.0 * f3 - 3.0 * f2 + 1.0) * values[a][j]
                        + (f3 - 2.0 * f2 + f) * h * slope(a, j)
                        + (3.0 * f2 - 2.0 * f3) * values[b][j]
                        + (f3 - f2) * h * slope(b, j)
                })
                .collect()
        }
    }
}

fn unpack(v: &[f64], i: usize) -> Vec3 {
    vec3(v[i], v[i + 1], v[i + 2])
}

fn turned(place: &Place) -> Quat {
    place.turns.iter().fold(Quat::IDENTITY, |q, t| q.then(Quat::turn(t.axis, t.degrees)))
}

pub fn pose(keys: &[Place], ease: Ease, t: f64) -> Pose {
    let Some(first) = keys.first() else { return Pose::IDENTITY };
    let times: Vec<f64> = keys.iter().map(|k| k.time).collect();
    let axes = |k: &Place| k.turns.iter().map(|t| t.axis).collect::<Vec<_>>();
    let same = keys.iter().all(|k| axes(k) == axes(first));
    let values: Vec<Vec<f64>> = keys
        .iter()
        .map(|k| {
            let degrees =
                if same { k.turns.iter().map(|t| t.degrees).collect() } else { Vec::new() };
            k.scale.to_array().into_iter().chain(k.move_to.to_array()).chain(degrees).collect()
        })
        .collect();
    let v = track(&times, &values, ease, t);
    let rotate = if same {
        first
            .turns
            .iter()
            .zip(&v[6..])
            .fold(Quat::IDENTITY, |q, (t, d)| q.then(Quat::turn(t.axis, *d)))
    } else {
        // Different axes: turn the shortest way from key to key.
        let i = times.partition_point(|&k| k <= t).clamp(1, keys.len() - 1);
        let f = ((t - times[i - 1]) / (times[i] - times[i - 1])).clamp(0.0, 1.0);
        let f = if ease == Ease::Settle { f * f * (3.0 - 2.0 * f) } else { f };
        turned(&keys[i - 1]).slerp(turned(&keys[i]), f)
    };
    Pose { scale: unpack(&v, 0), translate: unpack(&v, 3), rotate }
}

/// Camera pose and focus distance.
pub fn view(views: &[View], ease: Ease, t: f64) -> (Pose, f64) {
    let times: Vec<f64> = views.iter().map(|v| v.time).collect();
    let values: Vec<Vec<f64>> = views
        .iter()
        .map(|v| {
            [v.eye, v.target, v.up, v.focus.unwrap_or(v.target)]
                .into_iter()
                .flat_map(Vec3::to_array)
                .collect()
        })
        .collect();
    let v = track(&times, &values, ease, t);
    let [eye, target, up, focus] = [0, 3, 6, 9].map(|i| unpack(&v, i));
    let z = (eye - target).normalized();
    let x = up.cross(z).normalized();
    let pose = Pose { translate: eye, rotate: Quat::from_axes(x, z.cross(x), z), ..Pose::IDENTITY };
    // Distance along the view direction, because a flat field is sharp on a plane.
    (pose, (eye - focus).dot(z).max(1e-6))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Turn;

    fn key(time: f64, x: f64, degrees: f64) -> Place {
        Place {
            time,
            scale: vec3(1.0, 1.0, 1.0),
            turns: vec![Turn { axis: vec3(0.0, 0.0, 1.0), degrees }],
            move_to: vec3(x, 0.0, 0.0),
        }
    }

    #[test]
    fn every_ease_meets_its_keys_and_holds_outside() {
        let keys = [key(1.0, 0.0, 0.0), key(2.0, 3.0, 90.0), key(4.0, -1.0, 720.0)];
        for ease in [Ease::Linear, Ease::Smooth, Ease::Settle] {
            for (t, x) in [(0.0, 0.0), (1.0, 0.0), (2.0, 3.0), (4.0, -1.0), (9.0, -1.0)] {
                assert!((pose(&keys, ease, t).translate.x - x).abs() < 1e-12, "{ease:?} at {t}");
            }
        }
        assert!((pose(&keys, Ease::Linear, 3.0).translate.x - 1.0).abs() < 1e-12);
    }

    #[test]
    fn two_full_turns_really_turn_twice() {
        let keys = [key(0.0, 0.0, 0.0), key(1.0, 0.0, 720.0)];
        let p = pose(&keys, Ease::Linear, 0.125).rotate.rotate(vec3(1.0, 0.0, 0.0));
        assert!((p - vec3(0.0, 1.0, 0.0)).length() < 1e-12, "{p:?}");
    }

    #[test]
    fn camera_looks_at_its_target() {
        let v = View {
            time: 0.0,
            eye: vec3(1.0, 2.0, 3.0),
            target: vec3(-1.0, 0.5, 0.0),
            up: vec3(0.0, 0.0, 1.0),
            focus: None,
        };
        let (p, d) = view(&[v], Ease::Smooth, 0.3);
        let q = p.translate + p.rotate.rotate(vec3(0.0, 0.0, -d));
        assert!((q - vec3(-1.0, 0.5, 0.0)).length() < 1e-12, "{q:?}");
    }
}
