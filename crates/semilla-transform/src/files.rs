//! The files of a folder, and the result tree of an intent file.

use std::collections::BTreeMap;
use std::path::Path;

use std::collections::BTreeSet;

use semilla_syntax::lang::Lang;

use crate::edits::{Blame, Compose, Composed, Edit, Placed};
use crate::eval::{DocRenames, Eval, FileOp, Outcome as StmtOutcome, StmtResult, Trees};
use crate::intent::{Block, Entry, KINDS, Moved, Op, ScopeName, Stmt};
use crate::shown::Shown as _;
use crate::source::Source;
use crate::treetext::TreeText;

/// The text of each file of a folder by its relative path. The folders `.git` and `target`
/// are skipped.
#[derive(Clone, Debug, Default)]
pub struct Files {
    pub(crate) texts: BTreeMap<String, TreeText>,
    /// The source files that the intent file reads as data (see `datapaths.rs`).
    pub(crate) data: BTreeSet<String>,
    /// Paths whose decoded text cannot reproduce the original bytes.
    pub(crate) non_utf8: BTreeSet<String>,
    /// The mode of each file that is no plain file (see `modes.rs`).
    pub(crate) modes: BTreeMap<String, crate::modes::Mode>,
}

impl Files {
    /// The files of the folder `root`.
    ///
    /// # Errors
    ///
    /// An error of the file system.
    pub fn load(root: &Path) -> std::io::Result<Files> {
        let mut files = Files::default();
        files.walk(root, root)?;
        Ok(files)
    }

    /// The files with the text of each file by its relative path.
    #[must_use]
    pub fn from_texts(texts: BTreeMap<String, String>) -> Files {
        let text = |(path, text): (String, String)| (path.line(), TreeText::of_file(&path, text));
        Files {
            texts: texts.into_iter().map(text).collect(),
            ..Files::default()
        }
    }

    /// The text of a file by its relative path.
    #[must_use]
    pub fn text(&self, path: &str) -> Option<std::borrow::Cow<'_, str>> {
        self.texts.get(path).map(TreeText::file)
    }

    /// Each file of a loaded tree by its relative path, with its text. The files are in the order of the paths.
    pub fn texts(&self) -> impl Iterator<Item = (&str, &str)> {
        self.texts.iter().map(|(path, text)| (path.as_str(), text.source()))
    }

    fn walk(&mut self, root: &Path, dir: &Path) -> std::io::Result<()> {
        std::fs::read_dir(dir)?.try_for_each(|entry| self.visit(root, &entry?))
    }

    fn visit(&mut self, root: &Path, entry: &std::fs::DirEntry) -> std::io::Result<()> {
        let path = entry.path();
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        if entry.file_type()?.is_dir() {
            return if matches!(name, ".git" | "target") {
                Ok(())
            } else {
                self.walk(root, &path)
            };
        }
        // A path is in its canonical form: the form of a one-line place of an output, which an
        // intent file writes with the escapes of a string.
        let relative = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/").line();
        let mode = crate::modes::Mode::of(&path)?;
        let bytes = if matches!(mode, Some(crate::modes::Mode::Link(_))) {
            Vec::new()
        } else {
            std::fs::read(&path)?
        };
        let text = String::from_utf8(bytes).unwrap_or_else(|error| {
            self.non_utf8.insert(relative.clone());
            String::from_utf8_lossy(error.as_bytes()).into_owned()
        });
        if let Some(mode) = mode {
            self.modes.insert(relative.clone(), mode);
        }
        let text = TreeText::of_file(&relative, text);
        self.texts.insert(relative, text);
        Ok(())
    }
}

/// The result of an intent file: the result tree, the result of each statement, and the
/// errors of the file entries.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub(crate) data_lines: crate::datalines::FileLines,
    pub(crate) files: Files,
    pub(crate) stmts: Vec<StmtResult>,
    pub(crate) errors: Vec<String>,
    /// The trace of each old source file with edits, by its old path.
    pub(crate) traces: BTreeMap<String, crate::trace::Trace>,
    /// The new path of each old file that the intent file renames.
    pub(crate) renames: BTreeMap<String, String>,
    /// The statement of each old file that a file move or a folder move renames.
    pub(crate) file_moves: BTreeMap<String, usize>,
    /// The outer statement of each inner statement.
    pub(crate) parents: BTreeMap<usize, usize>,
    /// The parsed source files of the old tree and of the new tree: the map of the pairs takes
    /// each one whose text it reads, so no file is parsed two times.
    pub(crate) sources: (BTreeMap<String, Source>, BTreeMap<String, Source>),
    /// True when the apply ran the second evaluation, which leaves out the sites in removed
    /// code (see [`crate::eval::Gone`]).
    pub(crate) again: bool,
    /// The holes of each site of a `replace` or a `rewrite`, from its match.
    pub(crate) holes: Vec<crate::trace::SiteHoles>,
}

impl Outcome {
    /// Applies the entries of an intent file to the old tree.
    pub(crate) fn apply(old: &Files, new: &Files, entries: &[Entry]) -> Outcome {
        Outcome::apply_as(old, new, entries, None)
    }

    /// Applies the entries of an intent file to the old tree. The second evaluation runs when
    /// a statement of the first one is false, or as `again` says: a trial on a part of the
    /// trees runs it as the check of the whole trees did, since the statements of the files
    /// that the part leaves out are false there.
    pub(crate) fn apply_as(old: &Files, new: &Files, entries: &[Entry], again: Option<bool>) -> Outcome {
        let trees = Trees::build(old, new, entries);
        let first = Outcome::evaluate(&trees, entries, Vec::new(), DocRenames::new());
        let false_stmt = first.results.iter().any(|result| matches!(result.outcome, StmtOutcome::Fail(_)));
        let gone = if again.unwrap_or(false_stmt) { first.removed_code() } else { Vec::new() };
        let again = !gone.is_empty();
        // A doc may precede the plain rename of its declaration. Replay with the actual hits
        // so lookup observes the same rename regardless of statement order.
        let eval = if gone.is_empty() && first.doc_renames.is_empty() {
            first
        } else {
            Outcome::evaluate(&trees, entries, gone, first.doc_renames)
        };
        let mut outcome = Outcome {
            files: old.clone(),
            data_lines: eval.data_edits.checked,
            stmts: eval.results,
            errors: eval.errors,
            traces: BTreeMap::new(),
            renames: trees.renames.clone(),
            file_moves: trees.file_moves.clone(),
            parents: eval.parents.clone(),
            sources: (BTreeMap::new(), BTreeMap::new()),
            again,
            holes: eval.holes,
        };
        let by_file: BTreeMap<&String, Vec<Edit>> = eval.edits.iter().fold(BTreeMap::new(), |mut map, edit| {
            map.entry(&edit.file).or_default().push(edit.clone());
            map
        });
        outcome.compose_all(&trees, &by_file, &eval.parents);
        outcome.rename(&trees.renames);
        for op in &eval.file_ops {
            outcome.file_op(new, op);
        }
        outcome.not_checked(entries);
        outcome.place_hints(entries);
        outcome.lang_hints(entries, (old, new));
        outcome.sources = (trees.old, trees.new);
        outcome
    }

    /// One evaluation of the entries, where the code `gone` is no site.
    fn evaluate<'t>(trees: &'t Trees, entries: &[Entry], gone: Vec<crate::eval::Gone>, doc_renames: DocRenames) -> Eval<'t> {
        let mut eval = Eval::new(trees, doc_renames);
        eval.gone = gone;
        let top = eval.top();
        for entry in entries {
            let lang = entry.in_no_file().first().map_or(Lang::default(), |stmt| stmt.lang);
            let fits = |place: &&crate::scope::Place| trees.old[&place.file].lang.is_family(lang);
            let places: Vec<crate::scope::Place> = top.iter().filter(fits).cloned().collect();
            eval.entry(entry, &places);
        }
        eval.run_deferred();
        eval.fill_files();
        eval.apply_data();
        eval.report_errors(entries);
        eval.use_braces();
        eval.fill_slots();
        eval.kept_heads();
        eval
    }

    /// Composes each file until no new statement is false and the texts that move between
    /// files are stable. A statement that is false in one file gives no edit in any file.
    fn compose_all(&mut self, trees: &Trees, by_file: &BTreeMap<&String, Vec<Edit>>, parents: &BTreeMap<usize, usize>) {
        let fails: BTreeMap<usize, String> = self
            .stmts
            .iter()
            .filter_map(|result| match &result.outcome {
                StmtOutcome::Fail(reason) => Some((result.id, reason.clone())),
                StmtOutcome::Sites(_) => None,
            })
            .collect();
        let moves = Rounds {
            trees,
            by_file,
            parents,
            places: false,
            complete: self.errors.is_empty(),
        };
        let (state, _) = moves.settle(&(fails, BTreeMap::new(), BTreeMap::new(), BTreeMap::new()), 8);
        let rounds = Rounds { places: true, ..moves };
        let ((fails, _, _, _), done) = rounds.settle(&state, 8);
        let effect = done.iter().flat_map(|(_, composed)| &composed.effect).fold(
            BTreeMap::new(),
            |mut sum: BTreeMap<usize, (usize, usize)>, (stmt, (all, gone))| {
                let entry = sum.entry(*stmt).or_default();
                *entry = (entry.0 + all, entry.1 + gone);
                sum
            },
        );
        let no_effect: BTreeMap<usize, String> = done
            .iter()
            .flat_map(|(_, composed)| &composed.gone)
            .filter(|(stmt, _)| effect.get(stmt).is_some_and(|(all, gone)| all == gone) && !fails.contains_key(stmt))
            .map(|(stmt, (lost, _))| {
                let outer: BTreeSet<usize> = lost.iter().map(|(outer, _)| *outer).collect();
                let names: Vec<String> = outer.iter().map(|id| format!("statement {id}")).collect();
                let read: Vec<String> = (outer.iter())
                    .filter(|id| self.holes.iter().any(|holes| holes.stmt == **id && holes.lead_new.is_some()))
                    .map(|id| format!("statement {id}"))
                    .collect();
                let why = if read.is_empty() {
                    String::new()
                } else {
                    format!(
                        "; {} reads its NEW from the new tree (a run `…` of NEW), and code read from the new tree takes no inner edit: write a named run on the two sides in place of the `…` (`replace {{ if c {{ $..b }} }} => {{ if !c {{ $..b }} }}`), and the inner statement changes the code under it",
                        read.join(", ")
                    )
                };
                (
                    *stmt,
                    format!(
                        "no site has an effect: each site lies in code that {} removes or replaces{why}",
                        names.join(", ")
                    ),
                )
            })
            .collect();
        for (path, composed) in done {
            self.files.texts.insert(path.clone(), composed.text.into());
            composed.gone.iter().for_each(|(stmt, gone)| self.note_gone(&path, *stmt, gone));
            self.traces.insert(path, composed.trace);
        }
        let fails: BTreeMap<usize, String> = fails.into_iter().chain(no_effect).collect();
        for (stmt, reason) in &fails {
            self.fail(*stmt, reason);
        }
        self.cascade(parents, &fails);
    }

    /// A note on each true inner statement of a false statement: its edit does not apply.
    fn cascade(&mut self, parents: &BTreeMap<usize, usize>, fails: &BTreeMap<usize, String>) {
        let dead = |mut stmt: usize| {
            std::iter::from_fn(|| {
                stmt = *parents.get(&stmt)?;
                Some(stmt)
            })
            .find(|outer| fails.contains_key(outer))
        };
        self.stmts
            .iter_mut()
            .filter(|result| matches!(result.outcome, StmtOutcome::Sites(_)))
            .for_each(|result| {
                if let Some(outer) = dead(result.id) {
                    result.notes.push(format!("not applied: its outer statement {outer} is false"));
                }
            });
    }

    /// A result for each statement of the file that has none: its scope or its outer
    /// statement did not apply, so it is not checked. The results are in the order of the
    /// statement numbers.
    /// The answer of an `add` with no anchor whose result does not parse names its place: the
    /// node goes after the old partner of its neighbor in the new tree, and a neighbor that a
    /// different statement changes has no partner, so the node can go to a wrong place.
    fn place_hints(&mut self, entries: &[Entry]) {
        let mut all = Vec::new();
        Entry::stmts(entries, &mut all);
        let loose: BTreeSet<usize> = all
            .iter()
            .filter(|stmt| matches!(stmt.op, Op::Add { at: None, .. }))
            .map(|stmt| stmt.id)
            .collect();
        for result in self.stmts.iter_mut().filter(|result| loose.contains(&result.id)) {
            if let StmtOutcome::Fail(reason) = &mut result.outcome
                && reason.starts_with("its result does not parse")
            {
                reason.push_str(
                    "; with no anchor, the node goes after the old partner of its neighbor in the new tree, and a neighbor that a different statement changes has none: the place can be wrong, so give it with `after { OLD }` or `before { OLD }`",
                );
            }
        }
    }

    fn not_checked(&mut self, entries: &[Entry]) {
        let mut all = Vec::new();
        Entry::stmts(entries, &mut all);
        let missing: Vec<StmtResult> = all
            .into_iter()
            .filter(|stmt| !self.stmts.iter().any(|result| result.id == stmt.id))
            .map(|stmt| StmtResult {
                id: stmt.id,
                line: stmt.line,
                word: stmt.word.clone(),
                outcome: StmtOutcome::Fail("not checked: its scope or its outer statement did not apply".to_string()),
                notes: Vec::new(),
                binds: Vec::new(),
            })
            .collect();
        self.stmts.extend(missing);
        self.stmts.sort_by_key(|result| result.id);
        self.stmts.dedup_by_key(|result| result.id);
    }

    fn fail(&mut self, stmt: usize, reason: &str) {
        self.stmts
            .iter_mut()
            .filter(|result| result.id == stmt)
            .for_each(|result| result.outcome = StmtOutcome::Fail(reason.to_string()));
    }

    /// A site of a statement where each of its edits goes away with the code of a different
    /// statement has no effect: it leaves the list of the sites, and a note names it. A site in
    /// a part of an outer site of the same statement that its NEW text does not take has a note
    /// too: the result has the text of the outer site there, so the inner site has no place.
    fn note_gone(&mut self, path: &str, stmt: usize, (lost, live): &crate::edits::Gone) {
        let own: BTreeSet<usize> = lost.iter().filter(|(outer, _)| *outer == stmt).map(|(_, line)| *line).collect();
        let own_notes = own.iter().map(|line| {
            format!(
                "a site at \"{path}\" line {line} lies in a part of an outer site of this statement that its NEW text does not take (a hole that NEW drops, or a later place of a hole that occurs again): the result has the text of the outer site there"
            )
        });
        let dead: BTreeMap<usize, BTreeSet<usize>> =
            lost.iter()
                .filter(|(outer, line)| *outer != stmt && !live.contains(line))
                .fold(BTreeMap::new(), |mut dead, (outer, line)| {
                    dead.entry(*line).or_default().insert(*outer);
                    dead
                });
        let notes: Vec<String> = dead
            .iter()
            .map(|(line, outer)| {
                let names: Vec<String> = outer.iter().map(|id| format!("statement {id}")).collect();
                format!(
                    "no effect at \"{path}\" line {line}: the code there is removed or replaced by {}",
                    names.join(", ")
                )
            })
            .chain(own_notes)
            .collect();
        self.stmts.iter_mut().filter(|result| result.id == stmt).for_each(|result| {
            if let StmtOutcome::Sites(sites) = &mut result.outcome {
                sites.retain(|(file, line)| file != path || !dead.contains_key(line));
            }
            result.notes.extend(notes.iter().cloned());
        });
    }

    fn file_op(&mut self, new: &Files, op: &FileOp) {
        match op {
            // Statements that wrote parts of the file made its text already.
            FileOp::Add(path) => {
                self.files.texts.entry(path.clone()).or_insert_with(|| new.texts[path].clone());
                self.files.take_mode(new, path);
            }
            FileOp::Remove(path) => {
                self.files.texts.remove(path);
                self.files.modes.remove(path);
            }
            FileOp::Mode(path) => self.files.take_mode(new, path),
            FileOp::Write(path, text) => {
                self.files.texts.insert(path.clone(), text.clone().into());
            }
            FileOp::Change(path) => {
                self.files.texts.insert(path.clone(), new.texts[path].clone());
            }
        }
    }

    /// The file moves of a step apply to the old tree together, as one set of path changes:
    /// each old path gives its text first, then each new path takes it. So a swap of two paths
    /// and a cycle of three paths work.
    fn rename(&mut self, renames: &BTreeMap<String, String>) {
        let texts: Vec<(&String, TreeText)> = renames
            .iter()
            .filter_map(|(from, to)| self.files.texts.remove(from).map(|text| (to, text)))
            .collect();
        self.files.texts.extend(texts.into_iter().map(|(to, text)| (to.clone(), text)));
        self.files.rename_modes(renames);
    }
}

/// The false statements and the texts that move between files.
type State = (
    BTreeMap<usize, String>,
    BTreeMap<usize, String>,
    BTreeMap<usize, Vec<Placed>>,
    BTreeMap<usize, Vec<Blame>>,
);

/// The rounds of the composition of all files.
struct Rounds<'a> {
    trees: &'a Trees,
    by_file: &'a BTreeMap<&'a String, Vec<Edit>>,
    parents: &'a BTreeMap<usize, usize>,
    /// True when the place of each added node counts (see `Compose`).
    places: bool,
    /// True when the intent file has no error. An error leaves out a statement, so the result
    /// is not complete: a result that does not parse then blames no other statement.
    complete: bool,
}

impl Rounds<'_> {
    /// Composes rounds until the state does not change, at most `left` more rounds.
    fn settle(&self, state: &State, left: usize) -> (State, Vec<(String, Composed)>) {
        let done = self.round(state);
        let next = done
            .iter()
            .fold(state.clone(), |(mut fails, mut imports, mut placed, mut blames), (_, composed)| {
                fails.extend(composed.fails.clone());
                imports.extend(composed.exports.clone());
                placed.extend(composed.placed.clone());
                blames.extend(composed.blames.clone());
                (fails, imports, placed, blames)
            });
        if next == *state || left == 0 {
            (next, done)
        } else {
            self.settle(&next, left - 1)
        }
    }

    fn round(&self, state: &State) -> Vec<(String, Composed)> {
        self.by_file
            .iter()
            .map(|(path, edits)| ((*path).clone(), self.compose(path, edits, state)))
            .collect()
    }

    fn compose(&self, path: &str, edits: &[Edit], (fails, imports, placed, blames): &State) -> Composed {
        let old = &self.trees.old[path];
        let new_path = self.trees.renames.get(path).map_or(path, String::as_str);
        // A known import can still contain an empty hole from a previous round. Check the
        // parse in the same pass that checks placement, after nested imports have settled.
        let new_parses = self.places && self.complete && self.trees.new.get(new_path).is_some_and(|src| src.errors.is_empty());
        Compose {
            old,
            new_parses,
            imports,
            placed,
            blames,
            parents: self.parents,
            places: self.places,
        }
        .run(edits, fails)
    }
}

impl Trees {
    /// The parsed source files of the two trees, an empty old source for each added source file
    /// with statements, and the renames of the intent file.
    fn build(old: &Files, new: &Files, entries: &[Entry]) -> Trees {
        let code = |files: &Files| -> BTreeMap<String, Source> {
            files
                .texts
                .iter()
                .filter_map(|(path, text)| Some((path.clone(), Source::parse(text, files.lang_of(path)?))))
                .collect()
        };
        let mut trees = Trees {
            data: BTreeMap::new(),
            old: code(old),
            new: code(new),
            renames: BTreeMap::new(),
            added: BTreeSet::new(),
            move_targets: BTreeSet::new(),
            made_items: BTreeSet::new(),
            moved_items: BTreeSet::new(),
            item_renames: Vec::new(),
            old_files: old.texts.keys().cloned().collect(),
            new_files: new.texts.keys().cloned().collect(),
            modes: (old.modes.clone(), new.modes.clone()),
            file_moves: BTreeMap::new(),
            folders: Vec::new(),
            removed_files: BTreeSet::new(),
            comment_edits: BTreeSet::new(),
            doc_names: BTreeSet::new(),
        };
        trees.scan(entries);
        trees.folder_moves();
        trees.resolve_renamed_targets();
        trees.read_as_renamed(old);
        trees.load_data(old, new, entries);
        trees
    }

    /// Reads each old file whose new path has an other language of the same family (`a.js` that
    /// becomes `a.ts`) in the language of the new path: the statements give it the new code.
    fn read_as_renamed(&mut self, old: &Files) {
        let family = |from: &str, to: &str| {
            let (from, to) = (old.lang_of(from)?, Lang::of_path(to)?);
            (from != to && from.is_family(to)).then_some(to)
        };
        for (from, to) in &self.renames {
            if let (Some(lang), Some(text)) = (family(from, to), old.texts.get(from)) {
                self.old.insert(from.clone(), Source::parse(text, lang));
            }
        }
    }

    fn scan(&mut self, entries: &[Entry]) {
        for entry in entries {
            self.scan_one(entry);
        }
    }

    fn scan_one(&mut self, entry: &Entry) {
        match entry {
            Entry::Files { paths, body, .. } => {
                self.empty_olds(paths);
                self.scan(body);
            }
            Entry::Bind { body, .. } | Entry::In { body, .. } | Entry::Step { body, .. } => self.scan(body),
            Entry::Stmt(stmt) => self.scan_stmt(stmt),
            Entry::Error { .. } => {}
        }
    }

    /// An empty old source for each new source file of a `file` entry.
    fn empty_olds(&mut self, paths: &[String]) {
        for path in paths {
            self.empty_old(path);
        }
    }

    /// An empty old source for a new source file of the new tree that statements change.
    pub(crate) fn empty_old(&mut self, path: &str) {
        let added = Lang::of_path(path).filter(|_| !self.old.contains_key(path) && self.new.contains_key(path));
        if let Some(lang) = added {
            self.old.insert(path.to_string(), Source::parse("", lang));
            self.added.insert(path.to_string());
        }
    }

    fn scan_stmt(&mut self, stmt: &Stmt) {
        self.scan_paths(&stmt.op);
        match &stmt.op {
            Op::MoveFile { from, to, inner, .. } => {
                self.renames.insert(from.clone(), to.clone());
                self.file_moves.insert(from.clone(), stmt.id);
                self.scan(inner);
            }
            Op::MoveFolder { from, to } => self.folders.push((from.clone(), to.clone(), stmt.id)),
            Op::FileToModule { file, inner, .. } => {
                self.removed_files.insert(file.clone());
                self.scan(inner);
            }
            Op::ModuleToFile { file, inner, .. } => {
                self.empty_old(file);
                self.move_targets.insert(file.clone());
                self.scan(inner);
            }
            Op::RemoveFile(path) => {
                self.removed_files.insert(path.clone());
            }
            Op::Comment { from, to } => {
                self.comment_edits.insert((from.clone(), to.clone()));
            }
            Op::AddFile { path, body: Some(body) } => {
                self.empty_old(path);
                self.scan(body);
            }
            Op::Move {
                inner,
                file: Some(path),
                old,
                ..
            } => {
                self.moved_head(old);
                self.empty_old(path);
                if !self.old_files.contains(path) {
                    self.move_targets.insert(path.clone());
                }
                self.scan(inner);
            }
            Op::AddItem(name, _) => self.made(name),
            Op::Doc(name) => {
                self.doc_names.insert(name.name.trim().to_string());
            }
            Op::Add { new, inner, .. } => {
                if let Some(name) = Trees::item_head(new) {
                    self.made(&name);
                }
                self.scan(inner);
            }
            Op::Copy { from, to, inner, .. } => {
                self.made(&ScopeName::plain(&from.kind, to));
                self.scan(inner);
            }
            Op::Extract { item, inner, .. } => {
                self.made(item);
                self.scan(inner);
            }
            Op::MoveInto {
                old: Moved::Item(name),
                inner,
                ..
            } => {
                self.moved_items.insert((name.kind.clone(), name.normal()));
                self.scan(inner);
            }
            Op::MoveInto {
                old: Moved::Pattern(old),
                inner,
                ..
            }
            | Op::Move { old, inner, .. } => {
                self.moved_head(old);
                self.scan(inner);
            }
            Op::Replace { inner, .. }
            | Op::CopyRun { inner, .. }
            | Op::Rewrite { inner, .. }
            | Op::Wrap { inner, .. }
            | Op::Inline { inner, .. }
            | Op::ExtractLet { inner, .. } => self.scan(inner),
            Op::Rename { kind, from, to } => self.item_renames.push((kind.clone(), from.clone(), to.clone())),
            _ => {}
        }
    }

    /// Records the item that the text of a moved pattern starts with.
    fn moved_head(&mut self, old: &Block) {
        if let Some(name) = Trees::item_head(old) {
            self.moved_items.insert((name.kind.clone(), name.normal()));
        }
    }

    fn made(&mut self, name: &ScopeName) {
        self.made_items.insert((name.kind.clone(), name.normal()));
    }

    /// The kind and the name of the item that the text of an `add` starts with, after its
    /// attributes, docs, and qualifiers: `pub fn x …` gives `fn x`.
    pub(crate) fn item_head(code: &Block) -> Option<ScopeName> {
        let src = Source::part(&code.text, code.lang);
        let toks = &src.tokens.toks;
        let at = toks
            .iter()
            .position(|tok| (KINDS.contains(&tok.text.as_str()) && tok.text != "impl") || tok.text == "macro_rules")?;
        let macro_rules = toks[at].text == "macro_rules";
        let attrs = toks[..at].iter().fold((0_usize, true), |(depth, ok), tok| match tok.text.as_str() {
            "[" => (depth + 1, ok),
            "]" => (depth.saturating_sub(1), ok),
            _ if depth > 0 => (depth, ok),
            text => (
                depth,
                ok && (tok.class == crate::lex::Class::Doc
                    || matches!(
                        text,
                        "#" | "pub" | "crate" | "(" | ")" | "unsafe" | "async" | "extern" | "default" | "super" | "in" | "self"
                    )),
            ),
        });
        let skipped = attrs.1;
        let name = toks
            .get(at + 1 + usize::from(macro_rules))
            .filter(|tok| tok.class != crate::lex::Class::Punct)?;
        let kind = if macro_rules { "macro" } else { toks[at].text.as_str() };
        skipped.then(|| ScopeName {
            lang: code.lang,
            ..ScopeName::plain(kind, &name.text)
        })
    }
}
