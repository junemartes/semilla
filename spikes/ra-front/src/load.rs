//! The load of one version of a crate into a database of rust-analyzer.

use std::path::{Path, PathBuf};
use std::time::Instant;

use ra_ap_ide_db::RootDatabase;
use ra_ap_load_cargo::{LoadCargoConfig, ProcMacroServerChoice, load_workspace_at};
use ra_ap_paths::AbsPathBuf;
use ra_ap_project_model::{CargoConfig, CargoFeatures, RustLibSource};
use ra_ap_vfs::{FileId, Vfs};

/// The options of a load: the build scripts and the proc-macro server.
#[derive(Clone, Copy)]
pub(crate) struct LoadOptions {
    pub(crate) build_scripts: bool,
    pub(crate) proc_macros: bool,
    pub(crate) all_features: bool,
}

/// One loaded version: the database, the files, and the root folder.
pub(crate) struct Version {
    pub(crate) db: RootDatabase,
    pub(crate) vfs: Vfs,
    pub(crate) root: PathBuf,
}

/// The proc-macro server of the pinned tool chain. The path comes from the environment
/// variable `RA_FRONT_PROC_MACRO_SRV`; with no variable, rust-analyzer looks in the sysroot.
fn server_choice() -> ProcMacroServerChoice {
    std::env::var("RA_FRONT_PROC_MACRO_SRV").ok().map_or(ProcMacroServerChoice::Sysroot, |path| {
        ProcMacroServerChoice::Explicit(AbsPathBuf::assert_utf8(PathBuf::from(path)))
    })
}

impl Version {
    /// Loads the cargo workspace at `root`. It prints the time of the load to stderr.
    pub(crate) fn load(root: &Path, options: LoadOptions) -> anyhow::Result<Version> {
        let start = Instant::now();
        let cargo = CargoConfig {
            sysroot: Some(RustLibSource::Discover),
            all_targets: true,
            set_test: true,
            features: if options.all_features { CargoFeatures::All } else { CargoFeatures::default() },
            ..CargoConfig::default()
        };
        let config = LoadCargoConfig {
            load_out_dirs_from_check: options.build_scripts,
            with_proc_macro_server: if options.proc_macros { server_choice() } else { ProcMacroServerChoice::None },
            prefill_caches: false,
            num_worker_threads: 1,
            proc_macro_processes: 1,
        };
        let (db, vfs, _server) = load_workspace_at(root, &cargo, &config, &|_| {})?;
        eprintln!("load: {} ms ({})", start.elapsed().as_millis(), root.display());
        Ok(Version { db, vfs, root: std::fs::canonicalize(root)? })
    }

    /// The Rust files of the workspace below its root, not below `target`, in the order of
    /// their paths.
    pub(crate) fn local_files(&self) -> Vec<(FileId, String)> {
        let target = self.root.join("target");
        let mut files: Vec<(FileId, String)> = self
            .vfs
            .iter()
            .filter_map(|(id, path)| {
                let path = path.as_path()?;
                let path: &Path = path.as_ref();
                (path.starts_with(&self.root) && !path.starts_with(&target) && path.extension().is_some_and(|ext| ext == "rs"))
                    .then(|| (id, path.strip_prefix(&self.root).map_or_else(|_| path.display().to_string(), |rel| rel.display().to_string())))
            })
            .collect();
        files.sort_by(|a, b| a.1.cmp(&b.1));
        files
    }

    /// The path of a file relative to the root.
    pub(crate) fn file_name(&self, id: FileId) -> String {
        let path = self.vfs.file_path(id);
        path.as_path().map_or_else(
            || path.to_string(),
            |path| {
                let path: &Path = path.as_ref();
                path.strip_prefix(&self.root).map_or_else(|_| path.display().to_string(), |rel| rel.display().to_string())
            },
        )
    }
}
