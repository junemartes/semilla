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

use semilla_syntax::rs::{NodeOrToken, SyntaxKind};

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
        let head = format!("let {}{} = ", if mv.mutable { "mut " } else { "" }, mv.name);
        let parts = vec![Part::Text(head), Part::Old(value.0, value.1), Part::Text(format!(";\n{indent}"))];
        let mut edits = vec![Eval::insert(&place, point, (parts, None, None), id)];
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
