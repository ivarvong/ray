//! shader: for people and agents who write materials, lamps, skies, patterns and shapes as Wasm files.

use render::{output, stage::Stage};
use shader::{
    door::{self, Stage as Asked},
    encode, honest, lower, params,
    wasm::limit,
    Kind, Shader,
};
use std::fmt::Write;
use std::path::Path;
use std::process::ExitCode;

const HELP: &str = "\
shader check FILE [options]            reads a file, says what is in it and what is wrong with it,
                                       and tries whether its light is honest
shader preview FILE OUT.png [options]  a ball that wears it, on a grey floor; under a sky,
                                       a white ball and a chrome one
shader functions                       everything a shader may call, and every limit
shader build FROM.rs TO.wasm           compiles Rust, then checks what came out

options
  --with NAME=VALUE  sets a parameter, as many times as you like: a number, or for
                     a table 0,0.1,0.4. Anything else goes in as a scene writes it:
                     --with 'n={ \"points\": [[400, 2.1], [700, 2.8]] }'
  --turns N          turns its loops may take together for one ray (default 4096)
  --size METRES      radius of the ball (default 0.05); patterns depend on it
  --detail METRES    of a shape: across one cell of the grid it is found on
  --samples N        paths a pixel (default 48, fewer for a slow shader)
  --json             check's answer as JSON
Exit code 1 means that it was refused. How to write one: crates/shader/GUIDE.md";

/// Prints a line. Whoever reads it may stop half way, as `head` does.
macro_rules! say { ($($a:tt)*) => {{ use std::io::Write as _; let _ = writeln!(std::io::stdout(), $($a)*); }} }

struct Options {
    with: Vec<(String, String)>,
    turns: u32,
    size: f64,
    detail: Option<f64>,
    samples: Option<u32>,
    json: bool,
    files: Vec<String>,
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut o = Options {
        with: vec![],
        turns: lower::TURNS,
        size: 0.05,
        detail: None,
        samples: None,
        json: false,
        files: vec![],
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--json" {
            o.json = true;
            continue;
        }
        if !a.starts_with("--") {
            o.files.push(a.clone());
            continue;
        }
        if !["--with", "--turns", "--size", "--samples", "--detail"].contains(&a.as_str()) {
            return Err(format!("there is no option {a:?}; see shader help"));
        }
        let v = it.next().ok_or(format!("{a} needs a value"))?;
        let bad = |form: &str| format!("{a} takes {form}, found {v:?}");
        match a.as_str() {
            "--with" => {
                let (n, x) = v.split_once('=').ok_or(bad("NAME=VALUE"))?;
                o.with.push((
                    n.trim().into(),
                    if x.contains(',') && !x.contains(['{', '[']) {
                        format!("[{x}]")
                    } else {
                        x.into()
                    },
                ));
            }
            "--turns" => {
                o.turns = v.parse().ok().filter(|n| *n > 0).ok_or(bad("a whole number"))?
            }
            "--samples" => {
                o.samples = Some(v.parse().ok().filter(|n| *n > 0).ok_or(bad("a whole number"))?)
            }
            "--detail" => {
                o.detail =
                    Some(v.parse().ok().filter(|n| *n > 0.0).ok_or(bad("a length in metres"))?)
            }
            _ => o.size = v.parse().ok().filter(|n| *n > 0.0).ok_or(bad("a length in metres"))?,
        }
    }
    Ok(o)
}

/// A scene with one ball that wears the shader. The ball is as large in the
/// picture whatever its size.
fn studio(file: &str, o: &Options, stops: f64, as_what: Option<Asked>) -> String {
    let with = o.with.iter().map(|(n, v)| format!("{n:?}: {v}")).collect::<Vec<_>>().join(", ");
    let m = |v: f64| v * o.size / 0.05;
    let name =
        Path::new(file).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    // A colour shows on one of ours, under a clear coat, and a roughness on metal.
    let wears = format!(
        r#"{{ "shader": {{ "file": {name:?}, "turns": {}, "with": {{ {with} }} }} }}"#,
        o.turns
    );
    let wears = match as_what {
        Some(Asked::Color) => {
            format!(r#"{{ "glossy": {{ "color": {wears}, "roughness": 0.15 }} }}"#)
        }
        Some(_) => format!(r#"{{ "metal": {{ "kind": "aluminium", "roughness": {wears} }} }}"#),
        None => wears,
    };
    format!(
        r#"{{ "film": {{ "width": 360, "height": 270, "samples": {}, "light_paths": 0 }},
  "camera": {{ "focal_mm": 85, "f_number": 16, "views": [{{ "eye": [{:?}, {:?}, {:?}], "target": [0, 0, {:?}] }}] }},
  "exposure": {{ "iso": 1600, "stops": {stops:?} }},
  "sky": {{ "gradient": {{ "horizon": {{ "nits": 700 }}, "zenith": {{ "nits": 250 }} }} }},
  "materials": {{ "it": {wears}, "floor": {{ "matte": {{ "color": 0.35 }} }}, "lamp": {{ "light": {{ "light": {{ "color": {{ "blackbody": 5600 }}, "nits": 12000 }} }} }} }},
  "objects": [{{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }},
    {{ "name": "ball", "shape": {{ "sphere": {{ "radius": {:?} }} }}, "place": [{{ "move_to": [0, 0, {:?}] }}], "material": "it" }},
    {{ "name": "lamp", "shape": {{ "quad": {{ "corner": [{:?}, {:?}, {:?}], "u": [0, {:?}, 0], "v": [{:?}, 0, {:?}] }} }}, "material": "lamp" }}] }}"#,
        o.samples.unwrap_or(48),
        m(0.05),
        m(-0.5),
        m(0.2),
        m(0.045),
        o.size,
        o.size,
        m(-0.25),
        m(-0.2),
        m(0.25),
        m(0.25),
        m(0.15),
        m(0.12)
    )
}

/// A shape in plain grey, made as large in the picture whatever its size: `tall`
/// is how far it goes above and below its origin.
fn shown(file: &str, o: &Options, tall: Option<[f64; 2]>) -> String {
    let name =
        Path::new(file).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let with = o.with.iter().map(|(n, v)| format!("{n:?}: {v}")).collect::<Vec<_>>().join(", ");
    let detail = o.detail.map_or(String::new(), |d| format!(r#", "detail": {d:?}"#));
    let ball = r#"{ "sphere": { "radius": "#.to_string() + &format!("{:?} }} }}", o.size);
    let it = format!(
        r#"{{ "shader": {{ "file": {name:?}, "turns": {}, "with": {{ {with} }}{detail} }} }}"#,
        o.turns
    );
    let s = studio(file, o, 0.0, None);
    let s = s.replacen(&ball, &it, 1).replacen(
        &format!(r#""move_to": [0, 0, {:?}]"#, o.size),
        &format!(r#""move_to": [0, 0, {:?}]"#, tall.map_or(0.0, |t| -t[0])),
        1,
    );
    let from = s.find(r#""it": "#).expect("the studio has it");
    let to = s[from..].find(r#", "floor""#).expect("and a floor after it") + from;
    format!(
        r#"{}"it": {{ "glossy": {{ "color": 0.45, "roughness": 0.3 }} }}{}"#,
        &s[..from],
        &s[to..]
    )
}
/// Reads the scene that shows a shape, once to see how large it is and once so.
fn shape(file: &str, base: &Path, o: &Options) -> Result<(Stage, Options), String> {
    let read = |o: &Options, tall| {
        Stage::read_trusting(&shown(file, o, tall), base)
            .map_err(|p| p.iter().map(|p| p.message.clone()).collect::<Vec<_>>().join("\n"))
    };
    let first = read(o, None)?;
    let points = &first.solids[1].as_ref().expect("the ball is the shape").mesh.positions;
    let far = points.iter().map(|p| p.length()).fold(0.0, f64::max);
    let tall = points.iter().fold([0.0f64; 2], |t, p| [t[0].min(p.z), t[1].max(p.z)]);
    let o = Options { size: far, with: o.with.clone(), files: vec![], ..*o };
    Ok((read(&o, Some(tall))?, o))
}

/// The same for a sky: what it does to something white, and all of it in a mirror.
fn outdoors(file: &str, o: &Options, stops: f64) -> String {
    let with = o.with.iter().map(|(n, v)| format!("{n:?}: {v}")).collect::<Vec<_>>().join(", ");
    let name =
        Path::new(file).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    format!(
        r#"{{ "film": {{ "width": 400, "height": 225, "samples": {}, "light_paths": 0 }},
  "camera": {{ "focal_mm": 35, "f_number": 16, "views": [{{ "eye": [-0.6, 0, 0.09], "target": [0, 0, 0.09] }}] }},
  "exposure": {{ "iso": 100, "stops": {stops:?} }},
  "sky": {{ "shader": {{ "file": {name:?}, "turns": {}, "with": {{ {with} }} }} }},
  "materials": {{ "white": {{ "matte": {{ "color": 0.8 }} }}, "chrome": {{ "metal": {{ "kind": "silver" }} }}, "floor": {{ "matte": {{ "color": 0.25 }} }} }},
  "objects": [{{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }},
    {{ "name": "ball", "shape": {{ "sphere": {{ "center": [0, 0.075, 0.05], "radius": 0.05 }} }}, "material": "white" }},
    {{ "name": "mirror", "shape": {{ "sphere": {{ "center": [0, -0.075, 0.05], "radius": 0.05 }} }}, "material": "chrome" }}] }}"#,
        o.samples.unwrap_or(48),
        o.turns
    )
}
/// The same for a lens: balls near and far, sharp at the middle one, small lamps
/// far behind, and a mirror that throws light, to see it all bend and blur.
fn through(file: &str, o: &Options) -> String {
    let with = o.with.iter().map(|(n, v)| format!("{n:?}: {v}")).collect::<Vec<_>>().join(", ");
    let name =
        Path::new(file).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let balls: String = (-2..=2).map(|k| format!(r#"{{ "name": "ball {k}", "shape": {{ "sphere": {{ "center": [{:?}, {:?}, 0.07], "radius": 0.07 }} }}, "material": "{}" }}, "#, k as f64 * 0.21, k as f64 * 0.25, if k == 0 { "chrome" } else { "white" })).collect();
    let lamps: String = (0..45).map(|k| format!(r#"{{ "name": "lamp {k}", "shape": {{ "sphere": {{ "center": [{:?}, 4, {:?}], "radius": 0.012 }} }}, "material": "{}" }}, "#, (k % 9) as f64 * 0.42 - 1.68, (k / 9) as f64 * 0.42 - 0.4, ["warm", "cold"][k % 2])).collect();
    format!(
        r#"{{ "film": {{ "width": 480, "height": 320, "samples": {} }},
  "camera": {{ "focal_mm": 35, "f_number": 1.4, "lens": {{ "shader": {{ "file": {name:?}, "turns": {}, "with": {{ {with} }} }} }}, "views": [{{ "eye": [0, -1.2, 0.3], "target": [0, 0, 0.17], "focus": [0, 0, 0.1] }}] }},
  "exposure": {{ "iso": 400 }},
  "sky": {{ "gradient": {{ "horizon": {{ "nits": 14 }}, "zenith": {{ "nits": 4 }} }} }},
  "materials": {{ "white": {{ "matte": {{ "color": 0.7 }} }}, "chrome": {{ "metal": {{ "kind": "silver" }} }}, "floor": {{ "glossy": {{ "color": 0.1, "roughness": 0.25 }} }},
    "warm": {{ "light": {{ "light": {{ "color": {{ "blackbody": 2600 }}, "nits": 40000 }} }} }}, "cold": {{ "light": {{ "light": {{ "color": {{ "blackbody": 8000 }}, "nits": 40000 }} }} }}, "key": {{ "light": {{ "light": {{ "color": {{ "blackbody": 4200 }}, "nits": 900 }} }} }} }},
  "objects": [{balls}{lamps}{{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }},
    {{ "name": "key", "shape": {{ "sphere": {{ "center": [-1.2, -1, 1.6], "radius": 0.2 }} }}, "material": "key" }}] }}"#,
        o.samples.unwrap_or(64),
        o.turns
    )
}
/// The scene that shows a shader, as it takes the light it gives.
fn scene(s: &Shader, file: &str, o: &Options, stops: f64) -> String {
    if s.kind == Kind::Lens {
        through(file, o)
    } else if s.kind == Kind::Sky {
        outdoors(file, o, stops)
    } else {
        studio(
            file,
            o,
            stops,
            [Asked::Color, Asked::Number]
                .into_iter()
                .find(|k| s.kind == Kind::Pattern && s.stage(*k).is_some()),
        )
    }
}

/// The numbers that the shown shader was given.
fn row(s: &Stage) -> Vec<u32> {
    s.glass
        .iter()
        .chain(s.heaven.iter().map(|h| &h.ready))
        .chain(s.shaders.get("it"))
        .chain(s.dyes.get("it"))
        .chain(s.rubs.get("it"))
        .next()
        .expect("the scene shows it")
        .row
        .clone()
}

fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                o.push('\\');
                o.push(c);
            }
            c if (c as u32) < 32 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o + "\""
}

fn describe(s: &Shader) -> String {
    let mut t = format!(
        "{}\n",
        match s.kind {
            Kind::Material if s.stage(door::Stage::Eval).is_none() => "a lamp: it gives off light",
            Kind::Material if s.stage(door::Stage::Glow).is_some() =>
                "a material that glows: it brings its own scattering and its own light",
            Kind::Material => "a material: it brings its own scattering",
            Kind::Pattern => "a pattern: a colour or a number for one of our own materials",
            Kind::Sky => "a sky: light from outside the scene",
            Kind::Shape => "a shape: how far places are from its surface",
            Kind::Lens => "a lens: where each ray leaves the camera",
        }
    );
    if !s.params.is_empty() {
        t += "parameters\n";
    }
    for p in &s.params {
        let form = match &p.kind {
            params::Kind::Number { usual, low, high } => format!(
                "number {usual}{}{}",
                if *low > f32::MIN { format!(" from {low}") } else { String::new() },
                if *high < f32::MAX { format!(" to {high}") } else { String::new() }
            ),
            params::Kind::Curve { usual } => format!(
                "curve {}",
                if let [p] = &usual[..] {
                    p[1].to_string()
                } else {
                    usual.iter().map(|p| format!("{}:{}", p[0], p[1])).collect::<Vec<_>>().join(" ")
                }
            ),
            params::Kind::Table { usual } => format!("table of {}", usual.len()),
            params::Kind::Light { usual } => format!("light of {usual} nits"),
        };
        let _ = writeln!(t, "  {:<12} {form:<26} {}", p.name, p.help);
    }
    t += "stages\n";
    for (k, f) in s.stages() {
        let mut n = 0;
        f.body.each(&mut |_| n += 1);
        let _ = writeln!(t, "  {:<12} {n} steps", k.name());
    }
    t
}

/// A word to who writes a shader that is dear to compile, by what a server that
/// takes shaders from strangers should allow.
fn heavy(s: &Shader) -> Option<String> {
    let (w, most) = (s.weight(), encode::HOSTED);
    let share = |a: usize, b: usize| (a as f64 / b as f64 * 100.0).round();
    let (long, wide) = (share(w.instructions, most.instructions), share(w.carried, most.carried));
    if long.max(wide) < 50.0 {
        return None;
    }
    let (part, how) = if wide >= long {
        (wide, "its loops and ifs, times the values it works with; merge some loops, or replace small ifs by `select`")
    } else {
        (long, "its length; loop over what it writes out many times")
    };
    Some(if part > 100.0 {
        format!(
            "dear to compile, at {part:.0}% of what a server should take from strangers, by {how}"
        )
    } else {
        format!("at {part:.0}% of what a server should take from strangers, by {how}")
    })
}

fn check(file: &str, o: &Options) -> Result<(), String> {
    let bytes = std::fs::read(file).map_err(|e| format!("cannot read {file}: {e}"))?;
    let began = std::time::Instant::now();
    let read = Shader::read_with(&bytes, o.turns);
    let took = began.elapsed().as_secs_f64() * 1e3;
    let s = match read {
        Ok(s) => s,
        Err(e) if o.json => {
            say!("{{ \"ok\": false, \"problems\": [{{ \"message\": {}, \"function\": {}, \"byte\": {} }}] }}", quote(&e.why), e.function.as_deref().map_or("null".into(), quote), e.at.map_or("null".into(), |a| a.to_string()));
            return Err(String::new());
        }
        Err(e) => return Err(format!("{file} was refused: {e}")),
    };
    if s.kind == Kind::Shape {
        return check_shape(file, bytes.len(), &s, o, took);
    }
    // The scene format reads the parameters, so they mean the same here and there.
    let base = Path::new(file).parent().unwrap_or(Path::new("."));
    let stage = Stage::read_trusting(&scene(&s, file, o, 0.0), base)
        .map_err(|p| p.iter().map(|p| p.message.clone()).collect::<Vec<_>>().join("\n"))?;
    let numbers = row(&stage);
    let mut f = honest::check(&s, &numbers);
    f.notes.extend(heavy(&s));
    if o.json {
        let list = |v: &[String]| {
            v.iter()
                .map(|m| format!("{{ \"message\": {} }}", quote(m)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        say!("{{ \"ok\": {}, \"kind\": \"{:?}\", \"problems\": [{}], \"notes\": [{}], \"nits\": {}, \"returns\": {:.3}, \"noise\": {:.3}, \"turns\": {}, \"operations\": {} }}", f.faults.is_empty(), s.kind, list(&f.faults), list(&f.notes), f.nits.map_or("null".into(), |n| format!("[{:.4e}, {:.4e}]", n[0], n[1])), f.returns, f.noise, f.turns, s.price());
        return if f.faults.is_empty() { Ok(()) } else { Err(String::new()) };
    }
    print!("{file}, {} bytes: {}", bytes.len(), describe(&s));
    say!("cost\n  read and translated in {took:.1} ms\n  at most {} operations for a ray that lands on it{}", s.price(), if f.turns > 0 { format!(", if its loops took all of their {} turns; they took {} at most", s.turns, f.turns) } else { String::new() });
    if let Some([mean, most]) = f.nits {
        say!("brightness\n  {mean:.3e} cd/m² on average, up to {most:.1e}");
    }
    match s.kind {
        Kind::Sky => say!("aiming\n  one ray is off by {:.2} times what it brings; if none were aimed, by {:.1}\n  bright things smaller than about {:.1}° have to be pointed out by `aim`: nobody else can find them", f.noise.sqrt(), f.plain.sqrt(), f.finest.unwrap_or(0.0)),
        Kind::Material if s.stage(door::Stage::Eval).is_none() => say!("tried {} times", f.evals),
        Kind::Material => say!("light, tried from {} heights at {} places, {} times\n  gives back {:.2} of what it gets, at most\n  one sample is off by {:.2} times what it brings{}", 4, honest::PLACES, f.evals, f.returns, f.noise.sqrt(), if s.stage(door::Stage::Sample).is_some() { format!("; without its `sample` it would be {:.1}", f.plain.sqrt()) } else { String::new() }),
        Kind::Shape => {}
        Kind::Lens => say!("rays, {} tried at f/2.8 on a full frame\n  {:.0}% get through\n  one is off by {:.2} times what it brings, before anything is seen\n  {}", f.evals, 100.0 * f.returns, f.noise.sqrt(), if f.runs_back == Some(true) { "light can be followed into it from lamps, by way of mirrors and glass" } else { "light is only followed from the camera" }),
        Kind::Pattern => say!("tried at {} places", f.evals),
    }
    for n in &f.notes {
        say!("note: {n}");
    }
    if f.faults.is_empty() {
        say!("no problems");
        return Ok(());
    }
    Err(format!(
        "{}\n{} problem{}: {file} is refused with these parameters",
        f.faults.iter().map(|m| format!("problem: {m}")).collect::<Vec<_>>().join("\n"),
        f.faults.len(),
        if f.faults.len() == 1 { "" } else { "s" }
    ))
}

fn check_shape(file: &str, bytes: usize, s: &Shader, o: &Options, took: f64) -> Result<(), String> {
    let base = Path::new(file).parent().unwrap_or(Path::new("."));
    let began = std::time::Instant::now();
    let stage = Stage::read_trusting(&shown(file, o, None), base).map_err(|p| {
        let all: Vec<&String> = p.iter().map(|p| &p.message).collect();
        if o.json {
            say!(
                "{{ \"ok\": false, \"kind\": \"Shape\", \"problems\": [{}] }}",
                all.iter()
                    .map(|m| format!("{{ \"message\": {} }}", quote(m)))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            return String::new();
        }
        format!(
            "{}\n{} problem{}: {file} is refused with these parameters",
            all.iter().map(|m| format!("problem: {m}")).collect::<Vec<_>>().join("\n"),
            all.len(),
            if all.len() == 1 { "" } else { "s" }
        )
    })?;
    let made = stage.solids[1].as_ref().expect("the ball is the shape");
    let (m, n) = (&made.made, made.mesh.triangles.len());
    let notes: Vec<String> = m.notes.iter().cloned().chain(heavy(s)).collect();
    let size =
        made.mesh.positions.iter().fold([[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]], |b, p| {
            let p = p.to_array();
            [std::array::from_fn(|k| b[0][k].min(p[k])), std::array::from_fn(|k| b[1][k].max(p[k]))]
        });
    if o.json {
        say!("{{ \"ok\": true, \"kind\": \"Shape\", \"problems\": [], \"notes\": [{}], \"from\": {:?}, \"to\": {:?}, \"detail\": {:e}, \"triangles\": {n}, \"slope\": {:.3}, \"operations\": {} }}", notes.iter().map(|n| format!("{{ \"message\": {} }}", quote(n))).collect::<Vec<_>>().join(", "), size[0], size[1], m.detail, m.slope, m.operations);
        return Ok(());
    }
    print!("{file}, {bytes} bytes: {}", describe(s));
    say!("cost\n  read and translated in {took:.1} ms\n  {n} triangles in {:.2} s, once: {} places looked at, {:.1e} operations", began.elapsed().as_secs_f64(), m.asks, m.operations as f64);
    let mm = |k: usize| (size[1][k] - size[0][k]) * 1e3;
    say!(
        "size\n  {:.2} x {:.2} x {:.2} mm; cells of {:.3} mm, finer detail is lost",
        mm(0),
        mm(1),
        mm(2),
        m.detail * 1e3
    );
    for n in &notes {
        say!("note: {n}");
    }
    say!("no problems");
    Ok(())
}

fn preview(file: &str, to: &str, o: &Options) -> Result<(), String> {
    let base = Path::new(file).parent().unwrap_or(Path::new("."));
    let s = std::fs::read(file).map_err(|e| format!("cannot read {file}: {e}")).and_then(|b| {
        Shader::read_with(&b, o.turns).map_err(|e| format!("{file} was refused: {e}"))
    })?;
    if s.kind == Kind::Shape {
        let (stage, _) = shape(
            file,
            base,
            &Options { samples: o.samples.or(Some(48)), with: o.with.clone(), files: vec![], ..*o },
        )?;
        return shoot(&stage, to);
    }
    let read = |o: &Options, stops: f64| {
        Stage::read(&scene(&s, file, o, stops), base)
            .map_err(|p| p.iter().map(|p| p.message.clone()).collect::<Vec<_>>().join("\n"))
    };
    // What gives off light sets the exposure.
    let stage = read(o, 0.0)?;
    let found = honest::check(&s, &row(&stage));
    let nits = found.nits.map_or(0.0, |n| n[0]);
    // One look at a slow shader costs as much as many at a quick one.
    let slow = (found.operations / found.evals.max(1)) as f64;
    let afford = (3e10 / (slow * 1e5 * 3.0)).max(8.0) as u32;
    let o = &Options {
        samples: o.samples.or(Some(afford.min(48))),
        with: o.with.clone(),
        files: vec![],
        ..*o
    };
    let stops = if s.kind == Kind::Sky {
        (2500.0 / nits.max(1e-6)).log2()
    } else if nits > 3000.0 {
        (3000.0 / nits).log2()
    } else {
        0.0
    };
    shoot(&read(o, stops)?, to)
}
fn shoot(stage: &Stage, to: &str) -> Result<(), String> {
    let shot = trace::render(&stage.world(0), &stage.camera(0), &stage.settings(0));
    let t = shot.stats;
    let clean =
        output::finish(stage, &[&output::Shot { frame: shot.frame, guides: shot.guides }], 0, 0);
    look::image::write_png(
        &stage.grade().develop(&clean),
        look::image::Depth::Eight,
        Path::new(to),
    )
    .map_err(|e| format!("cannot save {to}: {e}"))?;
    say!("{to}: {} x {}, {:.1} s", stage.scene.film.width, stage.scene.film.height, t.seconds);
    for m in stage.lost(|r| r.lost()) {
        say!("warning: {m}");
    }
    Ok(())
}

fn functions() {
    say!("From `render`. Whole numbers are i32, others f32.");
    for h in door::HOSTS {
        say!("  {:<44} {}", format!("{}{}", h.name, shader::spell(h.params, h.result)), h.help);
    }
    say!("Also from `render`, and written out where they are called:");
    for (name, help) in shader::MATHS_HELP {
        let m = shader::maths();
        let f = &m.functions[m
            .exports
            .iter()
            .find(|e| e.0 == *name)
            .expect("every listed function is there")
            .1 as usize
            - m.imports.len()];
        say!(
            "  {:<44} {help}",
            format!("{name}{}", shader::spell(&f.ty.params, f.ty.results.first().copied()))
        );
    }
    say!("Limits\n  a file of {} KB, {} functions, {} instructions, {} KB of constants\n  {} steps in a stage once calls are written out\n  {} parameters, {} numbers kept", limit::BYTES / 1024, limit::FUNCTIONS, limit::OPS, limit::DATA * 4 / 1024, lower::STEPS, params::MOST, door::KEPT);
    say!("It writes only these instructions: {}", encode::used().join(" "));
}

fn build(from: &str, to: &str, o: &Options) -> Result<(), String> {
    let out = std::process::Command::new("rustc")
        .args([
            "--edition",
            "2021",
            "--target",
            "wasm32-unknown-unknown",
            "--crate-type",
            "cdylib",
            "--crate-name",
            "shader",
            "-Copt-level=3",
            "-Cpanic=abort",
            "-Cstrip=symbols",
            "-Clto=fat",
            "-Ccodegen-units=1",
            "-Clink-arg=-zstack-size=0",
            "-Ctarget-feature=-simd128",
            from,
            "-o",
            to,
        ])
        .output()
        .map_err(|e| format!("cannot run rustc: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{}\nif the target is missing: rustup target add wasm32-unknown-unknown",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    check(to, o)
}

fn run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        say!("{HELP}");
        return Ok(());
    }
    let command = args.first().map_or("help", String::as_str);
    let o = options(args.get(1..).unwrap_or(&[]))?;
    match (command, &o.files[..]) {
        ("help", _) => say!("{HELP}"),
        ("functions", []) => functions(),
        ("check", [f]) => check(f, &o)?,
        ("preview", [f, to]) => preview(f, to, &o)?,
        ("build", [from, to]) => build(from, to, &o)?,
        ("check", _) => return Err("shader check takes one file".into()),
        ("preview", _) => {
            return Err("shader preview takes a file and where the picture goes".into())
        }
        ("build", _) => return Err("shader build takes a Rust file and where the Wasm goes".into()),
        _ => return Err(format!("there is no command {command:?}; see shader help")),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("{e}");
            }
            ExitCode::FAILURE
        }
    }
}
