//! Parallelism: the one place that decides how a run is scheduled.
//!
//! Charton's heavy paths are map/reduce over a column or a row range. Keeping
//! the scheduling here means the renderers, scales and transforms never name a
//! thread or a pool.
//!
//! The primitive set and the scoped budget follow the shapes rayon offered
//! (`map`/`filter_map`/`fold`+`reduce` and `scope`), which this module replaced.
//!
//! A chart installs its budget with [`enter_scope`]; the primitives read it and
//! fall back to a single worker otherwise. Chunks are reduced in index order,
//! so the output never depends on the worker count.

use std::cell::Cell;

/// Below this many items, spawning workers costs more than it saves.
const MIN_PARALLEL_LEN: usize = 16_384;

/// How many workers a run may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Threads {
    /// All available cores.
    Auto,
    /// At most `n` workers, clamped to what the machine offers.
    Fixed(usize),
}

impl Threads {
    /// The budget used when no scope is installed.
    const SERIAL: Self = Self::Fixed(1);

    /// Map a user-facing count (`0` = auto) onto a budget.
    pub(crate) const fn from_count(n: usize) -> Self {
        if n == 0 { Self::Auto } else { Self::Fixed(n) }
    }

    /// The number of workers this budget allows right now.
    fn worker_count(self) -> usize {
        // A single-threaded target cannot spawn a worker.
        if cfg!(target_arch = "wasm32") {
            return 1;
        }
        let available = std::thread::available_parallelism().map_or(1, |v| v.get());
        match self {
            Self::Auto => available,
            Self::Fixed(n) => n.clamp(1, available),
        }
    }
}

thread_local! {
    /// The budget of the innermost active scope on this thread.
    static AMBIENT: Cell<Option<Threads>> = const { Cell::new(None) };
}

/// The budget in force on this thread.
fn active_threads() -> Threads {
    AMBIENT.with(Cell::get).unwrap_or(Threads::SERIAL)
}

/// Installs `setting` until the guard is dropped, then restores the previous
/// budget. `None` inherits the current one.
pub(crate) fn enter_scope(setting: Option<Threads>) -> EnterGuard {
    match setting {
        Some(budget) => {
            let previous = AMBIENT.with(|cell| cell.replace(Some(budget)));
            EnterGuard {
                previous,
                installed: true,
            }
        }
        None => EnterGuard {
            previous: None,
            installed: false,
        },
    }
}

/// Restores the previous budget when dropped.
pub(crate) struct EnterGuard {
    previous: Option<Threads>,
    installed: bool,
}

impl Drop for EnterGuard {
    fn drop(&mut self) {
        if self.installed {
            let previous = self.previous;
            AMBIENT.with(|cell| cell.set(previous));
        }
    }
}

/// Contiguous chunks of `0..n`, or `None` when the run should stay serial.
///
/// `None` lets the primitives take their serial path directly, without the
/// chunk vectors or the second allocation.
fn chunk_ranges(n: usize) -> Option<Vec<(usize, usize)>> {
    let threads = active_threads().worker_count();
    if threads <= 1 || n < MIN_PARALLEL_LEN {
        return None;
    }
    // One chunk per worker, of near-equal item count.
    let chunk = n.div_ceil(threads);
    Some(
        (0..n)
            .step_by(chunk)
            .map(|start| (start, (start + chunk).min(n)))
            .collect(),
    )
}

/// Runs `work` on each range, returning one result per range in order.
///
/// `ranges` always has at least two entries.
fn run_ranges<A, F>(ranges: Vec<(usize, usize)>, work: F) -> Vec<A>
where
    A: Send,
    F: Fn(usize, usize) -> A + Sync,
{
    std::thread::scope(|scope| {
        // The first chunk runs on the calling thread; the rest borrow `work`.
        let mut handles = Vec::with_capacity(ranges.len() - 1);
        for &(start, end) in &ranges[1..] {
            let work = &work;
            handles.push(scope.spawn(move || work(start, end)));
        }

        let mut results = Vec::with_capacity(ranges.len());
        results.push(work(ranges[0].0, ranges[0].1));
        for handle in handles {
            match handle.join() {
                Ok(value) => results.push(value),
                Err(payload) => std::panic::resume_unwind(payload),
            }
        }
        results
    })
}

/// `input.iter().map(f).collect()`, in order, possibly across workers.
pub(crate) fn map_collect<T, U, F>(input: &[T], f: F) -> Vec<U>
where
    T: Sync,
    U: Send,
    F: Fn(&T) -> U + Sync,
{
    map_collect_indexed(input.len(), |i| f(&input[i]))
}

/// `(0..n).map(f).collect()`, in order, possibly across workers.
pub(crate) fn map_collect_indexed<U, F>(n: usize, f: F) -> Vec<U>
where
    U: Send,
    F: Fn(usize) -> U + Sync,
{
    let Some(ranges) = chunk_ranges(n) else {
        return (0..n).map(f).collect();
    };
    run_ranges(ranges, |start, end| {
        (start..end).map(&f).collect::<Vec<U>>()
    })
    .into_iter()
    .flatten()
    .collect()
}

/// `input.iter().filter_map(f).collect()`, in order, possibly across workers.
pub(crate) fn filter_map_collect<T, U, F>(input: &[T], f: F) -> Vec<U>
where
    T: Sync,
    U: Send,
    F: Fn(&T) -> Option<U> + Sync,
{
    filter_map_collect_indexed(input.len(), |i| f(&input[i]))
}

/// `(0..n).filter_map(f).collect()`, in order, possibly across workers.
pub(crate) fn filter_map_collect_indexed<U, F>(n: usize, f: F) -> Vec<U>
where
    U: Send,
    F: Fn(usize) -> Option<U> + Sync,
{
    let Some(ranges) = chunk_ranges(n) else {
        return (0..n).filter_map(f).collect();
    };
    run_ranges(ranges, |start, end| {
        (start..end).filter_map(&f).collect::<Vec<U>>()
    })
    .into_iter()
    .flatten()
    .collect()
}

/// `(0..n).fold(init, fold)`, reduced across chunks in index order.
///
/// The ordered reduction keeps the result independent of the worker count;
/// `reduce` must be associative.
pub(crate) fn map_reduce_indexed<A, I, F, R>(n: usize, init: I, fold: F, reduce: R) -> A
where
    A: Send,
    I: Fn() -> A + Sync,
    F: Fn(A, usize) -> A + Sync,
    R: Fn(A, A) -> A,
{
    let Some(ranges) = chunk_ranges(n) else {
        let mut acc = init();
        for i in 0..n {
            acc = fold(acc, i);
        }
        return acc;
    };

    let init = &init;
    let fold = &fold;
    let parts = run_ranges(ranges, |start, end| {
        let mut acc = init();
        for i in start..end {
            acc = fold(acc, i);
        }
        acc
    });

    let mut parts = parts.into_iter();
    let first = parts
        .next()
        .expect("a parallel run yields at least one chunk");
    parts.fold(first, reduce)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `f` with an explicit budget, restoring the previous one after.
    fn with_budget<R>(threads: Threads, f: impl FnOnce() -> R) -> R {
        let _guard = enter_scope(Some(threads));
        f()
    }

    #[test]
    fn a_scope_restores_the_previous_budget() {
        assert_eq!(active_threads(), Threads::SERIAL);
        with_budget(Threads::Fixed(3), || {
            assert_eq!(active_threads(), Threads::Fixed(3));
            with_budget(Threads::Auto, || {
                assert_eq!(active_threads(), Threads::Auto)
            });
            assert_eq!(active_threads(), Threads::Fixed(3));
        });
        assert_eq!(active_threads(), Threads::SERIAL);
    }

    #[test]
    fn none_inherits_instead_of_resetting() {
        with_budget(Threads::Fixed(2), || {
            let _inherit = enter_scope(None);
            assert_eq!(active_threads(), Threads::Fixed(2));
        });
        assert_eq!(active_threads(), Threads::SERIAL);
    }

    #[test]
    fn map_collect_is_ordered_regardless_of_workers() {
        let input: Vec<usize> = (0..50_000).collect();
        let serial = with_budget(Threads::Fixed(1), || {
            map_collect(&input, |v| (*v as f64) * 1.5)
        });
        let parallel = with_budget(Threads::Fixed(4), || {
            map_collect(&input, |v| (*v as f64) * 1.5)
        });
        assert_eq!(serial, parallel);
        assert_eq!(serial.len(), input.len());
    }

    #[test]
    fn filter_map_collect_is_ordered_regardless_of_workers() {
        let input: Vec<usize> = (0..50_000).collect();
        let serial = with_budget(Threads::Fixed(1), || {
            filter_map_collect(&input, |v| v.is_multiple_of(7).then_some(*v))
        });
        let parallel = with_budget(Threads::Fixed(4), || {
            filter_map_collect(&input, |v| v.is_multiple_of(7).then_some(*v))
        });
        assert_eq!(serial, parallel);
    }

    #[test]
    fn map_reduce_is_stable_regardless_of_workers() {
        // A non-commutative fold: chunk order is the only thing that makes the
        // result well defined, and it must not depend on the worker count.
        let n = 50_000;
        let fold = |acc: String, i: usize| {
            let mut acc = acc;
            if i.is_multiple_of(1_000) {
                acc.push(char::from(b'a' + (i % 26) as u8));
            }
            acc
        };
        let serial = with_budget(Threads::Fixed(1), || {
            map_reduce_indexed(n, String::new, fold, |mut a, b| {
                a.push_str(&b);
                a
            })
        });
        let parallel = with_budget(Threads::Fixed(4), || {
            map_reduce_indexed(n, String::new, fold, |mut a, b| {
                a.push_str(&b);
                a
            })
        });
        assert_eq!(serial, parallel);
    }
}
