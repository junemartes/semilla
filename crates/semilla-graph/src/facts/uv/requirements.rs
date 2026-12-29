//! The list of the packages that Semilla writes for an installation.
//!
//! A file of a project can name a file on a different server, a folder, or a setting of the program. The
//! list has only the names and the versions of the packages.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;
use semilla_tools::paths::TreePath;
use toml_edit::{ImDocument, Item};

use super::super::described::Checkout;

/// The files with the version of each package, in one form.
const LOCKS: [&str; 3] = ["uv.lock", "poetry.lock", "pdm.lock"];

/// A package with its extras, its versions, and its condition: `httpx[http2]>=0.27 ; os_name == "nt"`. It
/// has no line break: each line of the list can be a setting, and a setting can start a build.
static REQUIREMENT: LazyLock<Regex> = LazyLock::new(|| {
    let parts = [
        r"([A-Za-z0-9][\w.-]*)",
        r"(?:\[[\w\t ,.-]*\])?",
        r"(?:\(?[<>=!~][\w\t .,*+<>=!~-]*\)?)?",
        r"(?:;[^$\\[:cntrl:]]*)?",
    ];
    Regex::new(&format!("^{}$", parts.join(r"[\t ]*"))).expect("a correct pattern")
});

/// The first version of Python 3 in a condition such as `>=3.9`.
static PYTHON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:>=?|\^|~=?|==)\s*3\.(\d+)").expect("a correct pattern"));

/// The characters that have one form in the name of a package.
static SEPARATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[-_.]+").expect("a correct pattern"));

/// The packages that the files of a tree need.
#[derive(PartialEq, Eq)]
pub(super) struct Requirements {
    /// Each package with the texts that name it.
    pub(super) wanted: BTreeMap<String, BTreeSet<String>>,
    /// The version of each package in the lock files.
    pub(super) locked: Vec<String>,
    /// The version of Python that the packages must fit.
    pub(super) python: String,
}

/// A part of a TOML file. It can be missing.
#[derive(Clone, Copy)]
struct Part<'t>(Option<&'t Item>);

impl<'t> Part<'t> {
    fn get(self, name: &str) -> Part<'t> {
        Part(self.0.and_then(|item| item.get(name)))
    }

    fn text(self) -> Option<&'t str> {
        self.0?.as_str()
    }

    /// The names and the values of a table.
    fn entries(self) -> impl Iterator<Item = (&'t str, Part<'t>)> {
        let table = self.0.and_then(Item::as_table_like);
        table
            .into_iter()
            .flat_map(|table| table.iter())
            .map(|(name, item)| (name, Part(Some(item))))
    }

    /// The texts of a list.
    fn texts(self) -> impl Iterator<Item = &'t str> {
        let list = self.0.and_then(Item::as_array);
        list.into_iter().flat_map(|list| list.iter()).filter_map(|value| value.as_str())
    }
}

/// The parts of a `pyproject.toml` that name packages.
struct Manifest<'t>(Part<'t>);

impl<'t> Manifest<'t> {
    const NAME: &str = "pyproject.toml";

    /// The packages of the standard tables.
    fn standard(&self) -> impl Iterator<Item = &'t str> {
        let project = self.0.get("project");
        let groups = [project.get("optional-dependencies"), self.0.get("dependency-groups")];
        let groups = groups.into_iter().flat_map(|groups| groups.entries().map(|(_, list)| list));
        std::iter::once(project.get("dependencies")).chain(groups).flat_map(Part::texts)
    }

    /// The tables of poetry. A name in them has its versions in a form of poetry.
    fn poetry(&self) -> impl Iterator<Item = (&'t str, Part<'t>)> {
        let poetry = self.0.get("tool").get("poetry");
        let groups = poetry.get("group").entries().map(|(_, group)| group.get("dependencies"));
        let tables = [poetry.get("dependencies"), poetry.get("dev-dependencies")];
        tables.into_iter().chain(groups).flat_map(Part::entries)
    }

    /// The names that lead to code out of the registry: the project itself, and each package with a
    /// source of its own. A registry can have a different package with this name.
    fn own(&self) -> impl Iterator<Item = &'t str> {
        let tool = self.0.get("tool");
        let names = [self.0.get("project"), tool.get("poetry")].map(|table| table.get("name").text());
        let sources = tool.get("uv").get("sources").entries().map(|(name, _)| name);
        let is_link = |value: Part<'_>| ["git", "path", "url"].into_iter().any(|key| value.get(key).0.is_some());
        let links = self.poetry().filter(move |(_, value)| is_link(*value)).map(|(name, _)| name);
        names.into_iter().flatten().chain(sources).chain(links)
    }

    /// The first version of Python 3 that the project accepts: 9 for `>=3.9`.
    fn python(&self) -> Option<u32> {
        let poetry = self.poetry().find(|(name, _)| *name == "python").and_then(|(_, value)| value.text());
        let text = self.0.get("project").get("requires-python").text().or(poetry)?;
        PYTHON.captures(text)?[1].parse().ok()
    }
}

impl Requirements {
    /// The version of Python for a project that names none.
    const PYTHON: u32 = 14;

    /// True for the name of a file that names packages.
    pub(super) fn reads(name: &str) -> bool {
        name == Manifest::NAME || LOCKS.contains(&name) || Requirements::is_list(name)
    }

    /// True for a file with one package on each line: `requirements.txt` or `requirements-dev.txt`.
    fn is_list(name: &str) -> bool {
        name.strip_suffix(".txt").is_some_and(|name| name.starts_with("requirements"))
    }

    /// The packages that the files name whose folder has a change.
    pub(super) fn of(tree: &Checkout) -> Requirements {
        let texts = |is_wanted: fn(&str) -> bool| {
            let files = tree.manifests.iter().filter(move |(path, _)| is_wanted(path.file_name()));
            files.map(|(path, text)| (tree.has_change_in(path.folder()), text.as_str()))
        };
        // Test data of a project can have a file with an error: it names no package.
        let parse = |(is_changed, text)| Some((is_changed, ImDocument::parse(text).ok()?));
        let documents: Vec<(bool, ImDocument<&str>)> = texts(|name| name == Manifest::NAME).filter_map(parse).collect();
        let locks: Vec<(bool, ImDocument<&str>)> = texts(|name| LOCKS.contains(&name)).filter_map(parse).collect();
        let manifests = documents
            .iter()
            .map(|(is_changed, text)| (*is_changed, Manifest(Part(Some(text.as_item())))));
        let locks = locks.iter().filter(|(is_changed, _)| *is_changed).flat_map(|(_, text)| Locked::all(text));
        let (locked, others): (Vec<Locked<'_>>, Vec<Locked<'_>>) = locks.partition(|package| package.is_public);

        let own = manifests.clone().flat_map(|(_, manifest)| manifest.own().collect::<Vec<_>>());
        let own: BTreeSet<String> = own.chain(others.iter().map(|package| package.name)).map(Requirements::plain).collect();
        let changed = || manifests.clone().filter(|(is_changed, _)| *is_changed).map(|(_, manifest)| manifest);
        let lists = texts(Requirements::is_list).filter(|(is_changed, _)| *is_changed);
        let lists = lists.flat_map(|(_, text)| Requirements::lines(text));
        let standard = changed().flat_map(|manifest| manifest.standard().map(str::to_string).collect::<Vec<_>>());
        // The versions of poetry have a form of their own, so the name stands alone.
        let poetry = changed().flat_map(|manifest| manifest.poetry().map(|(name, _)| name.to_string()).collect::<Vec<_>>());
        let named = standard.chain(poetry).chain(lists).filter_map(|text| {
            let name = Requirements::plain(REQUIREMENT.captures(text.trim())?.get(1)?.as_str());
            (name != "python" && !own.contains(&name)).then(|| (name, text.trim().to_string()))
        });
        let wanted = named.fold(BTreeMap::new(), |mut all: BTreeMap<String, BTreeSet<String>>, (name, text)| {
            all.entry(name).or_default().insert(text);
            all
        });
        let python = changed().filter_map(|manifest| manifest.python()).max();
        Requirements {
            wanted,
            locked: Locked::versions(&locked),
            python: format!("3.{}", python.unwrap_or(Requirements::PYTHON)),
        }
    }

    /// The packages in a file of `pip`. A line can go on after its end. A setting starts with `-`, also
    /// after a package.
    fn lines(text: &str) -> Vec<String> {
        let text = text.replace("\\\n", " ");
        let lines = text.lines().map(|line| line.split(" #").next().unwrap_or_default());
        lines.map(|line| line.split(" --").next().unwrap_or_default().to_string()).collect()
    }

    /// The one form of a name: `typing_extensions` and `Typing.Extensions` are one package.
    fn plain(name: &str) -> String {
        SEPARATOR.replace_all(name, "-").to_lowercase()
    }
}

/// A package in a lock file.
struct Locked<'t> {
    name: &'t str,
    version: &'t str,
    /// The conditions of this version. A lock file can have two versions of one package.
    markers: Vec<&'t str>,
    /// False for a package that is not from the public registry.
    is_public: bool,
}

impl<'t> Locked<'t> {
    const REGISTRY: &str = "https://pypi.org/simple";

    fn all(text: &'t ImDocument<&str>) -> impl Iterator<Item = Locked<'t>> {
        let packages = text.get("package").and_then(Item::as_array_of_tables);
        packages.into_iter().flat_map(|packages| packages.iter()).filter_map(|package| {
            let part = |name: &str| Part(package.get(name));
            let source = part("source");
            let is_link = ["git", "path", "url"].into_iter().any(|key| part(key).0.is_some());
            Some(Locked {
                name: part("name").text()?,
                version: part("version").text().unwrap_or_default(),
                markers: part("resolution-markers").texts().collect(),
                is_public: !is_link && (source.0.is_none() || source.get("registry").text() == Some(Locked::REGISTRY)),
            })
        })
    }

    /// One line for each version. A package with two versions and no conditions has no line: nothing
    /// says which one a file imports.
    fn versions(all: &[Locked<'_>]) -> Vec<String> {
        let counts = all.iter().fold(BTreeMap::new(), |mut counts: BTreeMap<&str, usize>, package| {
            *counts.entry(package.name).or_default() += 1;
            counts
        });
        let known = all.iter().filter(|package| counts[package.name] == 1 || !package.markers.is_empty());
        let lines = known.flat_map(|Locked { name, version, markers, .. }| {
            let markers = markers.iter().map(move |marker| format!("{name}=={version} ; {marker}"));
            markers
                .chain((counts[name] == 1).then(|| format!("{name}=={version}")))
                .collect::<Vec<_>>()
        });
        let is_whole = |line: &String| REQUIREMENT.is_match(line);
        lines.filter(is_whole).collect()
    }
}
