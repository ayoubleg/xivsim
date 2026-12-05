//! A tiny thread pool for batches of independent runs (R001 sweep, parity). The Rhai host is not `Send`: each worker
//! thread builds its own state (a mounted pack) and runs jobs on it.

use std::collections::VecDeque;
use std::sync::Mutex;

/// Number of threads: `requested`, or the machine's parallelism, never more than `jobs`.
pub fn thread_count(requested: Option<usize>, jobs: usize) -> usize {
    let n = requested.filter(|n| *n > 0).unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1));
    n.min(jobs).max(1)
}

/// Runs `f` on every job, `threads` at a time, and returns the results in job order. `init` builds the per-thread
/// state on the worker thread (so it may hold non-`Send` values).
pub fn par_map<T, S, R>(jobs: Vec<T>, threads: usize, init: impl Fn() -> S + Sync, f: impl Fn(&mut S, T) -> R + Sync) -> Vec<R>
where
    T: Send,
    R: Send,
{
    let n = jobs.len();
    let queue: Mutex<VecDeque<(usize, T)>> = Mutex::new(jobs.into_iter().enumerate().collect());
    let results: Mutex<Vec<Option<R>>> = Mutex::new((0..n).map(|_| None).collect());
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| {
                let mut state = init();
                loop {
                    let job = queue.lock().ok().and_then(|mut q| q.pop_front());
                    let Some((i, job)) = job else { break };
                    let r = f(&mut state, job);
                    if let Ok(mut res) = results.lock() {
                        res[i] = Some(r);
                    }
                }
            });
        }
    });
    results.into_inner().unwrap_or_default().into_iter().map(|r| r.expect("job completed")).collect()
}
