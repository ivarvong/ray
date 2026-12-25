//! Fan out over all cores with a result that does not depend on how many.
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const CHUNK: usize = 4096;
pub fn map<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let cores = std::thread::available_parallelism().map_or(1, |c| c.get());
    let mut got: Vec<(usize, T)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..cores)
            .map(|_| {
                s.spawn(|| {
                    let mut v = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Relaxed);
                        if i >= n {
                            return v;
                        }
                        v.push((i, f(i)));
                    }
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    got.sort_by_key(|g| g.0);
    got.into_iter().map(|g| g.1).collect()
}
pub fn sum<A: Send>(
    n: usize,
    zero: impl Fn() -> A + Sync,
    merge: impl Fn(A, A) -> A,
    f: impl Fn(usize, &mut A) + Sync,
) -> A {
    map(n.div_ceil(CHUNK), |c| {
        let mut a = zero();
        (c * CHUNK..((c + 1) * CHUNK).min(n)).for_each(|i| f(i, &mut a));
        a
    })
    .into_iter()
    .fold(zero(), merge)
}
