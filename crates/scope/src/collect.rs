//! The one thread that reads what all others wrote, adds it up and sends it off.

use crate::otlp::{Data, Histogram, Kind, Metric, Profile, Sample, Source};
use crate::send::{Sender, Signal};
use crate::span::{self, Done, Piece, Value, Work};
use crate::symbol::Names;
use crate::wire::Message;
use crate::{heap, sys, thread, Config};
use std::collections::HashMap;
use std::io::Write;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

/// Numbers set by the program itself, by name.
pub(crate) static SAID: Mutex<Vec<(&'static str, &'static str, Kind, f64)>> =
    Mutex::new(Vec::new());

struct Tick {
    time: u64,
    weight: u64,
    span: u64,
    piece: u64,
    thread: u64,
    stack: Arc<[u64]>,
}
#[derive(Clone)]
struct Block {
    bytes: u64,
    count: f64,
    span: u64,
    stack: Arc<[u64]>,
}

/// Slowest pieces of each stage that become spans of their own.
const SLOW: usize = 16;

pub struct Collector {
    config: Config,
    source: Source,
    names: Names,
    /// Written, but not yet sent or handed over.
    pub out: Vec<(Signal, Message)>,
    pub trouble: Option<String>,
    /// What the counters showed when this began.
    base: Counters,
    /// Added to steady time to get the time since 1970.
    shift: u64,
    begun: u64,
    window: u64,
    profile_window: u64,
    stacks: HashMap<Box<[u64]>, Arc<[u64]>>,
    ticks: Vec<Tick>,
    asked: HashMap<(Arc<[u64]>, u64), (u64, f64)>,
    live: HashMap<u64, Block>,
    live_bytes: u64,
    best: u64,
    best_blocks: Vec<Block>,
    best_time: u64,
    best_new: bool,
    /// Ends seen before their beginning, from another thread.
    early: Vec<(u64, u64)>,
    memory: Vec<(u64, f64, f64)>,
    slow: HashMap<u64, Vec<Piece>>,
    times: HashMap<u64, (Histogram, Work)>,
    stage_names: HashMap<u64, &'static str>,
    /// Processor time spent by the collector and by the tool that finds names.
    pub own: u64,
    pub naming: u64,
    pub ticks_seen: u64,
    pub cpu_seen: u64,
}

impl Collector {
    pub fn new(config: Config, source: Source) -> Collector {
        let now = sys::steady();
        Collector {
            names: Names::new(sys::modules()),
            shift: sys::wall() - now,
            begun: now,
            window: now,
            profile_window: now,
            config,
            source,
            out: vec![],
            trouble: None,
            base: Counters::now(),
            stacks: HashMap::new(),
            ticks: vec![],
            asked: HashMap::new(),
            live: HashMap::new(),
            live_bytes: 0,
            best: 0,
            best_blocks: vec![],
            best_time: now,
            best_new: false,
            early: vec![],
            memory: vec![],
            slow: HashMap::new(),
            times: HashMap::new(),
            stage_names: HashMap::new(),
            own: 0,
            naming: 0,
            ticks_seen: 0,
            cpu_seen: 0,
        }
    }

    /// The life of the collector's own thread.
    pub fn run(mut self, mut sender: Sender, stop: Receiver<()>) -> (Collector, Sender) {
        thread::stay_outside();
        loop {
            let last = !matches!(
                stop.recv_timeout(Duration::from_millis(100)),
                Err(RecvTimeoutError::Timeout)
            );
            self.look();
            if last || sys::steady() - self.window >= self.config.window.as_nanos() as u64 {
                let whole = last
                    || sys::steady() - self.profile_window
                        >= self.config.profile_window.as_nanos() as u64;
                self.export(whole);
                for (signal, m) in self.out.drain(..) {
                    sender.send(signal, &m);
                }
                sender.flush();
            }
            self.own = sys::thread_time();
            if last {
                if sender.unsent() > 0 {
                    sender.flush();
                }
                return (self, sender);
            }
        }
    }

    /// Empties every desk.
    pub fn look(&mut self) {
        let mut scratch = Vec::new();
        let mut blocks: Vec<Vec<u64>> = Vec::new();
        let mut pieces = Vec::new();
        for d in thread::all() {
            let (stacks, ticks) = (&mut self.stacks, &mut self.ticks);
            d.ticks.drain(&mut scratch, |r| {
                let stack = intern(stacks, &r[5..]);
                self.ticks_seen += 1;
                self.cpu_seen += r[1];
                ticks.push(Tick {
                    time: r[0],
                    weight: r[1],
                    span: r[2],
                    piece: r[3],
                    thread: r[4],
                    stack,
                });
            });
            d.blocks.drain(&mut scratch, |r| blocks.push(r.to_vec()));
            d.pieces.drain(&mut scratch, |r| {
                pieces.push(Piece {
                    span: r[0],
                    index: r[1],
                    thread: r[2],
                    start: r[3],
                    end: r[4],
                    work: Work { rays: r[5], paths: r[6], nodes: r[7], leaves: r[8] },
                })
            });
        }
        // By order of happening, across threads.
        blocks.sort_unstable_by_key(|b| b[0]);
        let early = std::mem::take(&mut self.early);
        for b in &blocks {
            self.block(b, &early);
        }
        let now = sys::steady();
        self.memory.push((now, heap::live().max(0) as f64, sys::resident() as f64));
        for p in &pieces {
            let (times, work) = self.times.entry(p.span).or_default();
            times.add((p.end - p.start) as f64 * 1e-9);
            work.add(p.work);
            let slow = self.slow.entry(p.span).or_default();
            slow.push(*p);
            slow.sort_unstable_by_key(|p| std::cmp::Reverse((p.end - p.start, p.work.nodes)));
            slow.truncate(SLOW);
        }
        if let Err(e) = self.list_pieces(&pieces) {
            self.trouble = Some(format!("cannot write pieces.csv: {e}"));
        }
    }

    fn block(&mut self, b: &[u64], early: &[(u64, u64)]) {
        let (order, p) = (b[0], b[2]);
        if b[1] == 0 {
            match self.live.remove(&p) {
                Some(old) => self.live_bytes -= old.bytes,
                None => self.early.push((p, order)),
            }
            return;
        }
        let block = Block {
            bytes: b[3],
            count: f64::from_bits(b[4]),
            span: b[5],
            stack: intern(&mut self.stacks, &b[6..]),
        };
        let asked = self.asked.entry((block.stack.clone(), block.span)).or_default();
        *asked = (asked.0 + block.bytes, asked.1 + block.count);
        if b[1] == 1 || early.iter().any(|e| e.0 == p && e.1 > order) {
            return;
        }
        self.live_bytes += block.bytes;
        if let Some(old) = self.live.insert(p, block) {
            self.live_bytes -= old.bytes;
        }
        // A new record is worth a copy only if it is 2% above the old one.
        if self.live_bytes > self.best + self.best / 50 {
            self.best = self.live_bytes;
            self.best_blocks = self.live.values().cloned().collect();
            (self.best_time, self.best_new) = (sys::steady(), true);
        }
    }

    /// Every tile and batch, for whoever wants to draw them.
    fn list_pieces(&self, pieces: &[Piece]) -> std::io::Result<()> {
        let Some(folder) = &self.config.folder else { return Ok(()) };
        if pieces.is_empty() {
            return Ok(());
        }
        let path = folder.join("pieces.csv");
        let mut out = String::new();
        if !path.exists() {
            out += "span,index,thread,start_ns,end_ns,rays,paths,nodes,leaves\n";
        }
        for p in pieces {
            out += &format!(
                "{:016x},{},{},{},{},{},{},{},{}\n",
                p.span,
                p.index,
                p.thread,
                p.start + self.shift,
                p.end + self.shift,
                p.work.rays,
                p.work.paths,
                p.work.nodes,
                p.work.leaves
            );
        }
        std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(out.as_bytes())
    }

    /// Writes up everything since the last time, `profiles` only if asked, since
    /// finding names costs the most.
    pub fn export(&mut self, profiles: bool) {
        let shift = self.shift;
        let unix = |t: u64| t + shift;
        let now = sys::steady();
        // Taken before the last look, so that all their pieces are in.
        let mut spans: Vec<Done> =
            std::mem::take(&mut *span::DONE.lock().unwrap_or_else(|e| e.into_inner()));
        self.look();
        let mut slow_spans = Vec::new();
        for s in &mut spans {
            self.stage_names.insert(s.id, s.name);
            if let Some((h, work)) = self.times.get(&s.id) {
                s.notes.extend(work.notes());
                s.notes.push(("render.pieces", h.count().into()));
                s.notes.push(("render.piece.longest", h.max.into()));
            }
            for p in self.slow.remove(&s.id).unwrap_or_default() {
                slow_spans.push(Done {
                    id: span::new_id(),
                    parent: s.id,
                    name: "piece",
                    start: p.start,
                    end: p.end,
                    thread: p.thread,
                    failed: None,
                    notes: [("render.piece", p.index.into())]
                        .into_iter()
                        .chain(p.work.notes())
                        .collect(),
                });
            }
        }
        spans.extend(slow_spans);
        if !spans.is_empty() {
            let m = self.source.traces(&spans, unix);
            self.out.push((Signal::Traces, m));
        }
        let metrics = self.metrics(now);
        self.out.push((Signal::Metrics, self.source.metrics(&metrics, unix(self.begun))));
        self.memory.clear();
        self.window = now;
        if !profiles {
            return;
        }

        let mut seen: Vec<u64> = self.ticks.iter().flat_map(|t| t.stack.iter().copied()).collect();
        seen.extend(self.asked.keys().flat_map(|k| k.0.iter().copied()));
        if self.best_new {
            seen.extend(self.best_blocks.iter().flat_map(|b| b.stack.iter().copied()));
        }
        let before = sys::steady();
        self.names.learn(seen.into_iter());
        self.naming += sys::steady() - before;
        let mut grouped: HashMap<(&[u64], u64, u64, u64), Sample> = HashMap::new();
        for t in &self.ticks {
            let s = grouped.entry((&t.stack, t.span, t.piece, t.thread)).or_insert_with(|| {
                let mut notes = vec![("thread.id", Value::Int(t.thread as i64))];
                if t.piece > 0 {
                    notes.push(("render.piece", Value::Int(t.piece as i64 - 1)));
                }
                Sample { stack: &t.stack, span: t.span, notes, values: vec![], times: vec![] }
            });
            s.values.push(t.weight as i64);
            s.times.push(unix(t.time));
        }
        let (start, length) = (unix(self.profile_window), now - self.profile_window);
        let every = self.config.heap_every as i64;
        let mut profiles = vec![];
        if !grouped.is_empty() {
            let mut samples: Vec<Sample> = grouped.into_values().collect();
            samples.sort_by_key(|s| s.times[0]);
            profiles.push(Profile {
                kind: ("cpu", "nanoseconds"),
                period: ("cpu", "nanoseconds", 1_000_000_000 / self.config.cpu_hz.max(1) as i64),
                start,
                length,
                notes: vec![],
                samples,
            });
        }
        if !self.asked.is_empty() {
            let of = |pick: fn(&(u64, f64)) -> i64| {
                self.asked
                    .iter()
                    .map(|((stack, span), v)| Sample {
                        stack,
                        span: *span,
                        notes: vec![],
                        values: vec![pick(v)],
                        times: vec![],
                    })
                    .collect()
            };
            profiles.push(Profile {
                kind: ("alloc_space", "bytes"),
                period: ("space", "bytes", every),
                start,
                length,
                notes: vec![],
                samples: of(|v| v.0 as i64),
            });
            profiles.push(Profile {
                kind: ("alloc_objects", "count"),
                period: ("space", "bytes", every),
                start,
                length,
                notes: vec![],
                samples: of(|v| v.1.round() as i64),
            });
        }
        if std::mem::take(&mut self.best_new) {
            let mut held: HashMap<(&[u64], u64), i64> = HashMap::new();
            for b in &self.best_blocks {
                *held.entry((&b.stack, b.span)).or_default() += b.bytes as i64;
            }
            let samples = held
                .into_iter()
                .map(|((stack, span), v)| Sample {
                    stack,
                    span,
                    notes: vec![],
                    values: vec![v],
                    times: vec![],
                })
                .collect();
            profiles.push(Profile {
                kind: ("inuse_space", "bytes"),
                period: ("space", "bytes", every),
                start: unix(self.best_time),
                length: 0,
                notes: vec![("render.moment", "peak".into())],
                samples,
            });
        }
        if !profiles.is_empty() {
            let m = self.source.profiles(&profiles, &self.names);
            self.out.push((Signal::Profiles, m));
        }

        self.ticks.clear();
        self.asked.clear();
        self.profile_window = now;
        if self.stacks.len() > 100_000 {
            self.stacks.clear();
        }
    }

    fn metrics(&mut self, now: u64) -> Vec<Metric> {
        let unix = |t: u64| t + self.shift;
        let one = |name, unit, kind, v: f64| Metric {
            name,
            unit,
            data: Data::Points(kind, vec![], vec![(unix(now), v)]),
        };
        let now_at = Counters::now();
        let since = |i: usize| now_at.0[i].saturating_sub(self.base.0[i]) as f64;
        let mut all = vec![
            Metric {
                name: "render.heap.live",
                unit: "By",
                data: Data::Points(
                    Kind::Gauge,
                    vec![],
                    self.memory.iter().map(|m| (unix(m.0), m.1)).collect(),
                ),
            },
            Metric {
                name: "process.memory.usage",
                unit: "By",
                data: Data::Points(
                    Kind::Gauge,
                    vec![],
                    self.memory.iter().map(|m| (unix(m.0), m.2)).collect(),
                ),
            },
            one("render.heap.allocated", "By", Kind::Total, since(0)),
            one("render.heap.allocations", "{allocation}", Kind::Total, since(1)),
            one("process.cpu.time", "s", Kind::Total, since(2) * 1e-9),
            one("process.thread.count", "{thread}", Kind::Gauge, thread::present() as f64),
            one("render.rays", "{ray}", Kind::Total, since(3)),
            one("render.paths", "{path}", Kind::Total, since(4)),
            one("render.nodes", "{node}", Kind::Total, since(5)),
            one("render.leaves", "{leaf}", Kind::Total, since(6)),
            one("scope.cpu.time", "s", Kind::Total, (self.own + self.naming) as f64 * 1e-9),
            one("scope.lost", "{record}", Kind::Total, since(7)),
        ];
        all.extend(
            SAID.lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .map(|&(name, unit, kind, v)| one(name, unit, kind, v)),
        );
        if !self.times.is_empty() {
            all.push(Metric {
                name: "render.piece.duration",
                unit: "s",
                data: Data::Histogram(
                    self.times
                        .iter()
                        .map(|(id, (h, _))| {
                            let stage = self.stage_names.get(id).copied().unwrap_or("open");
                            (
                                vec![
                                    ("render.stage", stage.into()),
                                    ("render.stage.id", format!("{id:016x}").into()),
                                ],
                                unix(now),
                                h.clone(),
                            )
                        })
                        .collect(),
                ),
            });
        }
        all
    }
}

/// Everything that only grows, as it stands.
struct Counters([u64; 8]);
impl Counters {
    fn now() -> Counters {
        let (bytes, times) = heap::allocated();
        Counters([
            bytes,
            times,
            sys::cpu_time(),
            thread::sum(|d| &d.rays),
            thread::sum(|d| &d.paths),
            thread::sum(|d| &d.nodes),
            thread::sum(|d| &d.leaves),
            lost(),
        ])
    }
}

fn intern(stacks: &mut HashMap<Box<[u64]>, Arc<[u64]>>, addresses: &[u64]) -> Arc<[u64]> {
    // All but the innermost are return addresses; step back into the call.
    let own: Box<[u64]> = addresses.iter().enumerate().map(|(i, a)| a - (i > 0) as u64).collect();
    if let Some(s) = stacks.get(&own) {
        return s.clone();
    }
    let s: Arc<[u64]> = own.clone().into();
    stacks.insert(own, s.clone());
    s
}

/// Records dropped because nobody read them in time, or no desk was free.
pub fn lost() -> u64 {
    thread::all()
        .iter()
        .flat_map(|d| [&d.ticks, &d.blocks, &d.pieces])
        .map(|r| r.lost.load(std::sync::atomic::Ordering::Relaxed))
        .sum::<u64>()
        + thread::STANDING.load(std::sync::atomic::Ordering::Relaxed)
}
