//! [R132-1] [R132-2] [R132-3] The forms with a check of their own on the syntax trees (design
//! 132): the head of an item (`s.head_changed`) and a run of statements that a body gets or
//! loses (`s.inserted_in`, `s.deleted_in`). The code of the form is a string: Semilla compares
//! its tokens with the tokens of the two parsed trees, so the result needs no compiled code.

use std::collections::BTreeMap;

use semilla_core::report::Position;
use semilla_syntax::Workspace;
use semilla_syntax::doc::{DocTests, What};

pub(crate) mod code;

use code::{Parsed, Pattern, Tokens, Version};

/// The rule of the head form.
pub(crate) const RULE_HEAD: &str = "R132-1";
/// The rule of a run of statements.
pub(crate) const RULE_RUN: &str = "R132-3";
/// The rule of the body form.
pub(crate) const RULE_BODY: &str = "R132-7";
/// The rule of a doc test form.
pub(crate) const RULE_DOC: &str = "R132-6";

/// The kind of a form with a check of its own on the syntax trees.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Head,
    Inserted,
    Deleted,
    /// [R132-7] The body of an item: the old code and the new code with holes.
    Body,
    /// [R132-6] The doc tests of an item are added, changed, or removed.
    DocTest(What),
}

impl Kind {
    /// The kind of a method of the intent file.
    pub(crate) fn of(method: &str) -> Option<Kind> {
        match method {
            "head_changed" => Some(Kind::Head),
            "inserted_in" => Some(Kind::Inserted),
            "deleted_in" => Some(Kind::Deleted),
            "body_changed" => Some(Kind::Body),
            "doc_test_added" => Some(Kind::DocTest(What::Added)),
            "doc_test_changed" => Some(Kind::DocTest(What::Changed)),
            "doc_test_removed" => Some(Kind::DocTest(What::Removed)),
            _ => None,
        }
    }

    /// The method of the intent file.
    pub(crate) fn method(self) -> &'static str {
        match self {
            Kind::Head => "head_changed",
            Kind::Inserted => "inserted_in",
            Kind::Deleted => "deleted_in",
            Kind::Body => "body_changed",
            Kind::DocTest(What::Added) => "doc_test_added",
            Kind::DocTest(What::Changed) => "doc_test_changed",
            Kind::DocTest(What::Removed) => "doc_test_removed",
        }
    }

    /// The count of the code arguments of the method: the old head and the new head, or the
    /// statements.
    pub(crate) fn codes(self) -> usize {
        match self {
            Kind::Head | Kind::Body => 2,
            Kind::Inserted | Kind::Deleted => 1,
            Kind::DocTest(_) => 0,
        }
    }
}

/// The result of a form that holds: the check text and the lines that it states.
#[derive(Debug)]
pub(crate) struct Stated {
    pub check: String,
    pub lines: Vec<Position>,
}

/// The result of a form that does not hold.
#[derive(Debug)]
pub(crate) enum Miss {
    /// The form is false: the cause.
    False(String),
    /// [R132-11] The check needs a record that a tree does not have yet: the cause. The form is
    /// not false, and it states no line.
    Waits(String),
}

/// One form of an intent file: its kind, its place, and its code.
pub(crate) struct TreeForm<'a> {
    pub kind: Kind,
    pub trees: [&'a Workspace; 2],
    pub place: &'a str,
    pub code: &'a [String],
}

/// The head of one item of a place in one version.
struct Head<'a> {
    path: &'a str,
    units: Vec<String>,
    display: String,
    lines: Position,
}

impl TreeForm<'_> {
    /// The check of the form on the two trees: the form holds with the lines that it states, or
    /// the cause of a false form, or the cause of a record that a tree does not have yet.
    pub(crate) fn check(&self) -> Result<Stated, Miss> {
        if self.code.len() != self.kind.codes() {
            return Err(Miss::False(format!(
                "the form has {} code argument(s), not {}",
                self.code.len(),
                self.kind.codes()
            )));
        }
        match self.kind {
            Kind::Head => self.head().map_err(Miss::False),
            Kind::Inserted => self.run(1).map_err(Miss::False),
            Kind::Deleted => self.run(0).map_err(Miss::False),
            Kind::Body => self.body().map_err(Miss::False),
            Kind::DocTest(what) => self.doc_test(what),
        }
    }

    fn version(&self, side: usize) -> Version<'_> {
        Version { tree: self.trees[side] }
    }

    fn heads(&self, side: usize) -> Vec<Head<'_>> {
        let version = self.version(side);
        version
            .items(self.place)
            .into_iter()
            .filter_map(|item| version.parse(item))
            .map(|parsed| {
                let tokens = parsed.head();
                Head {
                    path: parsed.item.path.as_str(),
                    units: tokens.units(),
                    display: tokens.display,
                    lines: parsed.head_lines(side == 0),
                }
            })
            .collect()
    }

    /// [R132-1] [R132-2] The old head fits the head of an item of the place in the old tree, the
    /// new head fits the head of the same item in the new tree (or, for a file or a module, of an
    /// item whose head the other tree does not have), and each hole takes the same tokens on the
    /// two sides.
    fn head(&self) -> Result<Stated, String> {
        let patterns = [Pattern::new(&self.code[0]), Pattern::new(&self.code[1])];
        if patterns[0] == patterns[1] {
            return Err(format!(
                "the old head and the new head have the same tokens: the form names no edit ({RULE_HEAD})"
            ));
        }
        let heads = [self.heads(0), self.heads(1)];
        if heads.iter().all(Vec::is_empty) {
            return Err(format!("`{}` names no item of the two trees ({RULE_HEAD})", self.place));
        }
        let changed = |head: &Head<'_>, other: usize| !heads[other].iter().any(|known| known.units == head.units);
        let pairs: Vec<(&Head<'_>, &Head<'_>)> = heads[0]
            .iter()
            .flat_map(|before| {
                heads[1]
                    .iter()
                    .filter(move |after| after.path == before.path || (changed(before, 1) && changed(after, 0)))
                    .filter(|after| Pattern::pair_fits(&patterns[0], &before.units, &patterns[1], &after.units))
                    .map(move |after| (before, after))
            })
            .collect();
        if pairs.is_empty() {
            return Err(self.head_miss(&heads, &patterns));
        }
        let check = pairs
            .iter()
            .map(|(before, after)| format!("the head of `{}` changes: `{}` → `{}`", after.path, before.display, after.display))
            .collect::<Vec<_>>()
            .join("; ");
        Ok(Stated {
            check: format!("{check} ({RULE_HEAD})"),
            lines: Position::normal(
                pairs
                    .iter()
                    .flat_map(|(before, after)| [before.lines.clone(), after.lines.clone()])
                    .collect(),
            ),
        })
    }

    /// The cause of a head form that does not fit: the heads of the place in the two trees.
    fn head_miss(&self, heads: &[Vec<Head<'_>>; 2], patterns: &[Pattern; 2]) -> String {
        let side = |at: usize, word: &str| {
            let fit = heads[at].iter().any(|head| patterns[at].bind(&head.units).is_some());
            match heads[at].as_slice() {
                [one] if !fit => format!("the head of `{}` in the {word} tree is `{}`", one.path, one.display),
                [] => format!("`{}` names no item of the {word} tree", self.place),
                _ if !fit => format!("no item of `{}` in the {word} tree has the {word} head", self.place),
                _ => String::new(),
            }
        };
        let parts: Vec<String> = [side(0, "old"), side(1, "new")].into_iter().filter(|part| !part.is_empty()).collect();
        if parts.is_empty() {
            format!(
                "no item of `{}` has the old head in the old tree and the new head in the new tree, with the same tokens in each hole ({RULE_HEAD})",
                self.place
            )
        } else {
            format!("{} ({RULE_HEAD})", parts.join("; "))
        }
    }

    /// The runs of statements of the place in a version that fit the pattern: the path of the
    /// item and the lines of each run.
    fn runs(&self, side: usize, pattern: &Pattern) -> Vec<(String, Position)> {
        let version = self.version(side);
        version
            .items(self.place)
            .into_iter()
            .filter_map(|item| version.parse(item))
            .flat_map(|parsed| Self::item_runs(&parsed, pattern, side == 0))
            .collect()
    }

    fn item_runs(parsed: &Parsed<'_>, pattern: &Pattern, old: bool) -> Vec<(String, Position)> {
        parsed
            .statement_lists()
            .into_iter()
            .flat_map(|list| {
                let units: Vec<Vec<String>> = list.iter().map(|node| Tokens::of_node(node, None).units()).collect();
                let spans: Vec<(usize, usize)> = list
                    .iter()
                    .map(|node| {
                        let range = semilla_syntax::rs::code_range(node);
                        (range.start, range.end)
                    })
                    .collect();
                (0..list.len())
                    .flat_map(|start| (start + 1..=list.len()).map(move |end| (start, end)))
                    .filter(|(start, end)| pattern.bind(&units[*start..*end].concat()).is_some())
                    .map(|(start, end)| (parsed.item.path.clone(), parsed.position(spans[start].0, spans[end - 1].1, old)))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// [R132-3] The statements are in a body of an item of the place on the side `side` more
    /// times than in the body of the same item on the other side.
    fn run(&self, side: usize) -> Result<Stated, String> {
        let pattern = Pattern::new(&self.code[0]);
        let word = if side == 1 { "new" } else { "old" };
        if pattern.is_empty() {
            return Err(format!("the form has no statement ({RULE_RUN})"));
        }
        let runs = [self.runs(0, &pattern), self.runs(1, &pattern)];
        let count = |at: usize| {
            runs[at].iter().fold(BTreeMap::<&str, usize>::new(), |mut count, (path, _)| {
                *count.entry(path.as_str()).or_default() += 1;
                count
            })
        };
        let [mine, other] = [count(side), count(1 - side)];
        let both = |path: &str| self.trees[1 - side].items.contains_key(path);
        let grown: Vec<&str> = mine
            .iter()
            .filter(|(path, known)| both(path) && other.get(*path).copied().unwrap_or_default() < **known)
            .map(|(path, _)| *path)
            .collect();
        if grown.is_empty() {
            let cause = if runs[side].is_empty() {
                format!("no body of `{}` in the {word} tree has these statements", self.place)
            } else {
                format!(
                    "each item of `{}` with these statements has them as many times in the other tree, or is only in the {word} tree (a new item: `s.added`)",
                    self.place
                )
            };
            return Err(format!("{cause} ({RULE_RUN})"));
        }
        let lines: Vec<Position> = runs[side]
            .iter()
            .filter(|(path, _)| grown.contains(&path.as_str()))
            .map(|(_, lines)| lines.clone())
            .collect();
        let shown: Vec<String> = lines.iter().map(Position::text).collect();
        let verb = if side == 1 { "new" } else { "gone" };
        Ok(Stated {
            check: format!(
                "the statements are {verb} in {} body(ies): {} ({}) ({RULE_RUN})",
                grown.len(),
                grown.iter().map(|path| format!("`{path}`")).collect::<Vec<_>>().join(", "),
                shown.join(", ")
            ),
            lines: Position::normal(lines),
        })
    }
}

impl TreeForm<'_> {
    /// [R132-7] The old code and the new code fit the body of the same item in the two trees,
    /// and each hole takes the same tokens on the two sides. The form states the lines of the two
    /// bodies.
    fn body(&self) -> Result<Stated, String> {
        let patterns = [Pattern::new(&self.code[0]), Pattern::new(&self.code[1])];
        if patterns[0] == patterns[1] {
            return Err(format!(
                "the old body and the new body have the same tokens: the form names no edit ({RULE_BODY})"
            ));
        }
        let bodies = [0, 1].map(|side| {
            let version = self.version(side);
            version
                .items(self.place)
                .into_iter()
                .filter_map(|item| version.parse(item))
                .filter_map(|parsed| Some((parsed.item.path.clone(), parsed.body_code(side == 0)?)))
                .collect::<Vec<_>>()
        });
        let patterns = &patterns;
        let found: Vec<(&String, &Position, &Position)> = bodies[0]
            .iter()
            .flat_map(|(path, (old, old_lines))| {
                bodies[1]
                    .iter()
                    .filter(move |(other, (new, _))| other == path && Pattern::pair_fits(&patterns[0], &old.units(), &patterns[1], &new.units()))
                    .map(move |(_, (_, new_lines))| (path, old_lines, new_lines))
            })
            .collect();
        if found.is_empty() {
            let named = bodies[0].iter().any(|(path, _)| bodies[1].iter().any(|(other, _)| other == path));
            let cause = if named {
                format!(
                    "the body of `{}` does not fit the old code in the old tree and the new code in the new tree, with the same tokens in each hole",
                    self.place
                )
            } else {
                format!("`{}` names no item with a body in the two trees", self.place)
            };
            return Err(format!("{cause} ({RULE_BODY})"));
        }
        Ok(Stated {
            check: format!(
                "the body of {} has the old code in the old tree and the new code in the new tree ({RULE_BODY})",
                found.iter().map(|(path, _, _)| format!("`{path}`")).collect::<Vec<_>>().join(", ")
            ),
            lines: Position::normal(found.iter().flat_map(|(_, old, new)| [(*old).clone(), (*new).clone()]).collect()),
        })
    }

    /// [R132-6] The doc tests of the item (or of the inner doc text of the module) of the place
    /// change as the form says, by the doc test record of rustdoc of each tree (R123-13). The form
    /// states the lines of the doc text of the place in the two trees. [R132-11] With no record of
    /// a tree, the form waits for the record with its cause (R123-13): it is never false.
    fn doc_test(&self, what: What) -> Result<Stated, Miss> {
        let found = [false, true]
            .into_iter()
            .find_map(|inner| Some((inner, DocTests::of(self.trees[0], self.place, self.trees[1], self.place, inner)?)));
        let place = self.place;
        match found {
            Some((inner, DocTests::Change { what: own, attributes, .. })) if own == what => {
                let lines: Vec<Position> = [0, 1]
                    .into_iter()
                    .flat_map(|side| {
                        let version = self.version(side);
                        if inner {
                            return version.inner_doc_lines(place, side == 0);
                        }
                        version
                            .items(place)
                            .into_iter()
                            .filter_map(|item| version.parse(item))
                            .flat_map(|parsed| parsed.doc_lines(side == 0))
                            .collect()
                    })
                    .collect();
                let attributes = if attributes.is_empty() {
                    String::new()
                } else {
                    format!(" (rustdoc: {})", attributes.join(", "))
                };
                Ok(Stated {
                    check: format!(
                        "the doc tests of `{place}` are {} by the doc test record of rustdoc{attributes} ({RULE_DOC})",
                        what.word()
                    ),
                    lines: Position::normal(lines),
                })
            }
            Some((_, DocTests::Change { what: own, .. })) => Err(Miss::False(format!(
                "the doc tests of `{place}` are {}, not {} ({RULE_DOC})",
                own.word(),
                what.word()
            ))),
            Some((_, DocTests::Waits(cause))) => Err(Miss::Waits(format!("the doc tests of `{place}` are not known: {cause} ({RULE_DOC})"))),
            None => Err(Miss::False(format!(
                "`{place}` has the same doc tests in the two trees by the doc test record of rustdoc, or no doc text ({RULE_DOC})"
            ))),
        }
    }
}

#[cfg(test)]
#[path = "treeforms_tests.rs"]
mod tests;
