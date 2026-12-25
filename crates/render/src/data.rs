//! One definition per scene type gives its struct, reader, writer and manual
//! entry. Reading collects every problem instead of stopping at the first.

use crate::json::{Json, Node, Spot};
use crate::limits::{short, MESSAGE, MISTAKES};
use spectra::Vec3;
use std::collections::BTreeMap;

/// Something wrong in a scene, where it is, and what would fix it.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub path: String,
    pub spot: Spot,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let path = if self.path.is_empty() { "scene" } else { self.path.trim_start_matches('.') };
        if self.spot.line > 0 {
            write!(f, "line {}, column {}: ", self.spot.line, self.spot.column)?;
        }
        write!(f, "{path}: {}", self.message)
    }
}

pub type Problems = Vec<Problem>;

/// Name of a type to its entry: a line on what it is, then its fields.
pub type Manual = BTreeMap<&'static str, String>;

pub trait Data: Sized {
    /// `None` means at least one problem was added.
    fn read(n: &Node, path: &str, problems: &mut Problems) -> Option<Self>;
    fn write(&self) -> Json;
    /// How the manual names this type; also adds its entry, if it has one.
    fn describe(manual: &mut Manual) -> String;
}

pub fn problem(n: &Node, path: &str, message: impl Into<String>) -> Problem {
    Problem { path: short(path, 200), spot: n.spot, message: short(&message.into(), MESSAGE) }
}

fn wrong<T>(n: &Node, path: &str, want: &str, problems: &mut Problems) -> Option<T> {
    problems.push(problem(n, path, format!("expected {want}, found {}", n.value.kind())));
    None
}

impl Data for f64 {
    fn read(n: &Node, path: &str, p: &mut Problems) -> Option<f64> {
        match n.value {
            Json::Number(v) => Some(v),
            _ => wrong(n, path, "a number", p),
        }
    }
    fn write(&self) -> Json {
        Json::Number(*self)
    }
    fn describe(_: &mut Manual) -> String {
        "number".into()
    }
}
impl Data for bool {
    fn read(n: &Node, path: &str, p: &mut Problems) -> Option<bool> {
        match n.value {
            Json::Bool(v) => Some(v),
            _ => wrong(n, path, "true or false", p),
        }
    }
    fn write(&self) -> Json {
        Json::Bool(*self)
    }
    fn describe(_: &mut Manual) -> String {
        "true|false".into()
    }
}
impl Data for u32 {
    fn read(n: &Node, path: &str, p: &mut Problems) -> Option<u32> {
        match n.value {
            Json::Number(v) if v.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(&v) => {
                Some(v as u32)
            }
            Json::Number(v) => {
                p.push(problem(n, path, format!("expected a whole number from 0, found {v}")));
                None
            }
            _ => wrong(n, path, "a whole number from 0", p),
        }
    }
    fn write(&self) -> Json {
        Json::Number(*self as f64)
    }
    fn describe(_: &mut Manual) -> String {
        "whole number".into()
    }
}
impl Data for String {
    fn read(n: &Node, path: &str, p: &mut Problems) -> Option<String> {
        match &n.value {
            Json::Text(v) => Some(v.clone()),
            _ => wrong(n, path, "text in double quotes", p),
        }
    }
    fn write(&self) -> Json {
        Json::Text(self.clone())
    }
    fn describe(_: &mut Manual) -> String {
        "\"text\"".into()
    }
}
impl Data for Vec3 {
    fn read(n: &Node, path: &str, p: &mut Problems) -> Option<Vec3> {
        <[f64; 3]>::read(n, path, p).map(Vec3::from)
    }
    fn write(&self) -> Json {
        self.to_array().write()
    }
    fn describe(_: &mut Manual) -> String {
        "[x, y, z]".into()
    }
}
impl<T: Data, const N: usize> Data for [T; N] {
    fn read(n: &Node, path: &str, p: &mut Problems) -> Option<[T; N]> {
        let Json::List(l) = &n.value else { return wrong(n, path, &format!("a list of {N}"), p) };
        if l.len() != N {
            p.push(problem(n, path, format!("expected {N} entries, found {}", l.len())));
            return None;
        }
        list(l, path, p)?.try_into().ok()
    }
    fn write(&self) -> Json {
        Json::List(self.iter().map(|v| v.write().into()).collect())
    }
    fn describe(m: &mut Manual) -> String {
        format!("[{}]", vec![T::describe(m); N].join(", "))
    }
}
impl<T: Data> Data for Vec<T> {
    fn read(n: &Node, path: &str, p: &mut Problems) -> Option<Vec<T>> {
        match &n.value {
            Json::List(l) => list(l, path, p),
            _ => wrong(n, path, "a list", p),
        }
    }
    fn write(&self) -> Json {
        Json::List(self.iter().map(|v| v.write().into()).collect())
    }
    fn describe(m: &mut Manual) -> String {
        format!("[{}, ...]", T::describe(m))
    }
}
impl<T: Data> Data for Option<T> {
    fn read(n: &Node, path: &str, p: &mut Problems) -> Option<Option<T>> {
        match n.value {
            Json::Null => Some(None),
            _ => T::read(n, path, p).map(Some),
        }
    }
    fn write(&self) -> Json {
        self.as_ref().map_or(Json::Null, T::write)
    }
    fn describe(m: &mut Manual) -> String {
        T::describe(m)
    }
}
impl<T: Data> Data for BTreeMap<String, T> {
    fn read(n: &Node, path: &str, p: &mut Problems) -> Option<Self> {
        let Json::Object(o) = &n.value else { return wrong(n, path, "an object of names", p) };
        let mut all = Some(BTreeMap::new());
        for (k, v) in o {
            if p.len() >= MISTAKES {
                return None;
            }
            match T::read(v, &format!("{path}.{}", short(k, 60)), p) {
                Some(v) => {
                    if let Some(all) = &mut all {
                        all.insert(k.clone(), v);
                    }
                }
                None => all = None,
            }
        }
        all
    }
    fn write(&self) -> Json {
        Json::Object(self.iter().map(|(k, v)| (k.clone(), v.write().into())).collect())
    }
    fn describe(m: &mut Manual) -> String {
        format!("{{ \"name\": {}, ... }}", T::describe(m))
    }
}

fn list<T: Data>(l: &[Node], path: &str, p: &mut Problems) -> Option<Vec<T>> {
    let mut all = Some(Vec::with_capacity(l.len()));
    for (i, n) in l.iter().enumerate() {
        if p.len() >= MISTAKES {
            return None;
        }
        match T::read(n, &format!("{path}[{i}]"), p) {
            Some(v) => {
                if let Some(all) = &mut all {
                    all.push(v);
                }
            }
            None => all = None,
        }
    }
    all
}

/// Reads a named field, or its default when it is absent.
pub fn field<T: Data>(
    n: &Node,
    path: &str,
    name: &str,
    default: Option<T>,
    p: &mut Problems,
) -> Option<T> {
    let Json::Object(o) = &n.value else { return None };
    match (o.iter().find(|f| f.0 == name), default) {
        (Some((_, v)), _) => T::read(v, &format!("{path}.{name}"), p),
        (None, Some(d)) => Some(d),
        (None, None) => {
            p.push(problem(
                n,
                path,
                format!("{name:?} is missing; add it as {}", T::describe(&mut Manual::new())),
            ));
            None
        }
    }
}

/// Checks for an object whose fields are all known.
pub fn known(n: &Node, path: &str, names: &[&str], p: &mut Problems) -> Option<()> {
    let Json::Object(o) = &n.value else {
        return wrong(n, path, &format!("an object with {}", names.join(", ")), p);
    };
    for (k, v) in o.iter().filter(|(k, _)| !names.contains(&k.as_str())) {
        if p.len() >= MISTAKES {
            return None;
        }
        p.push(unknown(v, path, "field", k, names));
    }
    Some(())
}

pub fn unknown(n: &Node, path: &str, what: &str, name: &str, names: &[&str]) -> Problem {
    problem(n, path, format!("there is no {what} {:?}; {}", short(name, 60), hint(name, names)))
}

/// What someone who wrote `name` may have wanted.
pub fn hint(name: &str, names: &[&str]) -> String {
    // A guess needs no long names, and no more than a glance at many.
    let near = names
        .iter()
        .take(200)
        .filter(|k| k.len() <= 64 && name.len() <= 64)
        .map(|k| (distance(name, k), k))
        .min()
        .filter(|(d, k)| *d <= 1 + k.len() / 3);
    match near {
        Some((_, k)) => format!("did you mean {k:?}?"),
        None if names.is_empty() => "there are none to choose from yet".into(),
        None => format!(
            "choose from {}{}",
            names.iter().take(20).map(|n| short(n, 60)).collect::<Vec<_>>().join(", "),
            if names.len() > 20 {
                format!(" and {} more", names.len() - 20)
            } else {
                String::new()
            }
        ),
    }
}

/// Edits between two words.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let cost = diagonal + usize::from(x != *y);
            diagonal = row[j + 1];
            row[j + 1] = cost.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

/// A struct written as an object. Fields with a default may be left out, and
/// are left out again when written.
#[macro_export]
macro_rules! record {
    ($(#[doc = $doc:literal])* $name:ident { $($(#[doc = $fdoc:literal])* $f:ident: $t:ty $(= $def:expr)?),* $(,)? }) => {
        $(#[doc = $doc])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name { $($(#[doc = $fdoc])* pub $f: $t),* }
        impl $crate::data::Data for $name {
            fn read(n: &$crate::json::Node, path: &str, p: &mut $crate::data::Problems) -> Option<Self> {
                $crate::data::known(n, path, &[$(stringify!($f)),*], p)?;
                $(let $f = $crate::data::field::<$t>(n, path, stringify!($f), $crate::default_of!($($def)?), p);)*
                Some($name { $($f: $f?),* })
            }
            fn write(&self) -> $crate::json::Json {
                let mut out: Vec<(String, $crate::json::Node)> = Vec::new();
                $(
                    let default: Option<$t> = $crate::default_of!($($def)?);
                    if default.as_ref() != Some(&self.$f) { out.push((stringify!($f).into(), $crate::data::Data::write(&self.$f).into())); }
                )*
                $crate::json::Json::Object(out)
            }
            fn describe(m: &mut $crate::data::Manual) -> String {
                if !m.contains_key(stringify!($name)) {
                    m.insert(stringify!($name), String::new());
                    let mut s = String::from(concat!($($doc, "\n"),*));
                    $(
                        let default: Option<$t> = $crate::default_of!($($def)?);
                        let default = default.map_or("required".into(), |d| format!("default {}", $crate::data::Data::write(&d).pretty().trim_end()));
                        s += &format!("  {}: {}  ({default}){}\n", stringify!($f), <$t as $crate::data::Data>::describe(m), [$($fdoc),*].iter().map(|d: &&str| d.to_string()).collect::<String>());
                    )*
                    m.insert(stringify!($name), s);
                }
                stringify!($name).into()
            }
        }
    };
}

#[macro_export]
macro_rules! default_of {
    () => {
        None
    };
    ($e:expr) => {
        Some($e)
    };
}

/// One of several forms, written as an object with one field that names it.
#[macro_export]
macro_rules! choice {
    ($(#[doc = $doc:literal])* $name:ident { $($(#[doc = $vdoc:literal])* $key:literal => $v:ident($t:ty)),* $(,)? }) => {
        $(#[doc = $doc])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $name { $($(#[doc = $vdoc])* $v($t)),* }
        impl $crate::data::Data for $name {
            fn read(n: &$crate::json::Node, path: &str, p: &mut $crate::data::Problems) -> Option<Self> {
                const NAMES: &[&str] = &[$($key),*];
                let example = || format!("expected an object that names one form, such as {{ {:?}: ... }}; the forms are {}", NAMES[0], NAMES.join(", "));
                let $crate::json::Json::Object(o) = &n.value else { p.push($crate::data::problem(n, path, example())); return None };
                let [(key, v)] = o.as_slice() else { p.push($crate::data::problem(n, path, example())); return None };
                let path = format!("{path}.{key}");
                match key.as_str() {
                    $($key => <$t as $crate::data::Data>::read(v, &path, p).map($name::$v),)*
                    _ => { p.push($crate::data::unknown(v, path.rsplit_once('.').map_or("", |s| s.0), "form", key, NAMES)); None }
                }
            }
            fn write(&self) -> $crate::json::Json {
                match self { $($name::$v(x) => $crate::json::Json::Object(vec![($key.into(), $crate::data::Data::write(x).into())])),* }
            }
            fn describe(m: &mut $crate::data::Manual) -> String {
                if !m.contains_key(stringify!($name)) {
                    m.insert(stringify!($name), String::new());
                    let mut s = String::from(concat!($($doc, "\n"),*));
                    $(s += &format!("  {{ {:?}: {} }}{}\n", $key, <$t as $crate::data::Data>::describe(m), [$($vdoc),*].iter().map(|d: &&str| d.to_string()).collect::<String>());)*
                    m.insert(stringify!($name), s);
                }
                stringify!($name).into()
            }
        }
    };
}

/// A choice between plain words.
#[macro_export]
macro_rules! words {
    ($(#[doc = $doc:literal])* $name:ident { $($(#[doc = $vdoc:literal])* $key:literal => $v:ident),* $(,)? }) => {
        $(#[doc = $doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($(#[doc = $vdoc])* $v),* }
        impl $name { /// As a scene writes it.
            pub fn word(self) -> &'static str { match self { $($name::$v => $key),* } } }
        impl $crate::data::Data for $name {
            fn read(n: &$crate::json::Node, path: &str, p: &mut $crate::data::Problems) -> Option<Self> {
                match String::read(n, path, p)?.as_str() {
                    $($key => Some($name::$v),)*
                    other => { p.push($crate::data::unknown(n, path, "choice", other, &[$($key),*])); None }
                }
            }
            fn write(&self) -> $crate::json::Json { $crate::json::Json::Text(self.word().into()) }
            fn describe(m: &mut $crate::data::Manual) -> String {
                let mut s = String::from(concat!($($doc, "\n"),*));
                $(s += &format!("  {:?}{}\n", $key, [$($vdoc),*].iter().map(|d: &&str| d.to_string()).collect::<String>());)*
                m.insert(stringify!($name), s);
                stringify!($name).into()
            }
        }
    };
}
