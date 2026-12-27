//! The work on many files, on all threads of the computer.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};

use semilla_core::tasks;

/// Jobs with no order between them.
pub(super) struct Jobs<'j, T>(pub(super) &'j [T]);

impl<T: Sync> Jobs<'_, T> {
    /// The result of each job, in no fixed order. A free thread takes the next job, so a large
    /// job at the end does not wait: put the large jobs first.
    pub(super) fn run<R: Send>(&self, job: impl Fn(&T) -> R + Sync) -> Vec<R> {
        // Each thread takes a different number, and no other data depends on the number.
        let next = AtomicUsize::new(0);
        let work = || -> Vec<R> {
            std::iter::from_fn(|| self.0.get(next.fetch_add(1, Ordering::Relaxed)))
                .map(&job)
                .collect()
        };
        let threads = tasks::threads(std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN));
        std::thread::scope(|scope| {
            let threads: Vec<_> = (0..threads.get()).map(|_| scope.spawn(work)).collect();
            let results = threads
                .into_iter()
                .map(|thread| thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
            results.flatten().collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Jobs;

    #[test]
    fn each_job_runs_one_time() {
        let jobs: Vec<usize> = (0..100).collect();
        let mut results = Jobs(&jobs).run(|job| job * 2);
        results.sort_unstable();
        assert_eq!(results, jobs.iter().map(|job| job * 2).collect::<Vec<_>>());
    }
}
