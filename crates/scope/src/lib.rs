//! Shows where a render's time and memory go, while it runs. Nothing here
//! touches the picture, and nothing here waits for anything.
//!
//! ```no_run
//! #[global_allocator] static HEAP: scope::Heap = scope::Heap;
//! let watch = scope::start(scope::Config { folder: Some("profile".into()), ..Default::default() }).unwrap();
//! { let mut s = scope::stage("build"); s.note("objects", 12u64); /* ... */ }
//! println!("{}", watch.finish());
//! ```

mod collect;
pub mod heap;
pub mod otlp;
pub mod price;
pub mod send;
pub mod span;
mod symbol;
pub mod sys;
mod thread;
mod ticks;
mod unwind;
pub mod wire;

pub use heap::Heap;
pub use otlp::Kind;
pub use span::{begin, end, span, stage, Done, Span, Value, Work};

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Config {
    pub service: String,
    /// How often to ask each busy thread where it is, per second of its
    /// processor time. 0 leaves the processor profile out.
    pub cpu_hz: u32,
    /// Look closely at one allocation in this many bytes. 0 only counts.
    pub heap_every: u64,
    /// Where to write traces, metrics and profiles as OTLP JSON lines.
    pub folder: Option<PathBuf>,
    /// A collector's OTLP/HTTP address, such as http://localhost:4318.
    pub endpoint: Option<String>,
    pub headers: Vec<(String, String)>,
    /// How often to write and send, so a long render can be followed.
    pub window: Duration,
    /// The same for profiles, which cost more to write.
    pub profile_window: Duration,
    /// Rough limit for each kind of file, in bytes; the oldest part goes first.
    pub limit: u64,
    /// More about this run, sent with everything.
    pub resource: Vec<(String, Value)>,
    /// Hand messages to the caller instead of writing or sending them, and start
    /// no thread. The only way where a program may start none, and possible anywhere.
    pub pull: bool,
    /// The trace and span this run is a part of.
    pub parent: Option<(u128, u64)>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            service: "render".into(),
            cpu_hz: 100,
            heap_every: 512 << 10,
            folder: None,
            endpoint: None,
            headers: vec![],
            window: Duration::from_secs(10),
            profile_window: Duration::from_secs(60),
            limit: 256 << 20,
            resource: vec![],
            pull: cfg!(target_arch = "wasm32"),
            parent: None,
        }
    }
}

impl Config {
    /// Stages, counts and peaks, for the caller alone. No samples, no thread.
    pub fn counting() -> Config {
        Config { cpu_hz: 0, heap_every: 0, ..Config::default() }
    }

    /// OpenTelemetry's own variables, plus SCOPE_DIR, SCOPE_CPU_HZ and
    /// SCOPE_HEAP_KB. `None` if they name nowhere to write or send to.
    pub fn from_env() -> Result<Option<Config>, String> {
        Config::from(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
    }

    fn from(get: impl Fn(&str) -> Option<String>) -> Result<Option<Config>, String> {
        let mut c = Config {
            folder: get("SCOPE_DIR").map(PathBuf::from),
            endpoint: get("OTEL_EXPORTER_OTLP_ENDPOINT"),
            ..Config::default()
        };
        if get("OTEL_SDK_DISABLED").is_some_and(|v| v.eq_ignore_ascii_case("true"))
            || (c.folder.is_none() && c.endpoint.is_none())
        {
            return Ok(None);
        }
        let pairs = |name: &str| -> Vec<(String, String)> {
            get(name)
                .unwrap_or_default()
                .split(',')
                .filter_map(|p| p.split_once('='))
                .map(|(k, v)| (k.trim().into(), unescape(v.trim())))
                .collect()
        };
        let number = |name: &str, or: u64| {
            get(name).map_or(Ok(or), |v| {
                v.parse::<u64>().map_err(|_| format!("{name} must be a whole number, found {v:?}"))
            })
        };
        c.headers = pairs("OTEL_EXPORTER_OTLP_HEADERS");
        c.resource = pairs("OTEL_RESOURCE_ATTRIBUTES")
            .into_iter()
            .map(|(k, v)| (k, Value::Text(v)))
            .collect();
        if let Some(i) = c.resource.iter().position(|r| r.0 == "service.name") {
            if let Value::Text(t) = c.resource.remove(i).1 {
                c.service = t;
            }
        }
        if let Some(name) = get("OTEL_SERVICE_NAME") {
            c.service = name;
        }
        c.cpu_hz = number("SCOPE_CPU_HZ", c.cpu_hz as u64)?.min(10_000) as u32;
        c.heap_every = number("SCOPE_HEAP_KB", c.heap_every >> 10)? << 10;
        // How a render farm says which job this frame belongs to.
        c.parent = get("TRACEPARENT").and_then(|t| {
            let p: Vec<&str> = t.split('-').collect();
            match p[..] {
                [_, trace, span, _] if trace.len() == 32 && span.len() == 16 => Some((
                    u128::from_str_radix(trace, 16).ok()?,
                    u64::from_str_radix(span, 16).ok()?,
                )),
                _ => None,
            }
        });
        Ok(Some(c))
    }
}

fn unescape(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let code = (b[i] == b'%')
            .then(|| b.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Profiling, until `finish` or drop.
pub struct Scope {
    root: Option<Span>,
    worker: Worker,
    folder: Option<PathBuf>,
    trace: u128,
    lost_before: u64,
}

type Thread = std::thread::JoinHandle<(collect::Collector, send::Sender)>;
enum Worker {
    None,
    Thread(Sender<()>, Thread),
    Here(Box<collect::Collector>),
}

/// A message ready to be sent by POST to a collector's address plus `path`,
/// with `Content-Type: application/x-protobuf`.
#[derive(Clone, Debug)]
pub struct Post {
    pub path: &'static str,
    pub body: Vec<u8>,
    /** The same, to read or store. */
    pub json: String,
}

fn posts(c: &mut collect::Collector) -> Vec<Post> {
    c.out
        .drain(..)
        .map(|(s, m)| Post { path: s.path(), body: wire::protobuf(&m), json: wire::json(&m) })
        .collect()
}

/// What came of it.
#[derive(Debug, Default)]
pub struct Summary {
    /// Stages in the order they ended, if nothing else was asked for.
    pub stages: Vec<Done>,
    pub folder: Option<PathBuf>,
    pub trace: u128,
    /// Times a thread was asked where it is, and the processor time that covers.
    pub ticks: u64,
    pub cpu_seconds: f64,
    /// Processor time the profiler's own thread used, and the wait for the tool
    /// that finds names, both beside the render.
    pub own_seconds: f64,
    pub naming_seconds: f64,
    /// Records and messages that did not make it.
    pub lost: u64,
    pub unsent: u64,
    pub trouble: Option<String>,
    /// With `Config::pull`: the last messages, for the caller to send.
    pub posts: Vec<Post>,
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "profile: {} looks over {:.1} s of processor time, for {:.2} s of its own, trace {:032x}", self.ticks, self.cpu_seconds, self.own_seconds + self.naming_seconds, self.trace)?;
        if let Some(d) = &self.folder {
            write!(f, ", in {}", d.display())?;
        }
        if self.lost > 0 {
            write!(f, "; {} records lost", self.lost)?;
        }
        if self.unsent > 0 {
            write!(f, "; {} messages not sent", self.unsent)?;
        }
        if let Some(t) = &self.trouble {
            write!(f, "; {t}")?;
        }
        Ok(())
    }
}

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Starts profiling everything this process does. One at a time.
pub fn start(c: Config) -> Result<Scope, String> {
    let endpoint = c.endpoint.as_deref().map(send::Endpoint::parse).transpose()?;
    let sender = send::Sender::new(endpoint, c.headers.clone(), c.folder.clone(), c.limit)
        .map_err(|e| format!("cannot write to the profile folder: {e}"))?;
    if RUNNING.swap(true, Ordering::AcqRel) {
        return Err("profiling is already on".into());
    }
    let lost_before = collect::lost();
    let (trace, parent) =
        c.parent.unwrap_or(((sys::random() as u128) << 64 | sys::random() as u128 | 1, 0));
    span::seed(sys::random());
    if let Some(m) =
        sys::modules().iter().find(|m| (m.start..m.end).contains(&(start as *const () as u64)))
    {
        unwind::ours(m);
    }
    let period = if c.cpu_hz > 0 { 1_000_000_000 / c.cpu_hz as u64 } else { 0 };
    thread::open(period);
    ticks::start(period);
    heap::start(c.heap_every);
    span::ON.store(true, Ordering::Release);
    let mut root = stage("run");
    root.adopt(parent);
    let folder = c.folder.clone();
    let quiet =
        c.cpu_hz == 0 && c.heap_every == 0 && folder.is_none() && c.endpoint.is_none() && !c.pull;
    let worker = if quiet {
        Worker::None
    } else {
        let text = |k: &str, v: &str| (k.to_string(), Value::Text(v.into()));
        let mut resource = vec![
            text("service.name", &c.service),
            text(
                "os.type",
                if cfg!(target_os = "macos") { "darwin" } else { std::env::consts::OS },
            ),
            text(
                "host.arch",
                match std::env::consts::ARCH {
                    "x86_64" => "amd64",
                    "aarch64" => "arm64",
                    a => a,
                },
            ),
            text("telemetry.sdk.name", "scope"),
            text("telemetry.sdk.language", "rust"),
            text("telemetry.sdk.version", env!("CARGO_PKG_VERSION")),
        ];
        if cfg!(unix) {
            resource.push(("process.pid".into(), Value::Int(std::process::id() as i64)));
        }
        resource.extend(c.resource.clone());
        let source = otlp::Source { trace, resource };
        let pull = c.pull;
        let collector = collect::Collector::new(c, source);
        if pull {
            Worker::Here(Box::new(collector))
        } else {
            let (tell, told) = std::sync::mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("scope".into())
                .spawn(move || collector.run(sender, told));
            Worker::Thread(tell, spawned.map_err(|e| format!("cannot start the profiler: {e}"))?)
        }
    };
    Ok(Scope { root: Some(root), worker, folder, trace, lost_before })
}

impl Scope {
    pub fn note(&mut self, key: &'static str, value: impl Into<Value>) {
        if let Some(r) = &mut self.root {
            r.note(key, value);
        }
    }
    /// With `Config::pull`: reads what was written down, so that nothing is lost
    /// however long the run. Call it every few hundred tiles.
    pub fn poll(&mut self) {
        if let Worker::Here(c) = &mut self.worker {
            c.look();
        }
    }
    /// With `Config::pull`: everything since the last call, ready to send.
    pub fn take(&mut self) -> Vec<Post> {
        if let Worker::Here(c) = &mut self.worker {
            c.export(true);
            posts(c)
        } else {
            vec![]
        }
    }
    /// Ends every stage, sends what is left and says how it went.
    pub fn finish(mut self) -> Summary {
        self.stop()
    }
    fn stop(&mut self) -> Summary {
        let Some(root) = self.root.take() else { return Summary::default() };
        drop(root);
        thread::close();
        ticks::stop();
        let mut s = Summary { folder: self.folder.take(), trace: self.trace, ..Summary::default() };
        match std::mem::replace(&mut self.worker, Worker::None) {
            Worker::None => {
                s.stages =
                    std::mem::take(&mut *span::DONE.lock().unwrap_or_else(|e| e.into_inner()))
            }
            Worker::Here(mut c) => {
                c.look();
                c.export(true);
                s.posts = posts(&mut c);
                (s.ticks, s.cpu_seconds, s.trouble) =
                    (c.ticks_seen, c.cpu_seen as f64 * 1e-9, c.trouble.take());
            }
            Worker::Thread(tell, worker) => {
                let _ = tell.send(());
                match worker.join() {
                    Ok((c, to)) => {
                        (s.own_seconds, s.naming_seconds) =
                            (c.own as f64 * 1e-9, c.naming as f64 * 1e-9);
                        (s.ticks, s.cpu_seconds, s.unsent, s.trouble) = (
                            c.ticks_seen,
                            c.cpu_seen as f64 * 1e-9,
                            to.unsent(),
                            to.trouble.or(c.trouble),
                        );
                    }
                    Err(_) => {
                        s.trouble = Some("the profiler itself failed; the render did not".into())
                    }
                }
            }
        }
        s.lost = collect::lost() - self.lost_before;
        span::ON.store(false, Ordering::Release);
        heap::stop();
        RUNNING.store(false, Ordering::Release);
        s
    }
}
impl Drop for Scope {
    fn drop(&mut self) {
        self.stop();
    }
}

fn say(name: &'static str, unit: &'static str, kind: Kind, value: impl Fn(f64) -> f64) {
    if !span::ON.load(Ordering::Relaxed) {
        return;
    }
    let mut said = collect::SAID.lock().unwrap_or_else(|e| e.into_inner());
    match said.iter_mut().find(|s| s.0 == name) {
        Some(s) => s.3 = value(s.3),
        None => said.push((name, unit, kind, value(0.0))),
    }
}
/// Sets a number worth following, such as the noise left. Not for hot code.
pub fn gauge(name: &'static str, unit: &'static str, value: f64) {
    say(name, unit, Kind::Gauge, |_| value);
}
/// Adds to a total, such as frames finished. Not for hot code.
pub fn count(name: &'static str, unit: &'static str, more: f64) {
    say(name, unit, Kind::Total, |v| v + more);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_from_variables() {
        let with = |vars: &[(&str, &str)]| {
            let v: Vec<(String, String)> =
                vars.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
            Config::from(move |k| v.iter().find(|p| p.0 == k).map(|p| p.1.clone()))
        };
        assert!(with(&[]).unwrap().is_none());
        assert!(with(&[("SCOPE_DIR", "x"), ("OTEL_SDK_DISABLED", "true")]).unwrap().is_none());
        assert!(with(&[("SCOPE_DIR", "x"), ("SCOPE_CPU_HZ", "fast")]).is_err());
        let c = with(&[
            ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://h:1"),
            ("OTEL_RESOURCE_ATTRIBUTES", "service.name=farm,shot=a%20b"),
            ("TRACEPARENT", "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01"),
        ])
        .unwrap()
        .unwrap();
        assert_eq!(
            (c.service.as_str(), &c.resource[..]),
            ("farm", &[("shot".to_string(), Value::Text("a b".into()))][..])
        );
        assert_eq!(c.parent, Some((0x0af7651916cd43dd8448eb211c80319c, 0xb7ad6b7169203331)));
    }
}
