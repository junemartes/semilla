//! The statement `move { EXPR } => { USE } to let NAME`: an expression that moves into a new
//! local variable, the reverse of `inline let NAME`.
//!
//! - Each site of EXPR in the scope becomes the USE text (one statement for each site of the
//!   expression).
//! - The new statement `let NAME = EXPR;` (`let mut NAME` with `to let mut NAME`) goes before
//!   the statement of the innermost block that holds each site, or at the place of an anchor
//!   (`before { STMT }`, `after { STMT }`). It is written with the indent of that statement.
//! - EXPR of the first site is the value of the new `let`: a hole of the old text, so the old
//!   expression pairs with its image in the new `let`, and inner statements change it.
//! - A hole of EXPR with the name of the new local (`move { s($to) } => { s(to) } to let to`) is
//!   the moved expression: the code around it names the site, as the code around a hole of a
//!   `replace` does, and USE takes the place of the whole site.
//! - The form states a move. It does not judge the behavior: an expression with a side effect
//!   that moves before a different call is a move all the same.

use semilla_syntax::lang::{Lang, marks};
use semilla_syntax::rs::ast::HasName as _;
use semilla_syntax::rs::{AstNode as _, NodeOrToken, SyntaxKind, ast};

use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval};
use crate::intent::{Anchor, Block, Entry};
use crate::ops::{Found, Side};
use crate::pattern::{Accept, Holes};
use crate::scope::Place;
use crate::source::Source;

/// A move of an expression into a new local variable.
pub(crate) struct LetMove<'a> {
    pub(crate) old: &'a Block,
    pub(crate) call: &'a Block,
    pub(crate) name: &'a str,
    pub(crate) mutable: bool,
    pub(crate) at: Option<&'a Anchor>,
    pub(crate) inner: &'a [Entry],
}

impl Eval<'_> {
    /// The edits of a move into a new `let`: USE at each site, and the new `let` with the
    /// first site as its value.
    pub(crate) fn move_to_let(&mut self, id: usize, mv: &LetMove, ctx: &[Place]) -> Result<Done, String> {
        let (_, found) = self.search(mv.old, ctx, (Side::Old, Holes::Strict, Accept::Node))?;
        let first = &found[0];
        let place = ctx[first.place].clone();
        if found.iter().any(|f| ctx[f.place].file != place.file) {
            return Err(format!(
                "the expression of line {} fits sites in more than one file; one `let` holds the sites of one block: narrow the scope with `in fn …`",
                mv.old.line
            ));
        }
        for f in &found {
            self.record_holes(id, &place.file, &f.site);
        }
        if !mv.inner.is_empty() {
            let site_place = self.site_place(&place, &first.site);
            self.entries(mv.inner, &[site_place]);
        }
        let src = self.old_src(&place);
        let point = match mv.at {
            Some(anchor) => self.anchor_point(anchor, std::slice::from_ref(&place))?.1,
            None => Eval::let_point(src, &found).ok_or_else(|| {
                format!(
                    "the sites of the expression of line {} have no block that holds each of them; move each site with its own statement, or name one site by the code around it with a hole `${}` for the moved expression",
                    mv.old.line, mv.name
                )
            })?,
        };
        // The new `let` is a node of the new tree: it goes where an `add` of it goes, under the
        // plain comment that the new tree keeps above it, in the order of the new tree.
        let new_let = self.new_let(&place, mv.name);
        let (point, lead) = new_let.map_or((point, String::new()), |(new, lo, hi)| {
            self.let_under_comment(&place, point, (new, lo, hi))
        });
        let line_start = src.tokens.text[..point].rfind('\n').map_or(0, |at| at + 1);
        let indent: String = src.tokens.text[line_start..point].chars().filter(|c| c.is_whitespace()).collect();
        // A hole with the name of the new local is the moved expression: the rest of the
        // pattern names its site by the code around it.
        let (lo, hi) = first
            .site
            .binds
            .iter()
            .find(|bind| bind.name == mv.name)
            .map_or((first.site.lo, first.site.hi), |bind| (bind.lo, bind.hi));
        let value = src.tokens.bytes(lo, hi);
        let (head, end) = Eval::let_text(src.lang, mv, new_let);
        let parts = vec![
            Part::Text(format!("{lead}{head}")),
            Part::Old(value.0, value.1),
            Part::Text(format!("{end}\n{indent}")),
        ];
        let order = new_let.map(|(_, lo, _)| Edit::node_order(lo));
        let mut insert = Eval::insert(&place, point, (parts, order, None), id);
        insert.claim = mv.at.and_then(|anchor| self.anchor_claim(anchor, std::slice::from_ref(&place)));
        let mut edits = vec![insert];
        edits.extend(found.iter().map(|f| {
            let (start, end) = src.tokens.bytes(f.site.lo, f.site.hi);
            Edit {
                file: place.file.clone(),
                start,
                end,
                stmt: id,
                parts: vec![Part::Text(mv.call.text.clone())],
                order: None,
                origin: None,
                claim: None,
            }
        }));
        let lines = found.iter().map(|f| self.site_line(&ctx[f.place], Side::Old, f.site.lo)).collect();
        Ok((edits, lines))
    }

    /// The text of the new statement before its value and after it. A language other than Rust
    /// has more than one form of a local (`const a`, `let a: A`, `a`), and a `;` or a mark at its
    /// end, so the form is the one of the new tree.
    fn let_text(lang: Lang, mv: &LetMove, new_let: Option<(&Source, usize, usize)>) -> (String, String) {
        if !lang.is_lowered() {
            let mutable = if mv.mutable { "mut " } else { "" };
            return (format!("let {mutable}{} = ", mv.name), ";".to_string());
        }
        let form = new_let.and_then(|(new, lo, hi)| {
            let stmt = new.nodes_of((lo, hi)).iter().find(|node| node.kind() == SyntaxKind::LET_STMT)?;
            let value = stmt.last_child()?.text_range();
            let (start, end) = (new.tokens.toks[lo].start, usize::from(stmt.text_range().end()));
            let text = |from: usize, to: usize| new.tokens.text[from..to].to_string();
            Some((text(start, value.start().into()), text(value.end().into(), end)))
        });
        let word = lang.words().locals.first().map_or_else(String::new, |word| format!("{word} "));
        form.unwrap_or_else(|| (format!("{word}{} = ", mv.name), marks::END.to_string()))
    }

    /// The one `let NAME` statement of the new side of a place, as tokens of the new source.
    fn new_let(&self, place: &Place, name: &str) -> Option<(&Source, usize, usize)> {
        let (new, scope) = self.src(place, Side::New)?;
        let named = |stmt: &ast::LetStmt| match stmt.pat() {
            Some(ast::Pat::IdentPat(pat)) => pat.name().is_some_and(|found| found.text() == name),
            _ => false,
        };
        let lets: Vec<(usize, usize)> = new
            .root
            .descendants()
            .filter_map(ast::LetStmt::cast)
            .filter(named)
            .map(|stmt| new.tok_range(&NodeOrToken::Node(stmt.syntax().clone())))
            .filter(|range| scope.holds(*range))
            .collect();
        let [(lo, hi)] = lets.as_slice() else { return None };
        Some((new, *lo, *hi))
    }

    /// The point of a new `let` at old byte `point`, and the text of the comments that go in
    /// above it. The new `let` is an added node: when the new tree has the plain comments of the
    /// old statement at `point` above it, it goes under them and writes none; else it writes
    /// the comments that the new tree has above it, as an `add` of it does.
    fn let_under_comment(&self, place: &Place, point: usize, (new, lo, hi): (&Source, usize, usize)) -> (usize, String) {
        let old = self.old_src(place);
        let start = new.lead_of(lo, lo + 1);
        let text = new.tokens.text[start..new.tokens.toks[hi - 1].end].to_string();
        let lead = new.tokens.text[start..new.tokens.toks[lo].start].to_string();
        let (at, rest) = Eval::under_kept_comment((old, &self.trees.comment_edits), point, (new, lo, hi), text.clone());
        (at, if rest == text { lead } else { String::new() })
    }

    /// The byte before the plain comments above the statement of the innermost block that
    /// holds each site: a child of a statement list (also the tail of the block).
    fn let_point(src: &Source, found: &[Found]) -> Option<usize> {
        let lo = found.iter().map(|f| f.site.lo).min()?;
        let hi = found.iter().map(|f| f.site.hi).max()?;
        let start = match src.covering(lo, hi) {
            NodeOrToken::Node(node) => node,
            NodeOrToken::Token(token) => token.parent()?,
        };
        let stmt = start
            .ancestors()
            .find(|node| node.parent().is_some_and(|parent| parent.kind() == SyntaxKind::STMT_LIST))?;
        let (stmt_lo, _) = src.tok_range(&NodeOrToken::Node(stmt));
        Some(src.lead(stmt_lo))
    }
}
