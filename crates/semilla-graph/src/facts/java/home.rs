//! The files of `jdtls` and of the JDK on this computer.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use semilla_tools::setup::Setup;
use semilla_tools::wanted::Wanted;

/// The Java that runs the server. Its library is the library of the project.
pub(super) struct Jdk {
    program: PathBuf,
    /// The folders with its files.
    folders: Vec<PathBuf>,
    pub(super) version: String,
}

impl Jdk {
    const WANTED: Wanted = Wanted {
        name: "java",
        setting: "SEMILLA_JAVA",
        install: "Install a JDK",
    };

    /// Finds the program that `SEMILLA_JAVA` names, the one of the folder `JAVA_HOME`, or the first
    /// one of the search path.
    pub(super) fn find() -> Result<Jdk> {
        let (named, folders) = Jdk::WANTED.places();
        let home = std::env::var_os("JAVA_HOME").filter(|home| !home.is_empty());
        let home = home.map(|home| Path::new(&home).join("bin"));
        let folders = home.into_iter().chain(std::env::split_paths(&folders));
        Jdk::WANTED.search(named.as_deref(), &std::env::join_paths(folders)?, |path| Jdk::at(&path))
    }

    /// The program can be a link into the folder of the JDK, and the settings in that folder can be
    /// links to a different folder.
    fn at(path: &Path) -> Result<Jdk> {
        let program = std::fs::canonicalize(path).with_context(|| format!("cannot find {}", path.display()))?;
        let home = program.ancestors().nth(2).unwrap_or(&program).to_path_buf();
        let security = std::fs::canonicalize(home.join("conf/security/java.security"));
        let settings = security.ok().and_then(|file| Some(file.ancestors().nth(2)?.to_path_buf()));
        let folders: Vec<PathBuf> = std::iter::once(home).chain(settings).collect();
        let setup = Setup {
            program: program.clone(),
            arguments: vec!["--version".into()],
            read: folders.clone(),
            ..Setup::default()
        };
        Ok(Jdk {
            version: setup.version_text()?,
            program,
            folders,
        })
    }
}

/// The server: an application of Eclipse in one folder.
pub(super) struct Jdtls {
    home: PathBuf,
    /// The program that starts the application.
    launcher: PathBuf,
    pub(super) version: String,
}

impl Jdtls {
    /// The start of the name of the file that starts the application.
    const LAUNCHER: &str = "org.eclipse.equinox.launcher_";
    /// The start of the name of the file with the server.
    const CORE: &str = "org.eclipse.jdt.ls.core_";

    /// The folder of the server that `path` starts. A package manager puts the program and the
    /// folder in different places below one folder.
    pub(super) fn home(path: &Path) -> Option<PathBuf> {
        let path = std::fs::canonicalize(path).ok()?;
        let places = path
            .ancestors()
            .flat_map(|folder| ["", "libexec", "share/java/jdtls", "share/jdtls"].map(|place| folder.join(place)));
        places.into_iter().find(|home| Jdtls::file(home, Jdtls::LAUNCHER).is_some())
    }

    /// The server in the folder `home`.
    pub(super) fn of(home: &Path) -> Result<Jdtls> {
        let file = |start: &str| Jdtls::file(home, start).with_context(|| format!("{} has no file plugins/{start}*.jar", home.display()));
        let core = file(Jdtls::CORE)?;
        let version = core.file_stem().and_then(OsStr::to_str).unwrap_or_default();
        Ok(Jdtls {
            launcher: file(Jdtls::LAUNCHER)?,
            version: version.trim_start_matches(Jdtls::CORE).to_string(),
            home: home.to_path_buf(),
        })
    }

    /// The archive in `plugins` whose name starts with `start` and ends with a version.
    fn file(home: &Path, start: &str) -> Option<PathBuf> {
        let files = std::fs::read_dir(home.join("plugins")).ok()?.flatten().map(|file| file.path());
        let mut files = files.filter(|path| {
            let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
            name.starts_with(start) && path.extension().is_some_and(|end| end == "jar")
        });
        files.next()
    }

    /// The folder with the settings of the application for this computer.
    fn settings(&self) -> PathBuf {
        let system = if cfg!(target_os = "macos") { "config_mac" } else { "config_linux" };
        let machine = if cfg!(target_arch = "aarch64") { "_arm" } else { "" };
        self.home.join(format!("{system}{machine}"))
    }

    /// The server with its state in the folder `temporary`. The application must not write to its
    /// own folder.
    pub(super) fn setup(self, jdk: Jdk, temporary: &Path) -> Setup {
        let with = |start: &str, path: &Path| {
            let mut argument = OsString::from(start);
            argument.push(path);
            argument
        };
        let state = temporary.join("data");
        let options = [
            "-Declipse.application=org.eclipse.jdt.ls.core.id1",
            "-Declipse.product=org.eclipse.jdt.ls.core.product",
            "-Dosgi.bundles.defaultStartLevel=4",
            "-Dosgi.checkConfiguration=true",
            "-Dosgi.sharedConfiguration.area.readOnly=true",
            "-Dosgi.configuration.cascaded=true",
            "-XX:-UsePerfData",
            "--add-modules=ALL-SYSTEM",
            "--add-opens=java.base/java.util=ALL-UNNAMED",
            "--add-opens=java.base/java.lang=ALL-UNNAMED",
        ];
        let folders = [
            with("-Dosgi.sharedConfiguration.area=", &self.settings()),
            with("-Djava.io.tmpdir=", temporary),
            "-jar".into(),
            self.launcher.into(),
            "-configuration".into(),
            temporary.join("configuration").into(),
            "-data".into(),
            state.clone().into(),
        ];
        Setup {
            program: jdk.program,
            arguments: options.into_iter().map(OsString::from).chain(folders).collect(),
            read: jdk.folders.into_iter().chain([self.home]).collect(),
            state: Some(state),
            ..Setup::default()
        }
    }
}
