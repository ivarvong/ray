//! render — scene in, frames out. `render help` lists the commands.

use look::clip::{Clip, Codec};
use look::image::{write_master, write_png, Depth};
use look::sensor::{Display, Grade};
use render::{
    explain,
    follow::{noise, Follow},
    library,
    limits::Limits,
    output,
    output::{Prepared, Shot},
    scene,
    stage::Stage,
};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU32, Ordering};
use trace::{Crop, Settings};

const HELP: &str = "\
render image SCENE [options]     one frame: a PNG to look at, an EXR master to keep
render frames SCENE [options]    many frames, kept raw until the clip is cut
render clip SCENE [options]      clean, grade and join raw frames: .mp4, and .mov (ProRes)
render explain SCENE --pixel X,Y what one pixel met, what lit it, and how sure it is (JSON)
render check SCENE               what is wrong in a scene (first its form, then the names in it), what would
                                 fix it, and where its materials are from
render pack SCENE --out DIR      the scene with every file and material it uses, to render alike anywhere
render materials                 every material there is to use by name, and where its numbers are from
render preview NAME [options]    one material on a standard scene; NAME may be the path of its file
render format SCENE              the scene written tidily, defaults left out
render manual                    every type and field a scene can hold

options
  --out DIR          where pictures go (default: beside the scene)
  --frames A..B      frames A up to but not including B (default: all in the scene; image takes A)
  --size WxH         override the picture size
  --samples N        override the paths per pixel
  --seed N           override the seed
  --crop X0,Y0,X1,Y1 only this part, pixels from the top left
  --threads N        default: every core; the picture is the same either way
  --raw              no noise removal
  --reference        follow each path alone in 64 bits, with nothing blurred and as many paths for
                     every pixel (film.gather, spread and adaptive off): far slower to the same
                     noise, and what the fast way is checked against; add --raw to leave the noise in
  --resume           skip frames already on disk with these settings
  --profile DIR      keep where the time and memory went, as OpenTelemetry files
                     OTEL_EXPORTER_OTLP_ENDPOINT=http://host:4318 sends the same to a collector while it runs
A material is a file, NAME.material.json; \"MaterialFile\" in render manual says what
it holds. A scene finds it beside itself, in materials/ there, in the folders of
RENDER_MATERIALS (split by :), or in our library; the first one found is used.
A scene of - is read from standard input.";

/// Prints a line. Whoever reads it may stop half way, as `head` does.
macro_rules! say { ($($a:tt)*) => {{ use std::io::Write; let _ = writeln!(std::io::stdout(), $($a)*); }} }

#[global_allocator]
static HEAP: scope::Heap = scope::Heap;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Default)]
struct Options {
    out: Option<PathBuf>,
    frames: Option<(u32, u32)>,
    size: Option<(u32, u32)>,
    samples: Option<u32>,
    seed: Option<u32>,
    crop: Option<Crop>,
    threads: usize,
    pixel: Option<(usize, usize)>,
    raw: bool,
    reference: bool,
    resume: bool,
    profile: Option<PathBuf>,
}

fn numbers<T: std::str::FromStr, const N: usize>(
    name: &str,
    v: &str,
    split: &str,
    form: &str,
) -> Result<[T; N], String> {
    let all: Option<Vec<T>> = v.split(split).map(|s| s.trim().parse().ok()).collect();
    all.and_then(|a| a.try_into().ok()).ok_or(format!("{name} takes {form}, found {v:?}"))
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(name) = it.next() {
        if name == "--raw" {
            o.raw = true;
            continue;
        }
        if name == "--reference" {
            o.reference = true;
            continue;
        }
        if name == "--resume" {
            o.resume = true;
            continue;
        }
        const NAMES: [&str; 9] = [
            "--profile",
            "--out",
            "--frames",
            "--size",
            "--samples",
            "--seed",
            "--crop",
            "--threads",
            "--pixel",
        ];
        if !NAMES.contains(&name.as_str()) {
            return Err(format!(
                "there is no option {name:?}; {} see render help",
                render::data::hint(name, &NAMES)
                    .split_once("?")
                    .filter(|h| h.0.starts_with("did"))
                    .map_or(String::new(), |h| format!("{}?", h.0))
            ));
        }
        let v = it.next().ok_or(format!("{name} needs a value"))?;
        match name.as_str() {
            "--profile" => o.profile = Some(v.into()),
            "--out" => o.out = Some(v.into()),
            "--frames" => {
                let [a, b] = numbers(name, v, "..", "a range such as 0..24")?;
                if a >= b {
                    return Err(format!("--frames {v} holds no frame: the second number is the first one left out, as in 0..24"));
                }
                o.frames = Some((a, b));
            }
            "--size" => {
                let [w, h] = numbers(name, v, "x", "a size such as 1920x1080")?;
                o.size = Some((w, h));
            }
            "--samples" => {
                let [n] = numbers(name, v, "\n", "a whole number")?;
                o.samples = Some(n);
            }
            "--seed" => {
                let [n] = numbers(name, v, "\n", "a whole number")?;
                o.seed = Some(n);
            }
            "--threads" => {
                let [n] = numbers(name, v, "\n", "a whole number")?;
                if n > 4096 {
                    return Err("--threads takes at most 4096".into());
                }
                o.threads = n;
            }
            "--crop" => {
                let [x0, y0, x1, y1] =
                    numbers(name, v, ",", "four numbers: left,top,right,bottom")?;
                o.crop = Some(Crop { x0, y0, x1, y1 });
            }
            _ => {
                let [x, y] = numbers(name, v, ",", "two numbers: x,y")?;
                o.pixel = Some((x, y));
            }
        }
    }
    Ok(o)
}

/// The user's own folders of materials.
fn folders() -> Result<Vec<String>, String> {
    let all = std::env::var_os("RENDER_MATERIALS").unwrap_or_default();
    std::env::split_paths(&all)
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| {
            let full = p
                .canonicalize()
                .map_err(|e| format!("RENDER_MATERIALS names {}: {e}", p.display()))?;
            Ok(format!(
                "{}/",
                full.to_str()
                    .ok_or("RENDER_MATERIALS names a folder whose name is not text")?
                    .trim_end_matches('/')
            ))
        })
        .collect()
}

/// The scene's text, and the folder it names files from.
fn text(file: &str) -> Result<(String, PathBuf), String> {
    if file == "-" {
        return Ok((
            std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?,
            PathBuf::from("."),
        ));
    }
    let text = std::fs::read_to_string(file).map_err(|e| format!("cannot read {file}: {e}"))?;
    let base =
        Path::new(file).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    Ok((text, base.to_path_buf()))
}

/// Reads the scene and applies overrides, so they pass the same checks.
fn load(command: &str, file: &str, o: &Options) -> Result<Stage, String> {
    let (text, base) = if command == "preview" {
        (render::preview::scene(file), PathBuf::from("."))
    } else {
        text(file)?
    };
    let mut stage = Stage::read_from(&text, &base, &folders()?, &Limits::OPEN).map_err(|p| {
        let n = p.len();
        // The first use says it; the others would repeat it.
        if command == "preview" {
            return p[0].message.clone();
        }
        format!(
            "{}\n{n} problem{} in {file}",
            p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"),
            if n == 1 { "" } else { "s" }
        )
    })?;
    let f = &mut stage.scene.film;
    if let Some((w, h)) = o.size {
        if w == 0 || h == 0 {
            return Err("--size cannot be 0".into());
        }
        (f.width, f.height) = (w, h);
    }
    if f.width as u64 * f.height as u64 > Limits::OPEN.pixels {
        return Err(format!("a picture has at most {} pixels", Limits::OPEN.pixels));
    }
    if let Some(c) = o.crop {
        let (w, h) = (f.width as usize, f.height as usize);
        if c.x0 >= c.x1 || c.y0 >= c.y1 || c.x1 > w || c.y1 > h {
            return Err(format!("--crop {},{},{},{} is no part of a picture of {w}x{h}: it takes left,top,right,bottom", c.x0, c.y0, c.x1, c.y1));
        }
    }
    if o.pixel.is_some() && command != "explain" {
        return Err("--pixel is for render explain; for a part of the picture use --crop".into());
    }
    if let Some(n) = o.samples {
        if n == 0 {
            return Err("--samples needs at least 1".into());
        }
        f.samples = n;
    }
    if let Some(n) = o.seed {
        f.seed = n;
    }
    if o.raw {
        f.denoise = false;
    }
    Ok(stage)
}

fn run(args: &[String]) -> Result<(), String> {
    // Asked for anywhere, as in `render image --help`.
    let help = args.iter().any(|a| a == "--help" || a == "-h");
    let command = if help { "help" } else { args.first().map(String::as_str).unwrap_or("help") };
    match command {
        "help" => {
            say!("{HELP}");
            return Ok(());
        }
        "--version" | "-V" => {
            say!("render {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        "manual" => {
            say!("{}", scene::manual());
            return Ok(());
        }
        "materials" => return materials(),
        "image" | "frames" | "clip" | "explain" | "check" | "format" | "preview" | "pack" => {}
        _ => return Err(format!("there is no command {command:?}; see render help")),
    }
    let file = args.get(1).ok_or(format!(
        "render {command} needs {}",
        if command == "preview" {
            "a material, by name or by file"
        } else {
            "a scene file, or - for standard input"
        }
    ))?;
    let o = options(&args[2..])?;
    let mut watch = None;
    if let Some(mut c) =
        scope::Config::from_env()?.or(o.profile.as_ref().map(|_| scope::Config::default()))
    {
        if o.profile.is_some() {
            c.folder = o.profile.clone();
        }
        let mut w = scope::start(c)?;
        w.note("render.command", command);
        watch = Some(w);
    }
    let result = work(command, file, &o);
    if let Some(w) = watch {
        eprintln!("{}", w.finish());
    }
    result
}

fn work(command: &str, file: &str, o: &Options) -> Result<(), String> {
    if command == "pack" {
        return pack(file, o);
    }
    let stage = {
        let _s = scope::stage("load scene");
        load(command, file, o)?
    };
    match command {
        "check" => {
            say!(
                "no problems: {} objects, {} materials, {} frames",
                stage.scene.objects.len(),
                stage.scene.materials.len(),
                stage.scene.clock.frames
            );
            for (name, f) in &stage.used {
                say!(
                    "{name}: {}; {}, from {}",
                    f.file.as_deref().unwrap_or("our library"),
                    f.source.how.word(),
                    f.source.from
                );
            }
        }
        "format" => print!(
            "{}",
            scene::write(&scene::Scene { materials: stage.written.clone(), ..stage.scene.clone() })
        ),
        "explain" => {
            let (x, y) = o.pixel.ok_or(format!("render explain needs a pixel, from the top left: render explain {file} --pixel 480,300"))?;
            let s = Settings { threads: o.threads, ..stage.settings(o.frames.map_or(0, |f| f.0)) };
            if x >= s.width || y >= s.height {
                return Err(format!(
                    "the picture is {} by {}, so pixel {x},{y} is outside it",
                    s.width, s.height
                ));
            }
            say!("{}", explain::explain(&stage, &s, x, y).pretty().trim_end());
        }
        "image" => image(&stage, file, o)?,
        "preview" => {
            let name = Path::new(file)
                .file_name()
                .map_or("material".into(), |s| s.to_string_lossy().into_owned());
            let o = Options {
                out: Some(o.out.clone().unwrap_or(".".into())),
                frames: o.frames,
                crop: o.crop,
                threads: o.threads,
                reference: o.reference,
                ..Options::default()
            };
            image(&stage, &format!("preview-{}.json", name.trim_end_matches(library::ENDING)), &o)?
        }
        "frames" => frames(&stage, file, o)?,
        _ => clip(&stage, file, o)?,
    }
    Ok(())
}

/// Lists every material that has a name, from the last place looked in to the first.
fn materials() -> Result<(), String> {
    let mut names: std::collections::BTreeMap<String, (String, String)> = library::OURS
        .iter()
        .map(|o| (o.0.to_string(), (o.0.to_string(), "our library".to_string())))
        .collect();
    let folders = folders()?;
    for f in folders.iter().rev() {
        for e in std::fs::read_dir(f).map_err(|e| format!("cannot read {f}: {e}"))?.flatten() {
            let Ok(file) = e.file_name().into_string() else { continue };
            if let Some(name) = file.strip_suffix(library::ENDING) {
                names.insert(name.into(), (format!("{f}{file}"), f.clone()));
            }
        }
    }
    let good = |_: &render::json::Node, _: &scene::Material| Vec::new();
    // Nothing but these folders, so that what lies in this one is not taken for theirs.
    let nowhere = spectra::host::Handed::default();
    let mut ours = library::Library::new(&nowhere, &[], &Limits::OPEN, &good);
    let disk = Path::new("/");
    let mut theirs = library::Library::new(&disk, &folders, &Limits::OPEN, &good);
    for (name, (file, place)) in &names {
        let found = if place == "our library" { ours.find(name) } else { theirs.find(file) };
        match found {
            Ok(Some(f)) => say!(
                "{name:<12} {:<7} {}; {}, from {}{}",
                scene_word(&f.material),
                place,
                f.source.how.word(),
                f.source.from,
                if f.source.note.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", f.source.note)
                }
            ),
            Ok(None) => {}
            Err(e) => say!("{name:<12} cannot be used: {e}"),
        }
    }
    Ok(())
}

fn scene_word(m: &scene::Material) -> &'static str {
    match m {
        scene::Material::Metal(_) => "metal",
        scene::Material::Glass(_) => "glass",
        scene::Material::Glossy(_) => "glossy",
        scene::Material::Matte(_) => "matte",
        scene::Material::Lacquered(_) => "lacquered",
        scene::Material::Snow(_) => "snow",
        scene::Material::Flake(_) => "flake",
        scene::Material::Fog(_) => "fog",
        scene::Material::Light(_) => "light",
        scene::Material::Shader(_) => "shader",
        _ => "",
    }
}

fn pack(file: &str, o: &Options) -> Result<(), String> {
    let out = o.out.as_ref().ok_or("render pack needs --out DIR, a new folder")?;
    if out.read_dir().is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!("{} is not empty; name a new folder", out.display()));
    }
    let (text, base) = text(file)?;
    let name = if file == "-" {
        "scene.json".into()
    } else {
        Path::new(file)
            .file_name()
            .map_or("scene.json".into(), |n| n.to_string_lossy().into_owned())
    };
    let all = render::pack::pack(&text, &name, &base, &folders()?)?;
    for (place, bytes) in &all {
        let full = out.join(place);
        let save = |e: std::io::Error| format!("cannot save {}: {e}", full.display());
        std::fs::create_dir_all(full.parent().unwrap_or(out)).map_err(save)?;
        std::fs::write(&full, bytes).map_err(save)?;
    }
    say!("{} and {} files it uses", out.join(&all[0].0).display(), all.len() - 1);
    Ok(())
}

fn place(file: &str, o: &Options) -> Result<(PathBuf, String), String> {
    let path = Path::new(file);
    let name = if file == "-" {
        "scene".into()
    } else {
        path.file_stem().map_or("scene".into(), |s| s.to_string_lossy().into_owned())
    };
    let out =
        o.out.clone().unwrap_or_else(|| path.parent().unwrap_or(Path::new(".")).to_path_buf());
    std::fs::create_dir_all(&out).map_err(|e| format!("cannot make {}: {e}", out.display()))?;
    Ok((out, name))
}

/// How a frame is traced. A reference is the plain sum of paths: nothing is
/// blurred, and no pixel gets more of them for how the others turned out.
fn settings(stage: &Stage, o: &Options, frame: u32) -> Settings {
    let s = Settings { crop: o.crop, threads: o.threads, ..stage.settings(frame) };
    if o.reference {
        Settings { tracer: None, gather: false, spread: false, adaptive: false, ..s }
    } else {
        s
    }
}

fn trace_frame(stage: &Stage, o: &Options, frame: u32) -> Shot {
    let s = settings(stage, o, frame);
    let shown = AtomicU32::new(0);
    let world = {
        let _s = scope::stage("build world");
        stage.world(frame)
    };
    let mut tracing = scope::stage("trace");
    tracing.note("render.frame", frame);
    let image = trace::render_watched(
        &world,
        &stage.camera(frame),
        &s,
        &Follow::new(|done| {
            let tenth = (done * 10.0) as u32;
            if shown.fetch_max(tenth, Ordering::Relaxed) < tenth {
                scope::gauge("render.progress", "1", done);
                eprint!("\rframe {frame}: {}%   ", tenth * 10);
            }
        }),
    );
    let t = image.stats;
    let left = noise(&image.frame);
    tracing.note("render.noise", left);
    scope::gauge("render.noise", "1", left);
    scope::count("render.frames", "{frame}", 1.0);
    drop(tracing);
    eprintln!(
        "\rframe {frame}: {:.1} s, {:.1} million rays/s{}",
        t.seconds,
        t.rays as f64 / t.seconds / 1e6,
        if t.broken > 0 { format!(", {} broken samples dropped", t.broken) } else { String::new() }
    );
    // Counts run on over the frames of a clip.
    for m in stage.lost(|r| r.lost()) {
        eprintln!("warning: {m}");
    }
    Shot { frame: image.frame, guides: image.guides }
}

fn image(stage: &Stage, file: &str, o: &Options) -> Result<(), String> {
    let (out, name) = place(file, o)?;
    let frame = o.frames.map_or(0, |f| f.0);
    let shot = trace_frame(stage, o, frame);
    let base =
        out.join(if stage.scene.clock.frames > 1 { format!("{name}-{frame:04}") } else { name });
    let save = |e: std::io::Error| format!("cannot save {}: {e}", base.display());
    let clean = {
        let _s = scope::stage("denoise");
        output::finish(stage, &[&shot], 0, frame)
    };
    drop(shot);
    let _s = scope::stage("develop and save");
    write_master(&clean, base.with_extension("exr")).map_err(save)?;
    write_png(&stage.grade().develop(&clean), Depth::Eight, base.with_extension("png"))
        .map_err(save)?;
    eprintln!("saved {}.png and .exr", base.display());
    Ok(())
}

fn raw_path(out: &Path, name: &str, frame: u32) -> PathBuf {
    out.join(format!("{name}-{frame:04}.frame"))
}

fn frames(stage: &Stage, file: &str, o: &Options) -> Result<(), String> {
    let (out, name) = place(file, o)?;
    let (first, end) = o.frames.unwrap_or((0, stage.scene.clock.frames));
    let f = &stage.scene.film;
    for frame in first..end {
        let path = raw_path(&out, &name, frame);
        let done = o.resume
            && Shot::load(&path).is_ok_and(|s| {
                (s.frame.width, s.frame.height, s.frame.samples)
                    == (f.width as usize, f.height as usize, f.samples)
            });
        if !done {
            trace_frame(stage, o, frame)
                .save(&path)
                .map_err(|e| format!("cannot save {}: {e}", path.display()))?;
        }
    }
    Ok(())
}

fn clip(stage: &Stage, file: &str, o: &Options) -> Result<(), String> {
    let (out, name) = place(file, o)?;
    let (first, end) = o.frames.unwrap_or((0, stage.scene.clock.frames));
    let load = |i: u32| {
        let path = raw_path(&out, &name, i);
        Shot::load(&path)
            .map_err(|e| format!("cannot read {}: {e}; make it with render frames", path.display()))
    };
    let grade = Grade { display: Display::Rec709, ..stage.grade() };
    // Two neighbours each side keep the picture steady over time.
    const REACH: u32 = 2;
    // Neighbours just outside the range help too, if they are there, so that a
    // clip cut in parts joins without a seam.
    let mut near = std::collections::BTreeMap::new();
    let fetch = |near: &mut std::collections::BTreeMap<u32, Prepared<'static>>,
                 i: u32|
     -> Result<(), String> {
        match load(i) {
            Ok(s) => {
                let _s = scope::stage("denoise");
                near.insert(i, output::prepare(stage, &s, true).into_owned());
            }
            Err(e) if (first..end).contains(&i) => return Err(e),
            Err(_) => {}
        }
        Ok(())
    };
    for i in first.saturating_sub(REACH)..first + REACH {
        fetch(&mut near, i)?;
    }
    let mut clip: Option<Clip> = None;
    let files = [
        (Codec::H264, out.join(format!("{name}.mp4"))),
        (Codec::ProRes, out.join(format!("{name}.mov"))),
    ];
    let fail = |e: std::io::Error| format!("cannot make the clip: {e}");
    for i in first..end {
        fetch(&mut near, i + REACH)?;
        near.retain(|&k, _| k + REACH >= i);
        let shots: Vec<&Prepared> = near.values().collect();
        let at = near.keys().position(|&k| k == i).ok_or("lost a frame")?;
        let clean = {
            let _s = scope::stage("denoise");
            output::finish_prepared(stage, &shots, at, i)
        };
        let _s = scope::stage("develop and encode");
        let clip = match &mut clip {
            Some(c) => c,
            None => clip.insert(
                Clip::create(
                    clean.width,
                    clean.height,
                    stage.scene.clock.fps.round() as u32,
                    &files.each_ref().map(|(c, p)| (*c, p.as_path())),
                )
                .map_err(fail)?,
            ),
        };
        clip.push(&grade.develop(&clean)).map_err(fail)?;
        eprint!("\rjoined {} of {}   ", i + 1 - first, end - first);
    }
    clip.ok_or("there are no frames to join")?.finish().map_err(fail)?;
    eprintln!("\nsaved {}", files.map(|f| f.1.display().to_string()).join(" and "));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_blurs_nothing() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scenes/first.json");
        let stage = load("image", file, &Options::default()).unwrap();
        let usual = settings(&stage, &Options::default(), 0);
        assert!(
            usual.gather && usual.spread && usual.adaptive && usual.tracer.is_some(),
            "the scene no longer turns these on, so it tests nothing"
        );
        let s = settings(&stage, &Options { reference: true, ..Options::default() }, 0);
        assert!(!s.gather && !s.spread && !s.adaptive && s.tracer.is_none());
    }
}
