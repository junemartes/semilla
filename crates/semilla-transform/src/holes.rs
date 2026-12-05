//! The rule of the mixed holes (see "The mixed holes" in `README.md`).
//!
//! A hole of a statement stands for code that stays, or for a whole thing that is new or goes.
//! It never holds kept code with a change inside. The code that a statement REMOVES under its
//! holes is each old token that it removes and its old side does not write; the code that the
//! check FILLS is each new token that it makes and its new side does not write. A token that an
//! inner statement makes or removes is a token of that statement. A statement is MIXED when:
//!
//! - (kept node) a node of the code that it removes under its holes is equal, token for token,
//!   to a node of the code that the check fills, and a token under its holes changes (it is not
//!   in the longest common run of its made and its removed tokens). The node is a statement, an
//!   arm, an item, a block, a closure, a call with its arguments, or an operator expression; or
//! - (same statement) a statement element of the old code of an edit of the statement that
//!   holds a token that the statement removes (an element that it carries whole stays) and a
//!   statement element of its new code have the same binding or the same head, and a token of
//!   the new element that the old element does not have at its place, and that no statement
//!   element inside the new element holds, is a token that the check fills. A `,` is never such a token: the `,` after a list element follows the element.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use semilla_syntax::rs::{AstNode, SyntaxKind, SyntaxNode, ast};

use crate::exact::{Align, At, Census};
use crate::intent::{Entry, Op, Parser, Stmt};

/// The fact that makes two statement elements the same statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fact {
    /// The same pattern of a `let` (with no `mut`), the same name of an item, a field, or a
    /// variant, the same pattern of an arm.
    Binding,
    /// The same callee of a call (with its receiver), the same target of an assignment, the
    /// same condition, scrutinee, or head of an `if`, a `match`, a loop.
    Head,
}

/// One part of the code that a hole keeps with a change inside.
#[derive(Clone, Debug)]
pub struct Held {
    /// `None` for an equal kept node; else the fact that makes the old and the new element the
    /// same statement.
    pub fact: Option<Fact>,
    /// The file and the line (from 1) of the old node.
    pub old: (String, usize),
    /// The file and the line (from 1) of the new node.
    pub new: (String, usize),
    /// The short text of the kept node, or the binding or head of the same statement.
    pub text: String,
    /// The count of the words (names, keywords, literals) of a kept node; 0 for a same
    /// statement.
    pub words: usize,
}

/// A statement that the rule of the mixed holes refuses.
#[derive(Clone, Debug)]
pub struct Mixed {
    pub stmt: usize,
    /// The kept nodes and the same statements, at most one for each new node.
    pub held: Vec<Held>,
    /// The count of the tokens that change under the holes and that no text states.
    pub changed: usize,
}

/// A node of one side: its file, its first token, and its end token.
type Span = (String, usize, usize);

/// The count of the kept parts that an answer names.
const SHOWN: usize = 3;

impl Census<'_> {
    /// Each statement that the rule of the mixed holes refuses.
    pub(crate) fn mixed(&self) -> Vec<Mixed> {
        let entries = Parser::parse(self.text);
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let (made, removed, sites) = (self.made(), self.removed(), self.edit_counts());
        let none = Vec::new();
        stmts
            .iter()
            .filter_map(|stmt| {
                let one = One {
                    census: self,
                    stmt,
                    made: made.get(&stmt.id).unwrap_or(&none),
                    removed: removed.get(&stmt.id).unwrap_or(&none),
                };
                one.mixed(sites.get(&stmt.id).copied().unwrap_or(1))
            })
            .collect()
    }
}

/// The tokens of one statement.
struct One<'c, 'a> {
    census: &'c Census<'a>,
    stmt: &'c Stmt,
    made: &'c [At],
    removed: &'c [At],
}

impl One<'_, '_> {
    fn mixed(&self, sites: usize) -> Option<Mixed> {
        let doc = matches!(self.stmt.op, Op::Doc(_) | Op::Text { .. } | Op::Comment { .. } | Op::MoveComment { .. });
        if doc || self.made.is_empty() {
            return None;
        }
        let (new_written, old_written) = self.census.writes(&self.stmt.op, (self.made, self.removed), sites)?;
        let filled: BTreeSet<At> = self
            .made
            .iter()
            .zip(&new_written)
            .filter(|(_, w)| !**w)
            .map(|(at, _)| at.clone())
            .collect();
        if filled.is_empty() {
            return None;
        }
        let under: BTreeSet<At> = self
            .removed
            .iter()
            .zip(&old_written)
            .filter(|(_, w)| !**w)
            .map(|(at, _)| at.clone())
            .collect();
        let changed = self.changed(&filled, &under);
        let mut held = if changed > 0 { self.kept_nodes(&under, &filled) } else { Vec::new() };
        held.extend(self.same(&filled));
        (!held.is_empty()).then_some(Mixed {
            stmt: self.stmt.id,
            held,
            changed,
        })
    }

    /// The count of the tokens under the holes that the run of the tokens that stay does not
    /// pair: the filled new tokens and the removed old tokens that change. A `,` does not count.
    fn changed(&self, filled: &BTreeSet<At>, under: &BTreeSet<At>) -> usize {
        let census = self.census;
        let new: Vec<&str> = self.made.iter().map(|at| census.text_of(false, at)).collect();
        let old: Vec<&str> = self.removed.iter().map(|at| census.text_of(true, at)).collect();
        let stay = Align::pairs(&new, &old);
        let (stay_new, stay_old): (BTreeSet<usize>, BTreeSet<usize>) = stay.into_iter().unzip();
        let count = |all: &[At], set: &BTreeSet<At>, stay: &BTreeSet<usize>, old: bool| {
            let change = |k: &usize| set.contains(&all[*k]) && !stay.contains(k) && census.text_of(old, &all[*k]) != ",";
            (0..all.len()).filter(change).count()
        };
        count(self.made, filled, &stay_new, false) + count(self.removed, under, &stay_old, true)
    }

    /// The kept nodes: each largest node of the filled code that is equal, token for token, to
    /// a node of the code under the holes.
    fn kept_nodes(&self, under: &BTreeSet<At>, filled: &BTreeSet<At>) -> Vec<Held> {
        let census = self.census;
        let old: HashMap<String, Span> = Nodes::all_in(census, under, true)
            .into_iter()
            .filter(|(span, kind)| Nodes::kept_kind(*kind) && census.source(true, &span.0).is_some())
            .map(|(span, _)| (Nodes::key(census, &span, true), span))
            .collect();
        let new = Nodes::all_in(census, filled, false)
            .into_iter()
            .filter(|(_, kind)| Nodes::kept_kind(*kind));
        let found = new.filter_map(|(span, _)| {
            let old = old.get(&Nodes::key(census, &span, false))?;
            let words = Nodes::key(census, &span, false).split('\u{1f}').filter(|text| Align::word(text)).count();
            Some((span, (old.clone(), words)))
        });
        Nodes::largest(found.collect())
            .into_iter()
            .map(|(new, (old, words))| Held {
                fact: None,
                words,
                text: Nodes::short(census, &new),
                old: Nodes::line(census, &old, true),
                new: Nodes::line(census, &new, false),
            })
            .collect()
    }

    /// The same statements: a statement element of the old code of an edit of the statement
    /// and one of its new code with the same binding or head, where a token of the new one that
    /// the old one does not have at its place is filled.
    fn same(&self, filled: &BTreeSet<At>) -> Vec<Held> {
        let census = self.census;
        // An old element that the statement carries whole (each token has an image) stays.
        let removed: BTreeSet<&At> = self.removed.iter().collect();
        let gone = |(file, lo, hi): &Span| (*lo..*hi).any(|i| removed.contains(&(file.clone(), i)));
        let olds: Vec<(Span, (Fact, String))> = self
            .elements(&self.old_region(), true)
            .into_iter()
            .filter(|(span, _)| gone(span))
            .collect();
        let by_key = olds.iter().fold(HashMap::new(), |mut map: HashMap<&str, Vec<&Span>>, (span, (_, key))| {
            map.entry(key.as_str()).or_default().push(span);
            map
        });
        let mut news = self.elements(&self.new_region(), false);
        news.sort_by(|a, b| (&a.0.0, a.0.1, std::cmp::Reverse(a.0.2)).cmp(&(&b.0.0, b.0.1, std::cmp::Reverse(b.0.2))));
        let found = news.iter().enumerate().filter_map(|(k, (new, (fact, key)))| {
            // The elements inside this element: their tokens are changes of their own level.
            let inner: Vec<(usize, usize)> = news[k + 1..]
                .iter()
                .take_while(|(other, _)| other.0 == new.0 && other.1 < new.2)
                .filter(|(other, _)| other != new)
                .map(|(other, _)| (other.1, other.2))
                .collect();
            let old = by_key
                .get(key.as_str())?
                .iter()
                .find(|old| Nodes::filled_change(census, (old, new), (filled, &inner)))?;
            Some((new.clone(), ((*old).clone(), *fact, key.clone())))
        });
        Nodes::largest(found.collect())
            .into_iter()
            .map(|(new, (old, fact, key))| Held {
                fact: Some(fact),
                words: 0,
                text: key,
                old: Nodes::line(census, &old, true),
                new: Nodes::line(census, &new, false),
            })
            .collect()
    }

    /// The token ranges of the edits of the statement, by old file.
    fn old_region(&self) -> BTreeMap<String, Vec<(usize, usize)>> {
        let map = &self.census.pairs.map;
        map.edits
            .iter()
            .filter_map(|(file, edits)| {
                let src = map.old.get(file)?;
                let mine = edits.iter().filter(|edit| edit.2 == self.stmt.id);
                let ranges: Vec<(usize, usize)> = mine.map(|edit| src.tokens.range_of(edit.0, edit.1)).collect();
                (!ranges.is_empty()).then(|| (file.clone(), ranges))
            })
            .collect()
    }

    /// The new code of the statement, by new file: from the first to the last token that it
    /// makes or that an old token of its edits becomes.
    fn new_region(&self) -> BTreeMap<String, Vec<(usize, usize)>> {
        let map = &self.census.pairs.map;
        let images = self.old_region().into_iter().flat_map(|(file, ranges)| {
            let images = map.images.get(&file).map(|images| &images.0);
            let toks = ranges.into_iter().flat_map(|(lo, hi)| lo..hi);
            toks.filter_map(move |i| images?.get(i)?.clone()).collect::<Vec<At>>()
        });
        let all = self.made.iter().cloned().chain(images);
        let spans = all.fold(BTreeMap::new(), |mut spans: BTreeMap<String, (usize, usize)>, (file, i)| {
            let span = spans.entry(file).or_insert((i, i + 1));
            *span = (span.0.min(i), span.1.max(i + 1));
            spans
        });
        spans.into_iter().map(|(file, span)| (file, vec![span])).collect()
    }

    /// The statement elements inside the ranges of one side, with their fact and key.
    fn elements(&self, region: &BTreeMap<String, Vec<(usize, usize)>>, old: bool) -> Vec<(Span, (Fact, String))> {
        let census = self.census;
        region
            .iter()
            .filter_map(|(file, ranges)| Some((file, ranges, census.source(old, file)?)))
            .flat_map(|(file, ranges, src)| {
                let starts = ranges.iter().flat_map(|(lo, hi)| (*lo..*hi).map(move |at| (at, *hi)));
                let nodes = starts.flat_map(move |(at, end)| {
                    let inside = src.nodes_at(at).iter().filter(move |(hi, _)| *hi <= end);
                    inside.map(move |(hi, kind)| (at, *hi, *kind))
                });
                nodes.filter_map(move |(lo, hi, kind)| {
                    let key = Nodes::element_key(&src.node_of((lo, hi), kind)?)?;
                    Some(((file.clone(), lo, hi), key))
                })
            })
            .collect()
    }
}

/// The nodes of a side and their facts.
struct Nodes;

impl Nodes {
    /// Each node whose tokens are all in `set`, with its kind.
    fn all_in(census: &Census, set: &BTreeSet<At>, old: bool) -> Vec<(Span, SyntaxKind)> {
        let by_file = set.iter().fold(BTreeMap::new(), |mut map: BTreeMap<&str, BTreeSet<usize>>, (file, i)| {
            map.entry(file.as_str()).or_default().insert(*i);
            map
        });
        by_file
            .into_iter()
            .filter_map(|(file, toks)| Some((file, census.source(old, file)?, toks)))
            .flat_map(|(file, src, toks)| {
                // The count of the tokens of the set before each index.
                let before: Vec<usize> = std::iter::once(0)
                    .chain((0..src.tokens.toks.len()).scan(0, |sum, i| {
                        *sum += usize::from(toks.contains(&i));
                        Some(*sum)
                    }))
                    .collect();
                let whole = move |lo: usize, hi: usize| before[hi] - before[lo] == hi - lo;
                let found: Vec<(Span, SyntaxKind)> = toks
                    .iter()
                    .flat_map(|lo| src.nodes_at(*lo).iter().map(move |(hi, kind)| (*lo, *hi, *kind)))
                    .filter(|(lo, hi, _)| whole(*lo, *hi))
                    .map(|(lo, hi, kind)| ((file.to_string(), lo, hi), kind))
                    .collect();
                found
            })
            .collect()
    }

    /// True for a kind of a kept node: a statement, an arm, an item, a block, a closure, a
    /// call with its arguments, or an operator expression.
    fn kept_kind(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            SyntaxKind::LET_STMT
                | SyntaxKind::EXPR_STMT
                | SyntaxKind::MATCH_ARM
                | SyntaxKind::BLOCK_EXPR
                | SyntaxKind::CLOSURE_EXPR
                | SyntaxKind::CALL_EXPR
                | SyntaxKind::METHOD_CALL_EXPR
                | SyntaxKind::MACRO_CALL
                | SyntaxKind::BIN_EXPR
                | SyntaxKind::PREFIX_EXPR
        ) || ast::Item::can_cast(kind)
            || ast::AssocItem::can_cast(kind)
    }

    /// The token texts of a node, as one key.
    fn key(census: &Census, (file, lo, hi): &Span, old: bool) -> String {
        let src = census.source(old, file);
        let texts = src
            .into_iter()
            .flat_map(|src| src.tokens.toks[*lo..*hi].iter().map(|tok| tok.text.as_str()));
        texts.collect::<Vec<&str>>().join("\u{1f}")
    }

    fn short(census: &Census, (file, lo, hi): &Span) -> String {
        census.source(false, file).map_or_else(String::new, |src| src.tokens.short(*lo, *hi, 60))
    }

    fn line(census: &Census, (file, lo, _): &Span, old: bool) -> (String, usize) {
        census.line_of(old, &(file.clone(), *lo))
    }

    /// The pairs whose new node no other pair's new node holds, in the order of the new tree.
    fn largest<T>(mut found: Vec<(Span, T)>) -> Vec<(Span, T)> {
        found.sort_by(|a, b| (&a.0.0, a.0.1, std::cmp::Reverse(a.0.2)).cmp(&(&b.0.0, b.0.1, std::cmp::Reverse(b.0.2))));
        found.into_iter().fold(Vec::new(), |mut kept: Vec<(Span, T)>, (span, value)| {
            let inside = kept
                .last()
                .is_some_and(|(outer, _)| outer.0 == span.0 && outer.1 <= span.1 && span.2 <= outer.2);
            if !inside {
                kept.push((span, value));
            }
            kept
        })
    }

    /// True when a token of the new element that the old element does not have at its place
    /// (one longest common run of their token texts does not pair it) is filled, and no
    /// statement element inside the new element holds it: a token of an inner element is a
    /// change of that element (a whole new inner element is a whole new thing).
    fn filled_change(census: &Census, (old, new): (&Span, &Span), (filled, inner): (&BTreeSet<At>, &[(usize, usize)])) -> bool {
        let texts = |(file, lo, hi): &Span, old: bool| -> Vec<&str> {
            let src = census.source(old, file);
            src.into_iter()
                .flat_map(|src| src.tokens.toks[*lo..*hi].iter().map(|tok| tok.text.as_str()))
                .collect()
        };
        let (a, b) = (texts(old, true), texts(new, false));
        let paired: BTreeSet<usize> = Align::pairs(&b, &a).into_iter().map(|(k, _)| k).collect();
        // The `,` after a list element follows the element: it is never a change of its own.
        let own = |at: usize| !inner.iter().any(|(lo, hi)| *lo <= at && at < *hi);
        (0..b.len()).any(|k| !paired.contains(&k) && b[k] != "," && own(new.1 + k) && filled.contains(&(new.0.clone(), new.1 + k)))
    }

    /// The fact and the key of a statement element: a `let`, an expression statement or the
    /// tail of a block, an arm, a field, a variant, or an item.
    fn element_key(node: &SyntaxNode) -> Option<(Fact, String)> {
        let binding = |word: &str, text: String| Some((Fact::Binding, format!("{word} {text}")));
        match node.kind() {
            SyntaxKind::LET_STMT => binding("let", Nodes::pattern(ast::LetStmt::cast(node.clone())?.pat()?.syntax())),
            SyntaxKind::MATCH_ARM => binding("arm", Nodes::words(ast::MatchArm::cast(node.clone())?.pat()?.syntax())),
            SyntaxKind::RECORD_FIELD => binding("field", Nodes::name(node)?),
            SyntaxKind::VARIANT => binding("variant", Nodes::name(node)?),
            SyntaxKind::EXPR_STMT => Nodes::head(&ast::ExprStmt::cast(node.clone())?.expr()?),
            SyntaxKind::MACRO_CALL => Some((
                Fact::Head,
                format!("call {} !", Nodes::words(ast::MacroCall::cast(node.clone())?.path()?.syntax())),
            )),
            SyntaxKind::IMPL => {
                let item = ast::Impl::cast(node.clone())?;
                let of = item.trait_().map_or_else(String::new, |tr| Nodes::words(tr.syntax()) + " for ");
                binding("impl", of + &Nodes::words(item.self_ty()?.syntax()))
            }
            kind if ast::Item::can_cast(kind) || ast::AssocItem::can_cast(kind) => binding(&format!("{kind:?}").to_lowercase(), Nodes::name(node)?),
            _ if node.parent().is_some_and(|parent| parent.kind() == SyntaxKind::STMT_LIST) => Nodes::head(&ast::Expr::cast(node.clone())?),
            _ => None,
        }
    }

    /// The head of an expression statement: the callee of a call with its receiver, the
    /// target of an assignment, the condition, scrutinee, or head of an `if`, a `match`, or a
    /// loop. A `?` and an `.await` take the head of their expression.
    fn head(expr: &ast::Expr) -> Option<(Fact, String)> {
        let words = |node: Option<&SyntaxNode>| node.map(Nodes::words);
        let text = match expr {
            ast::Expr::TryExpr(inner) => return Nodes::head(&inner.expr()?),
            ast::Expr::AwaitExpr(inner) => return Nodes::head(&inner.expr()?),
            ast::Expr::CallExpr(call) => format!("call {}", words(call.expr().as_ref().map(AstNode::syntax))?),
            ast::Expr::MethodCallExpr(call) => format!(
                "call {} . {}",
                words(call.receiver().as_ref().map(AstNode::syntax))?,
                call.name_ref()?.text()
            ),
            ast::Expr::MacroExpr(call) => format!("call {} !", words(call.macro_call()?.path().as_ref().map(AstNode::syntax))?),
            ast::Expr::BinExpr(bin) if matches!(bin.op_kind()?, ast::BinaryOp::Assignment { .. }) => {
                format!("assign {}", words(bin.lhs().as_ref().map(AstNode::syntax))?)
            }
            ast::Expr::IfExpr(cond) => format!("if {}", words(cond.condition().as_ref().map(AstNode::syntax))?),
            ast::Expr::MatchExpr(scrutinee) => format!("match {}", words(scrutinee.expr().as_ref().map(AstNode::syntax))?),
            ast::Expr::WhileExpr(cond) => format!("while {}", words(cond.condition().as_ref().map(AstNode::syntax))?),
            ast::Expr::ForExpr(each) => format!(
                "for {} in {}",
                words(each.pat().as_ref().map(AstNode::syntax))?,
                words(each.iterable().as_ref().map(AstNode::syntax))?
            ),
            ast::Expr::LoopExpr(_) => "loop".to_string(),
            _ => return None,
        };
        Some((Fact::Head, text))
    }

    /// The name of a named node.
    fn name(node: &SyntaxNode) -> Option<String> {
        let name = node.children().find(|child| child.kind() == SyntaxKind::NAME)?;
        Some(Nodes::words(&name))
    }

    /// The token texts of a node, with one space between two tokens.
    fn words(node: &SyntaxNode) -> String {
        let toks = node.descendants_with_tokens().filter_map(semilla_syntax::rs::NodeOrToken::into_token);
        let texts: Vec<String> = toks.filter(|tok| !tok.kind().is_trivia()).map(|tok| tok.text().to_string()).collect();
        texts.join(" ")
    }

    /// The words of a pattern with no `mut`: the name is the binding.
    fn pattern(node: &SyntaxNode) -> String {
        let toks = node.descendants_with_tokens().filter_map(semilla_syntax::rs::NodeOrToken::into_token);
        let texts: Vec<String> = toks
            .filter(|tok| !tok.kind().is_trivia() && tok.kind() != SyntaxKind::MUT_KW)
            .map(|tok| tok.text().to_string())
            .collect();
        texts.join(" ")
    }
}

impl Mixed {
    /// The count of the kept nodes, of the same statements by binding, and by head.
    #[must_use]
    pub fn counts(&self) -> (usize, usize, usize) {
        let count = |fact: Option<Fact>| self.held.iter().filter(|held| held.fact == fact).count();
        (count(None), count(Some(Fact::Binding)), count(Some(Fact::Head)))
    }

    /// The count of the words of the largest kept node (0 with no kept node).
    #[must_use]
    pub fn kept_words(&self) -> usize {
        let kept = self.held.iter().filter(|held| held.fact.is_none());
        kept.map(|held| held.words).max().unwrap_or_default()
    }

    /// The answer of the check for the statement: the kept parts and the count of the tokens
    /// that change next to them.
    #[must_use]
    pub fn reason(&self) -> String {
        let parts = self.held.iter().take(SHOWN).map(|held| {
            let what = match held.fact {
                None => format!("kept: `{}`", held.text),
                Some(Fact::Binding) => format!("the same statement (binding `{}`)", held.text),
                Some(Fact::Head) => format!("the same statement (head `{}`)", held.text),
            };
            format!(
                "\n        {what}: old \"{}\" line {}, new \"{}\" line {}",
                held.old.0, held.old.1, held.new.0, held.new.1
            )
        });
        let more = self.held.len().saturating_sub(SHOWN);
        let more = if more > 0 { format!("\n        and {more} more") } else { String::new() };
        format!(
            "a hole holds code that stays with a change inside: {} token(s) change under its holes next to the code that stays, and no text states them:{}{more}",
            self.changed,
            parts.collect::<String>()
        )
    }
}
