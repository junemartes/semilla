//! The check of the intent files with the oracle (design 78, part C): the builds of the two
//! trees, then the intent crate of `semilla_normal::intent`.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use semilla_normal::intent::{Compiled, Libraries, Source, compile, fnv, prepare, read_libraries};

mod alone;

/// The result of `semilla intent check` (design 78, part C).
#[derive(Debug)]
pub(crate) struct Check {
    pub compiled: Compiled,
    /// The heads of the claims of each file.
    pub heads: Vec<(String, Vec<semilla_intent::heads::Head>)>,
    /// The findings of Semilla for the meaning of the attributes.
    pub findings: Vec<semilla_intent::heads::Finding>,
    /// True if this check made the facades (a cold check).
    pub cold: bool,
    /// The time of the builds of the two trees (zero if the cache has them).
    pub build: Duration,
    /// The time of the check after the builds.
    pub took: Duration,
    /// [R78.1-2] The second build of the old tree: its time and true if this check ran it.
    pub second: Option<(Duration, bool)>,
    /// [R121-3] The place of each statement with an error: the compiled data have no part of it.
    pub alone: Vec<alone::Place>,
}

impl Check {
    /// The errors of rustc and of Semilla.
    pub(crate) fn errors(&self) -> (usize, usize) {
        let rustc = self.compiled.diagnostics.iter().filter(|d| d.level == "error").count();
        let semilla = self.findings.iter().filter(|f| f.error).count();
        (rustc, semilla)
    }

    /// [R121-3] The errors of rustc and of Semilla that are not at a statement with an error: an
    /// error of the file (a `use` line), so no statement of the file has its compiled form.
    pub(crate) fn file_errors(&self) -> (usize, usize) {
        let at_file = |file: Option<&str>, line: usize| file.is_none_or(|file| !self.is_alone(file, line));
        let rustc = self
            .compiled
            .diagnostics
            .iter()
            .filter(|d| d.level == "error" && at_file(d.file.as_deref(), d.line))
            .count();
        let semilla = self.findings.iter().filter(|f| f.error && at_file(Some(&f.file), f.line)).count();
        (rustc, semilla)
    }

    /// [R121-5] Each statement with an error, by the path of its file and the name of its
    /// function: pass A places it by the syntax.
    pub(crate) fn alone_functions(&self, sources: &[Source]) -> std::collections::BTreeSet<(String, String)> {
        sources
            .iter()
            .flat_map(|source| {
                semilla_intent::heads::check(&source.path, &source.text)
                    .0
                    .into_iter()
                    .filter(|head| self.is_alone(&source.path, head.line))
                    .map(|head| (source.path.clone(), head.function))
            })
            .collect()
    }

    /// [R121-3] True if a line of a file is a line of a statement with an error.
    fn is_alone(&self, file: &str, line: usize) -> bool {
        self.alone.iter().any(|place| place.has(file, line))
    }
}

/// [R78.3-6] The file that names the pair folder of two trees for a warm check: the key has the
/// two trees and each build setting that is not in a tree (the outer cargo configuration, the
/// toolchain, the driver, the sandbox).
///
/// [R107.1-1] The key also has the list of the configurations of the check: a check with
/// another list uses another build.
fn fast_file(cache_root: &std::path::Path, before: &str, after: &str, list: &str) -> Option<std::path::PathBuf> {
    let driver = semilla_normal::cargo::find_driver().ok()?;
    let settings = semilla_normal::cargo::settings_key(cache_root, Some(&driver));
    let key = format!("{:016x}", fnv(format!("{before}\n{after}\n{settings}\n{list}").as_bytes()));
    Some(cache_root.join("intent").join(format!("fast-{key}")))
}

/// [R78.3-6] A warm check: the pair folder of an earlier check of the same two trees, with no
/// build code test and no build. `None`: no such folder.
pub(crate) fn check_fast(cache_root: &std::path::Path, root: &std::path::Path, step: &semilla_core::Step, files: &[Source]) -> Result<Option<Check>> {
    let files = &full_texts(files);
    let started = Instant::now();
    let Some(fast) = fast_file(cache_root, &step.tree_before, &step.tree_after, &list_key(step)) else {
        return Ok(None);
    };
    let Ok(folder) = std::fs::read_to_string(&fast) else { return Ok(None) };
    let Some(prepared) = semilla_normal::intent::prepared_at(cache_root, std::path::Path::new(folder.trim()))? else {
        return Ok(None);
    };
    let (heads, mut findings) = heads_of(files);
    let sources = compile_sources(files, &heads, &findings);
    let mut compiled = compile(&prepared, &sources, root)?;
    clean_panic(&mut compiled, &heads, &sources, |sources| compile(&prepared, sources, root).ok());
    findings.extend(link_findings(&compiled, &heads));
    let alone = alone::Statements::new(&sources, &heads).isolate(&mut compiled, &findings, |sources| compile(&prepared, sources, root).ok());
    gated_notes(&mut compiled);
    generated_places(&mut compiled, &mut findings, files);
    Ok(Some(Check {
        compiled,
        heads,
        findings,
        cold: false,
        build: Duration::ZERO,
        took: started.elapsed(),
        second: None,
        alone,
    }))
}

/// [R105.4-1] The intent files with the attribute statements of each file of the method form.
fn full_texts(files: &[Source]) -> Vec<Source> {
    files
        .iter()
        .map(|file| Source {
            path: file.path.clone(),
            text: semilla_intent::methods::full_text(&file.path, &file.text),
        })
        .collect()
}

/// [R105.4-1] A message of rustc or of Semilla at a line of the generated statements of a file of
/// the method form goes to the place of its call: the agent never sees a line that it did not
/// write. A message of rustc there that the call has already (an error of rustc in the lines of
/// the call) goes away: the two compiles of one text give one error.
fn generated_places(compiled: &mut Compiled, findings: &mut [semilla_intent::heads::Finding], files: &[Source]) {
    for file in files {
        let Some(lowered) = semilla_intent::methods::lower(&file.path, &file.text) else {
            continue;
        };
        let generated = |line: usize| line > lowered.user_lines;
        let own: Vec<(usize, usize)> = compiled
            .diagnostics
            .iter()
            .filter(|d| d.level == "error" && d.file.as_deref() == Some(file.path.as_str()) && !generated(d.line))
            .map(|d| (d.line, d.column))
            .collect();
        compiled.diagnostics.retain_mut(|d| {
            if d.file.as_deref() != Some(file.path.as_str()) || !generated(d.line) {
                return true;
            }
            let Some(call) = semilla_intent::methods::call_at(&lowered.calls, d.line) else {
                return true;
            };
            if own.iter().any(|(line, _)| (call.line..=call.end_line).contains(line)) {
                return false;
            }
            d.rendered = format!(
                "{}\n  --> {}:{}:{} (the statement that Semilla reads from `s.{}`)",
                d.rendered, file.path, call.line, call.column, call.method
            );
            d.line = call.line;
            d.column = call.column;
            true
        });
        for finding in findings.iter_mut().filter(|f| f.file == file.path && generated(f.line)) {
            if let Some(call) = semilla_intent::methods::call_at(&lowered.calls, finding.line) {
                finding.message = format!("{} (in `s.{}`)", finding.message, call.method);
                (finding.line, finding.column, finding.start, finding.end) = (call.line, call.column, call.start, call.end);
            }
        }
    }
}

/// [R78.1-3] The error S0112 for each scope path that the driver gives no definition, at the place
/// of the path in the attribute, with the nearest names.
fn link_findings(compiled: &Compiled, heads: &[(String, Vec<semilla_intent::heads::Head>)]) -> Vec<semilla_intent::heads::Finding> {
    let mut found = Vec::new();
    for (file, heads) in heads {
        for head in heads {
            for (index, (scope, at)) in head.scope.iter().zip(&head.scope_at).enumerate() {
                for link in semilla_intent::heads::head_links(head, index, scope) {
                    let Some(entry) = compiled.links.iter().find(|entry| entry.path == link) else {
                        continue;
                    };
                    if entry.resolved.is_some() {
                        continue;
                    }
                    let near = semilla_intent::candidates(&link, &entry.near, 3);
                    let tail = if near.is_empty() {
                        String::new()
                    } else {
                        format!("; candidates: {}", semilla_intent::quoted_list(&near))
                    };
                    found.push(semilla_intent::heads::Finding {
                        code: "S0112",
                        error: true,
                        file: file.clone(),
                        line: at.0,
                        column: at.1,
                        start: at.2,
                        end: at.3,
                        message: format!("the scope path `{link}` names no item of the version{tail}"),
                        fix: None,
                    });
                }
            }
        }
    }
    found.sort_by(|a, b| (a.file.as_str(), a.start).cmp(&(b.file.as_str(), b.start)));
    found.dedup();
    found
}

fn heads_of(files: &[Source]) -> (Vec<(String, Vec<semilla_intent::heads::Head>)>, Vec<semilla_intent::heads::Finding>) {
    let mut heads = Vec::new();
    let mut findings = Vec::new();
    for file in files {
        let (found, mut finding) = semilla_intent::heads::check(&file.path, &file.text);
        heads.push((file.path.clone(), found));
        findings.append(&mut finding);
        // [R105.1-2] The errors of the method form (design 105), at the places of the agent.
        if let Some(lowered) = semilla_intent::methods::lower(&file.path, &file.text) {
            findings.extend(lowered.findings);
        }
    }
    (heads, findings)
}

/// [R78.3-1] Checks the intent files against two trees: the builds of the trees (from the
/// cache, or one N0 build each), the facades (one time for each pair), the compile of the
/// intent crate by rustc, then the meaning of each attribute.
pub(crate) fn check(oracle: &crate::oracle::NormalOracle, step: &semilla_core::Step, files: &[Source]) -> Result<Check> {
    let files = &full_texts(files);
    let (heads, findings) = heads_of(files);
    let started = Instant::now();
    let config = intent_configuration(oracle, step);
    let made = pair(oracle, step, &config, started)?;
    finish(oracle, &made, heads, findings, files)
}

/// [R96.4-1] The part of an intent check before the compile (design 96): the builds of the two
/// trees, the second build of the old tree (R78.1-2), and the facades. Its inputs are the two
/// trees and their builds, not the intent files: the task of the builds of a step starts it
/// when the builds end, and the gate and the check of the claims read it.
#[derive(Clone, Debug)]
pub(crate) struct Pair {
    prepared: semilla_normal::intent::Prepared,
    build: Duration,
    /// The start of the check after the builds (for the time of the check).
    checking: Instant,
    second: Option<(Duration, bool)>,
}

/// [R96.4-1] The pairs of this process, by the cache folders of the two trees.
static PAIRS: semilla_core::tasks::Keyed<String, std::sync::Arc<Pair>> = semilla_core::tasks::Keyed::new();

/// [R96.4-1] The key of the pair of two trees: the cache folder of the N0 build of each one.
fn pair_key(oracle: &crate::oracle::NormalOracle, before: &str, after: &str, config: &semilla_normal::Configuration) -> Result<String> {
    let folder = |tree: &str| -> Result<String> {
        let cache = oracle.cache_folder(tree, "n0", config)?.1;
        let time = std::fs::metadata(cache.join(".complete"))
            .and_then(|meta| meta.modified())
            .map_or_default(|time| format!("{time:?}"));
        Ok(format!("{} {time}", cache.display()))
    };
    Ok(format!("{}\n{}\n{}", oracle.repo.cache_dir().display(), folder(before)?, folder(after)?))
}

/// [R96.4-1] The pair of two trees, made one time in this process: a second reader waits for
/// the first one. A failed pair keeps no result (the next reader tries again, as each check
/// did before).
pub(crate) fn shared_pair(oracle: &crate::oracle::NormalOracle, step: &semilla_core::Step) -> Result<std::sync::Arc<Pair>> {
    let started = Instant::now();
    let config = intent_configuration(oracle, step);
    let key = pair_key(oracle, &step.tree_before, &step.tree_after, &config)?;
    PAIRS.get_or_run(&key, || pair(oracle, step, &config, started).map(std::sync::Arc::new))
}

/// [R107.1-1] The build configuration of the intent crate of a step: a checked configuration of
/// the step, so that a path of the intent file resolves only to an item that a checked
/// configuration compiles. Of the checked configurations, the one whose member units of the
/// tree after the step have the most features (the data of cargo); on a tie, the first one of
/// the list (`dev` before `release`). With no checked configuration (a build error), `dev`, as
/// before: the build gives the error.
pub(crate) fn intent_configuration(oracle: &crate::oracle::NormalOracle, step: &semilla_core::Step) -> semilla_normal::Configuration {
    let Ok(checked) = oracle.checked(step) else {
        return semilla_normal::Configuration::DEV;
    };
    let features = |config: &semilla_normal::Configuration| -> usize {
        let Ok((_, cache, _, _)) = oracle.cache_folder(&step.tree_after, "n0", config) else {
            return 0;
        };
        read_libraries(&cache).map_or(0, |found| found.members.iter().map(|member| member.features.len()).sum())
    };
    choose_configuration(&checked, features)
}

/// [R107.1-1] The configuration with the most features; on a tie, the first one. An empty list
/// gives `dev`.
fn choose_configuration(
    checked: &[semilla_normal::Configuration],
    features: impl Fn(&semilla_normal::Configuration) -> usize,
) -> semilla_normal::Configuration {
    let mut best: Option<(&semilla_normal::Configuration, usize)> = None;
    for config in checked {
        let count = features(config);
        if best.is_none_or(|(_, most)| count > most) {
            best = Some((config, count));
        }
    }
    best.map_or(semilla_normal::Configuration::DEV, |(config, _)| config.clone())
}

/// [R107.1-1] The text of the list of the configurations of a step for the key of a warm check.
fn list_key(step: &semilla_core::Step) -> String {
    serde_json::to_string(&step.configurations).unwrap_or_default()
}

/// [R107.1-2] A path to an item that the configuration of the intent crate does not compile:
/// rustc says that the item is "gated behind the `F` feature". The message gets a note with
/// the option that checks the feature, so the writer knows the next command.
fn gated_notes(compiled: &mut Compiled) {
    for diagnostic in compiled.diagnostics.iter_mut().filter(|d| d.level == "error") {
        let features = gated_features(&diagnostic.rendered);
        if features.is_empty() || diagnostic.rendered.contains(GATED_NOTE) {
            continue;
        }
        let options: Vec<String> = features.iter().map(|name| format!("`--features {name}`")).collect();
        diagnostic.rendered = format!(
            "{}\n  = note: {GATED_NOTE} (the feature {}); {} on `semilla step` checks it, and the intent file then names the item",
            diagnostic.rendered.trim_end(),
            features.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", "),
            options.join(" or ")
        );
    }
}

/// The start of the note of [`gated_notes`].
const GATED_NOTE: &str = "no checked configuration of the step compiles this item";

/// The features of the notes of rustc "the item is gated behind the `F` feature", in order.
fn gated_features(rendered: &str) -> Vec<String> {
    const START: &str = "gated behind the `";
    let mut found = Vec::new();
    let mut rest = rendered;
    while let Some(at) = rest.find(START) {
        rest = &rest[at + START.len()..];
        let Some(end) = rest.find('`') else { break };
        let name = rest[..end].to_string();
        if rest[end..].starts_with("` feature") && !found.contains(&name) {
            found.push(name);
        }
        rest = &rest[end..];
    }
    found
}

/// [R96.4-1] [`check`] with the pair of this process ([`shared_pair`]).
pub(crate) fn check_shared(oracle: &crate::oracle::NormalOracle, step: &semilla_core::Step, files: &[Source]) -> Result<Check> {
    let files = &full_texts(files);
    let (heads, findings) = heads_of(files);
    let made = shared_pair(oracle, step)?;
    finish(oracle, &made, heads, findings, files)
}

/// The compile of the intent files against a pair, then the meaning of each attribute.
fn finish(
    oracle: &crate::oracle::NormalOracle,
    made: &Pair,
    heads: Vec<(String, Vec<semilla_intent::heads::Head>)>,
    findings: Vec<semilla_intent::heads::Finding>,
    files: &[Source],
) -> Result<Check> {
    let prepared = &made.prepared;
    let sources = compile_sources(files, &heads, &findings);
    // [R99.4-1] The parts of the gate and of the intent check are on the time line (design 99).
    let _span = semilla_core::tasks::span("the compile of the intent crate");
    let mut compiled = compile(prepared, &sources, &oracle.repo.root)?;
    clean_panic(&mut compiled, &heads, &sources, |sources| {
        compile(prepared, sources, &oracle.repo.root).ok()
    });
    qualified_links(&mut compiled, &heads);
    let mut findings = findings;
    findings.extend(link_findings(&compiled, &heads));
    let alone =
        alone::Statements::new(&sources, &heads).isolate(&mut compiled, &findings, |sources| compile(prepared, sources, &oracle.repo.root).ok());
    gated_notes(&mut compiled);
    qualified_links(&mut compiled, &heads);
    generated_places(&mut compiled, &mut findings, files);
    let build = made.build;
    Ok(Check {
        compiled,
        heads,
        findings,
        cold: prepared.made,
        build: if build.as_millis() > 50 { build } else { Duration::ZERO },
        took: made.checking.elapsed(),
        second: made.second,
        alone,
    })
}

/// [R102.9-1] The one resolution of a qualified scope path `<T as Trait>::item` (D2): the link of
/// the attribute is `V::T::item`, and rustc resolves the type and the trait apart; the item of
/// the path is the candidate of the type (`Link::also`) whose impl names the trait that rustc
/// resolved for the trait path of the scope. So `semilla intent check`, `semilla step`, and
/// `semilla fact` read the same definition for the path.
pub(crate) fn qualified_links(compiled: &mut semilla_normal::intent::Compiled, heads: &[(String, Vec<semilla_intent::heads::Head>)]) {
    for (_, list) in heads {
        for head in list {
            for (index, scope) in head.scope.iter().enumerate() {
                let Some(wanted) = qualified_trait(scope) else { continue };
                // The trait as rustc resolved it (a link of the trait path), else as written.
                let written: String = wanted.chars().filter(|c| !c.is_whitespace()).collect();
                let resolved = compiled
                    .links
                    .iter()
                    .find(|link| link.path == written)
                    .and_then(|link| link.resolved.clone())
                    .unwrap_or(written.clone());
                for path in semilla_intent::heads::head_links(head, index, scope) {
                    let Some(link) = compiled.links.iter_mut().find(|link| link.path == path) else {
                        continue;
                    };
                    let candidates: Vec<String> = link.resolved.iter().chain(&link.also).cloned().collect();
                    if let Some(found) = candidates
                        .iter()
                        .find(|name| impl_trait(name).is_some_and(|name| same_trait(&name, &resolved) || same_trait(&name, &written)))
                    {
                        link.resolved = Some(found.clone());
                    }
                }
            }
        }
    }
}

/// The trait of a qualified scope path `<T as Trait>::item`, as written.
fn qualified_trait(scope: &str) -> Option<String> {
    let inner = scope.trim().strip_prefix('<')?;
    let (head, _) = inner.rsplit_once(">::")?;
    let (_, trait_path) = head.split_once(" as ")?;
    Some(trait_path.split('<').next().unwrap_or(trait_path).trim().to_string())
}

/// The trait of the impl of a record name `<T as Trait>::item` (with a facade or none).
pub(crate) fn impl_trait(name: &str) -> Option<String> {
    let start = name.find('<')?;
    let (head, _) = name[start + 1..].rsplit_once(">::")?;
    let (_, trait_path) = head.rsplit_once(" as ")?;
    Some(trait_path.split('<').next().unwrap_or(trait_path).trim().to_string())
}

/// True if two trait paths name one trait: equal paths, or equal paths after the first segment
/// (a trait of the standard library has a path in `core`, `alloc`, and `std`: one definition,
/// design 68.9).
pub(crate) fn same_trait(a: &str, b: &str) -> bool {
    let tail = |path: &str| path.split_once("::").map_or_else(|| path.to_string(), |(_, rest)| rest.to_string());
    a == b || (a.contains("::") && b.contains("::") && tail(a) == tail(b))
}

/// The work of [`Pair`].
///
/// `started`: the start of the choice of the configuration (its builds are a part of the time
/// of the builds).
fn pair(oracle: &crate::oracle::NormalOracle, step: &semilla_core::Step, config: &semilla_normal::Configuration, started: Instant) -> Result<Pair> {
    let (before, after) = (step.tree_before.as_str(), step.tree_after.as_str());
    let config = config.clone();
    let mut libraries = Vec::new();
    let builds_span = semilla_core::tasks::span("the builds of the pair of the intent check");
    let mut keys = String::new();
    for tree in [before, after] {
        oracle.records_or_build(tree, "n0", &config, false)?;
        let (_, cache, _, _) = oracle.cache_folder(tree, "n0", &config)?;
        let found = if crate::git::is_empty_tree(tree) {
            Some(Libraries {
                members: Vec::new(),
                deps: Vec::new(),
            })
        } else {
            read_libraries(&cache)
        };
        let found = found.with_context(|| {
            format!(
                "the cache of the build of tree {tree} has no metadata for the intent crate (a cache of an older driver): remove {}",
                cache.display()
            )
        })?;
        let time = std::fs::metadata(cache.join(".complete"))
            .and_then(|meta| meta.modified())
            .map_or_default(|time| format!("{time:?}"));
        let _ = write!(keys, "{}\n{time}\n", cache.display());
        libraries.push(found);
    }
    drop(builds_span);
    let build_time = started.elapsed();
    let checking = Instant::now();
    let key = format!("{:016x}", fnv(keys.as_bytes()));
    // [R78.1-2] The members of the old tree with the identity of a new member and another crate
    // hash: the second build gives them a new identity (option B of the user).
    let names = semilla_normal::intent::renamed_members(&libraries[0], &libraries[1])?;
    let mut second = None;
    let renamed = if names.is_empty() {
        None
    } else {
        let _span = semilla_core::tasks::span("the second build of the old tree");
        let started = Instant::now();
        let (root, _, _, name) = oracle.cache_folder(before, "n0", &config)?;
        let base = root.join("build");
        let driver = semilla_normal::cargo::find_driver()?;
        let settings = semilla_normal::cargo::settings_key(&base, Some(&driver));
        // [R107.1-1] The key has the configuration: the build selects its features.
        let second_key = format!(
            "{:016x}",
            fnv(format!(
                "{before}\n{}\n{settings}{}",
                names.join(","),
                if config == semilla_normal::Configuration::DEV {
                    String::new()
                } else {
                    format!("\n{}", config.name())
                }
            )
            .as_bytes())
        );
        // One build folder serves one build at a time: the lock of the builds of the step.
        std::fs::create_dir_all(&base)?;
        let lock = std::fs::File::create(base.join(format!("{name}.lock")))?;
        lock.lock()?;
        let folder = oracle.repo.cache_dir().join("intent").join(format!("before-{second_key}"));
        let found = if folder.join(".complete").exists() {
            semilla_normal::intent::second_build(&oracle.repo.cache_dir(), &second_key, &base.join(&name), &names, &config)
        } else {
            oracle
                .repo
                .checkout_build(&base.join(&name), before)
                .and_then(|()| semilla_normal::intent::second_build(&oracle.repo.cache_dir(), &second_key, &base.join(&name), &names, &config))
        };
        lock.unlock()?;
        let (libraries, built) = found?;
        second = Some((started.elapsed(), built));
        Some(libraries)
    };
    let facades_span = semilla_core::tasks::span("the facades of the intent check");
    let prepared = prepare(&oracle.repo.cache_dir(), &key, &libraries[0], &libraries[1], renamed.as_ref())?;
    drop(facades_span);
    if let Some(fast) = fast_file(&oracle.repo.cache_dir(), before, after, &list_key(step)) {
        let _ = std::fs::write(fast, prepared.folder.display().to_string());
    }
    Ok(Pair {
        prepared,
        build: build_time,
        checking,
        second,
    })
}

/// [R87.3-1] True for the text of an internal error of the compiler (a panic).
pub(crate) fn is_panic(text: &str) -> bool {
    text.contains("panicked at")
        || text.contains("unexpectedly panicked")
        || text.contains("internal compiler error")
        || text.starts_with("the driver stopped")
}

/// The claims of the files: the index of the file, the first line, the end line (exclusive),
/// and the function.
fn claim_units(heads: &[(String, Vec<semilla_intent::heads::Head>)], files: &[Source]) -> Vec<(usize, usize, usize, String)> {
    let mut units: Vec<(usize, usize, usize, String)> = Vec::new();
    for (file_at, file) in files.iter().enumerate() {
        let Some((_, list)) = heads.iter().find(|(path, _)| *path == file.path) else {
            continue;
        };
        let mut starts: Vec<(usize, String)> = Vec::new();
        for head in list {
            if !starts.iter().any(|(_, name)| *name == head.function) {
                starts.push((head.line, head.function.clone()));
            }
        }
        starts.sort();
        let lines = file.text.lines().count() + 1;
        for (index, (line, name)) in starts.iter().enumerate() {
            let end = starts.get(index + 1).map_or(lines + 1, |(next, _)| *next);
            units.push((file_at, *line, end, name.clone()));
        }
    }
    units
}

/// The files with only the claims `chosen` (each other claim is blank lines, so no line moves).
fn with_claims(files: &[Source], units: &[(usize, usize, usize, String)], chosen: &[usize]) -> Vec<Source> {
    files
        .iter()
        .enumerate()
        .map(|(file_at, file)| {
            let text = file
                .text
                .lines()
                .enumerate()
                .map(|(at, line)| {
                    let number = at + 1;
                    let blank = units
                        .iter()
                        .enumerate()
                        .any(|(unit, (f, start, end, _))| *f == file_at && (*start..*end).contains(&number) && !chosen.contains(&unit));
                    if blank { "" } else { line }
                })
                .collect::<Vec<_>>()
                .join("\n");
            Source {
                path: file.path.clone(),
                text: format!("{text}\n"),
            }
        })
        .collect()
}

/// [R87.3-1] The files for rustc: a claim with a scope path that rustc cannot take (`S0113`) is
/// blank lines, so the compiler never sees it (the finding of Semilla is its error).
fn compile_sources(
    files: &[Source],
    heads: &[(String, Vec<semilla_intent::heads::Head>)],
    findings: &[semilla_intent::heads::Finding],
) -> Vec<Source> {
    let units = claim_units(heads, files);
    let chosen: Vec<usize> = (0..units.len())
        .filter(|unit| {
            let (file_at, start, end, _) = &units[*unit];
            !findings
                .iter()
                .any(|finding| finding.code == "S0113" && finding.file == files[*file_at].path && (*start..*end).contains(&finding.line))
        })
        .collect();
    if chosen.len() == units.len() {
        files.to_vec()
    } else {
        with_claims(files, &units, &chosen)
    }
}

/// [R87.3-1] A compile that stops with an internal error of the compiler (a panic) gives one
/// error of Semilla (`S0121`) at the place of the claim whose compile alone stops the compiler,
/// in place of the text of the panic. The search compiles halves of the claims (the other
/// claims are blank lines, so no line moves).
fn clean_panic(
    compiled: &mut Compiled,
    heads: &[(String, Vec<semilla_intent::heads::Head>)],
    files: &[Source],
    again: impl Fn(&[Source]) -> Option<Compiled>,
) {
    let panicked = |compiled: &Compiled| {
        compiled
            .diagnostics
            .iter()
            .any(|d| d.level == "error" && (is_panic(&d.message) || is_panic(&d.rendered)))
    };
    if !panicked(compiled) {
        return;
    }
    let units = claim_units(heads, files);
    let keep = |chosen: &[usize]| with_claims(files, &units, chosen);
    let mut set: Vec<usize> = (0..units.len()).collect();
    while set.len() > 1 {
        let (left, right) = set.split_at(set.len() / 2);
        let (left, right) = (left.to_vec(), right.to_vec());
        if again(&keep(&left)).is_some_and(|found| panicked(&found)) {
            set = left;
        } else if again(&keep(&right)).is_some_and(|found| panicked(&found)) {
            set = right;
        } else {
            break;
        }
    }
    let message = compiled
        .diagnostics
        .iter()
        .find(|d| d.level == "error" && (is_panic(&d.message) || is_panic(&d.rendered)))
        .map_or_default(|d| d.message.lines().next().unwrap_or("").to_string());
    let _ = message;
    compiled
        .diagnostics
        .retain(|d| !(is_panic(&d.message) || is_panic(&d.rendered) || (d.level != "error" && d.file.is_none())));
    let (file, line, function) = match set.first().and_then(|at| units.get(*at)) {
        Some((file_at, line, _, function)) if set.len() == 1 => (Some(files[*file_at].path.clone()), *line, format!("the claim `fn {function}`")),
        _ => (None, 0, "a claim of the intent files (the search found no one claim)".to_string()),
    };
    let place = file.as_ref().map_or_default(|file| format!("\n  --> {file}:{line}:1"));
    let text =
        format!("the compiler stopped with an internal error at {function}; Semilla does not check this claim (`semilla intent explain S0121`)");
    compiled.diagnostics.insert(
        0,
        semilla_normal::intent::Diagnostic {
            level: "error".into(),
            code: Some("S0121".into()),
            message: text.clone(),
            file,
            line,
            column: 1,
            rendered: format!("error[S0121]: {text}{place}"),
            fixes: Vec::new(),
        },
    );
}

/// The text of a finding of Semilla, in the form of a message of rustc.
pub(crate) fn render_finding(finding: &semilla_intent::heads::Finding, text: &str) -> String {
    let word = if finding.error { "error" } else { "not checked yet" };
    let line_text = text.lines().nth(finding.line.saturating_sub(1)).unwrap_or("");
    let width = finding.line.to_string().len();
    let pad = " ".repeat(width);
    let start_column = finding.column.saturating_sub(1);
    // The mark has one caret for each character of the first line of the span, and at least one.
    let length = text
        .get(finding.start..finding.end)
        .and_then(|part| std::num::NonZeroUsize::new(part.lines().next().unwrap_or("").chars().count()))
        .unwrap_or(std::num::NonZeroUsize::MIN);
    let mut out = format!(
        "{word}[{}]: {}\n{pad}--> {}:{}:{}\n{pad} |\n{} | {line_text}\n{pad} | {}{}\n",
        finding.code,
        finding.message,
        finding.file,
        finding.line,
        finding.column,
        finding.line,
        " ".repeat(start_column),
        "^".repeat(length.get())
    );
    if let Some((_, _, replacement)) = &finding.fix {
        let _ = writeln!(out, "{pad} = help: write `{}`", replacement.trim());
    }
    let _ = writeln!(out, "{pad} = note: `semilla intent explain {}`", finding.code);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A compile of the test: a panic if a file has a line with `bad`.
    fn fake(sources: &[Source]) -> Compiled {
        let mut compiled = Compiled {
            ok: true,
            ..Default::default()
        };
        if sources.iter().any(|source| source.text.lines().any(|line| line.contains("bad"))) {
            compiled.ok = false;
            compiled.diagnostics.push(semilla_normal::intent::Diagnostic {
                level: "error".into(),
                code: None,
                message: "the driver stopped: thread 'rustc' panicked at compiler/rustc_middle/src/ty/assoc.rs".into(),
                file: None,
                line: 0,
                column: 0,
                rendered: "thread 'rustc' panicked at …".into(),
                fixes: Vec::new(),
            });
        }
        compiled
    }

    // rule+ R87.3-2
    // rule- R87.3-2
    #[test]
    fn a_panic_of_the_compiler_is_one_error_of_semilla_at_the_place_of_its_claim() {
        let text = "use semilla_intent::prelude::*;\n\n#[same(shop::a)]\nfn a_same() {}\n\n#[same(shop::bad)]\nfn bad_same() {}\n\n#[same(shop::c)]\nfn c_same() {}\n";
        let files = vec![Source {
            path: "i.rs".into(),
            text: text.into(),
        }];
        let (heads, _) = heads_of(&files);
        let mut compiled = fake(&files);
        clean_panic(&mut compiled, &heads, &files, |sources| Some(fake(sources)));
        assert_eq!(compiled.diagnostics.len(), 1, "{:?}", compiled.diagnostics);
        let found = &compiled.diagnostics[0];
        assert_eq!(
            (found.code.as_deref(), found.file.as_deref(), found.line),
            (Some("S0121"), Some("i.rs"), 6)
        );
        assert!(
            found.message.contains("the claim `fn bad_same`") && !found.rendered.contains("panicked"),
            "{found:?}"
        );
        // The negative case: a compile with no panic keeps its messages.
        let clean = vec![Source {
            path: "i.rs".into(),
            text: text.replace("bad", "b"),
        }];
        let (heads, _) = heads_of(&clean);
        let mut compiled = fake(&clean);
        clean_panic(&mut compiled, &heads, &clean, |sources| Some(fake(sources)));
        assert_eq!(compiled.diagnostics, [] as [semilla_normal::intent::Diagnostic; 0]);
    }
}

#[cfg(test)]
mod tests102 {
    use super::*;

    // rule- R102.9-1
    #[test]
    fn same_trait_names_one_trait_and_not_another() {
        assert!(same_trait("core::fmt::Display", "std::fmt::Display"));
        assert!(!same_trait("core::fmt::Debug", "std::fmt::Display"));
        assert_eq!(
            impl_trait("after::<shop::E as core::fmt::Debug>::fmt").as_deref(),
            Some("core::fmt::Debug")
        );
        assert_eq!(
            qualified_trait("<shop::E as core::fmt::Display>::fmt").as_deref(),
            Some("core::fmt::Display")
        );
        assert_eq!(qualified_trait("shop::E::fmt"), None);
    }
}

#[cfg(test)]
mod tests105 {
    use super::*;

    fn diagnostic(line: usize, message: &str) -> semilla_normal::intent::Diagnostic {
        semilla_normal::intent::Diagnostic {
            level: "error".into(),
            code: Some("E0425".into()),
            message: message.into(),
            file: Some("step.rs".into()),
            line,
            column: 1,
            rendered: format!("error[E0425]: {message}"),
            fixes: Vec::new(),
        }
    }

    // rule+ R105.1-1
    #[test]
    fn a_message_at_a_generated_line_goes_to_the_place_of_its_call() {
        let text = semilla_intent::methods::full_text(
            "step.rs",
            "fn g(s: &mut Step) {\n    s.changed(after::shop::f, \"x\");\n    s.changed(after::shop::h, \"y\");\n}\n",
        );
        let lowered = semilla_intent::methods::lower("step.rs", &text).unwrap();
        let (first, second) = (lowered.calls[0].lines.0, lowered.calls[1].lines.0);
        let files = vec![Source {
            path: "step.rs".into(),
            text,
        }];
        // The first call has its own error of rustc (line 2): the error of its statement goes away.
        // The second call has none: the error of its statement moves to line 3.
        let mut compiled = Compiled {
            diagnostics: vec![diagnostic(2, "no `f`"), diagnostic(first, "no `f`"), diagnostic(second, "no `h`")],
            ..Default::default()
        };
        let mut findings = Vec::new();
        generated_places(&mut compiled, &mut findings, &files);
        let places: Vec<(usize, &str)> = compiled.diagnostics.iter().map(|d| (d.line, d.message.as_str())).collect();
        assert_eq!(places, [(2, "no `f`"), (3, "no `h`")]);
        assert!(
            compiled.diagnostics[1]
                .rendered
                .contains("step.rs:3:5 (the statement that Semilla reads from `s.changed`)"),
            "{}",
            compiled.diagnostics[1].rendered
        );
    }
}

#[cfg(test)]
mod tests107 {
    use super::*;
    use semilla_normal::cargo::{Configuration, Features};

    #[test]
    fn the_intent_crate_takes_the_checked_configuration_with_the_most_features() {
        let dev = Configuration::DEV;
        let extra = Configuration::new(false, Features::Listed(vec!["extra".into()]));
        let release = Configuration::new(true, Features::Listed(vec!["extra".into()]));
        let count = |config: &Configuration| if config.features == Features::Default { 1 } else { 2 };
        assert_eq!(choose_configuration(&[dev.clone(), extra.clone(), release], count), extra);
        // Negative: a tie keeps the first one, and an empty list gives `dev`.
        assert_eq!(
            choose_configuration(&[dev.clone(), Configuration::new(true, Features::Default)], count),
            dev
        );
        assert_eq!(choose_configuration(&[], count), dev);
    }

    #[test]
    fn a_path_to_a_gated_item_gets_the_option_that_checks_its_feature() {
        let rendered = "error[E0425]: cannot find value `extra` in crate `shop`\n  |\nnote: found an item that was configured out\n1 | #[cfg(feature = \"extra\")]\n  |       ----------------- the item is gated behind the `extra` feature";
        assert_eq!(gated_features(rendered), ["extra"]);
        let mut compiled = Compiled {
            diagnostics: vec![semilla_normal::intent::Diagnostic {
                level: "error".into(),
                code: Some("E0425".into()),
                message: "cannot find value".into(),
                file: None,
                line: 1,
                column: 1,
                rendered: rendered.into(),
                fixes: Vec::new(),
            }],
            ..Default::default()
        };
        gated_notes(&mut compiled);
        assert!(
            compiled.diagnostics[0]
                .rendered
                .ends_with("`--features extra` on `semilla step` checks it, and the intent file then names the item"),
            "{}",
            compiled.diagnostics[0].rendered
        );
        // Negative: another error gets no note.
        assert_eq!(gated_features("error[E0425]: cannot find value `x` in this scope"), [] as [String; 0]);
    }
}
