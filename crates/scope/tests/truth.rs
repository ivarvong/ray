//! Checks against things whose answer is known. One test, since the profiler
//! belongs to the whole process.

use scope::{Config, Heap};
use std::hint::black_box;

#[global_allocator]
static HEAP: Heap = Heap;

#[inline(never)]
fn heavy(n: u64) -> f64 {
    (0..n).fold(1.0f64, |a, i| black_box(a * 1.000001 + i as f64).sqrt())
}
#[inline(never)]
fn light(n: u64) -> f64 {
    (0..n).fold(2.0f64, |a, i| black_box(a * 1.000002 + i as f64).sqrt())
}
#[inline(never)]
fn hoard() -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    for _ in 0..2000 {
        all.push(vec![1u8; 32 << 10]);
    }
    all
}
#[inline(never)]
fn churn() {
    for _ in 0..4000 {
        black_box(vec![1u8; 32 << 10]);
    }
}

/// All numbers after `"key":` in OTLP JSON, quoted or not.
fn numbers(text: &str, key: &str) -> Vec<f64> {
    let key = format!("\"{key}\":");
    text.split(&key)
        .skip(1)
        .filter_map(|t| {
            t.trim_start_matches('"')
                .split(|c: char| !(c.is_ascii_digit() || "+-.e".contains(c)))
                .next()?
                .parse()
                .ok()
        })
        .collect()
}

#[test]
fn finds_what_was_planted() {
    // Counting alone: stage peaks are exact.
    let watch = scope::start(Config::counting()).unwrap();
    {
        let _s = scope::stage("outer");
        {
            let _t = scope::stage("inner");
            drop(black_box(vec![0u8; 5 << 20]));
        }
        drop(black_box(vec![0u8; 3 << 20]));
    }
    let done = watch.finish();
    let peak = |name: &str| match done
        .stages
        .iter()
        .find(|s| s.name == name)
        .unwrap()
        .notes
        .iter()
        .find(|n| n.0 == "render.heap.peak")
        .unwrap()
        .1
    {
        scope::Value::Int(v) => v as f64 / (1 << 20) as f64,
        _ => 0.0,
    };
    assert!(
        (peak("inner") - 5.0).abs() < 0.1 && (peak("outer") - 5.0).abs() < 0.1,
        "{} {}",
        peak("inner"),
        peak("outer")
    );

    let folder = std::env::temp_dir().join(format!("scope-truth-{}", std::process::id()));
    let watch = scope::start(Config {
        folder: Some(folder.clone()),
        cpu_hz: 250,
        heap_every: 128 << 10,
        ..Config::default()
    })
    .unwrap();
    let before = scope::sys::cpu_time();
    {
        let _s = scope::stage("work");
        std::thread::scope(|s| {
            for t in 0..4 {
                s.spawn(move || {
                    for i in 0..8 {
                        scope::begin(t * 8 + i);
                        black_box(heavy(9_000_000) + light(3_000_000));
                        scope::end(scope::Work { rays: 10, paths: 1, nodes: 3, leaves: 2 });
                    }
                });
            }
        });
    }
    let used = (scope::sys::cpu_time() - before) as f64 * 1e-9;
    {
        let _s = scope::stage("memory");
        churn();
        let keep = black_box(hoard());
        drop(keep);
    }
    let done = watch.finish();
    #[cfg(target_os = "macos")]
    eprintln!("rounds, no time, no work, not stopped, looked: {:?}", scope::sys::SEEN);
    eprintln!("{done}\nprocessor time {used:.3} s");
    assert_eq!((done.lost, done.unsent, done.trouble), (0, 0, None));
    assert!(
        (done.cpu_seconds / used - 1.0).abs() < 0.08,
        "ticks cover {} s of {used}",
        done.cpu_seconds
    );

    let read = |f: &str| std::fs::read_to_string(folder.join(f)).unwrap();
    let (traces, metrics, profiles) =
        (read("traces.jsonl"), read("metrics.jsonl"), read("profiles.jsonl"));
    assert_eq!(read("pieces.csv").lines().count(), 33);
    assert_eq!(traces.matches("\"name\":\"piece\"").count(), 16);
    assert!(metrics.contains("render.piece.duration") && metrics.contains("\"asDouble\":320.0"));
    for name in ["heavy", "light", "hoard", "churn"] {
        assert!(
            profiles.contains(&format!("::{name}\"")) || profiles.contains(&format!("\"{name}\"")),
            "{name} is missing"
        );
    }
    // 128 KB sampling of 62.5 MB held at once.
    let held =
        profiles.split("\"sampleType\"").last().unwrap().split("\"timeUnixNano\"").next().unwrap();
    let total: f64 = held
        .split("\"values\":[\"")
        .skip(1)
        .filter_map(|t| t.split('"').next()?.parse::<f64>().ok())
        .sum();
    eprintln!("held {total}");
    // About 500 samples, so one standard deviation is 4.5%; allow four, and the 2% between copies.
    assert!((total / (62.5 * 1048576.0) - 1.0).abs() < 0.2, "held {total}");
    assert!(!numbers(&metrics, "timeUnixNano").is_empty());
    std::fs::remove_dir_all(folder).unwrap();
}
