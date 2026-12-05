//! [R144-7] The map of a change set from its base tree to its head tree: the composition of the
//! maps of its steps. Each step has an accepted tree intent file, and the check of the library
//! gives the origin of each token of its new tree (an old token, or a statement that writes it).
//! A range of the head tree goes back through the origins of each step, from the last step to the
//! first one, to its tokens in the base tree. The flow views and the sources of the review read
//! this map. Semilla compares no two trees of its own.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::treeorigins::{TokenOrigin, TokenOrigins};
use semilla_core::view::Status;
use semilla_syntax::{Item, Node, Workspace};

/// A byte range of a file.
type Place = (String, (usize, usize));

/// The inputs of the flow view of each function: the status of each changed statement path, and
/// the count of the removed statements.
pub type FlowInputs = BTreeMap<String, (BTreeMap<String, Status>, usize)>;

/// The source texts of the changed items, before and after, by the item path.
pub type Sources = BTreeMap<String, (Option<String>, Option<String>)>;

/// The composed map of a change set.
pub struct NetMap<'a> {
    /// The origins of the tokens of the new tree of each step, in the order of the steps.
    pub steps: Vec<&'a TokenOrigins>,
    pub base: &'a Workspace,
    pub head: &'a Workspace,
}

/// The image of ranges of the head tree in the base tree: true when a statement of a step writes
/// a token of the ranges, and the base place of each token that comes from the base tree.
struct Trace {
    made: bool,
    base: Vec<Place>,
}

/// An item with its byte range.
type Ranged<'a> = ((usize, usize), &'a Item);

/// The items of one tree with their byte ranges, by file.
struct Side<'a> {
    workspace: &'a Workspace,
    files: BTreeMap<&'a str, Vec<Ranged<'a>>>,
}

/// An item of the head tree, its byte range, and its partner in the base tree with its range.
type ItemPair<'w> = ((usize, usize), &'w Item, Option<Ranged<'w>>);

/// A body of one tree with the text of its file.
#[derive(Clone, Copy)]
struct Body<'a> {
    node: &'a Node,
    file: &'a str,
    text: &'a str,
}

impl NetMap<'_> {
    /// [R144-7] The source texts of each changed item. A head item gets the source of its partner
    /// in the base tree; a base item that is no partner of a head item is removed. An item whose
    /// own text (its text less the texts of the items inside it) is equal to the own text of its
    /// partner, with no regard to white space, is no changed item.
    #[must_use]
    pub fn sources(&self) -> Sources {
        let (head, base) = (Side::new(self.head), Side::new(self.base));
        let pairs = self.item_pairs(&head, &base);
        let taken: BTreeSet<&str> = pairs
            .iter()
            .filter_map(|(_, _, partner)| partner.map(|(_, old)| old.path.as_str()))
            .collect();
        let changed = pairs
            .iter()
            .filter(|(range, item, partner)| {
                partner.is_none_or(|(old_range, old)| old.source != item.source && head.own_text(item, *range) != base.own_text(old, old_range))
            })
            .map(|(_, item, partner)| (item.path.clone(), (partner.map(|(_, old)| old.source.clone()), Some(item.source.clone()))));
        let removed = self
            .base
            .items
            .values()
            .filter(|item| !taken.contains(item.path.as_str()))
            .map(|item| (item.path.clone(), (Some(item.source.clone()), None)));
        changed.chain(removed).collect()
    }

    /// [R144-7] The inputs of the flow view of each changed function of the head tree.
    #[must_use]
    pub fn flow_inputs(&self) -> FlowInputs {
        let (head, base) = (Side::new(self.head), Side::new(self.base));
        self.item_pairs(&head, &base)
            .into_iter()
            .filter(|(_, item, partner)| partner.is_none_or(|(_, old)| old.source != item.source))
            .filter_map(|(_, item, partner)| {
                let body = head.body(item)?;
                let old = partner.and_then(|(_, old)| base.body(old));
                let statuses = self.statuses(body, old);
                let removed = old.map_or(0, |old| old.outer_removed(old.node, &self.trace(vec![body.place(body.node)]).base));
                (!statuses.is_empty() || removed > 0).then(|| (item.path.clone(), (statuses, removed)))
            })
            .collect()
    }

    /// The image of ranges of the head tree in the base tree.
    fn trace(&self, places: Vec<Place>) -> Trace {
        self.steps.iter().rev().fold(Trace { made: false, base: places }, |trace, origins| {
            let origins: Vec<TokenOrigin> = trace.base.iter().flat_map(|(file, range)| origins.range(file, *range)).collect();
            Trace {
                made: trace.made || origins.iter().any(|origin| matches!(origin, TokenOrigin::Made(_))),
                base: origins
                    .into_iter()
                    .filter_map(|origin| match origin {
                        TokenOrigin::Old { file, bytes } => Some((file, bytes)),
                        TokenOrigin::Made(_) => None,
                    })
                    .collect(),
            }
        })
    }

    /// [R149-2] Each item of the head tree with its partner in the base tree: the image of its
    /// place, that is the one smallest base item that holds each base token of the own ranges of
    /// the head item. No partner when no base token or two base items hold them.
    fn item_pairs<'w>(&self, head: &Side<'w>, base: &Side<'w>) -> Vec<ItemPair<'w>> {
        head.files
            .iter()
            .flat_map(|(file, items)| items.iter().map(move |(range, item)| (*file, *range, *item)))
            .map(|(file, range, item)| {
                let trace = self.trace(head.own(file, range));
                let holders: BTreeMap<((usize, usize), &str), Ranged> = trace
                    .base
                    .iter()
                    .filter_map(|place| base.holder(place))
                    .map(|(range, old)| ((range, old.path.as_str()), (range, old)))
                    .collect();
                (range, item, NetMap::one(holders.into_values()))
            })
            .collect()
    }

    /// The one element of a set of distinct values, or `None`.
    fn one<T>(values: impl IntoIterator<Item = T>) -> Option<T> {
        let mut values = values.into_iter();
        values.next().filter(|_| values.next().is_none())
    }

    /// The status of each changed statement of a head body. A statement whose tokens a statement
    /// of a step writes each one is added. A statement is changed when a statement of a step
    /// writes one of its own tokens (the tokens outside its inner statements), or when its own
    /// text differs from the own text of its partner, the one smallest base statement that holds
    /// its own base tokens, with no regard to white space.
    fn statuses(&self, body: Body, old: Option<Body>) -> BTreeMap<String, Status> {
        body.statements()
            .into_iter()
            .filter_map(|(path, node)| {
                if self.trace(vec![body.place(node)]).base.is_empty() {
                    return Some((path, Status::Added));
                }
                let own = self.trace(body.own(node));
                let partner = old.and_then(|old| Some((old, old.partner(&own.base)?)));
                let changed = own.made || partner.is_none_or(|(old, partner)| body.own_text(node) != old.own_text(partner));
                changed.then_some((path, Status::Changed))
            })
            .collect()
    }
}

impl<'a> Side<'a> {
    fn new(workspace: &'a Workspace) -> Self {
        let starts: BTreeMap<&str, Vec<usize>> = workspace
            .rust_files
            .iter()
            .map(|(file, text)| (file.as_str(), Side::line_starts(text)))
            .collect();
        let mut files: BTreeMap<&'a str, Vec<Ranged<'a>>> = BTreeMap::new();
        workspace
            .items
            .values()
            .filter_map(|item| Some((item, Side::range(&workspace.rust_files, &starts, item)?)))
            .for_each(|(item, range)| files.entry(item.file.as_str()).or_default().push((range, item)));
        Side { workspace, files }
    }

    /// The byte of the start of each line of a text.
    fn line_starts(text: &str) -> Vec<usize> {
        std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect()
    }

    /// The byte range of an item in the text of its file.
    fn range(texts: &BTreeMap<String, String>, starts: &BTreeMap<&str, Vec<usize>>, item: &Item) -> Option<(usize, usize)> {
        let (text, starts) = (texts.get(&item.file)?, starts.get(item.file.as_str())?);
        let byte = |line: usize, column: usize| -> Option<usize> {
            let start = *starts.get(line.checked_sub(1)?)?;
            let rest = text.get(start..)?;
            Some(start + rest.char_indices().nth(column).map_or(rest.len(), |(at, _)| at))
        };
        Some((byte(item.line_start, item.col_start)?, byte(item.line_end, item.col_end)?))
    }

    /// The own ranges of an item: its range less the ranges of the items inside it.
    fn own(&self, file: &str, range: (usize, usize)) -> Vec<Place> {
        let inner: Vec<(usize, usize)> = self
            .files
            .get(file)
            .into_iter()
            .flatten()
            .map(|(other, _)| *other)
            .filter(|other| *other != range && range.0 <= other.0 && other.1 <= range.1)
            .collect();
        Gaps { range, inner }.places(file)
    }

    /// The own text of an item with no white space.
    fn own_text(&self, item: &Item, range: (usize, usize)) -> String {
        let text = self.workspace.rust_files.get(&item.file).map_or("", String::as_str);
        Gaps::text(text, &self.own(&item.file, range))
    }

    /// The smallest item that holds a place, with its range.
    fn holder(&self, (file, (start, end)): &Place) -> Option<Ranged<'a>> {
        self.files
            .get(file.as_str())?
            .iter()
            .filter(|((from, to), _)| from <= start && end <= to)
            .min_by_key(|((from, to), _)| to - from)
            .copied()
    }

    /// The body of a function item with the text of its file.
    fn body(&self, item: &'a Item) -> Option<Body<'a>> {
        Some(Body {
            node: item.body.as_ref()?,
            file: item.file.as_str(),
            text: self.workspace.rust_files.get(&item.file)?,
        })
    }
}

/// A range less the ranges inside it.
struct Gaps {
    range: (usize, usize),
    inner: Vec<(usize, usize)>,
}

impl Gaps {
    /// The parts of the range outside each inner range, as places of a file. An inner range
    /// inside a different inner range (a method of an impl in a module) joins it.
    fn places(mut self, file: &str) -> Vec<Place> {
        self.inner.sort_unstable();
        let outer = self.inner.into_iter().fold(Vec::<(usize, usize)>::new(), |mut outer, inner| {
            match outer.last_mut() {
                Some(last) if inner.0 < last.1 => last.1 = last.1.max(inner.1),
                _ => outer.push(inner),
            }
            outer
        });
        let ends = outer.iter().map(|inner| inner.0).chain([self.range.1]);
        let starts = std::iter::once(self.range.0).chain(outer.iter().map(|inner| inner.1));
        starts
            .zip(ends)
            .filter(|(start, end)| start < end)
            .map(|range| (file.to_string(), range))
            .collect()
    }

    /// The text of the places with no white space.
    fn text(text: &str, places: &[Place]) -> String {
        places
            .iter()
            .filter_map(|(_, (start, end))| text.get(*start..*end))
            .flat_map(str::chars)
            .filter(|c| !c.is_whitespace())
            .collect()
    }
}

impl<'a> Body<'a> {
    /// The place of a node of the body.
    fn place(&self, node: &Node) -> Place {
        (self.file.to_string(), node.span)
    }

    /// Each statement of the body with its role path from the body.
    fn statements(&self) -> Vec<(String, &'a Node)> {
        Body::walk(self.node, "")
    }

    fn walk<'n>(node: &'n Node, prefix: &str) -> Vec<(String, &'n Node)> {
        node.children
            .iter()
            .flat_map(|child| {
                let path = if prefix.is_empty() {
                    child.role.clone()
                } else {
                    format!("{prefix}/{}", child.role)
                };
                let below = Body::walk(child, &path);
                child.stmt.then_some((path, child)).into_iter().chain(below)
            })
            .collect()
    }

    /// The nearest statements inside a node.
    fn inner(node: &Node) -> Vec<&Node> {
        node.children
            .iter()
            .flat_map(|child| if child.stmt { vec![child] } else { Body::inner(child) })
            .collect()
    }

    /// The own ranges of a statement: its range less the ranges of its inner statements.
    fn own(&self, node: &Node) -> Vec<Place> {
        Gaps {
            range: node.span,
            inner: Body::inner(node).iter().map(|inner| inner.span).collect(),
        }
        .places(self.file)
    }

    /// The own text of a statement with no white space.
    fn own_text(&self, node: &Node) -> String {
        Gaps::text(self.text, &self.own(node))
    }

    /// The one smallest statement of the body that holds each place of its file.
    fn partner(&self, places: &[Place]) -> Option<&'a Node> {
        let statements = self.statements();
        let holders: BTreeSet<(usize, usize)> = places
            .iter()
            .filter(|(file, _)| file == self.file)
            .filter_map(|(_, (start, end))| {
                statements
                    .iter()
                    .map(|(_, node)| node.span)
                    .filter(|span| span.0 <= *start && *end <= span.1)
                    .min_by_key(|span| span.1 - span.0)
            })
            .collect();
        let span = NetMap::one(holders)?;
        statements.into_iter().map(|(_, node)| node).find(|node| node.span == span)
    }

    /// The count of the outer statements inside a node of the body that hold no reached place.
    fn outer_removed(&self, node: &Node, reached: &[Place]) -> usize {
        Body::inner(node)
            .into_iter()
            .map(|inner| {
                let hit = reached
                    .iter()
                    .any(|(file, (start, end))| file == self.file && inner.span.0 <= *start && *end <= inner.span.1);
                if hit { self.outer_removed(inner, reached) } else { 1 }
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const V0: &str = "pub fn withdraw(balance: u32, amount: u32) -> Result<u32, ()> {\n    if amount > 100 {\n        return Err(());\n    }\n    let fee = 1;\n    Ok(balance - amount - fee)\n}\n";

    /// One step of a test: the origins of the tokens of the new text of `src/lib.rs`. With equal
    /// token texts each token comes from the old token at its position. Else the common head and
    /// tail of the two texts come from the old text, and each other token is made.
    struct Edit<'t> {
        old: &'t str,
        new: &'t str,
    }

    impl Edit<'_> {
        /// Each run of word characters, and each other character that is no white space.
        fn tokens(text: &str) -> Vec<(usize, usize)> {
            let word = |c: char| c.is_alphanumeric() || c == '_';
            let starts = text
                .char_indices()
                .filter(|(at, c)| !c.is_whitespace() && (!word(*c) || !text[..*at].chars().next_back().is_some_and(word)));
            starts
                .map(|(at, c)| {
                    let end = if word(c) {
                        text[at..].find(|c: char| !word(c)).map_or(text.len(), |end| at + end)
                    } else {
                        at + c.len_utf8()
                    };
                    (at, end)
                })
                .collect()
        }

        fn origins(&self) -> TokenOrigins {
            let (old, new) = (self.old.as_bytes(), self.new.as_bytes());
            let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
            let room = old.len().min(new.len()) - head;
            let tail = old.iter().rev().zip(new.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
            let file = "src/lib.rs".to_string();
            let origin = |(start, end): (usize, usize)| match (end <= head, start >= new.len() - tail) {
                (true, _) => TokenOrigin::Old {
                    file: file.clone(),
                    bytes: (start, end),
                },
                (_, true) => TokenOrigin::Old {
                    file: file.clone(),
                    bytes: (start + old.len() - new.len(), end + old.len() - new.len()),
                },
                _ => TokenOrigin::Made(1),
            };
            let (olds, news) = (Edit::tokens(self.old), Edit::tokens(self.new));
            let text =
                |text: &'_ str, ranges: &[(usize, usize)]| ranges.iter().map(|(start, end)| text[*start..*end].to_string()).collect::<Vec<_>>();
            // A change of white space only keeps each token.
            let tokens = if text(self.old, &olds) == text(self.new, &news) {
                news.into_iter()
                    .zip(olds)
                    .map(|(range, bytes)| (range, TokenOrigin::Old { file: file.clone(), bytes }))
                    .collect()
            } else {
                news.into_iter().map(|range| (range, origin(range))).collect()
            };
            TokenOrigins {
                files: [(file.clone(), tokens)].into_iter().collect(),
            }
        }
    }

    #[test]
    fn the_flow_view_and_the_sources_of_three_steps_come_from_the_composed_map() {
        // Step 1 changes the fee, step 2 adds a statement before it, step 3 changes the condition.
        let v1 = V0.replace("let fee = 1;", "let fee = 2;");
        let v2 = v1.replace("    let fee", "    if balance == 0 {\n        return Err(());\n    }\n    let fee");
        let v3 = v2.replace("amount > 100", "amount >= 100");
        let texts = [V0, v1.as_str(), v2.as_str(), v3.as_str()];
        let origins: Vec<TokenOrigins> = texts.windows(2).map(|pair| Edit { old: pair[0], new: pair[1] }.origins()).collect();
        let ((_d0, base), (_d3, head)) = (crate::tests::load(V0), crate::tests::load(&v3));
        let net = NetMap {
            steps: origins.iter().collect(),
            base: &base,
            head: &head,
        };
        let inputs = net.flow_inputs();
        let (statuses, removed) = &inputs["demo::withdraw"];
        // The condition of `S0` has a new token; each token of `S1` is new; `S2` has a new value.
        assert_eq!(statuses.get("S0"), Some(&Status::Changed), "{statuses:?}");
        assert_eq!(statuses.get("S1"), Some(&Status::Added), "{statuses:?}");
        assert_eq!(statuses.get("S2"), Some(&Status::Changed), "{statuses:?}");
        // Negative: the last statement comes from the base tree with each token.
        assert!(!statuses.keys().any(|path| path.starts_with("S3")), "{statuses:?}");
        assert_eq!(*removed, 0);
        let sources = net.sources();
        assert_eq!(sources.keys().collect::<Vec<_>>(), ["demo::withdraw"], "{sources:?}");
        assert_eq!(
            sources["demo::withdraw"],
            (Some(V0.trim_end().to_string()), Some(v3.trim_end().to_string()))
        );
    }

    #[test]
    fn the_own_ranges_skip_an_inner_range_inside_an_inner_range() {
        // A module holds an impl, and the impl holds a method.
        let places = Gaps {
            range: (0, 100),
            inner: vec![(60, 70), (10, 50), (20, 30)],
        }
        .places("src/lib.rs");
        let ranges: Vec<(usize, usize)> = places.into_iter().map(|(_, range)| range).collect();
        assert_eq!(ranges, [(0, 10), (50, 60), (70, 100)]);
    }

    #[test]
    fn a_removed_statement_counts_and_a_change_of_white_space_is_no_change() {
        // Step 1 changes white space, step 2 removes a statement, step 3 removes its use.
        let v1 = V0.replace("if amount > 100", "if amount  >  100");
        let v2 = v1.replace("    let fee = 1;\n", "");
        let v3 = v2.replace(" - fee", "");
        let texts = [V0, v1.as_str(), v2.as_str(), v3.as_str()];
        let origins: Vec<TokenOrigins> = texts.windows(2).map(|pair| Edit { old: pair[0], new: pair[1] }.origins()).collect();
        let ((_d0, base), (_d3, head)) = (crate::tests::load(V0), crate::tests::load(&v3));
        let net = NetMap {
            steps: origins.iter().collect(),
            base: &base,
            head: &head,
        };
        let inputs = net.flow_inputs();
        let (statuses, removed) = &inputs["demo::withdraw"];
        assert_eq!(*removed, 1, "{statuses:?}");
        // The tail has no new token, and its own text differs from the text of its partner.
        assert_eq!(statuses.get("tail"), Some(&Status::Changed), "{statuses:?}");
        // Negative: the white space of the condition is no change.
        assert_eq!(statuses.get("S0"), None, "{statuses:?}");
    }
}
