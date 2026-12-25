//! gpu — the renderer as our own generated GPU code: check it, time it, use it.

use gpu::device::{Device, Reference};
use gpu::{
    agree::{self, Noise},
    exact, far,
    metal::Metal,
    picture::Renderer,
    scene::flatten,
    standin::{StandIn, Way},
    vulkan::Vulkan,
    wasm::{Fused, Wasm},
};
use kernel::Tiny;
use render::{output, stage::Stage};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
gpu devices                     what can run a kernel here
gpu check [options]             every operation and five scenes, bit for bit against the interpreter;
                                Moon distances; brightness against the 64-bit renderer and Mitsuba 3
gpu time [options]              rays per second, and what exact arithmetic costs
gpu image SCENE OUT.png [opts]  a picture
gpu lanes SCENE [--on simdN]    how full the lanes are in every branch and loop
gpu race [SCENE] [options]      against `trace` by turns: time to the same noise, with ranges;
                                without a scene, scenes/first.json and the gem
gpu agree SCENE [options]       brightness block by block, with and without light paths, against the 64-bit renderer's
gpu source [--on DEVICE]        the generated code
gpu all [options]               check, time and a picture

  --on DEVICE           metal, vulkan, simd16, simd8, simd4, clang, wasm, wasm-exact,
                                        wasm-twice or interpreter; default: the first that opens,
                                        software Vulkan aside
  --size WxH  --samples N               for image
  --light X                             light paths a pixel for race, or for each camera path for image; default: as the scene says
  --turns N                             for race, default 20
  --adaptive                            for race: more samples where the noise shows, in both engines
  --even                                for image: the same samples everywhere, even if the scene is adaptive
  --reference                           race against `trace` following one path at a time in 64 bits, as `render
                                        --reference` does, and not against its batches
  --effort X                            scales the samples of the brightness check, default 1
  --out DIR                             where `all` leaves report.txt and gimbal.png, default out/gpu";

const FIRST: &str = include_str!("../../../scenes/first.json");
use gpu::agree::{KINDS, MOVING};
const GIMBAL: &str = include_str!("../../../scenes/gimbal.json");

/// Says it on the screen and keeps it for the report.
struct Report {
    text: String,
    failures: Vec<String>,
}
impl Report {
    fn say(&mut self, line: impl AsRef<str>) {
        println!("{}", line.as_ref());
        self.text += line.as_ref();
        self.text.push('\n');
    }
    fn fail(&mut self, line: impl Into<String>) {
        let l = line.into();
        self.say(format!("  FAILED {l}"));
        self.failures.push(l);
    }
}

fn open(name: &str) -> Result<Box<dyn Device>, String> {
    Ok(match name {
        "metal" => Box::new(Metal::open()?),
        "vulkan" => Box::new(Vulkan::open()?),
        "clang" => Box::new(StandIn::open(Way::Metal)?),
        "simd4" => Box::new(StandIn::open(Way::Simd(4))?),
        "simd8" => Box::new(StandIn::open(Way::Simd(8))?),
        "simd16" => Box::new(StandIn::open(Way::Simd(16))?),
        "wasm" => Box::new(Wasm::open(Fused::Relaxed)?),
        "wasm-exact" => Box::new(Wasm::open(Fused::Emulated)?),
        "wasm-twice" => Box::new(Wasm::open(Fused::Twice)?),
        "interpreter" => Box::new(Reference(Tiny::Keep)),
        _ => {
            return Err(format!(
                "there is no device {name:?}; the names are {}",
                DEVICES.join(", ")
            ))
        }
    })
}
const DEVICES: [&str; 10] = [
    "metal",
    "vulkan",
    "simd16",
    "simd8",
    "simd4",
    "clang",
    "wasm",
    "wasm-exact",
    "wasm-twice",
    "interpreter",
];

struct Options {
    reference: bool,
    adaptive: bool,
    even: bool,
    turns: u32,
    light: Option<f32>,
    on: Option<String>,
    size: Option<(u32, u32)>,
    samples: u32,
    effort: f64,
    out: PathBuf,
    rest: Vec<String>,
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut o = Options {
        reference: false,
        adaptive: false,
        even: false,
        turns: 20,
        light: None,
        on: None,
        size: None,
        samples: 64,
        effort: 1.0,
        out: "out/gpu".into(),
        rest: vec![],
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if !a.starts_with("--") {
            o.rest.push(a.clone());
            continue;
        }
        if a == "--reference" {
            o.reference = true;
            continue;
        }
        if a == "--adaptive" {
            o.adaptive = true;
            continue;
        }
        if a == "--even" {
            o.even = true;
            continue;
        }
        let v = it.next().ok_or(format!("{a} needs a value"))?;
        let bad = || format!("{a} cannot be {v:?}");
        match a.as_str() {
            "--on" => o.on = Some(v.clone()),
            "--size" => {
                let (w, h) = v.split_once('x').ok_or_else(bad)?;
                o.size = Some((w.parse().map_err(|_| bad())?, h.parse().map_err(|_| bad())?));
            }
            "--samples" => o.samples = v.parse().ok().filter(|&n| n > 0).ok_or_else(bad)?,
            "--turns" => o.turns = v.parse().ok().filter(|&n| n > 2).ok_or_else(bad)?,
            "--light" => o.light = Some(v.parse().map_err(|_| bad())?),
            "--effort" => o.effort = v.parse().ok().filter(|&e: &f64| e > 0.0).ok_or_else(bad)?,
            "--out" => o.out = v.into(),
            _ => return Err(format!("there is no option {a:?}; see gpu help")),
        }
    }
    Ok(o)
}

impl Options {
    fn device(&self) -> Result<Box<dyn Device>, String> {
        match &self.on {
            Some(n) => open(n),
            None => DEVICES
                .iter()
                .find_map(|n| open(n).ok().filter(|d| !d.name().contains("llvmpipe")))
                .ok_or("nothing here runs kernels".into()),
        }
    }
}

fn check(d: &dyn Device, o: &Options, r: &mut Report) -> Result<(), String> {
    r.say(format!("\nOn {}", d.name()));
    let tiny = exact::tiny(d)?;
    r.say(format!(
        "Tiny (subnormal) numbers are {} here.",
        if tiny == Tiny::Keep { "kept" } else { "flushed to zero" }
    ));

    const TRIES: usize = 1 << 20;
    let cases = exact::cases();
    r.say(format!("\nOperations, {TRIES} inputs each, bit for bit against the interpreter"));
    let mut good = 0;
    for c in &cases {
        let v = exact::compare(d, c, TRIES, tiny, 7)?;
        if v.wrong == 0 {
            good += 1;
        } else {
            r.fail(format!(
                "{}: {} differ, first {:x?} (inputs, wanted, got)",
                v.name, v.wrong, v.first
            ));
        }
    }
    r.say(format!("  {good} of {} exact", cases.len()));

    r.say("\nWhole path tracer, bit for bit, 64 x 36 pixels, 16 paths each");
    for (name, text) in [
        ("first", FIRST),
        ("gem", proof::pipeline::GEM),
        ("kinds", KINDS),
        ("moving", MOVING),
        ("gimbal", GIMBAL),
    ] {
        let flat =
            flatten(&agree::stage(text, Path::new("."), Some((64, 36)))?, 0, Path::new("."))?;
        let [want, other, got] = [
            &Reference(tiny) as &dyn Device,
            &Reference(if tiny == Tiny::Keep { Tiny::Flush } else { Tiny::Keep }),
            d,
        ]
        .map(|d| Renderer::new(d, &flat).and_then(|mut k| k.slice(3, 0, 16)));
        let (want, other, got) = (want?.0, other?.0, got?.0);
        let differ = |a: &[u32]| a.iter().zip(&want).filter(|(a, b)| a != b).count();
        let wrong = differ(&got);
        r.say(format!(
            "  {name}: {} shapes, {} numbers, {wrong} differ; tiny numbers would change {}",
            flat.primitives,
            want.len(),
            differ(&other)
        ));
        if wrong > 0 {
            r.fail(format!("{name} is not the interpreter's picture"));
        }
        let [want, got] = [&Reference(tiny) as &dyn Device, d].map(|d| {
            Renderer::new(d, &flat)
                .and_then(|mut k| {
                    k.follow_light(d, &flat, 1.0)?;
                    k.sparks(3, 0, 20_000)
                })
                .map(|r| r.0)
        });
        if let (Ok(want), Ok(got)) = (want, got) {
            let wrong = got.iter().zip(&want).filter(|(a, b)| a != b).count();
            r.say(format!("    20000 light paths: {} numbers, {wrong} differ", want.len()));
            if wrong > 0 {
                r.fail(format!("{name}: light paths are not the interpreter's"));
            }
            // Light that landed too, and samples by noise.
            let [want, got] = [&Reference(tiny) as &dyn Device, d].map(|d| {
                Renderer::new(d, &flat).and_then(|mut k| {
                    k.follow_light(d, &flat, 1.0)?;
                    k.adapt(3, 32)
                })
            });
            let (want, got) = (want?, got?);
            let wrong = want
                .frame
                .xyz
                .iter()
                .flatten()
                .zip(got.frame.xyz.iter().flatten())
                .filter(|(a, b)| a.to_bits() != b.to_bits())
                .count()
                + (want.rays != got.rays) as usize;
            r.say(format!(
                "    a whole picture{}, {} rays: {wrong} numbers differ",
                if flat.gathers { " with light kept where it lands" } else { "" },
                want.rays
            ));
            if wrong > 0 {
                r.fail(format!("{name}: a whole picture is not the interpreter's"));
            }
        }
    }

    r.say("\nRays that graze the Moon, 200000 of them within 1 km of its edge, against 64-bit numbers");
    let [ours, usual] = far::moon(d, 200_000, 1000.0)?;
    r.say(format!(
        "  own frame: {:.3}% wrong hits, places off by {:.2} m typically, {:.2} m at worst",
        ours.wrong * 100.0,
        ours.median,
        ours.worst
    ));
    r.say(format!(
        "  plain 32-bit: {:.1}% wrong hits, places off by {:.0} km typically",
        usual.wrong * 100.0,
        usual.median / 1000.0
    ));
    if ours.wrong > 0.0 || ours.worst > 1.0 {
        r.fail("Moon rays are off by more than a metre");
    }

    r.say("\nBrightness of every 4 x 4 block, by `proof`'s test");
    let checks = agree::check(d, FIRST, o.effort)?;
    let level = proof::report::level(&checks);
    for c in &checks {
        r.say(format!("  {} {}: {}", c.name, c.number(), c.note));
        if !c.pass(level) {
            r.fail(c.name.clone());
        }
    }
    Ok(())
}

fn time(o: &Options, r: &mut Report) -> Result<(), String> {
    r.say("\nSpeed at 960 x 540, camera, bounce and shadow rays counted. The CPU rows are this machine, not a GPU.");
    let mut on: Vec<(String, Box<dyn Device>)> = vec![];
    let wanted = |n: &str| o.on.as_deref().is_none_or(|w| w == n);
    if wanted("metal") {
        for exact in [true, false] {
            if let Ok(mut m) = Metal::open() {
                m.exact = exact;
                on.push((
                    format!("{}, {} arithmetic", m.name(), if exact { "exact" } else { "fast" }),
                    Box::new(m),
                ));
            }
        }
    }
    if wanted("vulkan") {
        if let Ok(v) = Vulkan::open() {
            on.push((v.name(), Box::new(v)));
        }
    }
    for (n, w) in [
        ("simd16", Way::Simd(16)),
        ("simd8", Way::Simd(8)),
        ("simd4", Way::Simd(4)),
        ("clang", Way::Metal),
        ("clang", Way::MetalFastMath),
    ] {
        if wanted(n) {
            if let Ok(s) = StandIn::open(w) {
                on.push((s.name(), Box::new(s)));
            }
        }
    }
    for (n, w) in
        [("wasm", Fused::Relaxed), ("wasm-exact", Fused::Emulated), ("wasm-twice", Fused::Twice)]
    {
        if o.on.as_deref() == Some(n) {
            let w = Wasm::open(w)?;
            on.push((w.name(), Box::new(w)));
        }
    }
    for (name, text) in [("first", FIRST), ("gimbal", GIMBAL)] {
        let stage = agree::stage(text, Path::new("."), Some((960, 540)))?;
        let flat = flatten(&stage, 0, Path::new("."))?;
        r.say(format!("  {name}, {} shapes", flat.primitives));
        for (label, d) in &on {
            let mut k = Renderer::new(&**d, &flat)?;
            // The first run may still be compiling; the second sets the pace.
            k.render(9, 1)?;
            let pace = k.render(9, 1)?.seconds;
            let samples = ((4.0 / pace.max(1e-4)) as u32).clamp(2, 512);
            let s = k.render(1, samples)?;
            r.say(format!(
                "    {label}: {:.1} million rays/s, {:.4} s per path a pixel",
                s.rays as f64 / s.seconds / 1e6,
                s.seconds / samples as f64
            ));
        }
        let s = trace::render(
            &stage.world(0),
            &stage.camera(0),
            &trace::Settings {
                samples: 4,
                light_paths: 0.0,
                adaptive: false,
                tracer: None,
                ..stage.settings(0)
            },
        )
        .stats;
        r.say(format!(
            "    64-bit renderer on the CPU: {:.1} million rays/s, {:.4} s per path a pixel",
            s.rays as f64 / s.seconds / 1e6,
            s.seconds / 4.0
        ));
    }
    Ok(())
}

fn race(
    d: &dyn Device,
    name: &str,
    stage: &Stage,
    base: &Path,
    samples: u32,
    light: f32,
    o: &Options,
    r: &mut Report,
) -> Result<(), String> {
    let turns = o.turns;
    let race = agree::race(d, stage, base, samples, light, turns, o.reference, o.adaptive)?;
    let f = &stage.scene.film;
    r.say(format!("{name}, {} x {}, {samples} camera paths and {light} light paths a pixel, {turns} turns each; ranges hold 95 times in 100", f.width, f.height));
    for (who, ours) in [
        (d.name().as_str(), true),
        (if o.reference { "trace, one path at a time" } else { "trace, in batches" }, false),
    ] {
        r.say(format!("  {who}: {:.3} s a picture, {} million rays/s, noise {:.4} in the middle pixel, {:.4} to the eye", race.seconds(ours), race.speed(ours), race.noise(ours, Noise::Middle), race.noise(ours, Noise::Seen)));
    }
    r.say(format!(
        "  times as fast to the same noise: {} by the middle pixel, {} to the eye",
        race.gain(Noise::Middle),
        race.gain(Noise::Seen)
    ));
    let checks = agree::verdicts("brightness", &race.ours.blocks, &race.theirs.blocks, f.width);
    r.say(format!(
        "  all light together, ours over theirs: {:.5}; block by block {}",
        race.ours.light() / race.theirs.light(),
        if checks.iter().all(|c| c.pass(proof::report::level(&checks))) {
            "the same within the noise"
        } else {
            "not the same: rare bright paths can do that in few turns, so try more --turns"
        }
    ));
    Ok(())
}

/// Where lanes sit idle: visits to each place, and how many lanes were on.
fn lanes(way: u32, stage: &Stage, base: &Path, r: &mut Report) -> Result<(), String> {
    let flat = flatten(stage, 0, base)?;
    let program = gpu::shade::kernel_with(
        gpu::shade::Needs { gather: flat.gathers, ..flat.needs },
        &flat.shaders,
    );
    let d = StandIn::open(Way::Simd(way))?;
    let (k, tally) = d.tallied(&program)?;
    let mut k = Renderer::with(program, k, &flat)?;
    k.follow_light(
        &d,
        &flat,
        (stage.scene.film.from_lamps() as f32 / stage.scene.film.samples as f32).max(0.0),
    )?;
    let shot = k.render(1, 32)?;
    let rays = shot.rays as f64;
    r.say(format!(
        "{:>14} {:>10} {:>6} {:>8}  place, {way} lanes",
        "visits per ray", "lanes on", "time", "a visit"
    ));
    let tally = tally.read();
    let time: u64 = tally.iter().map(|t| t.1[2]).sum();
    for (name, [visits, on, ticks]) in tally {
        if visits > 0 {
            r.say(format!(
                "{:>14.3} {:>9.0}% {:>15}  {name}",
                visits as f64 / rays,
                on as f64 / (visits * way as u64) as f64 * 100.0,
                if ticks > 0 {
                    format!(
                        "{:>5.0}% {:>8.0}",
                        ticks as f64 / time as f64 * 100.0,
                        ticks as f64 / visits as f64
                    )
                } else {
                    String::new()
                }
            ));
        }
    }
    r.say(format!(
        "{:.0} ticks per ray in cases, {:.0} in all",
        time as f64 / rays,
        shot.seconds * 4.0 * 2.1e9 / rays
    ));
    Ok(())
}

fn image(
    d: &dyn Device,
    stage: &Stage,
    base: &Path,
    samples: u32,
    light: Option<f32>,
    adaptive: bool,
    out: &Path,
    r: &mut Report,
) -> Result<(), String> {
    let flat = flatten(stage, 0, base)?;
    let mut k = Renderer::new(d, &flat)?;
    k.follow_light(
        d,
        &flat,
        light.unwrap_or(stage.scene.film.from_lamps() as f32 / samples as f32),
    )?;
    let s = if adaptive && stage.scene.film.adaptive {
        k.adapt(stage.scene.film.seed, samples)?
    } else {
        k.render(stage.scene.film.seed, samples)?
    };
    let shot = output::Shot { frame: s.frame, guides: s.guides };
    let picture = stage.grade().develop(&output::finish(stage, &[&shot], 0, 0));
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    look::image::write_png(&picture, look::image::Depth::Eight, out).map_err(|e| e.to_string())?;
    r.say(format!(
        "\n{}: {} x {}, {samples} paths a pixel, {:.1} s on {}, {:.1} million rays/s",
        out.display(),
        shot.frame.width,
        shot.frame.height,
        s.seconds,
        d.name(),
        s.rays as f64 / s.seconds / 1e6
    ));
    let lost = |r: &shader::material::Ready| {
        flat.shaders
            .iter()
            .position(|x| x.hash == r.shader.hash && x.turns == r.shader.turns)
            .map_or(0, |k| s.lost[k])
    };
    for m in stage.lost(lost) {
        r.say(format!("warning: {m}"));
    }
    Ok(())
}

fn read(scene: &str, size: Option<(u32, u32)>) -> Result<(Stage, PathBuf), String> {
    let base = Path::new(scene).parent().unwrap_or(Path::new(".")).to_path_buf();
    let text = std::fs::read_to_string(scene).map_err(|e| format!("cannot read {scene}: {e}"))?;
    Ok((agree::stage(&text, &base, size)?, base))
}

fn run(args: &[String], r: &mut Report) -> Result<(), String> {
    let o = options(args.get(1..).unwrap_or(&[]))?;
    match args.first().map(String::as_str) {
        Some("devices") => {
            for n in DEVICES {
                match open(n) {
                    Ok(d) => r.say(format!("{n}: {}", d.name())),
                    Err(e) => r.say(format!("{n}: no, {e}")),
                }
            }
        }
        Some("check") => check(&*o.device()?, &o, r)?,
        Some("time") => time(&o, r)?,
        Some("lanes") => {
            let [scene] = &o.rest[..] else { return Err("lanes takes a scene".into()) };
            let (stage, base) = read(scene, o.size.or(Some((480, 270))))?;
            let way =
                o.on.as_deref()
                    .unwrap_or("simd8")
                    .strip_prefix("simd")
                    .and_then(|n| n.parse().ok())
                    .ok_or("lanes are counted on simd4, simd8 or simd16")?;
            lanes(way, &stage, &base, r)?;
        }
        Some("race") => {
            let d = o.device()?;
            if let [scene] = &o.rest[..] {
                let (stage, base) = read(scene, o.size.or(Some((480, 270))))?;
                return race(
                    &*d,
                    scene,
                    &stage,
                    &base,
                    o.samples,
                    o.light.unwrap_or(stage.scene.film.from_lamps() as f32),
                    &o,
                    r,
                );
            }
            for (name, text, samples, light) in
                [("first", FIRST, 16, 6.0), ("gem", GIMBAL, 12, 4.5)]
            {
                race(
                    &*d,
                    name,
                    &agree::stage(text, Path::new("."), Some((480, 270)))?,
                    Path::new("."),
                    samples,
                    light,
                    &o,
                    r,
                )?;
            }
        }
        Some("agree") => {
            let [scene] = &o.rest[..] else { return Err("agree takes a scene".into()) };
            let (mut stage, base) = read(scene, o.size.or(Some((64, 36))))?;
            let d = o.device()?;
            let paths = o.light.unwrap_or(o.samples as f32 / 4.0);
            stage.scene.film.light_paths = Some(paths as f64);
            let ours = [
                agree::kernel(&*d, &stage, &base, o.samples, 16, 0.0)?,
                agree::kernel(&*d, &stage, &base, o.samples, 16, paths / o.samples as f32)?,
            ];
            let theirs = agree::reference(&stage, o.samples, 16);
            let w = stage.scene.film.width;
            for (what, a, b) in [
                ("ours, light paths against none", &ours[1], &ours[0]),
                ("ours with light paths, theirs with", &ours[1], &theirs),
                ("ours without, theirs with", &ours[0], &theirs),
            ] {
                for c in agree::verdicts(what, a, b, w) {
                    r.say(format!("  {} {}: {}", c.name, c.number(), c.note));
                }
            }
        }
        Some("source") => {
            println!("{}", o.device()?.source(&gpu::shade::kernel(Default::default())))
        }
        Some("image") => {
            let [scene, out] = &o.rest[..] else {
                return Err("image takes a scene and where to put the picture".into());
            };
            let (stage, base) = read(scene, o.size)?;
            image(&*o.device()?, &stage, &base, o.samples, o.light, !o.even, Path::new(out), r)?;
        }
        Some("all") => {
            if let Ok(m) = Metal::open() {
                r.say(m.about());
            }
            let d = o.device()?;
            let parts = check(&*d, &o, r).and_then(|()| time(&o, r));
            let parts = parts.and_then(|()| {
                image(
                    &*d,
                    &agree::stage(GIMBAL, Path::new("."), o.size.or(Some((1920, 1080))))?,
                    Path::new("."),
                    o.samples,
                    o.light,
                    !o.even,
                    &o.out.join("gimbal.png"),
                    r,
                )
            });
            if let Err(e) = parts {
                r.fail(e);
            }
            r.say(if r.failures.is_empty() {
                "\nEverything passed.".to_string()
            } else {
                format!("\n{} failed:\n{}", r.failures.len(), r.failures.join("\n"))
            });
            std::fs::create_dir_all(&o.out).map_err(|e| e.to_string())?;
            std::fs::write(o.out.join("report.txt"), &r.text).map_err(|e| e.to_string())?;
        }
        _ => println!("{HELP}"),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut r = Report { text: String::new(), failures: vec![] };
    if let Err(e) = run(&args, &mut r) {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    if r.failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
