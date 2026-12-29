//! The description of a C or C++ project: a command of the compiler for each file.
//!
//! The commands of the real build are in the files of a build tool, and such a tool runs code. So
//! Semilla makes the commands from the sources: the language of a file comes from its name, and the
//! folders of the headers come from the texts of the includes. When the author has built the project,
//! the options of this build come first (see [`super::database`]).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use semilla_tools::paths::TreePath;
use serde_json::{Value, json};

use super::super::build::Build;

/// An include with its first sign and with the name of the file.
static INCLUDE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?m)^[ \t]*#[ \t]*include(?:_next)?[ \t]*(["<])([^">\n]+)[">]"#).expect("a correct pattern"));

/// The folders that each file includes headers from. The first folder has the most includes.
pub(super) struct Commands<'t> {
    files: &'t BTreeMap<String, String>,
    build: &'t Build,
    /// The folders for `#include "a.h"`.
    quoted: Vec<&'t str>,
    /// The folders for `#include <a.h>`. A header of the system with the same name comes first.
    library: Vec<&'t str>,
}

impl<'t> Commands<'t> {
    /// The name of the file that the server reads.
    pub(super) const FILE: &'static str = "compile_commands.json";

    /// The ends of the names of the files, with their language in the protocol.
    pub(super) const LANGUAGES: &'static [(&'static str, &'static str)] = &[
        ("c", "c"),
        ("cc", "cpp"),
        ("cpp", "cpp"),
        ("cxx", "cpp"),
        ("h", "cpp"),
        ("hh", "cpp"),
        ("hpp", "cpp"),
        ("hxx", "cpp"),
        ("inl", "cpp"),
        ("ipp", "cpp"),
        ("tcc", "cpp"),
        ("tpp", "cpp"),
    ];

    /// The language of each source file for the compiler, by the end of its name. The other files are
    /// headers.
    const SOURCES: [(&'static str, &'static str); 4] = [("c", "c"), ("cc", "c++"), ("cpp", "c++"), ("cxx", "c++")];

    pub(super) fn of(files: &'t BTreeMap<String, String>, build: &'t Build) -> Commands<'t> {
        Commands {
            files,
            build,
            quoted: Commands::folders(files, "\""),
            library: Commands::folders(files, "<"),
        }
    }

    pub(super) fn is_header(path: &str) -> bool {
        Commands::source(path).is_none()
    }

    fn source(path: &str) -> Option<&'static str> {
        let end = Path::new(path).extension()?.to_str()?;
        Commands::SOURCES.iter().find(|(known, _)| *known == end).map(|(_, language)| *language)
    }

    /// The folders that make the includes with the first sign `sign` lead to a file of the project. An
    /// include in quotes finds a file from its own folder with no such folder.
    fn folders(files: &'t BTreeMap<String, String>, sign: &str) -> Vec<&'t str> {
        let by_name = files.keys().fold(HashMap::new(), |mut all: HashMap<&str, Vec<&str>>, path| {
            all.entry(path.file_name()).or_default().push(path);
            all
        });
        let is_near = |path: &str, name: &str| path.folder().join(name).is_some_and(|near| files.contains_key(&near));
        let wanted = files.iter().flat_map(|(path, text)| {
            let includes = INCLUDE.captures_iter(text).filter(|include| &include[1] == sign);
            let paths = includes.filter_map(|include| Some(include.get(2)?.as_str()));
            paths.filter(move |name| sign == "<" || !is_near(path, name))
        });
        let folders = wanted.flat_map(|name| {
            let paths = by_name.get(name.file_name()).into_iter().flatten();
            let starts = paths.filter_map(move |path| path.strip_suffix(name));
            starts.filter(|start| start.is_empty() || start.ends_with('/'))
        });
        let counts = folders.fold(BTreeMap::new(), |mut counts: BTreeMap<&str, usize>, folder| {
            *counts.entry(folder).or_default() += 1;
            counts
        });
        let mut folders: Vec<(&str, usize)> = counts.into_iter().collect();
        folders.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        folders.into_iter().map(|(folder, _)| folder).collect()
    }

    /// The text of the description. A file that the build does not compile has the options of the nearest
    /// file, and the folders of the includes. The newest standard accepts the most code. The server gives no
    /// list of the problems, so it reads each file to its end.
    pub(super) fn description(&self, folder: &Path) -> String {
        let folder = folder.to_string_lossy();
        let is_cpp = self.files.keys().any(|path| !matches!(path.rsplit_once('.'), Some((_, "c" | "h"))));
        let option = |name: &'static str| move |folder: &&'t str| [name, folder.strip_suffix('/').unwrap_or(".")];
        let quoted = self.quoted.iter().flat_map(option("-iquote"));
        let library = self.library.iter().flat_map(option("-idirafter"));
        let folders: Vec<&str> = quoted.chain(library).collect();
        let commands = self.files.keys().map(|path| {
            let header = if is_cpp { "c++-header" } else { "c-header" };
            let language = Commands::source(path).unwrap_or(header);
            let standard = if language.starts_with("c++") { "-std=gnu++23" } else { "-std=gnu17" };
            let first = ["clang", "-x", language, standard, "-ferror-limit=0", "-w"];
            let (known, options) = self.build.nearest(path).unwrap_or_default();
            // The standard of a C file is an error for a file of C++. The last standard of a command counts.
            let is_same = Commands::source(known).is_some_and(|known| known == language.trim_end_matches("-header"));
            let options = options
                .iter()
                .map(String::as_str)
                .filter(|option| is_same || !option.starts_with("-std="));
            let folders = folders.iter().copied().filter(|_| known != path);
            // After the `--`, the path of a file such as `-include=a/b.c` is no option.
            let last = ["--", path.as_str()];
            let arguments: Vec<&str> = first.into_iter().chain(options).chain(folders).chain(last).collect();
            json!({ "directory": folder, "file": path, "arguments": arguments })
        });
        Value::from_iter(commands).to_string()
    }
}
