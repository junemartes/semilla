//! The similarity of each whole thing that a statement adds or removes with the code of the
//! other tree (see "The similarity of a whole thing" in `README.md`). It is a measure: it
//! refuses no statement.
//!
//! - A WHOLE THING is a top list element whose tokens a statement that names or writes whole
//!   things (`add fn f`, `remove fn f`, `replace fn f`, `add { … }`, `remove { … }`) makes or
//!   removes, or the file of `add file` and `remove file`.
//! - The SIMILARITY of a thing X with a candidate Y is the count of the tokens of one longest
//!   common run of the counted token texts of X and Y (in order), divided by the count of the
//!   counted tokens of the larger of the two. So a high similarity needs a large common part of
//!   EACH of them: a small thing in a large candidate is not similar. Each decision (the answer
//!   `SIMILAR:`, the warnings, and the note `similar:`) counts by one measure, [`MEASURE`]: the
//!   names, the literals, and the operators, with no name of the item itself.
//! - The candidates of a thing are elements of the same kind (files for a file) of the other
//!   side, in three classes: (i-same) the whole things of the other side of the same intent
//!   file in the SAME GAP of one list (a whole old thing that a whole new thing replaces);
//!   (i-other) the other whole things of the other side of the same intent file; (ii) the
//!   elements with the same kind and name, and for an element with no name, the elements of
//!   its kind in the twin of its parent.
//! - A removed old element and an added new element are in the same gap when the parent of the
//!   new one is the twin of the parent of the old one, and the new one lies between the images
//!   of the nearest kept old tokens before and after the old one in its parent. A file is in no
//!   gap.
//! - The best candidate of a class is exact: the candidates go in the order of a bound (the
//!   count of the tokens of X that Y also holds, by text, divided by the larger count), and a
//!   candidate whose bound is not more than the best similarity found so far is not compared.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::rs::SyntaxKind;

use crate::holes::Ref;
use crate::intent::{Entry, Op, Parser};
use crate::lex::Class;
use crate::mapcount::Sides;
use crate::source::Source;
use crate::stmttokens::{Align, At, StmtTokens};
use crate::trace::Prov;

/// The tokens that a measure of the similarity counts (see "The measures of the similarity" in
/// `README.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    /// M1: each token (no layout, no plain comment).
    All,
    /// M2: only the leaves with content: the names, the literals, and the operators. A
    /// keyword, a bracket, a separator, and a doc comment do not count.
    Content,
    /// M3: the tokens of [`Measure::Content`] with no name of the item itself.
    Unnamed,
}

impl Measure {
    /// The three measures in the order M1, M2, M3.
    pub const ALL: [Measure; 3] = [Measure::All, Measure::Content, Measure::Unnamed];

    /// True when token `i` of a source is a leaf with content, by the kind of its syntax token:
    /// a name (`IDENT`, a lifetime, `self`, `Self`), a literal (also `true` and `false`), or an
    /// operator: a punctuation that is no bracket (`(`, `[`, `{`, and `<` or `>` outside a
    /// binary expression) and no separator (`,`, `;`, `:`, `::`, `.`, `=>`, `->`, `#`).
    fn content(src: &Source, i: usize) -> bool {
        use SyntaxKind as K;
        let tok = &src.tokens.toks[i];
        let at = semilla_syntax::rs::TextSize::new(Source::size(tok.start));
        let Some(token) = src.root.token_at_offset(at).right_biased().filter(|_| tok.class != Class::Doc) else {
            return false;
        };
        let parent = token.parent().map(|node| node.kind());
        match token.kind() {
            K::IDENT
            | K::LIFETIME_IDENT
            | K::SELF_KW
            | K::SELF_TYPE_KW
            | K::INT_NUMBER
            | K::FLOAT_NUMBER
            | K::STRING
            | K::BYTE_STRING
            | K::C_STRING
            | K::CHAR
            | K::BYTE
            | K::TRUE_KW
            | K::FALSE_KW => true,
            K::L_ANGLE | K::R_ANGLE => parent == Some(K::BIN_EXPR),
            K::L_PAREN
            | K::R_PAREN
            | K::L_BRACK
            | K::R_BRACK
            | K::L_CURLY
            | K::R_CURLY
            | K::COMMA
            | K::SEMICOLON
            | K::COLON
            | K::COLON2
            | K::DOT
            | K::FAT_ARROW
            | K::THIN_ARROW
            | K::POUND => false,
            kind => kind.is_punct(),
        }
    }

    /// The token of the name of an element itself: the first name in its token range whose
    /// `NAME` node is a child of a node of the kind of the element. `None` for an element with
    /// no name (an `impl`).
    fn own_name(src: &Source, (lo, hi): (usize, usize), kind: SyntaxKind) -> Option<usize> {
        (lo..hi).find(|k| {
            let at = semilla_syntax::rs::TextSize::new(Source::size(src.tokens.toks[*k].start));
            let name = src.root.token_at_offset(at).right_biased().and_then(|token| token.parent());
            name.filter(|name| name.kind() == SyntaxKind::NAME)
                .and_then(|name| name.parent())
                .is_some_and(|item| item.kind() == kind)
        })
    }
}

/// The best candidate of one class for a whole thing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// The count of the tokens of the thing in one longest common run with the candidate.
    pub common: usize,
    /// The count of the tokens of the candidate.
    pub tokens: usize,
    /// The file and the first line (from 1) of the candidate.
    pub at: (String, usize),
    /// The kind and name of the candidate, or its kind and first tokens.
    pub label: String,
    /// The element of the candidate, or its file with `usize::MAX`.
    pub(crate) el: Ref,
}

/// A whole thing that a statement adds or removes, and its best candidate in each class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Similar {
    pub stmt: usize,
    /// True for a thing of the new tree that the statement adds.
    pub added: bool,
    /// The kind of the element, or `file`.
    pub kind: String,
    pub label: String,
    /// The file and the first line (from 1) of the thing.
    pub at: (String, usize),
    /// The count of the tokens of the thing.
    pub tokens: usize,
    /// The group of the kind (see [`Similar::group_of`]).
    pub group: &'static str,
    /// The best candidate of the classes (i-same), (i-other), and (ii) ([`CLASSES`]); `None`
    /// when a class is empty.
    pub best: [Option<Candidate>; 3],
    /// The element of the thing, or its file with `usize::MAX`.
    pub(crate) el: Ref,
}

/// The names of the classes of the candidates, in the order of [`Similar::best`].
pub const CLASSES: [&str; 3] = ["i-same", "i-other", "ii"];

/// The limits of the rule of the similar whole things (see "The similarity by place" in
/// `README.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    /// Each class above [`crate::convert::SIMILAR_PERCENT`].
    Each,
    /// Only the class (i-same) above [`crate::convert::SIMILAR_PERCENT`], for an added thing:
    /// the measure is the same in the two directions, so a removed thing above the limit has an
    /// added thing above it, and the pair gets one answer.
    SameGap,
    /// The class (i-same) above [`crate::convert::SIMILAR_PERCENT`]; the classes (i-other) and
    /// (ii) above it for a file or an item, and above [`ABOVE_KIND`] for each other kind.
    ByKind,
}

/// The rule of the `SIMILAR:` answer when the switch of the answer is on.
pub(crate) const RULE: Rule = Rule::SameGap;

/// The measure of each decision of the similarity: the answer `SIMILAR:`, the warnings, and
/// the note `similar:`. The other measures are only printed for a reader.
pub(crate) const MEASURE: Measure = Measure::Unnamed;

/// The limit in percent of the note `similar:` of a whole item whose kind gets no warning.
pub(crate) const NOTE_PERCENT: usize = 90;

/// The limit in percent of the classes (i-other) and (ii) for a thing that is no file and no
/// item, in [`Rule::ByKind`].
pub(crate) const ABOVE_KIND: usize = 90;

impl Similar {
    /// The group of the kind of a thing: `file`, `import`, `field` (a field or a variant),
    /// `arm`, `item`, `statement`, `expression`, or `other`.
    #[must_use]
    pub fn group_of(kind: Option<SyntaxKind>) -> &'static str {
        use semilla_syntax::rs::ast::{AstNode as _, Expr, Item, Stmt};
        match kind {
            None => "file",
            Some(SyntaxKind::USE | SyntaxKind::USE_TREE | SyntaxKind::EXTERN_CRATE) => "import",
            Some(
                SyntaxKind::RECORD_FIELD
                | SyntaxKind::TUPLE_FIELD
                | SyntaxKind::VARIANT
                | SyntaxKind::RECORD_EXPR_FIELD
                | SyntaxKind::RECORD_PAT_FIELD,
            ) => "field",
            Some(SyntaxKind::MATCH_ARM) => "arm",
            Some(kind) if Item::can_cast(kind) => "item",
            Some(kind) if Stmt::can_cast(kind) => "statement",
            Some(kind) if Expr::can_cast(kind) => "expression",
            Some(_) => "other",
        }
    }

    /// For each rule (each class, the same gap only, by kind): true when the rule refuses the
    /// thing.
    #[must_use]
    pub fn refused_by(&self) -> [bool; 3] {
        [Rule::Each, Rule::SameGap, Rule::ByKind].map(|rule| self.refused(rule).is_some())
    }

    /// The class with the highest similarity above the limit of a rule (the first class on a
    /// tie), or `None`.
    #[must_use]
    pub(crate) fn refused(&self, rule: Rule) -> Option<usize> {
        let base = crate::convert::SIMILAR_PERCENT;
        let limit = |class: usize| match (rule, class) {
            (Rule::SameGap, 0) if !self.added => None,
            (_, 0) | (Rule::Each, _) => Some(base),
            (Rule::SameGap, _) => None,
            (Rule::ByKind, _) if matches!(self.group, "file" | "item") => Some(base),
            (Rule::ByKind, _) => Some(ABOVE_KIND),
        };
        let above = (0..CLASSES.len()).filter(|class| limit(*class).zip(self.percent(*class)).is_some_and(|(limit, percent)| percent > limit));
        above.rev().max_by_key(|class| self.percent(*class))
    }

    /// The quality note `similar:` of a whole item whose kind gets no warning (see
    /// [`crate::warnings`]), that [`RULE`] does not refuse, and whose best candidate at a
    /// different place or of the same name is above [`NOTE_PERCENT`] by [`MEASURE`]: a near copy
    /// of a small item; `None` for each other self.
    pub(crate) fn note(&self) -> Option<String> {
        let wide = self.group == "item" && !self.warned_kind() && self.refused(RULE).is_none();
        let class = self.apart().filter(|(_, percent, _)| wide && *percent > NOTE_PERCENT)?.0;
        Some(format!("note: similar: {}: a move, a rename, or a copy states it", self.head(class)?))
    }

    /// True for a whole file and for a whole item of a kind of [`crate::warnings::SCOPE_KINDS`].
    pub(crate) fn warned_kind(&self) -> bool {
        self.group == "file" || crate::warnings::SCOPE_KINDS.iter().any(|kind| format!("{kind:?}") == self.kind)
    }

    /// The text of a thing and its best candidate of a class with the similarity.
    pub(crate) fn head(&self, class: usize) -> Option<String> {
        let best = self.best[class].as_ref()?;
        let (word, other) = match (self.added, class) {
            (true, 2) => ("added", "old"),
            (false, 2) => ("removed", "new"),
            (true, _) => ("added", "removed"),
            (false, _) => ("removed", "added"),
        };
        let place = ["in the same place", "at a different place", "of the same name or place"][class];
        Some(format!(
            "the {word} {} (\"{}\" line {}, {} tokens) is {} % similar to the {other} {} (\"{}\" line {}, {} tokens, {place})",
            self.label,
            self.at.0,
            self.at.1,
            self.tokens,
            self.percent(class)?,
            best.label,
            best.at.0,
            best.at.1,
            best.tokens,
        ))
    }

    /// The best candidate at a different place or of the same name (the classes (i-other) and
    /// (ii)) with its class and its similarity in percent; the first class on a tie.
    #[must_use]
    pub fn apart(&self) -> Option<(usize, usize, &Candidate)> {
        let classes = [1, 2]
            .into_iter()
            .filter_map(|class| Some((class, self.percent(class)?, self.best[class].as_ref()?)));
        classes.rev().max_by_key(|(_, percent, _)| *percent)
    }

    /// The similarity with the best candidate of a class, in percent: the common tokens divided
    /// by the tokens of the larger of the two. A thing has one token or more.
    #[must_use]
    pub fn percent(&self, class: usize) -> Option<usize> {
        self.best[class].as_ref().map(|best| best.common * 100 / self.tokens.max(best.tokens))
    }
}

/// The token texts of a thing or of a candidate, with the count of each text.
#[derive(Clone)]
struct Counted<'t> {
    texts: Vec<&'t str>,
    counts: BTreeMap<&'t str, usize>,
}

/// The counted texts of each whole thing, by its side (true for old) and its element.
type Counts<'t> = BTreeMap<(bool, Ref), Counted<'t>>;

/// One whole thing of one side: an element, or a whole file.
#[derive(Clone)]
struct Thing {
    stmt: usize,
    old: bool,
    /// The element, or the file with `usize::MAX`.
    at: Ref,
    kind: String,
}

impl StmtTokens<'_> {
    /// The similarity by [`MEASURE`] of each whole thing of an accepted file, in the order of
    /// the statements.
    pub(crate) fn similar(&self, sides: &Sides) -> Vec<Similar> {
        self.similar_with(sides, (true, false), MEASURE)
    }

    /// The similarity by [`MEASURE`] of each whole thing that the warnings read: the classes
    /// (i-other) and (ii) of a whole item or file above [`crate::convert::SIMILAR_PERCENT`].
    /// The top items of an added or a removed file are whole things too.
    pub(crate) fn similar_warned(&self, sides: &Sides) -> Vec<Similar> {
        self.similar_with(sides, (false, true), MEASURE)
    }

    /// The similarity of each whole thing of an accepted file by one measure, in the order of
    /// the statements.
    pub(crate) fn similar_by(&self, sides: &Sides, measure: Measure) -> Vec<Similar> {
        self.similar_with(sides, (true, false), measure)
    }

    /// The similarity of each whole thing that the answers of the check read: the class
    /// (i-same) of each thing, and the classes (i-other) and (ii) of a whole item or file only
    /// (the note `similar:`); the other classes are empty. The measure is [`MEASURE`].
    pub(crate) fn similar_answers(&self, sides: &Sides) -> Vec<Similar> {
        self.similar_with(sides, (false, false), MEASURE)
    }

    /// The similarity of each whole thing; with `full` false, only the classes that the answers
    /// of the check read. With `items` true, the top items of an added or a removed file are
    /// whole things too, as the items of a file that stays.
    fn similar_with(&self, sides: &Sides, (full, items): (bool, bool), measure: Measure) -> Vec<Similar> {
        let entries = Parser::parse(self.text);
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let none = Vec::new();
        let things: Vec<Thing> = stmts
            .iter()
            .flat_map(|stmt| {
                let (adds, removes) = Thing::sides(&stmt.op);
                let new_toks = if adds { sides.made.get(&stmt.id).unwrap_or(&none) } else { &none };
                let old_toks = if removes { sides.removed.get(&stmt.id).unwrap_or(&none) } else { &none };
                let file = matches!(stmt.op, Op::AddFile { .. } | Op::RemoveFile(_));
                let items = file && items;
                [
                    self.things(stmt.id, (false, new_toks), file),
                    self.things(stmt.id, (true, old_toks), file),
                    if items {
                        self.things(stmt.id, (false, new_toks), false)
                    } else {
                        Vec::new()
                    },
                    if items {
                        self.things(stmt.id, (true, old_toks), false)
                    } else {
                        Vec::new()
                    },
                ]
                .concat()
            })
            .collect();
        let counted: Counts = things
            .iter()
            .map(|thing| ((thing.old, thing.at.clone()), self.counted(thing.old, &thing.at, measure)))
            .collect();
        things
            .iter()
            .map(|thing| self.similar_of(thing, (&things, &counted), (full, measure)))
            .collect()
    }

    /// The token texts of a thing or of a candidate of one side, with the count of each text.
    fn counted(&self, old: bool, at: &Ref, measure: Measure) -> Counted<'_> {
        let texts = self.texts_of(old, at, measure);
        let counts = texts.iter().fold(BTreeMap::new(), |mut map: BTreeMap<&str, usize>, text| {
            *map.entry(*text).or_insert(0) += 1;
            map
        });
        Counted { texts, counts }
    }

    /// The whole things of the tokens of one side that a statement makes or removes.
    fn things(&self, stmt: usize, (old, toks): (bool, &[At]), file: bool) -> Vec<Thing> {
        if file {
            let files: BTreeSet<&String> = toks.iter().map(|(file, _)| file).collect();
            return files
                .into_iter()
                .map(|path| Thing {
                    stmt,
                    old,
                    at: (path.clone(), usize::MAX),
                    kind: "file".to_string(),
                })
                .collect();
        }
        let covered = self.covered(old, toks);
        self.top(old, &covered)
            .into_iter()
            .filter_map(|at| {
                let kind = self.el_of(old, &at)?.kind;
                Some(Thing {
                    stmt,
                    old,
                    at,
                    kind: format!("{kind:?}"),
                })
            })
            .collect()
    }

    pub(crate) fn el_of(&self, old: bool, (file, i): &Ref) -> Option<&crate::elems::El> {
        self.els(old, file).and_then(|els| els.list.get(*i))
    }

    /// The token texts of a thing or of a candidate of one side that a measure counts.
    fn texts_of(&self, old: bool, (file, i): &Ref, measure: Measure) -> Vec<&str> {
        let Some(src) = self.source(old, file) else {
            return Vec::new();
        };
        let (lo, hi) = if *i == usize::MAX {
            (0, src.tokens.toks.len())
        } else {
            self.el_of(old, &(file.clone(), *i)).map_or((0, 0), |el| (el.lo, el.hi))
        };
        let own = (*i != usize::MAX && measure == Measure::Unnamed)
            .then(|| {
                self.el_of(old, &(file.clone(), *i))
                    .and_then(|el| Measure::own_name(src, (el.lo, el.hi), el.kind))
            })
            .flatten();
        (lo..hi)
            .filter(|k| measure == Measure::All || (Some(*k) != own && Measure::content(src, *k)))
            .map(|k| src.tokens.toks[k].text.as_str())
            .collect()
    }

    /// The first line and the label of a thing or of a candidate of one side.
    fn place_of(&self, old: bool, (file, i): &Ref) -> ((String, usize), String) {
        if *i == usize::MAX {
            return ((file.clone(), 1), format!("file {file}"));
        }
        let el = self.el_of(old, &(file.clone(), *i));
        let line = el.map_or((file.clone(), 0), |el| self.line_of(old, &(file.clone(), el.lo)));
        (line, el.map_or_else(String::new, |el| el.label.clone()))
    }

    /// The similarity of one thing with the best candidate of each class; with `full` false,
    /// the classes (i-other) and (ii) of a thing that is no item and no file are empty.
    fn similar_of(&self, thing: &Thing, (all, counted): (&[Thing], &Counts), (full, measure): (bool, Measure)) -> Similar {
        let x = &counted[&(thing.old, thing.at.clone())];
        let other = !thing.old;
        let gap = |that: &Thing| {
            if thing.old {
                self.same_gap((&thing.at, &that.at))
            } else {
                self.same_gap((&that.at, &thing.at))
            }
        };
        let (same, apart): (Vec<&Thing>, Vec<&Thing>) = all
            .iter()
            .filter(|that| that.old == other && that.kind == thing.kind)
            .partition(|that| gap(that));
        let group = Similar::group_of(self.el_of(thing.old, &thing.at).map(|el| el.kind));
        let wide = full || matches!(group, "file" | "item");
        let refs = |things: Vec<&Thing>| things.into_iter().map(|that| that.at.clone()).collect::<Vec<Ref>>();
        let placed = if wide { self.named_or_placed(thing) } else { Vec::new() };
        let classes = [refs(same), if wide { refs(apart) } else { Vec::new() }, placed];
        // The answers of the check read a class only above the limit: a candidate whose bound
        // is below the limit cannot be the best candidate of such a class.
        let floor = if full { 0 } else { crate::convert::SIMILAR_PERCENT };
        // A thing with no token that the measure counts (`mod a;` with no name) has no
        // candidate.
        let best = classes.map(|class| {
            (!x.texts.is_empty())
                .then(|| self.best(x, (other, counted), (&class, floor, measure)))
                .flatten()
        });
        let (at, label) = self.place_of(thing.old, &thing.at);
        Similar {
            stmt: thing.stmt,
            added: !thing.old,
            kind: thing.kind.clone(),
            group,
            label,
            at,
            tokens: x.texts.len(),
            best,
            el: thing.at.clone(),
        }
    }

    /// True when a removed old element and an added new element are in the same gap of one
    /// list (see the module doc). A file is in no gap.
    fn same_gap(&self, (old, new): (&Ref, &Ref)) -> bool {
        let (Some(x), Some(y)) = (self.el_of(true, old), self.el_of(false, new)) else {
            return false;
        };
        let twin = self.twin_parent(true, (&old.0, x.parent));
        let Some(images) = self
            .pairs
            .map
            .images
            .get(&old.0)
            .filter(|_| twin == Some((new.0.clone(), y.parent.unwrap_or(usize::MAX))))
        else {
            return false;
        };
        let parent = x.parent.and_then(|p| self.el_of(true, &(old.0.clone(), p)));
        let (lo, hi) = parent.map_or((0, images.0.len()), |p| (p.lo, p.hi));
        let image = |i: usize| images.0[i].as_ref().filter(|(file, _)| *file == new.0).map(|(_, at)| *at);
        let before = (lo..x.lo).rev().find_map(image);
        let after = (x.hi..hi).find_map(image);
        before.is_none_or(|at| at < y.lo) && after.is_none_or(|at| y.hi <= at)
    }

    /// The best candidate of a class: the candidates in the order of their bound, and a
    /// candidate whose bound is not more than the best similarity so far is not compared. A
    /// candidate whose bound is below `floor` percent is not compared. A
    /// share is the pair (common tokens, larger count); two shares compare by cross products.
    fn best(&self, x: &Counted, (old, counted): (bool, &Counts), (class, floor, measure): (&[Ref], usize, Measure)) -> Option<Candidate> {
        let share = |common: usize, y: &[&str]| (common, x.texts.len().max(y.len()));
        let above = |(a, b): (usize, usize), (c, d): (usize, usize)| a * d > c * b;
        let mut bounded: Vec<((usize, usize), &Ref, Cow<Counted>)> = class
            .iter()
            .map(|at| {
                let y = counted
                    .get(&(old, at.clone()))
                    .map_or_else(|| Cow::Owned(self.counted(old, at, measure)), Cow::Borrowed);
                (share(Thing::bound(&x.counts, &y.counts), &y.texts), at, y)
            })
            .filter(|((common, larger), _, _)| common * 100 >= floor * larger)
            .collect();
        bounded.sort_by(|(a, _, _), (b, _, _)| (b.0 * a.1).cmp(&(a.0 * b.1)));
        let found = bounded
            .iter()
            .try_fold(None, |best: Option<((usize, usize), &Ref, usize)>, (bound, at, y)| {
                if best.is_some_and(|(top, _, _)| !above(*bound, top)) {
                    return Err(best);
                }
                let now = share(Align::pairs(&x.texts, &y.texts).len(), &y.texts);
                Ok(if best.is_some_and(|(top, _, _)| !above(now, top)) {
                    best
                } else {
                    Some((now, *at, y.texts.len()))
                })
            })
            .unwrap_or_else(|best| best);
        found.map(|((common, _), at, tokens)| {
            let (place, label) = self.place_of(old, at);
            Candidate {
                common,
                tokens,
                at: place,
                label,
                el: at.clone(),
            }
        })
    }

    /// The `SIMILAR:` answer of a whole thing whose best candidate is above the limit of
    /// [`RULE`], with the restated form (see [`StmtTokens::restated_form`]). `None` for a thing
    /// with no such candidate.
    pub(crate) fn similar_line(&self, thing: &Similar) -> Option<String> {
        let class = thing.refused(RULE)?;
        let best = thing.best[class].as_ref()?;
        let head = thing.head(class)?;
        let (old, new) = if thing.added { (&best.el, &thing.el) } else { (&thing.el, &best.el) };
        let form = self.restated_form(class, (old, new)).ok().map(|form| {
            let form = crate::coarse::Checker::layout(&form);
            format!(
                "; the restated form (not tried; `restate` writes it):\n{}",
                crate::coarse::Finer::indent(&form)
            )
        });
        Some(format!(
            "SIMILAR: {head}: state the change, the move, or the copy with its edits{}",
            form.unwrap_or_default()
        ))
    }

    /// The code of an element of one side, with `$$` for each `$` token; `None` for a file.
    pub(crate) fn code_of(&self, old: bool, (file, i): &Ref) -> Option<String> {
        let el = self.el_of(old, &(file.clone(), *i))?;
        let src = self.source(old, file)?;
        let (start, end) = src.tokens.bytes(el.lo, el.hi);
        Some(crate::pattern::Pattern::side_text(&src.tokens.text[start..end]))
    }

    /// Class (ii): the elements of the other side with the same kind and name; for an element
    /// with no name, the elements of its kind in the twin of its parent; for a file, the files
    /// with the same file name.
    fn named_or_placed(&self, thing: &Thing) -> Vec<Ref> {
        let other = !thing.old;
        if thing.at.1 == usize::MAX {
            let name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
            let files = if other { &self.pairs.map.old } else { &self.pairs.map.new };
            return files
                .keys()
                .filter(|path| name(path) == name(&thing.at.0))
                .map(|path| (path.clone(), usize::MAX))
                .collect();
        }
        let Some(el) = self.el_of(thing.old, &thing.at) else {
            return Vec::new();
        };
        if !el.label.contains('`') {
            let label = el.label.clone();
            return self
                .all_els(other)
                .filter(|(at, kind)| *kind == el.kind && self.el_of(other, at).is_some_and(|that| that.label == label))
                .map(|(at, _)| at)
                .collect();
        }
        let Some(twin) = self.twin_parent(thing.old, (&thing.at.0, el.parent)) else {
            return Vec::new();
        };
        let Some(els) = self.els(other, &twin.0) else {
            return Vec::new();
        };
        let parent = (twin.1 != usize::MAX).then_some(twin.1);
        els.children(parent)
            .into_iter()
            .filter(|i| els.list[*i].kind == el.kind)
            .map(|i| (twin.0.clone(), i))
            .collect()
    }

    /// The element of the other side that holds the partner of the first token of a parent
    /// and has its kind; for the root, the root of the file of the partner (`usize::MAX`).
    fn twin_parent(&self, old: bool, (file, parent): (&String, Option<usize>)) -> Option<Ref> {
        let map = &self.pairs.map;
        let Some(parent) = parent else {
            let path = if old {
                map.images.get(file).map(|_| file.clone())
            } else {
                map.toks.get(file).map(|_| file.clone())
            };
            return path.map(|path| (path, usize::MAX));
        };
        let el = self.el_of(old, &(file.clone(), parent))?;
        let partner = if old {
            map.images.get(file)?.0.get(el.lo)?.clone()?
        } else {
            match map.toks.get(file)?.0.get(el.lo)? {
                Prov::Old { file, index, .. } => (file.clone(), *index),
                _ => return None,
            }
        };
        let els = self.els(!old, &partner.0)?;
        let at = std::iter::successors(els.at_tok(partner.1), |i| els.list[*i].parent).find(|i| els.list[*i].kind == el.kind)?;
        Some((partner.0, at))
    }

    /// Each element of one side with its kind.
    fn all_els(&self, old: bool) -> impl Iterator<Item = (Ref, SyntaxKind)> + '_ {
        let all = if old { &self.pairs.old_els } else { &self.pairs.new_els };
        all.iter()
            .flat_map(|(file, els)| els.list.iter().enumerate().map(move |(i, el)| ((file.clone(), i), el.kind)))
    }
}

impl Thing {
    /// The sides of a statement that names or writes whole things: (adds, removes).
    fn sides(op: &Op) -> (bool, bool) {
        match op {
            Op::AddItem(..) | Op::AddFile { .. } | Op::Add { .. } => (true, false),
            Op::RemoveItem(_) | Op::RemoveFile(_) | Op::Remove { .. } => (false, true),
            Op::ReplaceItem(_) => (true, true),
            _ => (false, false),
        }
    }

    /// The count of the tokens of X that Y also holds, by text: no common run is longer.
    fn bound(counts: &BTreeMap<&str, usize>, held: &BTreeMap<&str, usize>) -> usize {
        counts
            .iter()
            .map(|(text, count)| (*count).min(held.get(text).copied().unwrap_or(0)))
            .sum()
    }
}
