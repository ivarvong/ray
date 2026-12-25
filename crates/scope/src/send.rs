//! Where telemetry goes: to a collector over plain HTTP, to files, or both.
//! Neither can hold up or fail a render.

use crate::wire::{self, Message};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Traces,
    Metrics,
    Profiles,
}
impl Signal {
    /// Where a collector takes it, after the address.
    pub fn path(self) -> &'static str {
        match self {
            Signal::Traces => "/v1/traces",
            Signal::Metrics => "/v1/metrics",
            Signal::Profiles => "/v1development/profiles",
        }
    }
    fn file(self) -> &'static str {
        match self {
            Signal::Traces => "traces",
            Signal::Metrics => "metrics",
            Signal::Profiles => "profiles",
        }
    }
}

/// `http://host:port/base`. A collector on this machine or network is expected;
/// it can pass everything on with encryption, so none is built in here.
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    host: String,
    base: String,
}
impl Endpoint {
    pub fn parse(url: &str) -> Result<Endpoint, String> {
        let rest = url.strip_prefix("http://").ok_or(format!("{url:?} must start with http://. For an encrypted address, run an OpenTelemetry Collector here and let it forward"))?;
        let (host, base) = rest.split_once('/').unwrap_or((rest, ""));
        if host.is_empty() {
            return Err(format!("{url:?} names no host"));
        }
        let host = if host.rsplit_once(':').is_some_and(|p| p.1.parse::<u16>().is_ok()) {
            host.to_string()
        } else {
            format!("{host}:80")
        };
        let base = base.trim_end_matches('/');
        Ok(Endpoint {
            host,
            base: if base.is_empty() { String::new() } else { format!("/{base}") },
        })
    }
}

enum Outcome {
    Sent,
    Later(String),
    Bad(String),
    Never(String),
}

fn post(to: &Endpoint, headers: &[(String, String)], signal: Signal, body: &[u8]) -> Outcome {
    let wait = Duration::from_secs(3);
    let send = || -> io::Result<String> {
        let at = to.host.to_socket_addrs()?.next().ok_or(io::Error::other("no such host"))?;
        let mut s = TcpStream::connect_timeout(&at, wait)?;
        s.set_read_timeout(Some(wait))?;
        s.set_write_timeout(Some(wait))?;
        let mut head = format!("POST {}{} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/x-protobuf\r\nContent-Length: {}\r\nConnection: close\r\n", to.base, signal.path(), to.host, body.len());
        if signal == Signal::Profiles {
            head += "OTLP-Profiles-Development-Version: 1\r\n";
        }
        for (k, v) in headers {
            head += &format!("{k}: {v}\r\n");
        }
        s.write_all((head + "\r\n").as_bytes())?;
        s.write_all(body)?;
        let mut answer = [0; 512];
        let n = s.read(&mut answer)?;
        Ok(String::from_utf8_lossy(&answer[..n]).into_owned())
    };
    match send() {
        Err(e) => Outcome::Later(format!("{}: {e}", to.host)),
        Ok(a) => match a.split(' ').nth(1).unwrap_or("") {
            c if c.starts_with('2') => Outcome::Sent,
            c @ ("408" | "429" | "502" | "503" | "504") => {
                Outcome::Later(format!("{} answered {c}", to.host))
            }
            c @ ("404" | "405" | "415" | "501") => {
                Outcome::Never(format!("{} takes no {} ({c})", to.host, signal.file()))
            }
            c => Outcome::Bad(format!("{} refused {} with {c}", to.host, signal.file())),
        },
    }
}

pub struct Sender {
    endpoint: Option<Endpoint>,
    headers: Vec<(String, String)>,
    folder: Option<PathBuf>,
    /// Each file starts afresh past half of this, keeping the part before.
    limit: u64,
    waiting: VecDeque<(Signal, Vec<u8>)>,
    refused: [bool; 3],
    pub lost: u64,
    pub trouble: Option<String>,
}

/// Messages kept while a collector is away.
const PATIENCE: usize = 32;

impl Sender {
    pub fn new(
        endpoint: Option<Endpoint>,
        headers: Vec<(String, String)>,
        folder: Option<PathBuf>,
        limit: u64,
    ) -> io::Result<Sender> {
        if let Some(f) = &folder {
            std::fs::create_dir_all(f)?;
        }
        Ok(Sender {
            endpoint,
            headers,
            folder,
            limit,
            waiting: VecDeque::new(),
            refused: [false; 3],
            lost: 0,
            trouble: None,
        })
    }

    pub fn send(&mut self, signal: Signal, m: &Message) {
        if let Err(e) = self.write(signal, m) {
            self.trouble = Some(format!("cannot write telemetry: {e}"));
        }
        if self.endpoint.is_some() && !self.refused[signal as usize] {
            self.waiting.push_back((signal, wire::protobuf(m)));
            if self.waiting.len() > PATIENCE {
                self.waiting.pop_front();
                self.lost += 1;
            }
        }
    }

    fn write(&self, signal: Signal, m: &Message) -> io::Result<()> {
        let Some(folder) = &self.folder else { return Ok(()) };
        let path = folder.join(format!("{}.jsonl", signal.file()));
        if std::fs::metadata(&path).is_ok_and(|d| d.len() > self.limit / 2) {
            std::fs::rename(&path, folder.join(format!("{}.before.jsonl", signal.file())))?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all((wire::json(m) + "\n").as_bytes())
    }

    /// Sends what waits, oldest first, and stops at the first failure.
    pub fn flush(&mut self) {
        let Some(to) = &self.endpoint else { return };
        while let Some((signal, body)) = self.waiting.front() {
            match post(to, &self.headers, *signal, body) {
                Outcome::Sent => {}
                Outcome::Later(why) => {
                    self.trouble = Some(why);
                    return;
                }
                Outcome::Bad(why) => {
                    self.trouble = Some(why);
                    self.lost += 1;
                }
                // Not worth repeating: a collector may well not take profiles yet.
                Outcome::Never(why) => {
                    self.trouble = Some(why);
                    self.lost += 1;
                    self.refused[*signal as usize] = true;
                }
            }
            self.waiting.pop_front();
        }
    }
    pub fn unsent(&self) -> u64 {
        self.lost + self.waiting.len() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoints() {
        assert_eq!(
            Endpoint::parse("http://localhost:4318").unwrap(),
            Endpoint { host: "localhost:4318".into(), base: "".into() }
        );
        assert_eq!(
            Endpoint::parse("http://a.b/otlp/").unwrap(),
            Endpoint { host: "a.b:80".into(), base: "/otlp".into() }
        );
        assert!(Endpoint::parse("https://a.b").is_err());
        assert!(Endpoint::parse("http:///x").is_err());
    }
}
