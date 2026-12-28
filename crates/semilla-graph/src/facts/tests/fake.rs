//! A program that plays rust-analyzer: a script of the shell.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::facts::Program;
use crate::facts::program::{Launch, Workplace};

/// The functions of each script. `say` writes a message, and `hear` reads one to `text`. `start`
/// is the start of a server that loads the project.
const FUNCTIONS: &str = r#"#!/bin/sh
say() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
hear() { read -r size; read -r empty; size=${size#*: }; text=$(head -c "${size%?}"); }
start() {
    hear
    say '{"id":0,"result":{"capabilities":{"positionEncoding":"utf-8"}}}'
    hear
    say '{"method":"experimental/serverStatus","params":{"quiescent":true,"health":"ok"}}'
}
"#;

/// The program and its work folder.
pub(super) struct Fake {
    folder: tempfile::TempDir,
    pub(super) program: Program,
}

impl Fake {
    /// The program that runs `server` as a server and `index` to write the index.
    pub(super) fn new(server: &str, index: &str) -> Fake {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rust-analyzer");
        script(
            &path,
            &format!("{FUNCTIONS}if [ \"$1\" = scip ]; then :\n{index}\nelse :\n{server}\nfi\n"),
        );
        let program = Program {
            path,
            toolchain: folder.path().join("toolchain"),
            version: "1.0".to_string(),
        };
        Fake { folder, program }
    }

    pub(super) fn work(&self) -> PathBuf {
        self.folder.path().join("work")
    }

    /// A launch with an empty tree.
    pub(super) fn launch(&self) -> Launch<'_> {
        let place = Workplace::create(&self.work()).unwrap();
        std::fs::create_dir(&place.new).unwrap();
        Launch {
            program: &self.program,
            place,
            no_code: None,
        }
    }

    /// True when the process ends in ten seconds that wrote its number with
    /// `echo $$ > ../../target/process`.
    pub(super) fn process_ends(&self) -> bool {
        let process = std::fs::read_to_string(self.work().join("target/process")).unwrap();
        let state = Path::new("/proc").join(process.trim()).join("stat");
        let started = Instant::now();
        std::iter::repeat_with(|| {
            std::thread::sleep(Duration::from_millis(20));
            // A process with the state `Z` has ended.
            std::fs::read_to_string(&state).map_or(true, |text| text.contains(") Z "))
        })
        .find(|ended| *ended || started.elapsed() > Duration::from_secs(10))
        .unwrap()
    }
}

/// Writes a script that can run.
pub(in crate::facts) fn script(path: &Path, text: &str) {
    super::trees::write(path, text);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}
