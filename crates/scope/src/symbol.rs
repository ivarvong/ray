//! Names for code addresses. Reading debug information is left to the tool that
//! comes with the system's compiler: `llvm-symbolizer` or `addr2line` on Linux,
//! `atos` on a Mac. Without one, addresses stay numbers and nothing else is lost.

use crate::sys::Module;
use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};

/// One function at one place. An address has several when some were inlined,
/// innermost first.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Line {
    pub function: String,
    pub file: String,
    pub line: u32,
}

#[derive(Default)]
pub struct Names {
    known: HashMap<u64, Vec<Line>>,
    modules: Vec<Module>,
}

impl Names {
    pub fn new(modules: Vec<Module>) -> Names {
        Names { known: HashMap::new(), modules }
    }
    pub fn modules(&self) -> &[Module] {
        &self.modules
    }
    pub fn module(&self, address: u64) -> Option<usize> {
        self.modules.iter().position(|m| (m.start..m.end).contains(&address))
    }
    pub fn get(&self, address: u64) -> &[Line] {
        self.known.get(&address).map_or(&[], Vec::as_slice)
    }

    /// Looks up addresses not yet known, one run of the tool per file.
    pub fn learn(&mut self, addresses: impl Iterator<Item = u64>) {
        let mut new: Vec<u64> = addresses.filter(|a| !self.known.contains_key(a)).collect();
        new.sort_unstable();
        new.dedup();
        for m in &self.modules {
            let here: Vec<u64> =
                new.iter().copied().filter(|a| (m.start..m.end).contains(a)).collect();
            if here.is_empty() || !m.path.starts_with('/') {
                continue;
            }
            let found = look_up(m, &here);
            for (a, lines) in here.iter().zip(found) {
                self.known.insert(*a, lines);
            }
        }
        for a in new {
            self.known.entry(a).or_default();
        }
    }
}

fn run(program: &str, args: &[String], input: &str) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut to = child.stdin.take()?;
    let input = input.to_string();
    let writer = std::thread::spawn(move || {
        let _ = to.write_all(input.as_bytes());
    });
    let out = child.wait_with_output().ok()?;
    let _ = writer.join();
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Rust names without the hash and with the crate path kept.
fn tidy(name: &str) -> String {
    let name = match name.rfind("::h") {
        Some(i) if name.len() - i == 19 => &name[..i],
        _ => name,
    };
    name.to_string()
}

#[cfg(not(target_os = "macos"))]
fn look_up(m: &Module, addresses: &[u64]) -> Vec<Vec<Line>> {
    let Some(shift) = link_address(m) else { return vec![vec![]; addresses.len()] };
    let ask = |a: &u64| format!("0x{:x}\n", (a - m.start).wrapping_add(shift));
    let input: String = addresses.iter().map(ask).collect();
    let text = ["llvm-symbolizer", "addr2line"].iter().find_map(|tool| {
        let args: Vec<String> = if *tool == "addr2line" {
            vec!["-aifC".into(), "-e".into(), m.path.clone()]
        } else {
            ["--output-style=GNU", "-a", "-i", "-f", "-C", "--no-debuginfod", "-e", &m.path]
                .map(String::from)
                .into()
        };
        run(tool, &args, &input)
    });
    // An address, then pairs of lines: function, then file:line.
    let mut all: Vec<Vec<Line>> = Vec::new();
    let mut name: Option<&str> = None;
    for l in text.as_deref().unwrap_or("").lines() {
        if name.is_none() && l.starts_with("0x") {
            all.push(vec![]);
            continue;
        }
        match name.take() {
            None => name = Some(l),
            Some(f) => {
                if let Some(last) = all.last_mut() {
                    let place = l.split(" (discriminator").next().unwrap_or(l);
                    let (file, line) = place.rsplit_once(':').unwrap_or((place, "0"));
                    if !f.starts_with("??") {
                        last.push(Line {
                            function: tidy(f),
                            file: file.trim_start_matches('?').into(),
                            line: line.parse().unwrap_or(0),
                        });
                    }
                }
            }
        }
    }
    all.resize(addresses.len(), vec![]);
    all
}

/// The address the linker gave the first byte of `m`, from the file's own
/// table of parts that hold code.
#[cfg(not(target_os = "macos"))]
fn link_address(m: &Module) -> Option<u64> {
    use std::io::Read;
    let mut b = vec![0u8; 4096];
    let n = std::fs::File::open(&m.path).ok()?.read(&mut b).ok()?;
    b.truncate(n);
    let int = |at: usize, size: usize| {
        b.get(at..at + size).map(|s| s.iter().rev().fold(0u64, |v, x| v << 8 | *x as u64))
    };
    if b.get(..5)? != b"\x7fELF\x02" {
        return None;
    }
    let (table, size, count) = (int(32, 8)? as usize, int(54, 2)? as usize, int(56, 2)? as usize);
    (0..count).map(|i| table + i * size).find_map(|p| {
        let (offset, address, length) = (int(p + 8, 8)?, int(p + 16, 8)?, int(p + 32, 8)?);
        (int(p, 4)? == 1
            && int(p + 4, 4)? & 1 == 1
            && (offset & !4095..offset + length).contains(&m.offset))
        .then(|| address.wrapping_sub(offset).wrapping_add(m.offset))
    })
}

/// `atos` answers one line per address, or several with a blank line after
/// each address when asked for inlined functions. Not yet run on a Mac.
#[cfg(target_os = "macos")]
fn look_up(m: &Module, addresses: &[u64]) -> Vec<Vec<Line>> {
    let mut args: Vec<String> = ["-i", "-fullPath", "-o", &m.path, "-l"].map(String::from).into();
    args.push(format!("0x{:x}", m.start));
    args.extend(addresses.iter().map(|a| format!("0x{a:x}")));
    let text = run("atos", &args, "").unwrap_or_default();
    eprintln!("ATOS {} {:x} n={} got {} bytes: {:?}", m.path, m.start, addresses.len(), text.len(), &text.chars().take(1500).collect::<String>());
    let o = Command::new("atos").args(&args[..8.min(args.len())]).output();
    eprintln!("ATOS2 {:?} {o:?}", &args[..8.min(args.len())]);
    if let Some(i) = text.find("heavy") { eprintln!("ATOS3 {:?}", &text[i.saturating_sub(100)..(i + 200).min(text.len())]); }
    let mut all: Vec<Vec<Line>> = text
        .split("\n\n")
        .map(|part| {
            part.lines()
                .filter_map(|l| {
                    // name (in module) (file:line)
                    let (name, rest) = l.split_once(" (in ")?;
                    let place = rest.rsplit_once('(').map_or("", |p| p.1.trim_end_matches(')'));
                    let (file, line) = place.rsplit_once(':').unwrap_or(("", "0"));
                    Some(Line {
                        function: tidy(name),
                        file: file.into(),
                        line: line.parse().unwrap_or(0),
                    })
                })
                .collect()
        })
        .collect();
    all.resize(addresses.len(), vec![]);
    all
}
