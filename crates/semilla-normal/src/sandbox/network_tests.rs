//! The tests of a program that can use a part of the network.

use super::{Network, Sandbox, imp, missing, run_and_stop};

/// Tries each kind of socket. A closed port gives a different error than a port that the sandbox
/// stops.
const SCRIPT: &str = r#"
import os, socket
def attempt(name, run):
    try:
        run()
        print(name, "open")
    except OSError as error:
        print(name, os.strerror(error.errno))
stream, packet = socket.SOCK_STREAM, socket.SOCK_DGRAM
attempt("https", lambda: socket.socket(socket.AF_INET, stream).connect(("127.0.0.1", 443)))
attempt("other", lambda: socket.socket(socket.AF_INET, stream).connect(("127.0.0.1", 444)))
attempt("server", lambda: socket.socket(socket.AF_INET, stream).bind(("127.0.0.1", 0)))
attempt("names", lambda: socket.socket(socket.AF_INET6, packet))
attempt("unix", lambda: socket.socket(socket.AF_UNIX, stream))
attempt("netlink", lambda: socket.socket(socket.AF_NETLINK, socket.SOCK_RAW))
attempt("pair", lambda: socket.socketpair(socket.AF_UNIX, stream))
attempt("group", os.setsid)
"#;

/// The program connects to the port of HTTPS only, and it reaches no program of the user.
#[test]
fn a_program_that_gets_files_uses_only_https() {
    let python = "/usr/bin/python3";
    if missing().is_some() || !std::path::Path::new(python).is_file() {
        eprintln!("no full sandbox or no python3 on this machine");
        return;
    }
    let sandbox = Sandbox {
        network: Network::Https,
        ..Sandbox::default()
    };
    let mut command = sandbox.command(python).unwrap();
    command.args(["-I", "-c", SCRIPT]).current_dir("/usr").env_clear();
    let output = run_and_stop(&mut command).unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let (stopped, port) = ("Operation not permitted", "Permission denied");
    // The rule for a port needs the version 4 of Landlock.
    let ports = imp::abi().unwrap() >= 4;
    let expected = [
        ("other", if ports { port } else { "Connection refused" }),
        ("server", if ports { port } else { "open" }),
        ("names", "open"),
        ("unix", stopped),
        ("netlink", stopped),
        ("pair", "open"),
        ("group", stopped),
    ];
    assert!(["https open", "https Connection refused"].contains(&lines[0]), "{lines:?}");
    assert_eq!(lines[1..], expected.map(|(name, result)| format!("{name} {result}")));
}
