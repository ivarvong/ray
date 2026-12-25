//! Stills keep more of their light than clips do, for now: see `keep_light`.
use look::denoise::{denoise_whole, Settings, Shot as Plain};
use render::{
    output::{finish, finish_prepared, prepare, Shot},
    stage::Stage,
};
use spectra::Frame;
use std::path::Path;

const FIRST: &str = include_str!("../../../scenes/first.json");

#[test]
fn a_frame_alone_keeps_its_light_and_one_among_neighbours_is_cleaned_as_before() {
    // Small and with few samples: metal, glass and rare bright paths.
    let mut stage = Stage::read(FIRST, Path::new(".")).unwrap();
    (stage.scene.film.width, stage.scene.film.height, stage.scene.film.samples) = (96, 54, 8);
    (stage.scene.film.denoise, stage.scene.film.grain) = (true, false);
    let shots: Vec<Shot> = (0..3)
        .map(|k| {
            let i = trace::render(
                &stage.world(0),
                &stage.camera(0),
                &trace::Settings { seed: 5 + k, ..stage.settings(0) },
            );
            Shot { frame: i.frame, guides: i.guides }
        })
        .collect();
    let sure: Vec<Frame> = shots.iter().map(|s| s.sure().into_owned()).collect();
    // The noise removal by itself, with the setting and without.
    let by_hand = |of: std::ops::Range<usize>, at: usize, keep_light: bool| {
        let plain: Vec<Plain> =
            of.clone().map(|k| Plain { frame: &sure[k], guides: Some(&shots[k].guides) }).collect();
        denoise_whole(
            &plain,
            &shots[of].iter().map(|s| &s.frame).collect::<Vec<_>>(),
            at,
            &Settings { keep_light, ..Settings::default() },
        )
        .xyz
    };
    let alone = finish(&stage, &[&shots[1]], 0, 0).xyz;
    assert!(alone == by_hand(1..2, 0, true), "a still is cleaned with keep_light");
    assert!(
        alone != by_hand(1..2, 0, false),
        "the setting does nothing here, so this test shows nothing"
    );
    let among = finish(&stage, &shots.iter().collect::<Vec<_>>(), 1, 0).xyz;
    assert!(among == by_hand(0..3, 1, false), "with neighbours it is cleaned without");
    assert!(
        among != by_hand(0..3, 1, true),
        "the setting does nothing here, so this test shows nothing"
    );
    // As `render clip` does it, frame by frame.
    let ready: Vec<_> = shots.iter().map(|s| prepare(&stage, s, true).into_owned()).collect();
    assert!(
        finish_prepared(&stage, &ready.iter().collect::<Vec<_>>(), 1, 0).xyz == among,
        "a clip joined from files is cleaned the same way"
    );
}
