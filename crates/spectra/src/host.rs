//! What the machine underneath offers: threads, a clock, named bytes. Nothing
//! else in the renderer asks which machine it runs on. WebAssembly has none of
//! the three, so there work runs in turn, time stands still, and bytes are
//! handed over by the caller.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// How many workers to use when `asked` for, 0 meaning every core.
pub fn workers(asked: usize) -> usize {
    if cfg!(target_family = "wasm") {
        1
    } else if asked > 0 {
        asked
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    }
}

/// Runs `job` on every one of `n` workers at once and returns what each made.
pub fn each<T: Send>(n: usize, job: impl Fn() -> T + Sync) -> Vec<T> {
    if n <= 1 {
        return vec![job()];
    }
    std::thread::scope(|scope| {
        let all: Vec<_> = (0..n).map(|_| scope.spawn(&job)).collect();
        all.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

/// Both answers, worked out side by side where there are threads.
pub fn both<A: Send, B: Send>(
    a: impl FnOnce() -> A + Send,
    b: impl FnOnce() -> B + Send,
) -> (A, B) {
    if workers(0) <= 1 {
        return (a(), b());
    }
    std::thread::scope(|s| {
        let a = s.spawn(a);
        let b = b();
        (a.join().unwrap_or_else(|e| std::panic::resume_unwind(e)), b)
    })
}

/// Results of `f` for `0..n`, in order, made by every core.
pub fn map<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let workers = workers(0).min(n);
    if workers <= 1 {
        return (0..n).map(f).collect();
    }
    // Runs of items share one trip to the counter.
    let run = (n / (workers * 16)).max(1);
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, Vec<T>)> = each(workers, || {
        std::iter::from_fn(|| Some(next.fetch_add(run, Ordering::Relaxed)).filter(|&a| a < n))
            .map(|a| (a, (a..(a + run).min(n)).map(&f).collect()))
            .collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect();
    done.sort_by_key(|d| d.0);
    done.into_iter().flat_map(|d| d.1).collect()
}

pub struct Clock(#[cfg(not(target_family = "wasm"))] std::time::Instant);

impl Clock {
    pub fn start() -> Clock {
        Clock(
            #[cfg(not(target_family = "wasm"))]
            std::time::Instant::now(),
        )
    }
    pub fn seconds(&self) -> f64 {
        #[cfg(not(target_family = "wasm"))]
        {
            self.0.elapsed().as_secs_f64()
        }
        #[cfg(target_family = "wasm")]
        {
            0.0
        }
    }
}

/// Where a scene's files come from. Names are as the scene writes them.
pub trait Files {
    fn read(&self, name: &str) -> io::Result<Vec<u8>>;
}
/// A folder on disk.
impl Files for Path {
    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        let full = self.join(name);
        std::fs::read(&full)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", full.display())))
    }
}
impl Files for PathBuf {
    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        self.as_path().read(name)
    }
}
impl<F: Files + ?Sized> Files for &F {
    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        (**self).read(name)
    }
}

/// Files handed over in memory. Each can be read once, so that a large one
/// never exists twice.
#[derive(Default)]
pub struct Handed(Mutex<BTreeMap<String, Vec<u8>>>);
impl Handed {
    pub fn new(files: impl IntoIterator<Item = (String, Vec<u8>)>) -> Handed {
        Handed(Mutex::new(files.into_iter().collect()))
    }
}
impl Files for Handed {
    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(name).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{name}: not handed over with the scene"),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn map_keeps_order() {
        let want: Vec<usize> = (0..1000).map(|i| i * i).collect();
        assert_eq!(map(1000, |i| i * i), want);
        assert!(map(0, |i| i).is_empty());
    }
    #[test]
    fn a_handed_file_is_read_once() {
        let f = Handed::new([("a".to_string(), vec![1])]);
        assert_eq!(f.read("a").unwrap(), [1]);
        assert!(f.read("a").is_err());
    }
}
