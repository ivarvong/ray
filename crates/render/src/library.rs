//! Materials by name. Every one is a file of the same form, `MaterialFile`, and
//! ours are only the last place that is looked in. After this, a scene holds no
//! names: metals have their n and k, glasses their index, plastics are glossy.

use crate::data::{hint, Data, Problems};
use crate::json::{Json, Node};
use crate::limits::Limits;
use crate::scene::{
    Dispersion, Glossy, Image, Material, MaterialFile, Metal, Paint, Rough, Source, Use,
};
use look::optics::{Index, Table};
use spectra::host::Files;
use std::collections::BTreeMap;
use std::sync::Arc;

macro_rules! ours { ($($name:literal)*) => { &[$(($name, include_str!(concat!("../materials/", $name, ".material.json")))),*] } }
/// The starter library: every file in `materials/`.
pub const OURS: &[(&str, &str)] = ours! {
    "aluminium" "chromium" "copper" "crown" "crystal" "diamond" "flint" "gold" "iron" "nickel" "pa12" "petg" "pla" "silica" "silver" "snow" "titanium"
};

/// How many files one material may be made from, each naming the next.
const DEEPEST: usize = 8;
pub const ENDING: &str = ".material.json";

/// A material that a scene uses by name.
#[derive(Clone, Debug)]
pub struct Found {
    /// Nothing in it is a name any more, and its pictures are named from the scene.
    pub material: Material,
    /// As the file has it, but for the pictures.
    raw: Material,
    pub source: Source,
    /// `None` for one of ours.
    pub file: Option<String>,
}

/// Where a mistake is, as a path from the material, and what it is.
pub type Wrong = (String, String);

pub struct Library<'a> {
    files: &'a dyn Files,
    limits: &'a Limits,
    /// Folders to look in after the scene's, each ending in `/`.
    folders: &'a [String],
    /// What is wrong with a material, given its file as text.
    check: &'a dyn Fn(&Node, &Material) -> Problems,
    found: BTreeMap<String, Result<Option<Found>, String>>,
    /// Names being looked up, to notice one that comes back to itself.
    open: Vec<String>,
}

impl<'a> Library<'a> {
    pub fn new(
        files: &'a dyn Files,
        folders: &'a [String],
        limits: &'a Limits,
        check: &'a dyn Fn(&Node, &Material) -> Problems,
    ) -> Library<'a> {
        Library { files, limits, folders, check, found: BTreeMap::new(), open: Vec::new() }
    }

    /// Everything that was asked for and found.
    pub fn used(self) -> BTreeMap<String, Found> {
        self.found.into_iter().filter_map(|(k, f)| Some((k, f.ok()??))).collect()
    }

    /// `None` if there is no such material anywhere.
    pub fn find(&mut self, name: &str) -> Result<Option<Found>, String> {
        if let Some(seen) = self.found.get(name) {
            return seen.clone();
        }
        if self.open.iter().any(|n| n == name) {
            return Err(format!(
                "{name:?} is made from itself, by way of {}",
                self.open.join(", ")
            ));
        }
        if self.open.len() >= DEEPEST {
            return Err(format!("{name:?} is made from others more than {DEEPEST} deep"));
        }
        self.open.push(name.into());
        let found = self.look(name);
        self.open.pop();
        self.found.insert(name.into(), found.clone());
        found
    }

    fn look(&mut self, name: &str) -> Result<Option<Found>, String> {
        let places = if name.ends_with(".json") {
            vec![name.to_string()]
        } else {
            let beside = [String::new(), "materials/".into()];
            beside.iter().chain(self.folders).map(|f| format!("{f}{name}{ENDING}")).collect()
        };
        for place in places {
            match self.files.read(&place) {
                Ok(bytes) => {
                    let text =
                        String::from_utf8(bytes).map_err(|_| format!("{place} is not text"))?;
                    return self
                        .open_file(&text, &place)
                        .map(|f| Some(Found { file: Some(place), ..f }));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("cannot read {e}")),
            }
        }
        OURS.iter().find(|o| o.0 == name).map(|(_, text)| self.open_file(text, name)).transpose()
    }

    fn open_file(&mut self, text: &str, place: &str) -> Result<Found, String> {
        let say = |p: Problems| {
            p.iter().map(|p| format!("in {place}, {p}")).collect::<Vec<_>>().join("; ")
        };
        let root = crate::scene::tree_within(text, self.limits).map_err(say)?;
        let mut problems = Problems::new();
        let read = MaterialFile::read(&root, "", &mut problems).filter(|_| problems.is_empty());
        let Some(MaterialFile { source, material: mut raw }) = read else {
            return Err(say(problems));
        };
        if source.from.trim().is_empty() {
            return Err(format!("in {place}, source.from: say where its numbers are from, if only \"judged by eye from a photo\""));
        }
        rebase(&mut raw, place.rfind('/').map_or("", |i| &place[..=i]));
        let material =
            self.resolve(&raw).map_err(|(path, m)| format!("in {place}, material{path}: {m}"))?;
        let problems = (self.check)(&root, &material);
        if !problems.is_empty() {
            return Err(say(problems));
        }
        Ok(Found { material, raw, source, file: None })
    }

    fn need(&mut self, name: &str, what: &str, at: &str) -> Result<Found, Wrong> {
        let wrong = |m: String| (at.to_string(), m);
        self.find(name).map_err(wrong)?.ok_or_else(|| {
            let fits = |m: &str| match what { "metal" => m.contains("\"metal\""), "glass" => m.contains("\"glass\""), "plastic" => m.contains("\"glossy\""), _ => true };
            let names: Vec<&str> = OURS.iter().filter(|o| fits(o.1)).map(|o| o.0).collect();
            wrong(format!("there is no {what} {name:?}; {} Or add {name}{ENDING} beside the scene or in materials/", hint(name, &names)))
        })
    }

    /// The same material with every name replaced by what it stands for.
    pub fn resolve(&mut self, m: &Material) -> Result<Material, Wrong> {
        Ok(match m {
            Material::Glass(g) => {
                let mut g = g.clone();
                match (&g.kind, &g.index) {
                    (Some(_), Some(_)) => {
                        return Err((
                            ".glass.index".into(),
                            "a glass has a kind or an index, not both".into(),
                        ))
                    }
                    (None, Some(_)) => {}
                    (kind, None) => {
                        let name = kind.clone().unwrap_or("crown".into());
                        let Material::Glass(of) =
                            self.need(&name, "glass", ".glass.kind")?.material
                        else {
                            return Err((".glass.kind".into(), format!("{name:?} is not a glass")));
                        };
                        (g.kind, g.index) = (None, of.index);
                        if g.absorption.is_none() {
                            g.absorption = of.absorption;
                        }
                    }
                }
                Material::Glass(g)
            }
            Material::Metal(m) => Material::Metal(self.metal(m, ".metal")?),
            Material::Lacquered(x) => Material::Lacquered(crate::scene::Lacquered {
                metal: self.metal(&x.metal, ".lacquered.metal")?,
                ..x.clone()
            }),
            Material::Plastic(p) => {
                let Material::Glossy(of) = self.need(&p.kind, "plastic", ".plastic.kind")?.material
                else {
                    return Err((
                        ".plastic.kind".into(),
                        format!("{:?} is not a glossy material", p.kind),
                    ));
                };
                Material::Glossy(Glossy { color: p.color.clone().unwrap_or(of.color), ..of })
            }
            Material::Use(Use { name, with }) => {
                let found = self.need(name, "material", ".use")?;
                let Json::Object(with) = with else { return Ok(found.material) };
                if with.is_empty() {
                    return Ok(found.material);
                }
                let at = |field: &str, m: String| Err((format!(".use.with{field}"), m));
                let mut full: Node = found.raw.write().into();
                let Json::Object(form) = &mut full.value else {
                    return at("", format!("{name:?} has no fields to change"));
                };
                let [(form, Node { value: Json::Object(fields), .. })] = form.as_mut_slice() else {
                    return at("", format!("{name:?} has no fields to change"));
                };
                let form = form.clone();
                for (k, v) in with {
                    match fields.iter_mut().find(|f| f.0 == *k) {
                        Some(f) => f.1 = v.clone(),
                        None => fields.push((k.clone(), v.clone())),
                    }
                }
                let mut problems = Problems::new();
                let changed =
                    Material::read(&full, "", &mut problems).filter(|_| problems.is_empty());
                let Some(changed) = changed else {
                    let first = &problems[0];
                    return at(
                        first.path.strip_prefix(&format!(".{form}")).unwrap_or(""),
                        format!("{name:?} is {form}: {}", first.message),
                    );
                };
                if matches!(changed, Material::Use(_)) {
                    return at("", format!("{name:?} is itself another by name; change that one"));
                }
                self.resolve(&changed).map_err(|(_, m)| (".use.with".into(), m))?
            }
            Material::Matte(_)
            | Material::Glossy(_)
            | Material::Snow(_)
            | Material::Fog(_)
            | Material::Flake(_)
            | Material::Light(_)
            | Material::Shader(_) => m.clone(),
        })
    }

    fn metal(&mut self, m: &Metal, at: &str) -> Result<Metal, Wrong> {
        match (&m.kind, &m.n, &m.k) {
            (None, Some(_), Some(_)) => Ok(m.clone()),
            (Some(name), None, None) => {
                let at = format!("{at}.kind");
                let Material::Metal(of) = self.need(name, "metal", &at)?.material else {
                    return Err((at, format!("{name:?} is not a metal")));
                };
                Ok(Metal { kind: None, n: of.n, k: of.k, roughness: m.roughness.clone() })
            }
            (None, None, None) => Err((
                at.into(),
                "a metal needs a kind, such as \"gold\", or measured n and k".into(),
            )),
            (Some(_), _, _) => {
                Err((at.into(), "a metal has a kind or its own n and k, not both".into()))
            }
            _ => Err((at.into(), "n and k go together; one of them is missing".into())),
        }
    }
}

fn paint(m: &mut Material) -> Option<&mut Paint> {
    match m {
        Material::Matte(m) => Some(&mut m.color),
        Material::Glossy(m) => Some(&mut m.color),
        Material::Plastic(m) => m.color.as_mut(),
        _ => None,
    }
}
/// The pictures a material names.
pub fn pictures(m: &mut Material) -> Vec<&mut Image> {
    paint(m)
        .into_iter()
        .filter_map(|p| if let Paint::Image(i) = p { Some(i) } else { None })
        .collect()
}

/// Names the pictures and shaders of a file in `folder` as the scene would.
fn rebase(m: &mut Material, folder: &str) {
    let full = |name: &mut String| {
        if !name.starts_with('/') {
            *name = format!("{folder}{name}")
        }
    };
    for i in pictures(m) {
        full(&mut i.image)
    }
    if let Material::Shader(x) = m {
        full(&mut x.file)
    }
    if let Some(Paint::Pattern(x)) = paint(m) {
        full(&mut x.shader.file)
    }
    if let Material::Metal(Metal { roughness: Rough::Pattern(x), .. })
    | Material::Glossy(Glossy { roughness: Rough::Pattern(x), .. }) = m
    {
        full(&mut x.shader.file)
    }
    if let Material::Use(Use { with: Json::Object(with), .. }) = m {
        for (_, v) in with {
            if let Json::Object(o) = &mut v.value {
                for (k, v) in o {
                    match &mut v.value {
                        Json::Text(name) if k == "image" => full(name),
                        Json::Object(x) if k == "shader" => {
                            for (k, v) in x {
                                if let (true, Json::Text(name)) = (k == "file", &mut v.value) {
                                    full(name)
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

/// The names there are, by what they can be the kind of.
pub fn manual() -> String {
    let of = |form: &str| {
        OURS.iter()
            .filter(|o| o.1.contains(form))
            .map(|o| format!("{:?}", o.0))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!("Library\n Materials to use by name, besides your own.\n  metal: {}\n  glass: {}\n  plastic: {}\n", of("\"metal\""), of("\"glass\""), of("\"glossy\""))
}

impl Dispersion {
    /// Its numbers as `look` has them, or what is wrong with them.
    pub fn index(&self) -> Result<Index, String> {
        Ok(match self {
            Dispersion::Flat(v) => Index::Constant(*v),
            Dispersion::Points(p) => {
                if p.is_empty() || p.windows(2).any(|w| w[1][0] <= w[0][0]) {
                    return Err("points need at least one entry and rising wavelengths".into());
                }
                Index::Table(Arc::new(Table::new(p.iter().map(|p| (p[0], p[1])))))
            }
            Dispersion::Sellmeier(s) => {
                if s.b.len() != s.c.len() || !(1..=3).contains(&s.b.len()) {
                    return Err(format!("needs one to three b and as many c, found {} and {}; tabulate a longer formula as points", s.b.len(), s.c.len()));
                }
                let three = |v: &[f64]| std::array::from_fn(|i| v.get(i).copied().unwrap_or(0.0));
                Index::Sellmeier { b: three(&s.b), c: three(&s.c) }
            }
            Dispersion::Abbe(a) => {
                if !(a.vd > 0.0) {
                    return Err(format!("an Abbe number is more than 0, found {}", a.vd));
                }
                Index::Abbe { nd: a.nd, vd: a.vd }
            }
        })
    }
}
