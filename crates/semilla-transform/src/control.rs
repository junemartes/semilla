//! Source-level control decisions and exits, attributed to the statements that
//! edit their tokens. A carried keyword links the two sides even across files.
//! An unpaired keyword stays a deletion or addition. Line proximity alone
//! cannot decide which branch replaced which.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_syntax::rs::{AstNode, SyntaxKind, SyntaxNode, SyntaxToken, ast, ast::HasName};

use crate::Verdict;
use crate::flowforms::Logic;
use crate::source::Source;
use crate::trace::{Carry, Map, Prov};

/// The changed decisions and exits under each statement, in old source
/// order followed by the remaining additions in new source order.
/// The signed lines name the location in the corresponding revision.
pub type ControlFlow = BTreeMap<usize, Vec<String>>;

impl Verdict<'_> {
    /// Compare the control structures of the two checked revisions.
    /// No intent prose, rendered lines or compiled target are needed.
    #[must_use]
    pub fn control_flow(&self) -> Option<ControlFlow> {
        if !self.accepted() {
            return None;
        }
        self.view().map(|view| Changes::of(&view.pairs.map))
    }
}

/// A decision owns its header only. A change in the body belongs to the
/// statements there. The anchor is the keyword, arrow or propagation operator.
struct Point {
    node: SyntaxNode,
    anchor: usize,
    span: (usize, usize),
    label: &'static str,
}

impl Point {
    fn of(src: &Source, node: &SyntaxNode) -> Option<Self> {
        let span = |n: &SyntaxNode| src.tok_range(&n.clone().into());
        let index = |t: SyntaxToken| src.tok_range(&t.into()).0;
        let mut start = None;
        let mut label = "";
        let (anchor, end) = match node.kind() {
            SyntaxKind::IF_EXPR => {
                let parts = src.choice(&ast::IfExpr::cast(node.clone())?)?;
                start = Some(parts.head.0);
                // A conditional expression of JavaScript has no keyword.
                label = if parts.head.0 == parts.anchor { "" } else { "if " };
                (parts.anchor, parts.head.1)
            }
            SyntaxKind::WHILE_EXPR | SyntaxKind::FOR_EXPR | SyntaxKind::MATCH_EXPR if src.lang.is_lowered() => src.headed(node)?,
            SyntaxKind::WHILE_EXPR => {
                let item = ast::WhileExpr::cast(node.clone())?;
                (index(item.while_token()?), src.header_end(item.condition()?.syntax()))
            }
            SyntaxKind::FOR_EXPR => {
                let item = ast::ForExpr::cast(node.clone())?;
                (index(item.for_token()?), span(item.iterable()?.syntax()).1)
            }
            SyntaxKind::LOOP_EXPR => {
                let item = ast::LoopExpr::cast(node.clone())?;
                if let Some((from, to)) = src.repeats_while(&item) {
                    start = Some(from);
                    label = "do … ";
                    (from, to)
                } else if src.lang.is_lowered() {
                    src.headed(node)?
                } else {
                    let keyword = item.loop_token()?;
                    (index(keyword.clone()), src.tok_range(&keyword.into()).1)
                }
            }
            SyntaxKind::MATCH_EXPR => {
                let item = ast::MatchExpr::cast(node.clone())?;
                (index(item.match_token()?), src.header_end(item.expr()?.syntax()))
            }
            SyntaxKind::MATCH_ARM => {
                let item = ast::MatchArm::cast(node.clone())?;
                if src.lang.is_lowered() {
                    return Self::branch(src, &item);
                }
                let arrow = item.fat_arrow_token()?;
                start = Some(span(item.pat()?.syntax()).0);
                label = "arm ";
                (index(arrow.clone()), src.tok_range(&arrow.into()).1)
            }
            SyntaxKind::LET_STMT => {
                let item = ast::LetStmt::cast(node.clone())?;
                let keyword = item.let_else()?.else_token()?;
                (index(keyword.clone()), src.tok_range(&keyword.into()).1)
            }
            // Another language has more words for a jump: `goto`, `co_return`, `raise`.
            SyntaxKind::RETURN_EXPR | SyntaxKind::BREAK_EXPR | SyntaxKind::CONTINUE_EXPR | SyntaxKind::YEET_EXPR if src.lang.is_lowered() => {
                span(node)
            }
            SyntaxKind::RETURN_EXPR => (index(ast::ReturnExpr::cast(node.clone())?.return_token()?), span(node).1),
            SyntaxKind::BREAK_EXPR => (index(ast::BreakExpr::cast(node.clone())?.break_token()?), span(node).1),
            SyntaxKind::CONTINUE_EXPR => (index(ast::ContinueExpr::cast(node.clone())?.continue_token()?), span(node).1),
            SyntaxKind::BIN_EXPR => {
                let (_, op) = Logic::of(&ast::BinExpr::cast(node.clone())?)?;
                label = "short circuit ";
                (index(op), span(node).1)
            }
            SyntaxKind::TRY_EXPR => {
                if let Some(keyword) = src.attempt(node) {
                    (keyword, keyword + 1)
                } else {
                    label = "propagate with ";
                    (index(ast::TryExpr::cast(node.clone())?.question_mark_token()?), span(node).1)
                }
            }
            _ => return None,
        };
        let start = start.unwrap_or_else(|| span(node).0);
        (start < end && anchor < end).then(|| Self {
            node: node.clone(),
            anchor,
            span: (start, end),
            label,
        })
    }

    /// A `case`, an `except` or a `catch`: the tokens up to its body.
    fn branch(src: &Source, item: &ast::MatchArm) -> Option<Self> {
        let body = item.syntax().children().find_map(ast::BlockExpr::cast)?;
        let start = src.tok_range(&item.syntax().clone().into()).0;
        // A case of a `switch` can have an empty body, which has no token.
        let end = if item.syntax().parent().is_some_and(|list| list.kind() == SyntaxKind::MATCH_ARM_LIST) {
            src.arm_end(item)?
        } else {
            src.before_block(&body)
        };
        Some(Self {
            node: item.syntax().clone(),
            anchor: start,
            span: (start, end),
            label: "",
        })
    }

    /// The parts of a structure after its first body: the `else`, and the `finally` of a `try`.
    /// An `elif` and the `:` of a conditional expression have no word of their own to show.
    fn otherwise(src: &Source, node: &SyntaxNode) -> Vec<Self> {
        let structures = [SyntaxKind::IF_EXPR, SyntaxKind::FOR_EXPR, SyntaxKind::WHILE_EXPR, SyntaxKind::TRY_EXPR];
        if !structures.contains(&node.kind()) {
            return Vec::new();
        }
        let shown = |(word, at): (&'static str, usize)| {
            (src.tokens.toks[at].text == word).then(|| Self {
                node: node.clone(),
                anchor: at,
                span: (at, at + 1),
                label: "",
            })
        };
        src.sections(node).into_iter().filter_map(shown).collect()
    }

    fn text(&self, src: &Source) -> String {
        let (lo, hi) = self.span;
        format!("{}{}", self.label, src.flow_label((lo, hi)))
    }

    /// Each enclosing control region has a token that identifies it on both
    /// sides. A closure or an async block can change the target of an exit.
    fn regions<'a>(&'a self, src: &'a Source) -> impl Iterator<Item = (usize, String)> + 'a {
        self.node
            .ancestors()
            .skip(1)
            .take_while(|node| node.kind() != SyntaxKind::FN)
            .filter_map(|node| self.region(src, &node))
    }

    fn region(&self, src: &Source, node: &SyntaxNode) -> Option<(usize, String)> {
        let marker = |head: SyntaxNode, text: &str| (src.tok_range(&head.into()).0, text.to_string());
        if let Some(closure) = ast::ClosureExpr::cast(node.clone()) {
            // A closure of C++ can have no list of parameters.
            let head = closure.param_list().map_or_else(|| node.clone(), |list| list.syntax().clone());
            return Some(marker(head, "closure"));
        }
        if let Some(block) = ast::BlockExpr::cast(node.clone()) {
            if let Some(keyword) = block.async_token() {
                return Some((src.tok_range(&keyword.into()).0, "async block".to_string()));
            }
            return Some(marker(block.try_block_modifier()?.syntax().clone(), "try block"));
        }
        let mut parent = Self::of(src, node)?;
        if node.kind() == SyntaxKind::BIN_EXPR && self.anchor > parent.anchor {
            // The right operand executes only when the left one permits it.
            let (logic, _) = Logic::of(&ast::BinExpr::cast(node.clone())?)?;
            parent.span.1 = parent.anchor;
            parent.label = "";
            let state = logic.state();
            return Some((parent.anchor, format!("when ({}) is {state}", parent.text(src))));
        }
        // The value of `a if b else c` and the body of `do … while` come before the header.
        if (parent.span.0..parent.span.1).contains(&self.anchor) {
            return None;
        }
        let header = parent.text(src);
        let section = src.sections(node).into_iter().rfind(|(_, at)| *at <= self.anchor);
        if let Some((word, at)) = section.filter(|(_, at)| *at != self.anchor || self.node != *node) {
            return Some((at, format!("{header} • {word}")));
        }
        Some((parent.anchor, header))
    }

    /// The count of the tokens of a logical operator: `&` and `&` in Rust, one word in Python.
    fn operator(&self, src: &Source) -> usize {
        let item = ast::BinExpr::cast(self.node.clone());
        item.and_then(|item| Logic::of(&item)).map_or(1, |(_, token)| {
            let (start, end) = src.tok_range(&token.into());
            end - start
        })
    }

    fn exit(&self) -> bool {
        // The keyword of a `try` statement is no exit, but the operator `?` is one.
        let attempt = || self.node.children().any(|child| child.kind() == SyntaxKind::BLOCK_EXPR) && self.label.is_empty();
        match self.node.kind() {
            SyntaxKind::RETURN_EXPR | SyntaxKind::BREAK_EXPR | SyntaxKind::CONTINUE_EXPR | SyntaxKind::YEET_EXPR => true,
            SyntaxKind::TRY_EXPR => !attempt(),
            _ => false,
        }
    }

    fn context(&self, src: &Source) -> String {
        let mut path = self.regions(src).map(|(_, text)| text).collect::<Vec<_>>();
        let function = self.node.ancestors().find_map(ast::Fn::cast).and_then(|f| f.name());
        path.extend(function.map(|name| format!("fn {name}")));
        path.reverse();
        if self.span.0 == self.anchor
            && let Some(parent) = Self::of(src, &self.node).filter(|p| p.anchor != self.anchor)
        {
            path.push(parent.text(src));
        }
        path.push(self.text(src));
        path.join(" → ")
    }
}

struct Side<'a> {
    file: &'a str,
    src: &'a Source,
    point: Point,
    owners: BTreeSet<usize>,
}

impl Side<'_> {
    fn line(&self, sign: char, marks: &str) -> String {
        let token = &self.src.tokens.toks[self.point.span.0];
        let line = self.src.tokens.line(token.start);
        format!("{sign} {}:{line}  {marks}{}", self.file, self.point.context(self.src))
    }
}

/// A complete rewrite can spell an unchanged header again. Compare these
/// headers only in the same syntax slot, with the same statement owners.
#[derive(Ord, PartialOrd, Eq, PartialEq)]
struct Slot<'a> {
    file: &'a str,
    position: Vec<usize>,
    owners: BTreeSet<usize>,
    context: String,
}

impl<'a> Side<'a> {
    fn slot(&self) -> Slot<'a> {
        Slot {
            file: self.file,
            position: self.point.node.ancestors().map(|node| node.index()).collect(),
            owners: self.owners.clone(),
            context: self.point.context(self.src),
        }
    }

    /// A carried exit can gain or lose an enclosing guard or change its
    /// target. A change to a condition alone keeps the region's anchor.
    fn changed_regions(&self, new: &Self, map: &Map) -> BTreeSet<usize> {
        let mut owners = BTreeSet::new();
        if !self.point.exit() {
            return owners;
        }
        let before: Vec<_> = self.point.regions(self.src).map(|(i, _)| i).collect();
        let after: Vec<_> = new.point.regions(new.src).map(|(i, _)| i).collect();
        let images = &map.images[self.file].0;
        if before.len() == after.len()
            && before
                .iter()
                .zip(&after)
                .all(|(i, j)| images[*i].as_ref().is_some_and(|(file, k)| file == new.file && k == j))
        {
            return owners;
        }
        owners.extend(before.iter().filter_map(|i| map.deleters[self.file].0[*i]));
        let sources = &map.toks[new.file].0;
        owners.extend(after.iter().filter_map(|i| match sources[*i] {
            Prov::Made(id) => Some(id),
            _ => None,
        }));
        if let Prov::Old { carry: Carry::Move(id), .. } = sources[new.point.anchor] {
            owners.insert(id);
        }
        owners.remove(&0);
        owners
    }
}

struct Changes;

impl Changes {
    fn points(map: &Map, old: bool) -> impl Iterator<Item = Side<'_>> {
        let sources = if old { &map.old } else { &map.new };
        let other = if old { &map.new } else { &map.old };
        sources
            .iter()
            .filter(move |(file, src)| other.get(*file).is_none_or(|peer| peer.tokens.text != src.tokens.text))
            .flat_map(move |(file, src)| {
                src.root
                    .descendants()
                    .flat_map(|node| Point::of(src, &node).into_iter().chain(Point::otherwise(src, &node)))
                    .map(move |point| {
                        let (lo, hi) = if point.node.kind() == SyntaxKind::BIN_EXPR {
                            // Only edits of the operator change the short-circuit rule.
                            (point.anchor, point.anchor + point.operator(src))
                        } else {
                            point.span
                        };
                        let owners = map.flow_owners(file, src, old, (lo, hi));
                        Side { file, src, point, owners }
                    })
            })
    }

    fn of(map: &Map) -> ControlFlow {
        let mut after: BTreeMap<_, _> = Self::points(map, false)
            .map(|side| ((side.file, side.point.anchor, side.point.node.kind()), side))
            .collect();
        let rewritten: BTreeMap<_, _> = after
            .iter()
            .filter(|(_, side)| map.old.contains_key(side.file))
            .filter(|(_, side)| !side.owners.is_empty() && matches!(map.toks[side.file].0[side.point.anchor], Prov::Made(_)))
            .map(|(key, side)| (side.slot(), *key))
            .collect();
        let mut out = ControlFlow::new();
        Self::points(map, true).for_each(|mut old| {
            let image = map.images.get(old.file).and_then(|images| images.0[old.point.anchor].as_ref());
            let new = image.and_then(|(file, token)| after.remove(&(file.as_str(), *token, old.point.node.kind())));
            if let Some(peer) = &new {
                old.owners.extend(old.changed_regions(peer, map));
                if (!old.owners.is_empty() || !peer.owners.is_empty()) && old.point.context(old.src) == peer.point.context(peer.src) {
                    return;
                }
            } else if image.is_none()
                && !old.owners.is_empty()
                && let Some(key) = rewritten.get(&old.slot())
            {
                after.remove(key);
                return;
            }
            Self::record(&mut out, Some(&old), new.as_ref());
        });
        for new in after.into_values() {
            Self::record(&mut out, None, Some(&new));
        }
        out
    }

    fn record(out: &mut ControlFlow, before: Option<&Side<'_>>, after: Option<&Side<'_>>) {
        let owners: BTreeSet<_> = before.iter().chain(&after).flat_map(|side| side.owners.iter().copied()).collect();
        if owners.is_empty() {
            return;
        }
        let marks = if owners.len() > 1 {
            owners.iter().fold(String::new(), |mut text, id| {
                let _ = write!(text, "[{id}]");
                text
            }) + " "
        } else {
            String::new()
        };
        let lines: Vec<_> = before
            .iter()
            .map(|old| old.line('-', &marks))
            .chain(after.iter().map(|new| new.line('+', &marks)))
            .collect();
        for owner in owners {
            out.entry(owner).or_default().extend(lines.iter().cloned());
        }
    }
}

impl Source {
    pub(crate) fn flow_label(&self, (lo, hi): (usize, usize)) -> String {
        let mut text = String::new();
        let mut end = None;
        let shown = (lo..hi).filter(|at| !self.tokens.is_mark(*at)).map(|at| &self.tokens.toks[at]);
        shown.for_each(|tok| {
            if end.is_some_and(|last| last < tok.start) {
                text.push(' ');
            }
            text.push_str(&tok.text.replace('\n', "\\n"));
            end = Some(tok.end);
        });
        text
    }
}

impl Map {
    /// Include owners of partial-token writes, for example two edits in one string.
    pub(crate) fn flow_owners(&self, file: &str, src: &Source, old: bool, (lo, hi): (usize, usize)) -> BTreeSet<usize> {
        let parts = self.parts.get(&(old, file.to_string())).map_or(&[][..], Vec::as_slice);
        let writer = move |i: usize| {
            if old {
                self.deleters.get(file)?.0[i]
            } else if let Prov::Made(id) = self.toks.get(file)?.0[i] {
                Some(id)
            } else {
                None
            }
        };
        let start = src.tokens.toks[lo].start;
        let end = src.tokens.toks[hi - 1].end;
        let partial = parts.iter().filter_map(|&(a, b, id)| (a < end && start < b).then_some(id));
        (lo..hi).filter_map(writer).chain(partial).filter(|id| *id != 0).collect()
    }
}
