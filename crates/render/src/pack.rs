//! A scene with every file it reads and every material it names, as one folder
//! that renders the same anywhere, whatever is in the library there.

use crate::library::{ENDING, OURS};
use crate::stage::Stage;
use spectra::host::Files;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

/// Remembers what was read.
struct Noted<'a> {
    from: &'a Path,
    read: Mutex<BTreeMap<String, Vec<u8>>>,
}
impl Files for Noted<'_> {
    fn read(&self, name: &str) -> std::io::Result<Vec<u8>> {
        let bytes = self.from.read(name)?;
        self.read.lock().unwrap_or_else(|e| e.into_inner()).insert(name.into(), bytes.clone());
        Ok(bytes)
    }
}

/// Every file to write, by its place in the folder; the scene's is the first.
/// `file` is the scene's name, `base` its folder.
pub fn pack(
    text: &str,
    file: &str,
    base: &Path,
    folders: &[String],
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let noted = Noted { from: base, read: Mutex::default() };
    let tell = |p: Vec<crate::data::Problem>| {
        p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n")
    };
    let stage =
        Stage::read_from(text, &noted, folders, &crate::limits::Limits::OPEN).map_err(tell)?;
    let mut out: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();
    let mut add = |name: String, bytes: Vec<u8>| match out.insert(tidy(Path::new(&name)), bytes) {
        // Two folders of one user can both hold an oak.png.
        Some(old) if old != out[&tidy(Path::new(&name))] => {
            Err(format!("two different files would both be {name}; rename one"))
        }
        _ => Ok(()),
    };
    for (name, bytes) in noted.read.into_inner().unwrap_or_else(|e| e.into_inner()) {
        let place = match folders.iter().find_map(|f| name.strip_prefix(f.as_str())) {
            Some(rest) if tidy(Path::new(rest)).starts_with("..") => return Err(format!("{name} is outside the folder of the material that uses it; keep them together")),
            Some(rest) => format!("materials/{rest}"),
            None if Path::new(&name).is_absolute() => return Err(format!("{name} is named by its whole path, which other machines do not have; name it from the scene")),
            None => name,
        };
        add(place, bytes)?;
    }
    for name in stage.used.iter().filter(|u| u.1.file.is_none()).map(|u| u.0) {
        let (_, ours) = OURS.iter().find(|o| o.0 == name).ok_or(format!("lost {name}"))?;
        add(format!("materials/{name}{ENDING}"), ours.as_bytes().to_vec())?;
    }
    // What lies above the scene needs that much room above it.
    let up = out
        .keys()
        .map(|p| p.components().take_while(|c| *c == Component::ParentDir).count())
        .max()
        .unwrap_or(0);
    let full = base.canonicalize().map_err(|e| format!("{}: {e}", base.display()))?;
    let above: Vec<_> = full.components().collect();
    let home: PathBuf = above[above.len().saturating_sub(up)..]
        .iter()
        .filter(|c| matches!(c, Component::Normal(_)))
        .collect();
    if home.components().count() < up {
        return Err("the scene names files above the top folder".into());
    }
    let mut all = vec![(home.join(file), text.as_bytes().to_vec())];
    all.extend(out.into_iter().map(|(p, b)| (tidy(&home.join(p)), b)));
    Ok(all)
}

/// Without `.` and with every `..` that can be taken.
fn tidy(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(out.components().next_back(), Some(Component::Normal(_))) =>
            {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}
