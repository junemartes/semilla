//! The neighbors of a list element: the proof that an added node is at its place.
//!
//! The place of an added node is where the new tree has it: between its two neighbors in
//! its list. A neighbor is named by its key: the kind and the name of an item, or else its
//! tokens with no `,` at the end. Two keys are equal when their tokens are equal: the spaces
//! of the text do not count. After the composition, the tool finds the added node in the
//! result and compares the keys of its neighbors there with the keys in the new tree.

use semilla_syntax::rs::SyntaxNode;

use crate::scope::ItemScope;
use crate::source::Source;
use crate::trace::{Seg, Src};

/// The new-tree origin of an inserted node: its token range in the new file and the keys of
/// its neighbors there. `None` for a neighbor is the edge of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Origin {
    pub(crate) file: String,
    pub(crate) lo: usize,
    pub(crate) hi: usize,
    pub(crate) line: usize,
    pub(crate) prev: Option<Key>,
    pub(crate) next: Option<Key>,
    /// For an added item whose name an old item has: the byte ranges of the old name tokens,
    /// which a different statement must change, and the message when one does not.
    pub(crate) taken: Option<(Vec<(usize, usize)>, String)>,
    /// The token ranges of the node that the statement leaves open for a move (a slot): the
    /// moved code fills them, so the statement does not write them.
    pub(crate) open: Vec<(usize, usize)>,
    /// The keys of the other elements of its list in the new tree (shared: an origin is
    /// copied with each edit of each round).
    pub(crate) list: std::sync::Arc<[Key]>,
}

/// The key of a list element: the token texts that name it, and its text for a message.
#[derive(Clone, Debug, Eq)]
pub(crate) struct Key {
    tokens: Vec<String>,
    shown: String,
}

impl Key {
    /// The short text of the key for a message.
    pub(crate) fn shown(&self) -> &str {
        &self.shown
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        self.tokens == other.tokens
    }
}

/// One element of a list: its token range and its key.
pub(crate) struct Elem {
    pub(crate) lo: usize,
    pub(crate) hi: usize,
    pub(crate) key: Key,
}

impl Source {
    /// True for the text of a doc comment.
    fn is_doc(text: &str) -> bool {
        crate::lex::Comment::is_doc(text)
    }

    /// The elements of a list around the run `lo..hi`: for a token tree with a `,` whose runs
    /// between `,` (`Source::tree_runs`) hold the run as whole runs (a `,` at its end does not
    /// count), those runs, each outer attribute and doc comment at the start of a run an element of its own (an
    /// attribute is a part of the element after it, but it has its own place); else its child
    /// nodes and its doc comments.
    pub(crate) fn elems_around(&self, list: &SyntaxNode, (lo, hi): (usize, usize)) -> Vec<Elem> {
        let comma = list
            .children_with_tokens()
            .any(|child| child.as_token().is_some_and(|tok| tok.text() == ","));
        let runs = (list.kind() == semilla_syntax::rs::SyntaxKind::TOKEN_TREE && comma).then(|| self.tree_runs(list));
        let hi = if hi > lo + 1 && self.tokens.toks[hi - 1].text == "," {
            hi - 1
        } else {
            hi
        };
        let runs = runs.map(|runs| runs.into_iter().flat_map(|run| self.split_attrs(run)).collect::<Vec<_>>());
        let whole = |runs: &Vec<(usize, usize)>| runs.iter().any(|run| run.0 == lo) && runs.iter().any(|run| run.1 == hi);
        match runs.filter(whole) {
            Some(runs) => runs
                .into_iter()
                .map(|(lo, hi)| Elem {
                    lo,
                    hi,
                    key: self.tok_key(lo, hi),
                })
                .collect(),
            None => self.elems(list),
        }
    }

    /// The outer attributes and doc comments at the start of the run `lo..hi`, each one alone,
    /// and the rest of the run.
    fn split_attrs(&self, (lo, hi): (usize, usize)) -> Vec<(usize, usize)> {
        let starts: Vec<usize> = std::iter::successors(Some(lo), |at| self.attr_end(*at).filter(|end| *end < hi)).collect();
        let ends = starts.iter().skip(1).copied().chain([hi]);
        starts.iter().copied().zip(ends).collect()
    }

    /// The elements of a list node that hold a token: its child nodes and its doc comments.
    pub(crate) fn elems(&self, list: &SyntaxNode) -> Vec<Elem> {
        list.children_with_tokens()
            .filter(|child| child.as_node().is_some() || child.as_token().is_some_and(|tok| Source::is_doc(tok.text())))
            .filter_map(|child| {
                let (lo, hi) = self.tok_range(&child);
                (hi > lo).then(|| Elem {
                    lo,
                    hi,
                    key: child.as_node().map_or_else(|| self.tok_key(lo, hi), |node| self.key(node, (lo, hi))),
                })
            })
            .collect()
    }

    /// The key of an element: `fn name` for a named item, else its tokens.
    fn key(&self, node: &SyntaxNode, (lo, hi): (usize, usize)) -> Key {
        if let Some(item) = ItemScope::of(self, node.clone()) {
            let name = format!("{} {}", item.kind, ItemScope::normal_name(item.kind, &item.name));
            return Key {
                tokens: vec![name.clone()],
                shown: name,
            };
        }
        let end = if self.tokens.toks[hi - 1].text == "," { hi - 1 } else { hi };
        self.tok_key(lo, end)
    }

    /// The key of the tokens `lo..hi`: each token text, and a short text for a message.
    fn tok_key(&self, lo: usize, hi: usize) -> Key {
        Key {
            tokens: self.tokens.toks[lo..hi].iter().map(|tok| tok.text.clone()).collect(),
            shown: self.tokens.short(lo, hi, 12),
        }
    }

    /// The keys of the neighbors of the run of whole elements `lo..hi`, or `None` when the
    /// run is not whole elements of a list.
    pub(crate) fn neighbors(&self, lo: usize, hi: usize) -> Option<(Option<Key>, Option<Key>)> {
        self.neighbors_in_list(lo, hi).map(|(prev, next, _)| (prev, next))
    }

    /// The keys of the neighbors of the run `lo..hi` and the keys of the other elements of
    /// its list.
    pub(crate) fn neighbors_in_list(&self, lo: usize, hi: usize) -> Option<(Option<Key>, Option<Key>, Vec<Key>)> {
        let list = self.list_of(lo, hi)?;
        let elems = self.elems_around(&list, (lo, hi));
        let prev = elems.iter().rev().find(|elem| elem.hi <= lo).map(|elem| elem.key.clone());
        let next = elems.iter().find(|elem| elem.lo >= hi).map(|elem| elem.key.clone());
        let others = elems
            .into_iter()
            .filter(|elem| elem.hi <= lo || elem.lo >= hi)
            .map(|elem| elem.key)
            .collect();
        Some((prev, next, others))
    }

    /// The run of whole list elements in a byte range of a result text: the range without a
    /// `,` at its ends that a list join adds.
    pub(crate) fn run_in(&self, (start, end): (usize, usize)) -> Option<(usize, usize)> {
        let (lo, hi) = self.tokens.range_of(start, end);
        let comma = |i: usize| self.tokens.toks.get(i).is_some_and(|tok| tok.text == ",");
        let lo = if comma(lo) { lo + 1 } else { lo };
        let fits = |hi: usize| {
            (hi > lo)
                .then(|| self.snap_start(lo, hi))
                .filter(|lo| self.list_of(*lo, self.snap_end(*lo, hi)).is_some())
        };
        let cut = if hi > lo && comma(hi - 1) { hi - 1 } else { hi };
        [hi, cut].into_iter().find_map(|hi| fits(hi).map(|lo| (lo, self.snap_end(lo, hi))))
    }
}

impl Origin {
    /// The reason why an inserted node is not at its place in the result, or `None`.
    pub(crate) fn misplaced(&self, result: &Source, span: (usize, usize)) -> Option<String> {
        let Some((lo, hi)) = result.run_in(span) else {
            return Some(format!(
                "the tool cannot show the place of the node of new line {}: in the result it is not a whole list element",
                self.line
            ));
        };
        let (prev, next) = result.neighbors(lo, hi)?;
        // Two neighbors with different keys are one element whose code differs (a different
        // statement changes it, or a false statement does not) when the result list does not
        // hold the neighbor of the new tree and the new list does not hold the neighbor of the
        // result: that is no fact of the place. The edge of a list is in each list.
        let list = result.list_of(lo, hi)?;
        let keys: Vec<Key> = result.elems_around(&list, (lo, hi)).into_iter().map(|elem| elem.key).collect();
        let in_result = |key: Option<&Key>| key.is_none_or(|key| keys.contains(key));
        let in_new = |key: Option<&Key>| key.is_none_or(|key| self.list.contains(key));
        let fits = |got: Option<&Key>, want: Option<&Key>| got == want || !(in_result(want) || in_new(got));
        if fits(prev.as_ref(), self.prev.as_ref()) && fits(next.as_ref(), self.next.as_ref()) {
            return None;
        }
        let show = |key: Option<&Key>| key.map_or_else(|| "the edge of the list".to_string(), |key| format!("`{}`", key.shown));
        Some(format!(
            "the node of new line {} is at a wrong place: the result has it between {} and {}; the new tree has it between {} and {}. A neighbor that is new needs its own true statement; a neighbor with no partner in the old tree (a changed node, or two equal nodes) does not fix the place: give it with `after {{ OLD }}` or `before {{ OLD }}`",
            self.line,
            show(prev.as_ref()),
            show(next.as_ref()),
            show(self.prev.as_ref()),
            show(self.next.as_ref())
        ))
    }

    /// True if two origins share a token of the new tree that both statements write: a node
    /// inside a range that the other statement leaves open for a move is no shared node.
    /// The reason why a statement that adds this node is false when statement `other` adds
    /// node `outer` that overlaps it. A node inside a node that a statement adds whole is no
    /// site of a second `add`.
    pub(crate) fn twin_text(&self, outer: &Origin, other: usize) -> String {
        let inside = outer.lo <= self.lo && self.hi <= outer.hi && (outer.lo, outer.hi) != (self.lo, self.hi);
        if inside {
            format!(
                "its node of new line {} lies inside the node of new line {} that statement {other} adds whole, and a node inside an added node is no site of an `add`: leave this statement out, or add the outer node in parts",
                self.line, outer.line
            )
        } else {
            format!(
                "it adds the node of new line {} that statement {other} adds too; one statement must add it",
                self.line
            )
        }
    }

    pub(crate) fn overlaps(&self, other: &Origin) -> bool {
        let open = |a: &Origin, b: &Origin| a.open.iter().any(|(lo, hi)| *lo <= b.lo && b.hi <= *hi);
        self.file == other.file && self.lo < other.hi && other.lo < self.hi && !open(self, other) && !open(other, self)
    }
}

/// What the result must show for a node that a statement puts at a place it names: the
/// effect of the statement. The tool checks it after the composition, for each kind of
/// statement with a place (`move … to after/before`, `add … after/before`, `at start`,
/// `at end`, and `move … to KIND NAME`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Claim {
    /// The old byte range of the anchor: the insertion follows the anchor into the hole of a
    /// different statement that moves the anchor.
    pub(crate) anchor: Option<(usize, usize)>,
    pub(crate) want: Want,
    /// The text of the place for a message: `after { fn a … }`, `at end`, `in trait T`.
    pub(crate) shown: String,
}

/// The relation of a placed node to the result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Want {
    /// The element before the node (`true`) or after it (`false`) has this key.
    Next(bool, Key),
    /// The nearest item around the node has this kind and name.
    Inside(String, String),
}

impl Source {
    /// The key of the list element with the token range `lo..hi`, or `None` when the range is
    /// not one element of a list.
    pub(crate) fn elem_key(&self, lo: usize, hi: usize) -> Option<Key> {
        let list = self.list_of(lo, hi)?;
        self.elems_around(&list, (lo, hi))
            .into_iter()
            .find(|elem| elem.lo == lo && elem.hi == hi)
            .map(|elem| elem.key)
    }

    /// The kind and the name of the nearest item that holds the tokens `lo..hi` and is not
    /// the node itself.
    fn item_around(&self, lo: usize, hi: usize) -> Option<(String, String)> {
        let at = self.covering(lo, hi.max(lo + 1));
        let start = match at {
            semilla_syntax::rs::NodeOrToken::Node(node) => node.parent(),
            semilla_syntax::rs::NodeOrToken::Token(tok) => tok.parent(),
        };
        std::iter::successors(start, SyntaxNode::parent)
            .filter(|node| self.tok_range(&semilla_syntax::rs::NodeOrToken::Node(node.clone())) != (lo, hi))
            .find_map(|node| ItemScope::of(self, node))
            .map(|item| (item.kind.to_string(), ItemScope::normal_name(item.kind, &item.name)))
    }
}

/// The image of an anchor in a result: the node that the old anchor became through the
/// edits, moves, and renames of the other statements. It is the set of result byte ranges
/// whose source is old text of the anchor, together with the result text of each edit that
/// changes the anchor in place. It is not a node with an equal key.
pub(crate) struct Image {
    ranges: Vec<(usize, usize)>,
    /// True when a different statement moves the anchor to a different file.
    away: bool,
}

impl Image {
    /// The image of the old byte range `anchor` in the result `text` with the trace `segs`.
    /// Spaces are no part of an image: an anchor that a statement replaces whole has none.
    /// `changed` holds the result range of each edit of a different statement that writes
    /// over a part of the anchor.
    pub(crate) fn of((text, segs): (&str, &[Seg]), anchor: Option<(usize, usize)>, (changed, away): (Vec<(usize, usize)>, bool)) -> Image {
        let Some((lo, hi)) = anchor else {
            return Image { ranges: Vec::new(), away };
        };
        let ends = segs.iter().skip(1).map(|seg| seg.at).chain(std::iter::once(text.len()));
        let ranges = segs
            .iter()
            .zip(ends)
            .filter_map(|(seg, end)| match seg.src {
                Src::Old(byte, _) => {
                    let (from, to) = (byte.max(lo), (byte + end.saturating_sub(seg.at)).min(hi));
                    (from < to).then(|| (seg.at + from - byte, seg.at + to - byte))
                }
                Src::Text(_) | Src::Import(_) => None,
            })
            .chain(changed)
            .filter(|(a, b)| text.get(*a..*b).is_some_and(|part| !part.trim().is_empty()))
            .collect();
        Image { ranges, away }
    }

    /// The image without the text of the placed node: a node that a statement moves out of
    /// its own anchor carries anchor text, and that text is no image of the anchor.
    fn outside(&self, (lo, hi): (usize, usize)) -> Image {
        Image {
            ranges: self.ranges.iter().copied().filter(|(a, b)| !(lo <= *a && *b <= hi)).collect(),
            away: self.away,
        }
    }

    fn holds(&self, (start, end): (usize, usize)) -> bool {
        self.ranges.iter().any(|(a, b)| *a < end && start < *b)
    }
}

/// The result of a composition as a claim sees it: the parsed text, the result bytes of each
/// insertion, and the image of the anchor.
pub(crate) struct Seen<'a> {
    pub(crate) result: &'a Source,
    pub(crate) inserted: &'a [(usize, usize)],
    pub(crate) image: Image,
}

impl Claim {
    /// The reason why the result does not show the effect of the statement at the result
    /// bytes `span`, or `None` when it shows it. Between the node and its anchor, the result
    /// may hold other nodes that insertions put at the same gap (`inserted`: the result
    /// bytes of each insertion): the order of the new tree orders them.
    pub(crate) fn unmet(&self, seen: &Seen, span: (usize, usize)) -> Option<String> {
        let (result, inserted) = (seen.result, seen.inserted);
        let (lo, hi) = result.run_in(span).or_else(|| {
            let (lo, hi) = result.tokens.range_of(span.0, span.1);
            (hi > lo).then_some((lo, hi))
        })?;
        match &self.want {
            Want::Next(after, _) => {
                let list = result.list_of(lo, hi)?;
                let elems = result.elems_around(&list, (lo, hi));
                let put = |elem: &&Elem| {
                    let (a, b) = result.tokens.bytes(elem.lo, elem.hi);
                    let around = |(start, end): &&(usize, usize)| *start <= span.0 && span.1 <= *end;
                    inserted
                        .iter()
                        .filter(|range| !around(range))
                        .any(|(start, end)| *start <= a && b <= *end)
                };
                let near = if *after {
                    elems.iter().rev().filter(|elem| elem.hi <= lo).find(|elem| !put(elem))
                } else {
                    elems.iter().filter(|elem| elem.lo >= hi).find(|elem| !put(elem))
                };
                let image = seen.image.outside(span);
                let met = near.is_some_and(|elem| image.holds(result.tokens.bytes(elem.lo, elem.hi)));
                let side = if *after { "before" } else { "after" };
                let shown = near.map_or_else(|| "the edge of the list".to_string(), |elem| format!("`{}`", elem.key.shown));
                match (met, image.ranges.first()) {
                    (true, _) => None,
                    (false, Some((start, _))) => Some(format!(
                        "its code is not {} in the result: the result has {shown} {side} it, and the anchor is at result line {}",
                        self.shown,
                        result.tokens.line(*start)
                    )),
                    (false, None) => image.away.then(|| {
                        format!(
                            "its code is not {} in the result: a different statement moves the anchor to a different file, and the new tree has the node in this file; the result has {shown} {side} it",
                            self.shown
                        )
                    }),
                }
            }
            Want::Inside(kind, name) => {
                let around = result.item_around(lo, hi);
                (around.as_ref() != Some(&(kind.clone(), name.clone()))).then(|| {
                    let found = around.map_or_else(|| "no item".to_string(), |(k, n)| format!("{k} `{n}`"));
                    format!("its code is not {} in the result: the nearest item around it is {found}", self.shown)
                })
            }
        }
    }
}
