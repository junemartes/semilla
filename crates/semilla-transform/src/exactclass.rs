//! The class of the hidden tokens of a statement (see "The classes" in `README.md`).
//!
//! - A word STAYS UNDER A HOLE in two cases. (1) An old token of an edit of the statement (an
//!   edit of an inner statement inside it owns its own tokens) keeps an image, and one longest
//!   common run of the new tokens of the site (the made tokens and these images) and of the
//!   new side outside its holes does not pair the image: the new text does not write it.
//!   (2) The run of the tokens that stay pairs it, and the new side does not write it: the
//!   statement removes it and makes it again through a hole. A new side that writes the
//!   token pastes it (E2): a hole of the old side alone does not keep a token. A mark (`(`, `;`, `,`)
//!   does not count: two different nodes share marks.
//! - `mixed`: a word that stays under a hole, and a hidden token between the first and the
//!   last token that stays at one site (one edit of the statement, in one file, on its side). The template covers kept code with a
//!   change inside, and the text does not state the change. The hidden tokens outside that
//!   span (the head of an extract, the new code of a `wrap`) count as whole.
//! - `whole-new`, `whole-removed`, `whole-replaced`: hidden new tokens, hidden removed tokens,
//!   or both, and no word that stays under a hole.
//! - `doc`: hidden tokens of a `doc` or of a text from the new tree.
//! - `exact`: no hidden token (variant N). A statement that names a whole item is `exact`.

use std::collections::BTreeMap;

use crate::exact::{Align, At, Census, Exact, ExactStmt, HiddenKind, Line};

/// The class of the hidden tokens of a statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExactClass {
    Exact,
    WholeNew,
    WholeRemoved,
    WholeReplaced,
    Mixed,
    Doc,
}

/// The kind of command of a `mixed` statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Command {
    Replace,
    Rewrite,
    Add,
    Move,
    Extract,
    Wrap,
    Inline,
    Other,
}

impl Command {
    /// The kinds in the order of the output.
    const ALL: [Command; 8] = [
        Command::Replace,
        Command::Rewrite,
        Command::Add,
        Command::Move,
        Command::Extract,
        Command::Wrap,
        Command::Inline,
        Command::Other,
    ];

    /// The kind of command of a statement kind.
    fn of(kind: &str) -> Command {
        match kind {
            "replace {}" | "replace item" => Command::Replace,
            "rewrite" => Command::Rewrite,
            "add {}" => Command::Add,
            "move" => Command::Move,
            "extract" => Command::Extract,
            "wrap" => Command::Wrap,
            "inline" => Command::Inline,
            _ => Command::Other,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Command::Replace => "replace",
            Command::Rewrite => "rewrite",
            Command::Add => "add",
            Command::Move => "move",
            Command::Extract => "extract",
            Command::Wrap => "wrap",
            Command::Inline => "inline",
            Command::Other => "other",
        }
    }
}

impl ExactClass {
    /// The classes in the order of the output.
    const ALL: [ExactClass; 6] = [
        ExactClass::Exact,
        ExactClass::WholeNew,
        ExactClass::WholeRemoved,
        ExactClass::WholeReplaced,
        ExactClass::Mixed,
        ExactClass::Doc,
    ];

    /// The short name of the class in the output.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ExactClass::Exact => "exact",
            ExactClass::WholeNew => "whole-new",
            ExactClass::WholeRemoved => "whole-removed",
            ExactClass::WholeReplaced => "whole-replaced",
            ExactClass::Mixed => "mixed",
            ExactClass::Doc => "doc",
        }
    }
}

impl ExactStmt {
    /// The statement with its class.
    pub(crate) fn classed(mut self) -> ExactStmt {
        let (new, removed) = self.hidden(false);
        self.class = match (new + removed, self.hidden_kind) {
            (0, _) => ExactClass::Exact,
            (_, HiddenKind::Doc) => ExactClass::Doc,
            _ if self.kept > 0 && self.inside != (0, 0) => ExactClass::Mixed,
            _ if removed == 0 => ExactClass::WholeNew,
            _ if new == 0 => ExactClass::WholeRemoved,
            _ => ExactClass::WholeReplaced,
        };
        self
    }

    /// The hidden tokens by class: under `whole-new`, under `whole-removed`, of `mixed`. The
    /// hidden tokens of a `mixed` statement outside the code that stays count as whole.
    #[must_use]
    pub fn by_class(&self) -> (usize, usize, usize) {
        let (new, removed) = self.hidden(false);
        match self.class {
            ExactClass::WholeNew | ExactClass::WholeRemoved | ExactClass::WholeReplaced => (new, removed, 0),
            ExactClass::Mixed => (new - self.inside.0, removed - self.inside.1, self.inside.0 + self.inside.1),
            ExactClass::Exact | ExactClass::Doc => (0, 0, 0),
        }
    }

    /// The lines of the hidden tokens: true for the old side, the file, the line from 1.
    pub(crate) fn hidden_at(&self) -> impl Iterator<Item = (bool, String, usize)> + '_ {
        let new = self.hidden_new.iter().map(|(file, line)| (false, file.clone(), *line));
        new.chain(self.hidden_removed.iter().map(|(file, line)| (true, file.clone(), *line)))
    }

    /// The lines of the hidden tokens and of the words that stay under a hole.
    pub(crate) fn all_lines(&self) -> impl Iterator<Item = (bool, String, usize)> + '_ {
        self.hidden_at().chain(self.kept_lines.iter().cloned())
    }

    /// The text of the class on the line of the statement.
    pub(crate) fn class_text(&self) -> String {
        let (new, removed, mixed) = self.by_class();
        format!(
            "; class {}; whole-new {new}; whole-removed {removed}; mixed hidden {mixed}; kept under holes {} (marks {})",
            self.class.name(),
            self.kept,
            self.kept_marks
        )
    }
}

impl Exact {
    /// The summary lines of the classes: the statements and tokens by class, the `mixed`
    /// statements by kind of command, and each `mixed` statement (hidden, kept, inner).
    pub(crate) fn classes(&self) -> String {
        let count = |class: ExactClass| self.stmts.iter().filter(|stmt| stmt.class == class).count();
        let classes: Vec<String> = ExactClass::ALL
            .iter()
            .map(|class| format!("{} {}", class.name(), count(*class)))
            .collect();
        let tokens = self.stmts.iter().fold((0, 0, 0, 0), |sum, stmt| {
            let (new, removed, mixed) = stmt.by_class();
            let kept = if stmt.class == ExactClass::Mixed { stmt.kept } else { 0 };
            (sum.0 + new, sum.1 + removed, sum.2 + mixed, sum.3 + kept)
        });
        let marks = self
            .stmts
            .iter()
            .filter(|stmt| matches!(stmt.class, ExactClass::WholeNew | ExactClass::WholeRemoved | ExactClass::WholeReplaced))
            .filter(|stmt| stmt.kept_marks > 0)
            .count();
        let mixed: Vec<&ExactStmt> = self.stmts.iter().filter(|stmt| stmt.class == ExactClass::Mixed).collect();
        let kinds = mixed.iter().fold(BTreeMap::new(), |mut map: BTreeMap<Command, usize>, stmt| {
            *map.entry(Command::of(&stmt.kind)).or_default() += 1;
            map
        });
        let kinds: Vec<String> = Command::ALL
            .iter()
            .map(|kind| format!("{} {}", kind.name(), kinds.get(kind).copied().unwrap_or_default()))
            .collect();
        let each: Vec<String> = mixed
            .iter()
            .map(|stmt| format!("{} {} {}", stmt.by_class().2, stmt.kept, u8::from(stmt.inner)))
            .collect();
        format!(
            "exact classes: {}; tokens whole-new {}, whole-removed {}, mixed hidden {}, mixed kept {}; whole with marks only under a hole {marks}; changed lines under a mixed statement {}\nexact mixed kinds: {}\nexact mixed statements (hidden, kept, inner): {}\n",
            classes.join("; "),
            tokens.0,
            tokens.1,
            tokens.2,
            tokens.3,
            self.mixed_lines,
            kinds.join("; "),
            if each.is_empty() { "none".to_string() } else { each.join("; ") }
        )
    }
}

/// The inputs of the tokens that stay under the holes of one statement.
pub(crate) struct Under<'c, 'a> {
    pub(crate) census: &'c Census<'a>,
    pub(crate) id: usize,
    /// The made tokens and the removed tokens of the statement.
    pub(crate) sides: (&'c [At], &'c [At]),
    /// The pairs of the run of the tokens that stay (made, removed).
    pub(crate) stay: &'c [(usize, usize)],
    /// The made tokens that the new side writes.
    pub(crate) written: &'c std::collections::BTreeSet<usize>,
    /// The tokens of the new side outside its holes, once for each site; `None` when the
    /// statement writes each token.
    pub(crate) text: Option<Vec<String>>,
    /// The hidden new tokens and the hidden removed tokens.
    pub(crate) hidden: (&'c [At], &'c [At]),
}

/// A token that stays under a hole: its new token and its old token.
type Stays = (At, At);

/// A site of a statement on one side: its edit (file and first byte), and the file of the side.
type Site<'f> = (Option<(String, usize)>, &'f str);

/// The tokens that stay under the holes of one statement.
pub(crate) struct Kept {
    pub(crate) words: usize,
    pub(crate) marks: usize,
    pub(crate) lines: Vec<Line>,
    pub(crate) inside: (usize, usize),
}

impl Under<'_, '_> {
    /// The old tokens of the edits of the statement with their new tokens. The smallest edit
    /// that holds an old token owns it.
    fn images(&self) -> Vec<(At, At)> {
        let map = &self.census.pairs.map;
        let files = map
            .edits
            .iter()
            .filter_map(|(file, edits)| Some((file, edits, map.old.get(file)?, &map.images.get(file)?.0)));
        files
            .flat_map(|(file, edits, src, images)| {
                let owner = move |i: usize| {
                    let tok = &src.tokens.toks[i];
                    let holds = edits.iter().filter(|edit| edit.0 <= tok.start && tok.end <= edit.1);
                    holds.min_by_key(|edit| edit.1 - edit.0).map(|edit| edit.2)
                };
                let mine = edits.iter().filter(|edit| edit.2 == self.id);
                mine.flat_map(move |edit| {
                    let (lo, hi) = src.tokens.range_of(edit.0, edit.1);
                    (lo..hi)
                        .filter(move |i| owner(*i) == Some(self.id))
                        .filter_map(move |i| Some(((file.clone(), i), images[i].clone()?)))
                })
            })
            .collect()
    }

    /// The edit of the statement that holds an old token: its file and its first byte. The
    /// smallest edit owns the token.
    fn edit_of(&self, (file, i): &At) -> Option<(String, usize)> {
        let map = &self.census.pairs.map;
        let tok = &map.old.get(file)?.tokens.toks[*i];
        let holds = map
            .edits
            .get(file)?
            .iter()
            .filter(|edit| edit.2 == self.id && edit.0 <= tok.start && tok.end <= edit.1);
        holds.min_by_key(|edit| edit.1 - edit.0).map(|edit| (file.clone(), edit.0))
    }

    /// The count of the hidden tokens of one side between the first and the last token that
    /// stays at one site (one edit of the statement), in one file on that side.
    fn inside(&self, stays: &[Stays], hidden: &[At], old: bool) -> usize {
        let spans = stays
            .iter()
            .fold(BTreeMap::new(), |mut spans: BTreeMap<Site, (usize, usize)>, (new, was)| {
                let (file, i) = if old { was } else { new };
                let span = spans.entry((self.edit_of(was), file.as_str())).or_insert((*i, *i));
                *span = (span.0.min(*i), span.1.max(*i));
                spans
            });
        let within = |(file, i): &At| spans.iter().any(|((_, at), (lo, hi))| at == file && lo < i && i < hi);
        hidden.iter().filter(|at| within(at)).count()
    }

    /// The words and the marks that stay under the holes, and the lines of the words.
    pub(crate) fn kept(&self) -> Kept {
        let census = self.census;
        let (made, removed) = self.sides;
        let images = self.images();
        let mut site: Vec<(&At, Option<&At>)> = made
            .iter()
            .map(|at| (at, None))
            .chain(images.iter().map(|(old, new)| (new, Some(old))))
            .collect();
        site.sort();
        site.dedup_by(|a, b| a.0 == b.0);
        let texts: Vec<&str> = site.iter().map(|(at, _)| census.text_of(false, at)).collect();
        let written = self
            .text
            .as_ref()
            .map_or_else(|| (0..texts.len()).collect(), |text| Align::paired(&texts, text));
        let kept_images = site
            .iter()
            .enumerate()
            .filter(|(k, _)| !written.contains(k))
            .filter_map(|(_, (new, old))| Some(((*new).clone(), (*old)?.clone())));
        let again = self
            .stay
            .iter()
            .filter(|(n, _)| !self.written.contains(n))
            .map(|(n, o)| (made[*n].clone(), removed[*o].clone()));
        let all: Vec<Stays> = kept_images.chain(again).collect();
        let inside = (self.inside(&all, self.hidden.0, false), self.inside(&all, self.hidden.1, true));
        let (words, marks): (Vec<Stays>, Vec<Stays>) = all.into_iter().partition(|(new, _)| Align::word(census.text_of(false, new)));
        let line = |old: bool, at: &At| {
            let (file, line) = census.line_of(old, at);
            (old, file, line)
        };
        let lines = words.iter().flat_map(|(new, old)| [line(false, new), line(true, old)]).collect();
        Kept {
            words: words.len(),
            marks: marks.len(),
            lines,
            inside,
        }
    }
}
