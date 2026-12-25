//! OpenTelemetry's messages, as in opentelemetry-proto 1.12. Traces and metrics
//! are stable there. Profiles are still "development", version 1, so they may
//! change and live in this file alone.

use crate::span::{Done, Value};
use crate::symbol::Names;
use crate::wire::{Field::*, Message};
use std::collections::HashMap;

pub fn attribute(key: &str, v: &Value) -> Message {
    vec![(1, "key", Text(key.into())), (2, "value", One(any(v)))]
}
fn any(v: &Value) -> Message {
    vec![match v {
        Value::Text(t) => (1, "stringValue", Text(t.clone())),
        Value::Yes(b) => (2, "boolValue", Yes(*b)),
        Value::Int(i) => (3, "intValue", Long(*i)),
        Value::Real(r) => (4, "doubleValue", Real(*r)),
    }]
}
fn attributes(all: &[(&str, Value)]) -> Vec<Message> {
    all.iter().map(|(k, v)| attribute(k, v)).collect()
}

/// Who is speaking: the same in every message.
pub struct Source {
    pub trace: u128,
    pub resource: Vec<(String, Value)>,
}
impl Source {
    fn resource(&self) -> Message {
        vec![(1, "attributes", Many(self.resource.iter().map(|(k, v)| attribute(k, v)).collect()))]
    }
    fn scope() -> Message {
        vec![
            (1, "name", Text("scope".into())),
            (2, "version", Text(env!("CARGO_PKG_VERSION").into())),
        ]
    }
    /// All three signals nest the same way, with other names.
    fn wrap(
        &self,
        outer: &'static str,
        inner: &'static str,
        items: &'static str,
        all: Vec<Message>,
    ) -> Message {
        vec![(
            1,
            outer,
            Many(vec![vec![
                (1, "resource", One(self.resource())),
                (
                    2,
                    inner,
                    Many(vec![vec![(1, "scope", One(Self::scope())), (2, items, Many(all))]]),
                ),
            ]]),
        )]
    }

    pub fn traces(&self, spans: &[Done], unix: impl Fn(u64) -> u64) -> Message {
        self.wrap(
            "resourceSpans",
            "scopeSpans",
            "spans",
            spans
                .iter()
                .map(|s| {
                    let mut m = vec![
                        (1, "traceId", Id(self.trace.to_be_bytes().into())),
                        (2, "spanId", Id(s.id.to_be_bytes().into())),
                    ];
                    if s.parent != 0 {
                        m.push((4, "parentSpanId", Id(s.parent.to_be_bytes().into())));
                    }
                    let notes: Vec<(&str, Value)> =
                        s.notes.iter().cloned().chain([("thread.id", s.thread.into())]).collect();
                    m.extend([
                        (5, "name", Text(s.name.into())),
                        (6, "kind", Int(1)),
                        (7, "startTimeUnixNano", Fixed(unix(s.start))),
                        (8, "endTimeUnixNano", Fixed(unix(s.end))),
                        (9, "attributes", Many(attributes(&notes))),
                    ]);
                    if let Some(why) = &s.failed {
                        m.push((
                            15,
                            "status",
                            One(vec![(2, "message", Text(why.clone())), (3, "code", Int(2))]),
                        ));
                    }
                    m
                })
                .collect(),
        )
    }

    pub fn metrics(&self, all: &[Metric], begun: u64) -> Message {
        self.wrap(
            "resourceMetrics",
            "scopeMetrics",
            "metrics",
            all.iter().map(|m| m.message(begun)).collect(),
        )
    }
}

/// What a metric's numbers mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /** The latest value counts. */
    Gauge,
    /** Only grows; a total since the start. */
    Total,
}

pub struct Metric {
    pub name: &'static str,
    pub unit: &'static str,
    pub data: Data,
}
pub enum Data {
    /// Time and value, with notes shared by every point.
    Points(Kind, Vec<(&'static str, Value)>, Vec<(u64, f64)>),
    Histogram(Vec<(Vec<(&'static str, Value)>, u64, Histogram)>),
}

/// Durations sorted into buckets that double in width, from 0.1 ms.
#[derive(Clone, Debug, Default)]
pub struct Histogram {
    pub counts: [u64; 20],
    pub sum: f64,
    pub min: f64,
    pub max: f64,
}
impl Histogram {
    pub fn bound(i: usize) -> f64 {
        1e-4 * (1u64 << i) as f64
    }
    pub fn add(&mut self, seconds: f64) {
        let i = (0..19).find(|&i| seconds <= Self::bound(i)).unwrap_or(19);
        self.min = if self.count() == 0 { seconds } else { self.min.min(seconds) };
        self.max = self.max.max(seconds);
        self.counts[i] += 1;
        self.sum += seconds;
    }
    pub fn count(&self) -> u64 {
        self.counts.iter().sum()
    }
}

impl Metric {
    fn message(&self, begun: u64) -> Message {
        const CUMULATIVE: i64 = 2;
        let mut m = vec![(1, "name", Text(self.name.into())), (3, "unit", Text(self.unit.into()))];
        match &self.data {
            Data::Points(kind, notes, points) => {
                let points = points
                    .iter()
                    .map(|(t, v)| {
                        let mut p = vec![
                            (7, "attributes", Many(attributes(notes))),
                            (3, "timeUnixNano", Fixed(*t)),
                            (4, "asDouble", Real(*v)),
                        ];
                        if *kind == Kind::Total {
                            p.insert(1, (2, "startTimeUnixNano", Fixed(begun)));
                        }
                        p
                    })
                    .collect();
                m.push(match kind {
                    Kind::Gauge => (5, "gauge", One(vec![(1, "dataPoints", Many(points))])),
                    Kind::Total => (
                        7,
                        "sum",
                        One(vec![
                            (1, "dataPoints", Many(points)),
                            (2, "aggregationTemporality", Int(CUMULATIVE)),
                            (3, "isMonotonic", Yes(true)),
                        ]),
                    ),
                });
            }
            Data::Histogram(all) => {
                let points = all
                    .iter()
                    .map(|(notes, time, h)| {
                        vec![
                            (9, "attributes", Many(attributes(notes))),
                            (2, "startTimeUnixNano", Fixed(begun)),
                            (3, "timeUnixNano", Fixed(*time)),
                            (4, "count", Fixed(h.count())),
                            (5, "sum", Real(h.sum)),
                            (6, "bucketCounts", Fixeds(h.counts.into())),
                            (7, "explicitBounds", Reals((0..19).map(Histogram::bound).collect())),
                            (11, "min", Real(h.min)),
                            (12, "max", Real(h.max)),
                        ]
                    })
                    .collect();
                m.push((
                    9,
                    "histogram",
                    One(vec![
                        (1, "dataPoints", Many(points)),
                        (2, "aggregationTemporality", Int(CUMULATIVE)),
                    ]),
                ));
            }
        }
        m
    }
}

/// One stack seen in one place, and what was measured there.
pub struct Sample<'a> {
    pub stack: &'a [u64],
    pub span: u64,
    pub notes: Vec<(&'static str, Value)>,
    pub values: Vec<i64>,
    /** One per value, or none. */
    pub times: Vec<u64>,
}

pub struct Profile<'a> {
    /// What the values are, and in what unit.
    pub kind: (&'static str, &'static str),
    /// What was counted between samples, its unit, and how much of it.
    pub period: (&'static str, &'static str, i64),
    pub start: u64,
    pub length: u64,
    pub notes: Vec<(&'static str, Value)>,
    pub samples: Vec<Sample<'a>>,
}

/// Numbers things in the order they are first met. Entry 0 means "none".
struct Table<T, M> {
    index: HashMap<T, i64>,
    rows: Vec<M>,
}
impl<T: std::hash::Hash + Eq, M> Table<T, M> {
    fn new(zero: M) -> Self {
        Table { index: HashMap::new(), rows: vec![zero] }
    }
    fn at(&mut self, key: T, row: impl FnOnce() -> M) -> i64 {
        let next = self.rows.len() as i64;
        *self.index.entry(key).or_insert_with(|| {
            self.rows.push(row());
            next
        })
    }
}

impl Source {
    pub fn profiles(&self, profiles: &[Profile], names: &Names) -> Message {
        let mut text: Table<String, String> = Table::new(String::new());
        text.index.insert(String::new(), 0);
        let mut say = |t: &str| text.at(t.into(), || t.into());
        let mut mappings = vec![vec![]];
        mappings.extend(names.modules().iter().map(|m| {
            vec![
                (1, "memoryStart", Long(m.start as i64)),
                (2, "memoryLimit", Long(m.end as i64)),
                (3, "fileOffset", Long(m.offset as i64)),
                (4, "filenameStrindex", Int(say(m.path.rsplit('/').next().unwrap_or(&m.path)))),
            ]
        }));
        let mut functions: Table<(i64, i64), Message> = Table::new(vec![]);
        let mut places: Table<u64, Message> = Table::new(vec![]);
        let mut stacks: Table<Vec<u64>, Message> = Table::new(vec![]);
        let mut links: Table<u64, Message> =
            Table::new(vec![(1, "traceId", Id(vec![0; 16])), (2, "spanId", Id(vec![0; 8]))]);
        let mut notes: Table<String, Message> = Table::new(vec![]);
        let mut pair = |say: &mut dyn FnMut(&str) -> i64, k: &str, v: &Value| {
            let k_index = say(k);
            notes.at(format!("{k}={v:?}"), || {
                vec![(1, "keyStrindex", Int(k_index)), (2, "value", One(any(v)))]
            })
        };
        let list = profiles
            .iter()
            .map(|p| {
                let samples = p
                    .samples
                    .iter()
                    .map(|s| {
                        let stack = stacks.at(s.stack.to_vec(), || {
                            vec![(
                                1,
                                "locationIndices",
                                Ints(
                                    s.stack
                                        .iter()
                                        .map(|&a| {
                                            places.at(a, || {
                                                let lines = names
                                                    .get(a)
                                                    .iter()
                                                    .map(|l| {
                                                        let (name, file) =
                                                            (say(&l.function), say(&l.file));
                                                        let f = functions.at((name, file), || {
                                                            vec![
                                                                (1, "nameStrindex", Int(name)),
                                                                (3, "filenameStrindex", Int(file)),
                                                            ]
                                                        });
                                                        vec![
                                                            (1, "functionIndex", Int(f)),
                                                            (2, "line", Long(l.line as i64)),
                                                        ]
                                                    })
                                                    .collect();
                                                vec![
                                                    (
                                                        1,
                                                        "mappingIndex",
                                                        Int(names
                                                            .module(a)
                                                            .map_or(0, |i| i as i64 + 1)),
                                                    ),
                                                    (2, "address", Long(a as i64)),
                                                    (3, "lines", Many(lines)),
                                                ]
                                            })
                                        })
                                        .collect(),
                                ),
                            )]
                        });
                        let marks = s.notes.iter().map(|(k, v)| pair(&mut say, k, v)).collect();
                        let link = if s.span == 0 {
                            0
                        } else {
                            links.at(s.span, || {
                                vec![
                                    (1, "traceId", Id(self.trace.to_be_bytes().into())),
                                    (2, "spanId", Id(s.span.to_be_bytes().into())),
                                ]
                            })
                        };
                        let mut m = vec![
                            (1, "stackIndex", Int(stack)),
                            (2, "attributeIndices", Ints(marks)),
                            (3, "linkIndex", Int(link)),
                            (4, "values", Longs(s.values.clone())),
                        ];
                        if !s.times.is_empty() {
                            m.push((5, "timestampsUnixNano", Fixeds(s.times.clone())));
                        }
                        m
                    })
                    .collect();
                let kind = |a: i64, b: i64| {
                    One(vec![(1, "typeStrindex", Int(a)), (2, "unitStrindex", Int(b))])
                };
                let marks = p.notes.iter().map(|(k, v)| pair(&mut say, k, v)).collect();
                vec![
                    (1, "sampleType", kind(say(p.kind.0), say(p.kind.1))),
                    (2, "samples", Many(samples)),
                    (3, "timeUnixNano", Fixed(p.start)),
                    (4, "durationNano", Long(p.length as i64)),
                    (5, "periodType", kind(say(p.period.0), say(p.period.1))),
                    (6, "period", Long(p.period.2)),
                    (11, "attributeIndices", Ints(marks)),
                ]
            })
            .collect();
        let mut m = self.wrap("resourceProfiles", "scopeProfiles", "profiles", list);
        m.push((
            2,
            "dictionary",
            One(vec![
                (1, "mappingTable", Many(mappings)),
                (2, "locationTable", Many(places.rows)),
                (3, "functionTable", Many(functions.rows)),
                (4, "linkTable", Many(links.rows)),
                (5, "stringTable", Texts(text.rows)),
                (6, "attributeTable", Many(notes.rows)),
                (7, "stackTable", Many(stacks.rows)),
            ]),
        ));
        m
    }
}
