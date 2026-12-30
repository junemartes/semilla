//! The evaluation of the entries of an intent file: the scopes, the statements, and their
//! edits.
//!
//! A scope is a set of places. The top scope is each source file of the old tree; `file` and
//! `in` narrow it. A statement applies at each place of its scope: a statement for one site
//! must fit exactly one site over all the places.

use std::collections::{BTreeMap, BTreeSet};

use crate::edits::Edit;
use crate::intent::{Entry, ScopeName, Stmt};
use crate::scope::{ItemScope, Place, Scope};
use crate::source::Source;

/// The parsed Rust files of the two trees.
pub(crate) struct Trees {
    /// Each Rust file of the old tree, and an empty source for each file that `add file` names.
    pub(crate) old: BTreeMap<String, Source>,
    pub(crate) new: BTreeMap<String, Source>,
    /// The old path and the new path of each renamed file.
    pub(crate) renames: BTreeMap<String, String>,
    /// The new Rust files that statements fill (`add file "PATH" { … }`, a `move` into the
    /// file, a `file "PATH" { … }` entry), with an empty old source.
    pub(crate) added: BTreeSet<String>,
    /// The new files that a `move` or a folder move fills.
    pub(crate) move_targets: BTreeSet<String>,
    /// The kind and the normal name of each item that a statement makes whole: `add fn x`,
    /// `add { fn x … }`, the target of a `copy` or of an extract. A site of an `add` inside
    /// such an item is no site.
    pub(crate) made_items: BTreeSet<(String, String)>,
    /// The kind and the normal name of each item that a statement moves: its name is free
    /// at its old place, so a new item of that name there is no change of it.
    pub(crate) moved_items: BTreeSet<(String, String)>,
    /// The kind (if the statement names one), the old name, and the new name of each `rename`.
    pub(crate) item_renames: Vec<(Option<String>, String, String)>,
    /// The paths of each file of the old tree and of the new tree.
    pub(crate) old_files: BTreeSet<String>,
    pub(crate) new_files: BTreeSet<String>,
    /// UTF-8 contents of data files named by literal replacements, on both sides.
    pub(crate) data: BTreeMap<String, (String, String)>,
    /// The mode of each file of the old tree and of the new tree that is no plain file.
    pub(crate) modes: (BTreeMap<String, crate::modes::Mode>, BTreeMap<String, crate::modes::Mode>),
    /// The statement of each old file that a `file "A" => "B"` or a `folder` statement moves.
    pub(crate) file_moves: BTreeMap<String, usize>,
    /// The old folder, the new folder, and the statement of each `folder` statement.
    pub(crate) folders: Vec<(String, String, usize)>,
    /// The files that `remove file` names: a folder move does not move them.
    pub(crate) removed_files: BTreeSet<String>,
    /// The FROM text and the TO text of each `comment "FROM" => "TO"`.
    pub(crate) comment_edits: BTreeSet<(String, String)>,
    /// The name of each node that a `doc KIND NAME` statement names: such a statement states
    /// the doc lines of that node, so an `add` does not take them.
    pub(crate) doc_names: BTreeSet<String>,
}

/// One site of a statement: the file and the line.
pub(crate) type SiteLine = (String, usize);

/// The result of a statement: its sites, or the reason why it is false.
#[derive(Clone, Debug)]
pub(crate) enum Outcome {
    Sites(Vec<SiteLine>),
    Fail(String),
}

/// The result of one statement.
#[derive(Clone, Debug)]
pub(crate) struct StmtResult {
    pub(crate) id: usize,
    pub(crate) line: usize,
    pub(crate) word: String,
    pub(crate) outcome: Outcome,
    pub(crate) notes: Vec<String>,
    /// The text that each hole bound at the first site, shown when the statement is false.
    pub(crate) binds: Vec<String>,
}

/// A file that a statement adds or removes.
#[derive(Clone, Debug)]
pub(crate) enum FileOp {
    Add(String),
    Remove(String),
    /// A changed file that is not Rust: the result has its new bytes.
    Change(String),
    Write(String, String),
    /// A file whose mode changes: the result has its new mode.
    Mode(String),
}

/// The edits and the sites of a true statement.
pub(crate) type Done = (Vec<Edit>, Vec<SiteLine>);

/// Plain renames that actually hit the declaration of a documented item, by old file and item range.
pub(crate) type DocRenames = BTreeMap<String, BTreeMap<(usize, usize), BTreeSet<String>>>;

/// The evaluation of an intent file.
pub(crate) struct Eval<'a> {
    pub(crate) shared: Vec<crate::conditions::Condition>,
    pub(crate) doc_renames: DocRenames,
    pub(crate) trees: &'a Trees,
    pub(crate) results: Vec<StmtResult>,
    pub(crate) edits: Vec<Edit>,
    pub(crate) errors: Vec<String>,
    pub(crate) file_ops: Vec<FileOp>,
    pub(crate) data_edits: crate::dataedit::DataEdits,
    /// The outer statement of each inner statement.
    pub(crate) parents: BTreeMap<usize, usize>,
    /// The statements that run now, the innermost last.
    outer: Vec<usize>,
    /// The hole texts of the first site of each statement with holes.
    /// The notes of a statement that its op gives with a true result (a plain rename of a
    /// name with two kinds).
    pub(crate) hints: BTreeMap<usize, Vec<String>>,
    pub(crate) binds: BTreeMap<usize, Vec<String>>,
    /// The ranges of the new tree that a move into a new item fills.
    pub(crate) slots: Vec<crate::into::Slot>,
    /// The node of the new tree that the NEW of each `wrap` writes: a move can fill a slot in
    /// its text (a condition that comes back around the wrapped code).
    pub(crate) wraps: Vec<crate::into::WrapNode>,
    /// The places that a move to a different file makes: the old range of the moved node and
    /// its range in the new file. A statement that names the new file finds the node there.
    pub(crate) made: Vec<Place>,
    /// The `file` entries that name only new files: they run after each other entry, so the
    /// places that moves make are known.
    deferred: Vec<crate::bindings::Deferred>,
    /// The statement and the path of each `add file "PATH"` with no body whose file other
    /// statements also fill: it adds the rest of the file after each other statement (see
    /// `addfile`).
    pub(crate) fills: Vec<(usize, String)>,
    /// The old code that a true `remove` takes away whole: the file, the byte range, and the
    /// statement. It is no site and no use of a different statement (see `Gone`).
    pub(crate) gone: Vec<Gone>,
    /// The statements that carry old code to a new place (`move`, `copy`, `inline`): a move
    /// takes its code out first, so code that a `remove` takes away stays a site of them and of
    /// their inner statements.
    carriers: BTreeSet<usize>,
    /// The `add` statements whose text starts with comment lines that the old tree can keep
    /// (see `keptcomment`).
    pub(crate) heads: Vec<crate::keptcomment::Head>,
    /// The holes of the NEW of the `add` whose inner statements run now: the name, the new
    /// file, and the token range in the new tree.
    pub(crate) add_holes: Vec<(String, String, usize, usize)>,
    /// The holes of each site of a `replace` or a `rewrite`, from its match.
    pub(crate) holes: Vec<crate::trace::SiteHoles>,
    /// The leaves that a `remove` takes from, or an `add` writes into, an old `use` group
    /// with braces (see `usegroup`).
    pub(crate) use_leaves: Vec<crate::usegroup::UseLeaf>,
}

/// Old code that a `remove` takes away whole. Each statement reads the old tree, and the code
/// of a removed node is in no tree that a different statement makes: a site or a use of a
/// statement for one site (and no use of `inline let`) inside it is no site when the statement
/// has a site outside it, unless the statement is the `remove` itself, or a `move`, a `copy`,
/// or an `inline` (or a statement inside one), which takes its code out first. A statement for
/// each site keeps its sites there: their edits go with the removed code. A
/// check finds the removed code with a first evaluation; it runs the second one, which leaves
/// such sites out, only when a statement of the first one is false.
#[derive(Clone, Debug)]
pub(crate) struct Gone {
    pub(crate) file: String,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) stmt: usize,
}

impl<'a> Eval<'a> {
    pub(crate) fn new(trees: &'a Trees, doc_renames: DocRenames) -> Eval<'a> {
        Eval {
            shared: Vec::new(),
            doc_renames,
            trees,
            results: Vec::new(),
            edits: Vec::new(),
            errors: Vec::new(),
            file_ops: Vec::new(),
            data_edits: crate::dataedit::DataEdits::default(),
            parents: BTreeMap::new(),
            outer: Vec::new(),
            binds: BTreeMap::new(),
            hints: BTreeMap::new(),
            slots: Vec::new(),
            wraps: Vec::new(),
            made: Vec::new(),
            deferred: Vec::new(),
            fills: Vec::new(),
            gone: Vec::new(),
            carriers: BTreeSet::new(),
            heads: Vec::new(),
            add_holes: Vec::new(),
            holes: Vec::new(),
            use_leaves: Vec::new(),
        }
    }

    /// The code that each true `remove` of this evaluation takes away whole.
    pub(crate) fn removed_code(&self) -> Vec<Gone> {
        let removes: BTreeSet<usize> = self
            .results
            .iter()
            .filter(|result| result.word == "remove" && matches!(result.outcome, Outcome::Sites(_)))
            .map(|result| result.id)
            .collect();
        self.edits
            .iter()
            .filter(|edit| removes.contains(&edit.stmt) && edit.parts.is_empty())
            .map(|edit| Gone {
                file: edit.file.clone(),
                start: edit.start,
                end: edit.end,
                stmt: edit.stmt,
            })
            .collect()
    }

    /// Inner statements of a copy, move or inline describe the carried code.
    pub(crate) fn inside_carrier(&self) -> bool {
        self.outer.iter().any(|id| self.carriers.contains(id))
    }

    /// True if the old bytes `start..end` of `file` lie in code that a `remove` takes away,
    /// and that `remove` is not the statement that runs now or a statement around it.
    pub(crate) fn in_gone(&self, file: &str, (start, end): (usize, usize)) -> bool {
        let carried = self.inside_carrier();
        !carried
            && self
                .gone
                .iter()
                .any(|gone| gone.file == file && gone.start <= start && end <= gone.end && !self.outer.contains(&gone.stmt))
    }

    /// The places of the top scope: each source file of the old tree that the new tree keeps
    /// (by its path or by a rename).
    pub(crate) fn top(&self) -> Vec<Place> {
        let kept = |path: &&String| self.trees.new.contains_key(self.trees.renames.get(*path).unwrap_or(path));
        let paths = self.trees.old.keys().filter(|path| !self.trees.added.contains(*path)).filter(kept);
        paths.filter_map(|path| self.file_place(path)).collect()
    }

    /// The place of a whole old file, with the new file of its path or of its rename.
    pub(crate) fn file_place(&self, path: &str) -> Option<Place> {
        let src = self.trees.old.get(path)?;
        let new_file = self.trees.renames.get(path).cloned().unwrap_or_else(|| path.to_string());
        let new = self.trees.new.get(&new_file).map(Scope::file);
        Some(Place {
            file: path.to_string(),
            new_file,
            old: Scope::file(src),
            new,
        })
    }

    pub(crate) fn old_src(&self, place: &Place) -> &'a Source {
        &self.trees.old[&place.file]
    }

    pub(crate) fn new_src(&self, place: &Place) -> Option<&'a Source> {
        self.trees.new.get(&place.new_file)
    }

    pub(crate) fn entries(&mut self, entries: &[Entry], ctx: &[Place]) {
        for entry in entries {
            self.entry(entry, ctx);
        }
    }

    pub(crate) fn entry(&mut self, entry: &Entry, ctx: &[Place]) {
        match entry {
            Entry::Bind { pattern, line, body, .. } => self.binding(pattern, *line, body, ctx),
            Entry::Files { paths, line, body, .. } => self.files(paths, *line, body),
            Entry::In { scope, line, body } => match self.narrow(&scope.within, ctx).and_then(|places| self.find_in(scope, &places)) {
                Ok(places) => self.entries(body, &places),
                Err(message) => self.fail_all(
                    body,
                    &format!("the scope `in {} …` of intent line {line} is not found: {message}", scope.kind),
                ),
            },
            Entry::Step { body, .. } => self.entries(body, ctx),
            Entry::Stmt(stmt) => self.stmt(stmt, ctx),
            Entry::Error { line, message } => self.errors.push(format!("intent line {line}: {message}")),
        }
    }

    fn files(&mut self, paths: &[String], line: usize, body: &[Entry]) {
        let paths: Vec<String> = paths.iter().map(|path| self.trees.old_path(path).to_string()).collect();
        let paths = paths.as_slice();
        if paths.iter().all(|path| self.trees.added.contains(path)) {
            self.deferred.push(crate::bindings::Deferred {
                paths: paths.to_vec(),
                body: body.to_vec(),
                shared: self.shared.clone(),
            });
            return;
        }
        let missing: Vec<&String> = paths.iter().filter(|path| self.file_place(path).is_none()).collect();
        if missing.is_empty() {
            let places: Vec<Place> = paths.iter().filter_map(|path| self.file_place(path)).collect();
            return self.entries(body, &places);
        }
        let names: Vec<String> = missing.iter().map(|path| format!("\"{path}\"")).collect();
        let message = format!(
            "intent line {line}: the old tree has no source file {} (a new file is `add file \"PATH\"`)",
            names.join(", ")
        );
        self.fail_all(body, &message);
        self.errors.push(message);
    }

    /// The `file` entries of new files: their places are the nodes that moves put into those
    /// files (by the new range of each node, and the old range where its text comes from),
    /// then the whole new files. A statement there names a moved node by its new place, and
    /// its anchors fit the moved text.
    pub(crate) fn run_deferred(&mut self) {
        for entry in std::mem::take(&mut self.deferred) {
            entry.run(self);
        }
    }

    /// Adds each parse error of the file that no evaluation reported: an error inside the body
    /// or the inner statements of a statement that did not apply is an answer too.
    pub(crate) fn report_errors(&mut self, entries: &[Entry]) {
        for error in Entry::errors(entries) {
            if !self.errors.contains(&error) {
                self.errors.push(error);
            }
        }
    }

    pub(crate) fn fail_all(&mut self, body: &[Entry], message: &str) {
        for entry in body {
            self.fail_entry(entry, message);
        }
    }

    fn fail_entry(&mut self, entry: &Entry, message: &str) {
        match entry {
            Entry::Bind { body, .. } | Entry::In { body, .. } | Entry::Step { body, .. } | Entry::Files { body, .. } => self.fail_all(body, message),
            Entry::Stmt(stmt) => self.record(stmt, Outcome::Fail(message.to_string())),
            Entry::Error { line, message } => self.errors.push(format!("intent line {line}: {message}")),
        }
    }

    pub(crate) fn record(&mut self, stmt: &Stmt, outcome: Outcome) {
        self.results.push(StmtResult {
            id: stmt.id,
            line: stmt.line,
            word: stmt.word.clone(),
            outcome,
            notes: self.hints.remove(&stmt.id).unwrap_or_default(),
            binds: self.binds.remove(&stmt.id).unwrap_or_default(),
        });
    }

    fn stmt(&mut self, stmt: &Stmt, ctx: &[Place]) {
        if let Some(outer) = self.outer.last() {
            self.parents.insert(stmt.id, *outer);
        }
        // A file move is the scope of its inner statements, not a hole around them.
        let scope_only = matches!(stmt.op, crate::intent::Op::MoveFile { .. });
        if !scope_only {
            self.outer.push(stmt.id);
        }
        if matches!(stmt.word.as_str(), "move" | "copy") || matches!(stmt.op, crate::intent::Op::Inline { .. }) {
            self.carriers.insert(stmt.id);
        }
        let done = self.edits_of(stmt, ctx);
        if !scope_only {
            self.outer.pop();
        }
        match done {
            Ok((edits, sites)) => {
                self.record(stmt, Outcome::Sites(sites));
                self.edits.extend(edits);
            }
            Err(message) => self.record(stmt, Outcome::Fail(message)),
        }
    }

    /// The items of a kind and a name in a scope of a source, in the order of the source.
    pub(crate) fn items(src: &Source, scope: &Scope, name: &ScopeName) -> Vec<Scope> {
        Eval::named(src, scope, name).iter().map(|item| Scope::of_item(src, item)).collect()
    }

    fn named(src: &Source, scope: &Scope, name: &ScopeName) -> Vec<ItemScope> {
        let wanted = name.normal();
        ItemScope::all_of(src, &name.kind)
            .into_iter()
            .filter(|item| item.kind == name.kind && item.named(&wanted))
            .filter(|item| scope.holds(item.range(src)))
            .collect()
    }

    /// The items of a source that have the kind and the name of `item`. When there is more than one
    /// in a language that declares an item apart from its body or its type, only the ones of the
    /// same type that have a body as `item` has one.
    pub(crate) fn like(src: &Source, scope: &Scope, item: &ItemScope) -> Vec<Scope> {
        let items = Eval::named(src, scope, &ScopeName::plain(item.kind, &item.name));
        let twins = src.lang.is_lowered() && items.len() > 1;
        let same = |other: &&ItemScope| !twins || (other.has_body(), &other.owner) == (item.has_body(), &item.owner);
        items.iter().filter(same).map(|other| Scope::of_item(src, other)).collect()
    }

    /// The items that a name means: the one definition with a body, and not the declarations with
    /// no body next to it (the prototypes of C, the overloads of TypeScript), else each item.
    fn definitions(src: &Source, scope: &Scope, name: &ScopeName) -> Vec<Scope> {
        let items = Eval::named(src, scope, name);
        let bodies: Vec<&ItemScope> = items.iter().filter(|item| src.lang.is_lowered() && item.has_body()).collect();
        let declares = |item: &&ItemScope| match bodies.as_slice() {
            [only] => only.node != item.node && only.node.parent() == item.node.parent(),
            _ => false,
        };
        items
            .iter()
            .filter(|item| !declares(item))
            .map(|item| Scope::of_item(src, item))
            .collect()
    }

    /// The places of a path of scopes in `ctx`, outermost first. A scope of the kind `file`
    /// keeps the places of that file; with no such place in `ctx`, it is the whole file.
    pub(crate) fn narrow(&self, within: &[ScopeName], ctx: &[Place]) -> Result<Vec<Place>, String> {
        within.iter().try_fold(ctx.to_vec(), |places, scope| {
            if scope.kind != "file" {
                return self.find_in(scope, &places);
            }
            let path = scope.name.as_str();
            let kept: Vec<Place> = places
                .iter()
                .filter(|place| place.file == path || place.new_file == path)
                .cloned()
                .collect();
            if !kept.is_empty() {
                return Ok(kept);
            }
            let whole = self.file_place(path).or_else(|| {
                let (old, _) = self.trees.renames.iter().find(|(_, to)| to.as_str() == path)?;
                self.file_place(old)
            });
            whole.map(|place| vec![place]).ok_or_else(|| format!("no file \"{path}\" in the scope"))
        })
    }

    /// True for an item scope that no other item of the source holds: an item at the top
    /// level of its file.
    pub(crate) fn top_level(src: &Source, scope: &Scope) -> bool {
        !ItemScope::all(src).iter().any(|item| {
            let (lo, hi) = item.range(src);
            (lo, hi) != (scope.lo, scope.hi) && lo <= scope.lo && scope.hi <= hi
        })
    }

    /// The places of the items of `name` in each place of `ctx`. The new side of the k-th item
    /// of a place is the k-th item of that name in the new side of the place.
    fn find_in(&self, name: &ScopeName, ctx: &[Place]) -> Result<Vec<Place>, String> {
        let mut found: Vec<Place> = ctx.iter().flat_map(|place| self.scope_items_of(place, name)).collect();
        // Inside a move or a copy, the scope can name the moved item itself.
        if found.is_empty() {
            found = ctx.iter().filter(|place| self.is_scope_item(place, name)).cloned().collect();
        }
        if found.is_empty() {
            return Err(format!(
                "no {} `{}`; the candidates: {}{}",
                name.kind,
                name.name.trim(),
                self.candidates(name, ctx),
                self.new_name_hint(name)
            ));
        }
        name.picked("in")?;
        Ok(found)
    }

    /// The name that a `rename` with the kind of the item gives to an old item: `rename fn
    /// new => with_seed`. A plain rename can be the rename of a local name in one scope.
    /// The name of an impl block is its header: its new name is the header with the renames of
    /// the types (a `rename` of a struct, enum, union, trait, or type alias, or a `rename` with
    /// no kind) on each name token, so `in impl { A<'_> }` after `rename struct A => B` has the
    /// new side `impl B<'_>`.
    pub(crate) fn renamed(&self, name: &ScopeName) -> Option<ScopeName> {
        if name.kind == "impl" {
            let to = self.renamed_header(&name.name);
            return (to != name.name).then(|| ScopeName { name: to, ..name.clone() });
        }
        let old = name.name.trim();
        self.trees
            .item_renames
            .iter()
            .find(|(kind, from, _)| from == old && kind.as_ref() == Some(&name.kind))
            .map(|(_, _, to)| ScopeName {
                name: to.clone(),
                ..name.clone()
            })
    }

    /// The kinds of a rename that can give a name token of an impl header.
    const TYPES: [&str; 5] = ["struct", "enum", "union", "trait", "type"];

    /// An impl header with the type renames of `renamed` on each name token.
    fn renamed_header(&self, header: &str) -> String {
        Eval::map_words(header, |word| {
            self.trees
                .item_renames
                .iter()
                .find(|(kind, from, _)| from == word && kind.as_deref().is_none_or(|kind| Eval::TYPES.contains(&kind)))
                .map(|(_, _, to)| to.clone())
        })
    }

    /// An impl header with the type renames of `renamed` the other way: the old header of a new
    /// header, when a rename gives one of its name tokens.
    fn old_header(&self, header: &str) -> Option<String> {
        let old = Eval::map_words(header, |word| {
            self.trees
                .item_renames
                .iter()
                .find(|(kind, _, to)| to == word && kind.as_deref().is_none_or(|kind| Eval::TYPES.contains(&kind)))
                .map(|(_, from, _)| from.clone())
        });
        (old != header && self.renamed_header(&old) == header).then_some(old)
    }

    /// A text with each name token (not a lifetime) that `to` maps written as its image.
    fn map_words(text: &str, to: impl Fn(&str) -> Option<String>) -> String {
        let mut out = String::new();
        let mut word = String::new();
        for c in text.chars().chain(std::iter::once(' ')) {
            if c.is_alphanumeric() || c == '_' {
                word.push(c);
                continue;
            }
            let image = (!word.is_empty() && !out.ends_with('\'')).then(|| to(&word)).flatten();
            out.push_str(image.as_deref().unwrap_or(&word));
            word.clear();
            out.push(c);
        }
        out.pop();
        out
    }

    /// A hint for a name that a `rename` gives: a scope names the old item by its old name.
    pub(crate) fn new_name_hint(&self, name: &ScopeName) -> String {
        if name.kind == "impl" {
            return self.old_header(&name.name).map_or_else(String::new, |old| {
                format!(
                    "; `{}` is the header after a `rename` of a type: a scope names the old impl block by its old header, `impl {{ {} }}`",
                    name.name.trim(),
                    old.trim()
                )
            });
        }
        let shown = name.name.trim();
        self.trees
            .item_renames
            .iter()
            .find(|(kind, _, to)| to == shown && kind.as_ref() == Some(&name.kind))
            .map_or_else(String::new, |(_, from, _)| {
                format!(
                    "; `{shown}` is the new name that a `rename` gives to `{} {from}`: name the old item by its old name",
                    name.kind
                )
            })
    }

    /// The pairs of the old and the new items of `name` in one place.
    pub(crate) fn items_of(&self, place: &Place, name: &ScopeName) -> Vec<Place> {
        self.items_with_twins(place, name, false)
    }

    /// The items of `items_of` as scopes. A scope names old code: an item whose head a
    /// statement changes (`impl F<'_>` that becomes `impl F`) has no new item of its name, and
    /// its new node is the node of its kind at its index (see below).
    fn scope_items_of(&self, place: &Place, name: &ScopeName) -> Vec<Place> {
        self.items_with_twins(place, name, true)
    }

    fn items_with_twins(&self, place: &Place, name: &ScopeName, as_scope: bool) -> Vec<Place> {
        let old = Eval::definitions(self.old_src(place), &place.old, name);
        // The new side of an old item that a `rename` renames is the item of the new name.
        let new_name = self.renamed(name).unwrap_or_else(|| name.clone());
        let new = match (self.new_src(place), &place.new) {
            (Some(src), Some(scope)) => Eval::definitions(src, scope, &new_name),
            _ => Vec::new(),
        };
        // A scope names old code. A local scope whose name an inner statement changes (the
        // pattern of a `let`, the tree of a `use`), and an item scope whose head a statement
        // changes, have no new node of that name: the new node is
        // the node of its kind at the same index in the new place, when the two places have
        // equal counts of such nodes; else the one node that `Eval::between_twins` gives.
        let local = crate::intent::LOCAL_KINDS.contains(&name.kind.as_str());
        let kind_items = |src: &Source, scope: &Scope| {
            ItemScope::all_of(src, &name.kind)
                .into_iter()
                .filter(|item| item.kind == name.kind && scope.holds(item.range(src)))
                .map(|item| (item.normal(), Scope::of_item(src, &item)))
                .collect::<Vec<(String, Scope)>>()
        };
        let by_index = |scope: &Scope| -> Option<Scope> {
            let (src, at) = (self.new_src(place)?, place.new.as_ref()?);
            let olds = kind_items(self.old_src(place), &place.old);
            let news = kind_items(src, at);
            let j = olds.iter().position(|(_, other)| (other.lo, other.hi) == (scope.lo, scope.hi))?;
            if olds.len() == news.len() {
                return Some(news[j].1);
            }
            Eval::between_twins(&olds, &news, j)
        };
        let found = old.len() == new.len();
        old.into_iter()
            .enumerate()
            .map(|(k, scope)| Place {
                file: place.file.clone(),
                new_file: place.new_file.clone(),
                new: if let Some(targets) = self.doc_renames.get(&place.file).and_then(|items| items.get(&(scope.lo, scope.hi))) {
                    targets.iter().next().filter(|_| targets.len() == 1).and_then(|to| {
                        let target = ScopeName {
                            name: to.clone(),
                            ..name.clone()
                        };
                        let items = Eval::items(self.new_src(place)?, place.new.as_ref()?, &target);
                        match items.as_slice() {
                            [item] => Some(*item),
                            _ => None,
                        }
                    })
                } else if (local && !found) || (as_scope && new.is_empty()) {
                    by_index(&scope)
                } else {
                    new.get(k).copied()
                },
                old: scope,
            })
            .collect()
    }

    /// The new node of old local node `j` (of `olds`, each with its name) when the new place has
    /// a different count of nodes of its kind: the one node of `news` between the new twins (the
    /// one new node of an equal name) of its nearest old neighbors with a twin, that is no twin
    /// of an old node, and whose name holds the tokens of the old name in their order, or the
    /// reverse. `None` when no such node or more than one is there.
    fn between_twins(olds: &[(String, Scope)], news: &[(String, Scope)], j: usize) -> Option<Scope> {
        let twin = |name: &String| {
            let mut at = news.iter().enumerate().filter(|(_, (new, _))| new == name).map(|(k, _)| k);
            at.next().filter(|_| at.next().is_none())
        };
        let lo = olds[..j].iter().rev().find_map(|(name, _)| twin(name)).map_or(0, |k| k + 1);
        let hi = olds[j + 1..].iter().find_map(|(name, _)| twin(name)).unwrap_or(news.len());
        let holds = |long: &str, short: &str| {
            let mut tokens = long.split(' ');
            short.split(' ').all(|token| tokens.any(|other| other == token))
        };
        let old = &olds[j].0;
        let mut fits = news
            .get(lo..hi)?
            .iter()
            .filter(|(name, _)| !olds.iter().any(|(other, _)| other == name))
            .filter(|(name, _)| holds(name, old) || holds(old, name))
            .map(|(_, scope)| *scope);
        fits.next().filter(|_| fits.next().is_none())
    }

    fn candidates(&self, name: &ScopeName, ctx: &[Place]) -> String {
        let all: Vec<String> = ctx
            .iter()
            .flat_map(|place| {
                let src = self.old_src(place);
                ItemScope::all_of(src, &name.kind)
                    .into_iter()
                    .filter(|item| item.kind == name.kind && place.old.holds(item.range(src)))
                    .map(move |item| {
                        format!(
                            "{} (\"{}\" line {})",
                            item.label(),
                            place.file,
                            src.tokens.line(src.tokens.bytes(item.range(src).0, item.range(src).0).0)
                        )
                    })
            })
            .take(12)
            .collect();
        if all.is_empty() { "none".to_string() } else { all.join(", ") }
    }
}
