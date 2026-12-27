//! The tests of an open program: its streams, its limits, and the end of each of its processes.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{OpenChild, Sandbox};

/// Starts a shell script as an open program with pipes.
fn shell(sandbox: &Sandbox, script: &str) -> OpenChild {
    let mut command = sandbox.open("/bin/sh").unwrap();
    command.args(["-c", script]).stdin(Stdio::piped()).stdout(Stdio::piped());
    command.start().unwrap()
}

/// True when the process ends in ten seconds. A process with no parent that reads its state is
/// a zombie: it has ended.
fn ends(process: &str) -> bool {
    let started = Instant::now();
    let state = || std::fs::read_to_string(Path::new("/proc").join(process).join("stat")).unwrap_or_default();
    std::iter::repeat_with(|| {
        std::thread::sleep(Duration::from_millis(20));
        state().rsplit(") ").next().is_none_or(|rest| rest.is_empty() || rest.starts_with('Z'))
    })
    .find(|ended| *ended || started.elapsed() > Duration::from_secs(10))
    .unwrap_or_default()
}

/// The program reads what Semilla writes and writes what Semilla reads.
#[test]
fn an_open_program_answers_on_its_streams() {
    let mut child = shell(&Sandbox::default(), "while read -r line; do echo \"answer $line\"; done; exit 3");
    let (mut input, output) = (child.input().unwrap(), child.output().unwrap());
    let mut lines = BufReader::new(output).lines();
    input.write_all(b"one\n").unwrap();
    assert_eq!(lines.next().unwrap().unwrap(), "answer one");
    input.write_all(b"two\n").unwrap();
    assert_eq!(lines.next().unwrap().unwrap(), "answer two");
    assert_eq!(child.wait(Duration::from_millis(50)).unwrap(), None, "the program still runs");
    {
        let _closed = input;
    }
    assert_eq!(child.wait(Duration::from_secs(10)).unwrap().unwrap().code(), Some(3));
}

/// An open program has the limits of the sandbox.
#[test]
fn an_open_program_reads_only_the_allow_list() {
    if super::missing().is_some() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "text").unwrap();
    let script = format!("cat {}/a.txt || echo stopped", dir.path().display());
    let first = |read: Vec<std::path::PathBuf>| {
        let sandbox = Sandbox { read, ..Sandbox::default() };
        let mut child = shell(&sandbox, &script);
        let output = child.output().unwrap();
        BufReader::new(output).lines().next().unwrap().unwrap()
    };
    assert_eq!(first(vec![dir.path().to_path_buf()]), "text");
    assert_eq!(first(Vec::new()), "stopped");
}

/// The end of the value stops the program and each process that the program started.
#[test]
fn the_end_of_the_value_stops_each_process() {
    let mut child = shell(&Sandbox::default(), "sleep 300 & echo $!; echo $$; wait");
    let output = child.output().unwrap();
    let processes: Vec<String> = BufReader::new(output).lines().take(2).map(Result::unwrap).collect();
    {
        let _stopped = child;
    }
    assert!(processes.iter().all(|process| ends(process)), "{processes:?}");
}

/// No process of an open program stays after `SIGKILL` of the process that started it. The test
/// runs its own program as that process.
#[test]
fn no_process_stays_after_the_kill_of_semilla() {
    if std::env::var_os("SEMILLA_TEST_KILLED").is_some() {
        let mut child = shell(&Sandbox::default(), "sleep 300 & echo $!; echo $$; echo $PPID; wait");
        let output = child.output().unwrap();
        BufReader::new(output)
            .lines()
            .take(3)
            .for_each(|line| println!("\nprocess {}", line.unwrap()));
        let _ = child.wait(Duration::from_secs(300));
        return;
    }
    let mut semilla = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "sandbox::open_tests::no_process_stays_after_the_kill_of_semilla",
            "--nocapture",
        ])
        .env("SEMILLA_TEST_KILLED", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = BufReader::new(semilla.stdout.take().unwrap()).lines().map(Result::unwrap);
    let processes: Vec<String> = lines
        .filter_map(|line| line.strip_prefix("process ").map(str::to_string))
        .take(3)
        .collect();
    assert_eq!(processes.len(), 3);
    semilla.kill().unwrap();
    semilla.wait().unwrap();
    assert!(processes.iter().all(|process| ends(process)), "{processes:?}");
}
