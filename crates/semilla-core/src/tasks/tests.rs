use super::*;

// rule+ R96.6-1
#[test]
fn the_wait_of_a_task_comes_from_the_seed_and_has_a_limit() {
    // The same seed, task, and count give the same wait; the waits are not all equal.
    assert_eq!(delay_of(7, "build", 3), delay_of(7, "build", 3));
    let waits: std::collections::BTreeSet<Duration> = (0..50).map(|count| delay_of(7, "build", count)).collect();
    assert!(waits.len() > 5, "{waits:?}");
    assert!(waits.iter().all(|wait| *wait <= Duration::from_millis(MOST_DELAY_MS)));
}

// rule- R96.6-1
#[test]
fn another_seed_gives_other_waits() {
    let one: Vec<Duration> = (0..20).map(|count| delay_of(1, "read", count)).collect();
    let two: Vec<Duration> = (0..20).map(|count| delay_of(2, "read", count)).collect();
    assert_ne!(one, two);
}

// rule+ R96.1-2
#[test]
fn a_second_reader_of_a_key_waits_and_gets_the_result_of_the_first() {
    let keyed: Keyed<String, usize> = Keyed::new();
    let runs = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let found: Result<usize, String> = keyed.get_or_run(&"k".to_string(), || {
                    std::thread::sleep(Duration::from_millis(20));
                    Ok(runs.fetch_add(1, Ordering::SeqCst) + 10)
                });
                assert_eq!(found, Ok(10));
            });
        }
    });
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

// rule- R96.1-2
#[test]
fn a_failed_task_keeps_no_result_and_another_key_is_not_stopped() {
    let keyed: Keyed<String, usize> = Keyed::new();
    let failed: Result<usize, String> = keyed.get_or_run(&"a".to_string(), || Err("no build".to_string()));
    assert_eq!(failed, Err("no build".to_string()));
    // Another key does not read the failed task: it runs.
    assert_eq!(keyed.get_or_run(&"b".to_string(), || Ok::<usize, String>(2)), Ok(2));
    // The next reader of the failed key runs the task again.
    assert_eq!(keyed.get_or_run(&"a".to_string(), || Ok::<usize, String>(3)), Ok(3));
}

// rule+ R96.7-1
#[test]
fn the_time_line_has_each_run_in_the_order_of_the_starts() {
    let ms = Duration::from_millis;
    let lines = line_texts(vec![
        ("b build", ms(300), ms(900)),
        ("a load", ms(100), ms(200)),
        ("c read", ms(300), ms(400)),
    ]);
    assert_eq!(
        lines,
        [
            "[timing] task a load: from 0.100 s to 0.200 s",
            "[timing] task b build: from 0.300 s to 0.900 s",
            "[timing] task c read: from 0.300 s to 0.400 s"
        ]
    );
}

// rule- R96.7-1
// rule- R99.7-1
#[test]
fn with_no_timing_lines_a_task_has_no_run_on_the_time_line() {
    if !crate::timing::enabled() {
        assert!(span("a task").is_none());
    }
    assert_eq!(line_texts(Vec::new()), [] as [std::string::String; 0]);
}

// [R99.5-1] Each job runs on a thread of the pool (at most `pool_size` threads for a call),
// and the results come in the order of the jobs, not in the order of their ends.
// rule+ R99.5-1
#[test]
fn the_jobs_run_on_the_threads_of_the_pool_and_give_their_results_in_order() {
    type Found = (usize, String, bool);
    let make = |count: usize| {
        (0..count).map(move |at| {
            move || -> Found {
                // A later job ends first.
                std::thread::sleep(Duration::from_millis(((count - at) % 4) as u64 * 5));
                (at, std::thread::current().name().unwrap_or_default().to_string(), on_pool_thread())
            }
        })
    };
    for _ in 0..2 {
        let found: Vec<Found> = run_all(make(12)).into_iter().map(|done| done.unwrap()).collect();
        assert_eq!(found.iter().map(|(at, _, _)| *at).collect::<Vec<_>>(), (0..12).collect::<Vec<_>>());
        assert!(found.iter().all(|(_, _, pool)| *pool));
        // The threads are the threads of the pool: the same names in each run.
        let names: std::collections::BTreeSet<String> = found.iter().map(|(_, name, _)| name.clone()).collect();
        let allowed: std::collections::BTreeSet<String> = (0..pool_size()).map(|index| format!("semilla-task-{index}")).collect();
        assert!(names.is_subset(&allowed), "{names:?}");
    }
    assert!(!on_pool_thread());
}

// [R99.5-1] A job of a job runs at once on its thread (a job never waits for the pool), and
// a job that panics stops only itself.
// rule- R99.5-1
#[test]
fn a_job_of_a_job_runs_at_once_and_a_panic_stops_only_its_job() {
    let wait = Duration::from_secs(60);
    let outer = submit(move || {
        let inner = submit(|| (on_pool_thread(), std::thread::current().id()));
        (inner.recv_timeout(wait).ok().and_then(Result::ok), std::thread::current().id())
    });
    let (inner, thread) = outer.recv_timeout(wait).expect("the pool stopped").unwrap();
    assert_eq!(inner, Some((true, thread)));
    let failed = submit(|| -> usize { panic!("a job that fails") });
    assert!(failed.recv_timeout(wait).expect("the pool stopped").is_err());
    let next = submit(|| 7usize);
    assert_eq!(next.recv_timeout(wait).expect("the pool stopped").unwrap(), 7);
}

// [R99.5-1] The jobs of `submit` and of `run_all` share the limit of the pool: at most
// `pool_size` jobs run at the same time.
#[test]
fn at_most_the_size_of_the_pool_of_jobs_run_at_the_same_time() {
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let job = |running: Arc<AtomicUsize>, most: Arc<AtomicUsize>| {
        move || {
            most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(5));
            running.fetch_sub(1, Ordering::SeqCst);
        }
    };
    let submitted: Vec<_> = (0..pool_size() * 2).map(|_| submit(job(running.clone(), most.clone()))).collect();
    let all = run_all((0..pool_size() * 3).map(|_| job(running.clone(), most.clone())));
    assert!(all.iter().all(Result::is_ok));
    let wait = Duration::from_secs(60);
    assert!(
        submitted
            .iter()
            .all(|receiver| receiver.recv_timeout(wait).is_ok_and(|done| done.is_ok()))
    );
    let seen = most.load(Ordering::SeqCst);
    assert!(
        (1..=pool_size()).contains(&seen),
        "{seen} jobs at the same time, the pool has {}",
        pool_size()
    );
    assert_eq!(running.load(Ordering::SeqCst), 0);
}

// [R99.5-1] A job that starts jobs while each slot of the pool is in use does not wait: its
// jobs run at once on its own thread, in their order.
#[test]
fn a_job_that_starts_jobs_while_the_pool_is_full_ends() {
    type Found = (Vec<(usize, bool)>, Option<usize>);
    // The outer `run_all` runs on a thread that is not a thread of the pool, so its jobs
    // take each slot.
    let (sender, outer) = channel();
    std::thread::spawn(move || {
        let found = run_all((0..pool_size()).map(|at| {
            move || {
                let thread = std::thread::current().id();
                let inner: Vec<(usize, bool)> = run_all((0..3).map(|step| move || (at * 10 + step, std::thread::current().id() == thread)))
                    .into_iter()
                    .map(|done| done.unwrap())
                    .collect();
                let submitted = submit(move || at).recv().ok().and_then(Result::ok);
                (inner, submitted)
            }
        }))
        .into_iter()
        .map(|done| done.unwrap())
        .collect::<Vec<_>>();
        let _ = sender.send(found);
    });
    let found = outer.recv_timeout(Duration::from_secs(60)).expect("a job waits for the pool");
    let expected: Vec<Found> = (0..pool_size())
        .map(|at| ((0..3).map(|step| (at * 10 + step, true)).collect(), Some(at)))
        .collect();
    assert_eq!(found, expected);
}

// rule+ R96.5-1
// rule- R96.5-1
#[test]
fn a_build_that_runs_limits_the_threads_of_a_task() {
    let most = NonZeroUsize::new(64).expect("64 is not zero");
    // Negative: with no build, a task has its own count.
    if !building() {
        assert_eq!(threads(most), most);
    }
    let build = Building::start();
    let cpus = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    assert_eq!(limit().get(), if cpus < 3 { 1 } else { cpus / 3 });
    assert_eq!(threads(most), limit().min(most));
    assert!(building());
    drop(build);
}
