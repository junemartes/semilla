//! The tests of the start of a build: no build process starts with `fork`, the launcher sets
//! each part of the set-up, and a start that does not end gives an error at the time limit.

use super::{BuildCommand, Sandbox, run_and_stop};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

/// The count of the `fork` calls of this test process, from a `pthread_atfork` handler.
static FORKS: AtomicUsize = AtomicUsize::new(0);
/// True while the child handler takes [`HELD`].
static ARMED: AtomicBool = AtomicBool::new(false);
/// A lock that a different thread holds during the start of a build.
static HELD: std::sync::Mutex<()> = std::sync::Mutex::new(());

extern "C" fn count_fork() {
    FORKS.fetch_add(1, Ordering::SeqCst);
}

/// A child handler with the shape of the handler of a library: it takes a lock. In a copy of a
/// process with more than one thread, a lock that a different thread holds stays locked.
extern "C" fn take_lock() {
    if ARMED.load(Ordering::SeqCst) {
        let _held = HELD.lock();
    }
}

/// A build starts while a different thread holds a lock that a `pthread_atfork` handler takes,
/// and no build process starts with `fork`. With a `fork`, the copy waits for the lock forever.
#[test]
fn a_lock_of_a_different_thread_does_not_stop_the_start_of_a_build() {
    // SAFETY: the two handlers take no argument and return nothing, as `pthread_atfork` needs.
    assert_eq!(unsafe { libc::pthread_atfork(Some(count_fork), None, Some(take_lock)) }, 0);
    let (held, holding) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let _guard = HELD.lock().unwrap();
        held.send(()).unwrap();
        let _ = released.recv_timeout(Duration::from_secs(30));
    });
    holding.recv().unwrap();
    ARMED.store(true, Ordering::SeqCst);
    let forks = FORKS.load(Ordering::SeqCst);
    let (sender, result) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let output = Sandbox::default().command("/bin/true").map(|mut command| run_and_stop(&mut command));
        let _ = sender.send(output.map(|output| output.map(|output| output.status.success()).map_err(|error| error.to_string())));
    });
    let result = result.recv_timeout(Duration::from_secs(20));
    ARMED.store(false, Ordering::SeqCst);
    release.send(()).unwrap();
    holder.join().unwrap();
    assert!(matches!(result, Ok(Ok(Ok(true)))), "the build starts and ends: {result:?}");
    assert_eq!(FORKS.load(Ordering::SeqCst), forks, "no build process starts with fork");
}

/// The bits of the exit code of the child of [`the_launcher_sets_each_part_of_the_set_up`]: one
/// bit for each part that is missing.
fn missing_parts() -> i32 {
    use std::os::unix::fs::MetadataExt;
    let exe = std::fs::metadata(std::env::current_exe().unwrap()).unwrap();
    let open = std::env::var("SEMILLA_TEST_OPEN_FILE").unwrap().parse::<libc::c_int>().unwrap();
    // SAFETY: `stat` is plain data that the calls write.
    let (mut input, mut file): (libc::stat, libc::stat) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
    // SAFETY: each call reads a flag of this process or the state of a descriptor. `input` and
    // `file` live until the calls return.
    let parts = unsafe {
        [
            libc::prctl(libc::PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) == 1,
            libc::prctl(libc::PR_GET_SECCOMP, 0, 0, 0, 0) == 2,
            libc::getpgrp() == libc::getpid(),
            libc::fstat(open, &raw mut file) != 0 || file.st_ino != exe.ino(),
            libc::fstat(libc::STDIN_FILENO, &raw mut input) == 0 && input.st_rdev == libc::makedev(1, 3),
        ]
    };
    parts.iter().enumerate().filter(|(_, present)| !**present).map(|(bit, _)| 1 << bit).sum()
}

/// The launcher sets each part of the set-up before it starts the program: no new privileges,
/// the seccomp filter, the process group, the close of each open file of Semilla, and
/// `/dev/null` on the standard input.
#[test]
fn the_launcher_sets_each_part_of_the_set_up() {
    if super::missing().is_some() {
        return;
    }
    if std::env::var_os("SEMILLA_TEST_PARTS").is_some() {
        std::process::exit(64 + missing_parts());
    }
    let exe = std::env::current_exe().unwrap();
    // An open file with no close flag: a spawn gives it to the launcher.
    let file = std::fs::File::open(&exe).unwrap();
    // SAFETY: `dup` makes a new descriptor of an open file. The test closes it at the end.
    let open = unsafe { libc::dup(std::os::fd::AsRawFd::as_raw_fd(&file)) };
    assert!(open > 2);
    let read: Vec<std::path::PathBuf> = std::env::var_os("LD_LIBRARY_PATH").map_or_default(|paths| std::env::split_paths(&paths).collect());
    let mut command = Sandbox {
        folders: Vec::new(),
        files: Vec::new(),
        read: read.into_iter().chain([exe.parent().unwrap().to_path_buf()]).collect(),
    }
    .command(&exe)
    .unwrap();
    command
        .args([
            "--exact",
            "sandbox::start_tests::the_launcher_sets_each_part_of_the_set_up",
            "--nocapture",
        ])
        .env("SEMILLA_TEST_PARTS", "1")
        .env("SEMILLA_TEST_OPEN_FILE", open.to_string());
    let output = run_and_stop(&mut command).unwrap();
    // SAFETY: `open` is the descriptor of `dup` above, and nothing else closes it.
    unsafe { libc::close(open) };
    assert_eq!(
        output.status.code(),
        Some(64),
        "each part is set (bits: no new privileges, filter, group, open file, null): {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A launcher that does not give the start signal stops at the time limit, and the error names
/// the program.
#[test]
fn a_start_that_does_not_end_gives_an_error_at_the_time_limit() {
    let dir = tempfile::tempdir().unwrap();
    // The "launcher" is a shell, and the program is a script that keeps the start pipe.
    let script = dir.path().join("wait.sh");
    std::fs::write(&script, "exec sleep 30\n").unwrap();
    let mut command = BuildCommand::new(std::path::Path::new("/bin/sh"), &super::Plan::default(), script.as_os_str());
    command.start_limit = Duration::from_secs(1);
    let started = std::time::Instant::now();
    let error = run_and_stop(&mut command).unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(10), "the limit stops the wait");
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    assert_eq!(
        error.to_string(),
        format!(
            "{} did not start in 1 seconds: the launcher semilla-sandbox did not end the set-up of the build",
            script.display()
        )
    );
}

/// A launcher that cannot start the program gives an error with the cause, and no output.
#[test]
fn a_launcher_that_cannot_start_the_program_gives_an_error() {
    let mut command = Sandbox::default().command("/missing/program").unwrap();
    let error = run_and_stop(&mut command).unwrap_err();
    assert!(error.to_string().starts_with("cannot start /missing/program ("), "{error}");
}

/// A build stops when the Semilla thread that starts it stops first: the launcher sets the
/// signal at the death of the parent.
#[test]
fn a_build_stops_when_its_thread_stops() {
    let mut command = Sandbox::default().command("/bin/sleep").unwrap();
    command.arg("30");
    let mut child = std::thread::spawn(move || {
        let mut child = command.spawn_group().unwrap();
        command.wait_start(&mut child).unwrap();
        child
    })
    .join()
    .unwrap();
    let started = std::time::Instant::now();
    let status = std::iter::repeat_with(|| {
        std::thread::sleep(Duration::from_millis(20));
        child.try_wait().unwrap()
    })
    .find(|status| status.is_some() || started.elapsed() > Duration::from_secs(10))
    .flatten();
    super::group::stop(child.id());
    let _ = child.wait();
    let signal = status.and_then(|status| std::os::unix::process::ExitStatusExt::signal(&status));
    assert_eq!(signal, Some(libc::SIGKILL), "the build gets SIGKILL when its thread stops");
}
