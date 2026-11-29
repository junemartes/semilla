//! The tasks of a step (design 96). A step is one graph of tasks: a task starts when its inputs
//! exist, and the builds run while Semilla does the work that does not read their results.
//!
//! This module has the parts that each task uses:
//!
//! - [`Keyed`]: one result for each key, made one time. A second reader of a key waits for the
//!   first one, and a failed task stops only its readers (R96.1-2).
//! - [`delay`]: the test mode of R96.6-1. Each task waits a random time from a seed before it
//!   starts, so a test can run each case with another order of the tasks.
//! - [`Building`] and [`threads`]: the share of the CPUs (R96.5-1). While a build runs, the tasks
//!   of Semilla use a limited count of threads.
//! - [`span`]: the time line of the tasks for the timing lines (R96.7-1).

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// [R96.6-1] The variable of the test mode: a number (the seed). With it, each task waits a
/// random time from the seed before it starts. The variable changes no result.
pub const DELAY_ENV: &str = "SEMILLA_TASK_DELAY";

/// [R96.6-1] The longest wait of a task in the test mode.
const MOST_DELAY_MS: u64 = 40;

/// The seed of the test mode, read one time.
fn seed() -> Option<u64> {
    static SEED: OnceLock<Option<u64>> = OnceLock::new();
    *SEED.get_or_init(|| std::env::var(DELAY_ENV).ok().and_then(|text| text.trim().parse::<u64>().ok()))
}

/// The FNV-1a hash of a text.
fn fnv(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// A step of the generator `splitmix64`.
fn mix(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

/// [R96.6-1] The wait of the test mode for the task `task` with the seed `seed`, and the count
/// of the tasks that started before it in this process.
#[must_use]
pub fn delay_of(seed: u64, task: &str, count: u64) -> Duration {
    Duration::from_millis(mix(seed ^ fnv(task) ^ mix(count)) % (MOST_DELAY_MS + 1))
}

/// [R96.6-1] In the test mode, waits a random time before the task `task` starts. With no seed,
/// it does nothing.
pub fn delay(task: &str) {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let Some(seed) = seed() else { return };
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    std::thread::sleep(delay_of(seed, task, count));
}

/// [R96.1-2] One result for each key, made one time. The first reader of a key runs the task;
/// a reader that comes while the task runs waits for its end. A result that is `Ok` stays for
/// each later reader. A failed task keeps no result: it stops only the readers that wait for it
/// now, and the next reader runs the task again (the behavior of a task with no shared result).
pub struct Keyed<K, T> {
    slots: Mutex<BTreeMap<K, Arc<Mutex<Option<T>>>>>,
}

impl<K, T> std::fmt::Debug for Keyed<K, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Keyed")
    }
}

impl<K: Ord + Clone, T: Clone> Default for Keyed<K, T> {
    fn default() -> Self {
        Keyed {
            slots: Mutex::new(BTreeMap::new()),
        }
    }
}

impl<K: Ord + Clone, T: Clone> Keyed<K, T> {
    #[must_use]
    pub const fn new() -> Self {
        Keyed {
            slots: Mutex::new(BTreeMap::new()),
        }
    }

    /// The result of the key: the kept result, or the result of `run` (the task) now. Only one
    /// reader of a key runs `run` at a time.
    ///
    /// # Errors
    /// Returns the error of `run`, or the kept error of the key.
    pub fn get_or_run<E>(&self, key: &K, run: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let slot = self
            .slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(key.clone())
            .or_default()
            .clone();
        let mut kept = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(found) = kept.as_ref() {
            return Ok(found.clone());
        }
        let made = run()?;
        *kept = Some(made.clone());
        Ok(made)
    }

    /// Runs `run` while no other reader of the key runs a task of the key. A reader that comes
    /// later waits for the end of `run`. The value of `run` is not kept.
    pub fn alone<R>(&self, key: &K, run: impl FnOnce() -> R) -> R {
        let slot = self
            .slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(key.clone())
            .or_default()
            .clone();
        let _kept = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        run()
    }

    /// Removes each kept result (for a test).
    pub fn clear(&self) {
        self.slots.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    }
}

/// [R96.5-1] The count of the builds that run now in this process.
static BUILDS: AtomicUsize = AtomicUsize::new(0);

/// [R96.5-1] A build that runs: while one exists, the tasks of Semilla use at most
/// [`limit`] threads.
pub struct Building;

impl Building {
    pub fn start() -> Building {
        BUILDS.fetch_add(1, Ordering::SeqCst);
        Building
    }
}

impl Drop for Building {
    fn drop(&mut self) {
        BUILDS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// True if a build runs now in this process.
pub fn building() -> bool {
    BUILDS.load(Ordering::SeqCst) > 0
}

/// [R96.5-1] The most threads of the tasks of Semilla while a build runs: a third of the CPUs of
/// this process, and at least one. Cargo uses the other CPUs.
#[must_use]
pub fn limit() -> NonZeroUsize {
    let cpus = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    NonZeroUsize::new(cpus / 3).unwrap_or(NonZeroUsize::MIN)
}

/// [R96.5-1] The count of threads for a task of Semilla that can use `most` threads: the limit
/// while a build runs, else `most`.
#[must_use]
pub fn threads(most: NonZeroUsize) -> NonZeroUsize {
    if building() { most.min(limit()) } else { most }
}

std::thread_local! {
    /// [R99.5-1] True on a thread that runs jobs of the pool.
    static IN_POOL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [R99.5-1] The most jobs of the pool that run at the same time in this process: the CPU share
/// of R96.5-1 ([`limit`]). The count is fixed for the process.
#[must_use]
pub fn pool_size() -> usize {
    limit().get()
}

/// [R99.5-1] A request to the keeper of the slots of the pool.
enum Request {
    /// A job waits for a slot. The keeper sends one value on the channel when the job has a slot.
    Take(Sender<()>),
    /// A job ended and gives its slot back.
    Give,
}

/// [R99.5-1] The keeper of the slots of the pool: the count of the free slots, and the jobs that
/// wait for a slot, in the order of their requests. One thread owns it, so it needs no lock.
struct Keeper {
    free: usize,
    waiting: VecDeque<Sender<()>>,
}

impl Keeper {
    /// The channel to the keeper of this process. The keeper thread starts at the first request
    /// with [`pool_size`] free slots. If the thread cannot start, each request fails at once, and
    /// a job does not wait.
    fn channel() -> &'static Sender<Request> {
        static KEEPER: OnceLock<Sender<Request>> = OnceLock::new();
        KEEPER.get_or_init(|| {
            let (sender, requests) = channel();
            let keeper = Keeper {
                free: pool_size(),
                waiting: VecDeque::new(),
            };
            let _ = std::thread::Builder::new()
                .name("semilla-task-slots".to_string())
                .spawn(move || keeper.keep(requests));
            sender
        })
    }

    /// Answers each request while the process lives.
    fn keep(mut self, requests: Receiver<Request>) {
        for request in requests {
            self.answer(request);
        }
    }

    fn answer(&mut self, request: Request) {
        match request {
            Request::Take(waiter) => self.waiting.push_back(waiter),
            // Each give follows the take of its slot, so `free` stays at most `pool_size`.
            Request::Give => self.free += 1,
        }
        self.serve();
    }

    /// Gives each free slot to the next job that waits. A waiter that stopped gets no slot.
    fn serve(&mut self) {
        while self.free > 0
            && let Some(waiter) = self.waiting.pop_front()
        {
            // The condition of the loop gives `free > 0`.
            self.free -= usize::from(waiter.send(()).is_ok());
        }
    }
}

/// [R99.5-1] One slot of the pool. The end of the value gives the slot back.
struct Slot;

impl Slot {
    /// Waits for a free slot.
    fn take() -> Slot {
        let (waiter, granted) = channel();
        // A failed send drops `waiter`, so the wait ends at once.
        let _ = Keeper::channel().send(Request::Take(waiter));
        let _ = granted.recv();
        Slot
    }

    /// Runs `job` with a slot of the pool. A panic of the job is the `Err` of the result.
    fn run<T>(job: impl FnOnce() -> T) -> std::thread::Result<T> {
        let _slot = Slot::take();
        caught(job)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let _ = Keeper::channel().send(Request::Give);
    }
}

/// [R99.5-1] Runs one job: a panic of the job is the `Err` of the result.
fn caught<T>(job: impl FnOnce() -> T) -> std::thread::Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
}

/// [R99.5-1] The result channel of one job.
type Done<T> = Sender<std::thread::Result<T>>;

/// [R99.5-1] The thread of one job of [`submit`]. The job comes through `take` after the start
/// of the thread.
struct Submitted<J, T> {
    take: Receiver<(J, Done<T>)>,
}

impl<J: FnOnce() -> T, T> Submitted<J, T> {
    fn run(self) {
        IN_POOL.with(|flag| flag.set(true));
        let Ok((job, done)) = self.take.recv() else { return };
        let _ = done.send(Slot::run(job));
    }
}

/// [R99.5-1] Runs `job` on a thread of its own, and gives a receiver of its result (`Err`: the
/// job panicked). The job waits for a slot of the pool. A job that a job of the pool starts runs
/// at once on the thread of that job, with its slot: a job never waits for the pool, so the pool
/// cannot stop itself. If the thread cannot start, the job runs at once on the caller.
pub fn submit<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Receiver<std::thread::Result<T>> {
    let (done, receiver) = channel();
    if on_pool_thread() {
        let _ = done.send(caught(job));
        return receiver;
    }
    // The job goes to its thread after the start, so a failed start keeps the job here.
    let (give, take) = channel();
    let thread = Submitted { take };
    match std::thread::Builder::new().name("semilla-task".to_string()).spawn(move || thread.run()) {
        Ok(_) => {
            let _ = give.send((job, done));
        }
        Err(_) => {
            let _ = done.send(caught(job));
        }
    }
    receiver
}

/// [R99.5-1] Runs each job on the pool, and gives the results in the order of the jobs: the
/// order of the result does not depend on the order in which the jobs end. The call starts at
/// most [`pool_size`] threads, and each job waits for a slot of the pool. On a thread of the
/// pool, the jobs run at once on that thread, in their order.
pub fn run_all<T: Send + 'static>(jobs: impl IntoIterator<Item = impl FnOnce() -> T + Send + 'static>) -> Vec<std::thread::Result<T>> {
    if on_pool_thread() {
        return jobs.into_iter().map(caught).collect();
    }
    let jobs: Vec<_> = jobs.into_iter().collect();
    std::thread::scope(|scope| Dispatch::new(jobs).run(scope))
}

/// [R99.5-1] True if the thread of the caller runs jobs of the pool.
#[must_use]
pub fn on_pool_thread() -> bool {
    IN_POOL.with(std::cell::Cell::get)
}

/// [R99.5-1] The request of a worker of [`run_all`] for its next job, with the result of its
/// last job.
struct Ask<J, T> {
    reply: Sender<(usize, J)>,
    done: Option<(usize, std::thread::Result<T>)>,
}

/// [R99.5-1] A thread of [`run_all`]: it asks the caller for each job.
struct Worker<J, T> {
    asks: Sender<Ask<J, T>>,
}

impl<J: FnOnce() -> T, T> Worker<J, T> {
    /// Runs the jobs that the caller gives, until no job is left.
    fn work(self) {
        IN_POOL.with(|flag| flag.set(true));
        let mut done = None;
        while let Some((index, job)) = self.ask(done.take()) {
            done = Some((index, Slot::run(job)));
        }
    }

    /// Gives the result of the last job, and waits for the next job.
    fn ask(&self, done: Option<(usize, std::thread::Result<T>)>) -> Option<(usize, J)> {
        let (reply, answer) = channel();
        self.asks.send(Ask { reply, done }).ok()?;
        answer.recv().ok()
    }
}

/// [R99.5-1] The caller side of [`run_all`]: it owns the jobs that no worker has, and the
/// result of each job by its position.
struct Dispatch<J, T> {
    jobs: std::iter::Enumerate<std::vec::IntoIter<J>>,
    results: Vec<Option<std::thread::Result<T>>>,
}

impl<J: FnOnce() -> T + Send, T: Send> Dispatch<J, T> {
    fn new(jobs: Vec<J>) -> Self {
        Dispatch {
            results: jobs.iter().map(|_| None).collect(),
            jobs: jobs.into_iter().enumerate(),
        }
    }

    /// Gives each job to the next worker that asks, and then runs on the caller each job that no
    /// worker took (only if no worker started).
    fn run<'scope>(mut self, scope: &'scope std::thread::Scope<'scope, '_>) -> Vec<std::thread::Result<T>>
    where
        J: 'scope,
        T: 'scope,
    {
        let count = pool_size().min(self.results.len());
        for ask in Self::start(scope, count) {
            self.answer(ask);
        }
        let Dispatch { jobs, mut results } = self;
        jobs.for_each(|(index, job)| results[index] = Some(caught(job)));
        results
            .into_iter()
            .map(|result| result.unwrap_or_else(|| Err(Box::new("a job of the pool stopped"))))
            .collect()
    }

    /// Starts `count` workers, and gives the channel of their requests. The channel ends when
    /// each worker ends.
    fn start<'scope>(scope: &'scope std::thread::Scope<'scope, '_>, count: usize) -> Receiver<Ask<J, T>>
    where
        J: 'scope,
        T: 'scope,
    {
        let (asks, requests) = channel();
        (0..count).for_each(|index| {
            let worker = Worker { asks: asks.clone() };
            let _ = std::thread::Builder::new()
                .name(format!("semilla-task-{index}"))
                .spawn_scoped(scope, move || worker.work());
        });
        requests
    }

    /// Keeps the result of the worker, and gives it the next job. With no job left, the end of
    /// `ask` ends the worker.
    fn answer(&mut self, ask: Ask<J, T>) {
        if let Some((index, result)) = ask.done {
            self.results[index] = Some(result);
        }
        if let Some(next) = self.jobs.next() {
            let _ = ask.reply.send(next);
        }
    }
}

/// The start of the time line of this process.
fn origin() -> Instant {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    *ORIGIN.get_or_init(Instant::now)
}

/// [R96.7-1] Starts the time line of the tasks (the first call fixes the start).
pub fn start_line() {
    let _ = origin();
}

/// [R96.7-1] The runs of the tasks of this process: the name, the start, and the end.
static LINE: Mutex<Vec<(&'static str, Duration, Duration)>> = Mutex::new(Vec::new());

/// [R96.7-1] One run of a task on the time line. The end of the value ends the run.
pub struct Span {
    name: &'static str,
    started: Duration,
}

/// [R96.7-1] Starts one run of the task `name` on the time line. With no timing lines, the
/// run is not kept.
#[must_use]
pub fn span(name: &'static str) -> Option<Span> {
    crate::timing::enabled().then(|| Span {
        name,
        started: origin().elapsed(),
    })
}

impl Drop for Span {
    fn drop(&mut self) {
        let ended = origin().elapsed();
        LINE.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((self.name, self.started, ended));
    }
}

/// [R96.7-1] Puts one run of a phase on the time line: from `started` to now.
pub fn add_run(name: &'static str, started: Instant) {
    let start = started.saturating_duration_since(origin());
    LINE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push((name, start, origin().elapsed()));
}

/// [R96.7-1] Prints one timing line for each run of a task, in the order of the starts, and
/// starts a new time line.
pub fn print_line() {
    let runs = std::mem::take(&mut *LINE.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    if !crate::timing::enabled() {
        return;
    }
    for line in line_texts(runs) {
        eprintln!("{line}");
    }
}

/// [R96.7-1] The lines of the time line: one line for each run, in the order of the starts (a
/// start of two runs has the order of the names).
fn line_texts(mut runs: Vec<(&'static str, Duration, Duration)>) -> Vec<String> {
    runs.sort_by_key(|(name, start, _)| (*start, *name));
    runs.into_iter()
        .map(|(name, start, end)| format!("[timing] task {name}: from {:.3} s to {:.3} s", start.as_secs_f64(), end.as_secs_f64()))
        .collect()
}

#[cfg(test)]
mod tests;
