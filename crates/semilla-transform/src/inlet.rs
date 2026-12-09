//! The statement `inline let NAME`: the value of a variable takes the place of its one use.
//!
//! `let a = E; f(a);` becomes `f(E);`. The `let` statement goes away, and E moves to the place
//! of the use, as the hole of a move: inner edits of other statements in E go with it.

use semilla_syntax::rs::ast::HasName as _;
use semilla_syntax::rs::{AstNode, NodeOrToken, ast};

use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval};
use crate::ops::Side;
use crate::renames::NameUse;
use crate::scope::Place;

impl Eval<'_> {
    /// The edits of `inline let NAME`: the one `let NAME = E;` of the scope, and the one use of
    /// NAME after it in its block.
    pub(crate) fn inline_let(&self, id: usize, name: &str, ctx: &[Place]) -> Result<Done, String> {
        let found: Vec<(&Place, ast::LetStmt)> = ctx
            .iter()
            .flat_map(|place| {
                let src = self.old_src(place);
                src.root
                    .descendants()
                    .filter_map(ast::LetStmt::cast)
                    .filter(|stmt| {
                        let (lo, hi) = src.tok_range(&NodeOrToken::Node(stmt.syntax().clone()));
                        place.old.lo <= lo && hi <= place.old.hi
                    })
                    .filter(|stmt| match stmt.pat() {
                        Some(ast::Pat::IdentPat(pat)) => pat.name().is_some_and(|found| found.text() == name),
                        _ => false,
                    })
                    .map(move |stmt| (place, stmt))
                    .collect::<Vec<_>>()
            })
            .collect();
        let [(place, stmt)] = found.as_slice() else {
            return Err(format!("the scope has {} `let {name}`; one is needed", found.len()));
        };
        let src = self.old_src(place);
        let value = stmt.initializer().ok_or_else(|| format!("`let {name}` has no value"))?;
        let block = stmt.syntax().parent().ok_or("the `let` has no block")?;
        let (lo, hi) = src.tok_range(&NodeOrToken::Node(stmt.syntax().clone()));
        // A use is a token of the name after the `let` in its block, also inside a macro call,
        // and not a field or a path segment after `.` or `::`.
        let (_, last) = src.tok_range(&NodeOrToken::Node(block));
        let toks = &src.tokens.toks;
        let uses: Vec<usize> = (hi..last)
            .filter(|at| toks[*at].text == name && !matches!(toks[at - 1].text.as_str(), "." | "::") && src.name_use(*at) != NameUse::Field)
            .collect();
        // A use in code that a different statement removes is no use, when a use stays.
        let live: Vec<usize> = uses
            .iter()
            .copied()
            .filter(|at| !self.in_gone(&place.file, src.tokens.bytes(*at, at + 1)))
            .collect();
        let uses = if live.is_empty() { uses } else { live };
        let [at] = uses.as_slice() else {
            return Err(format!("`{name}` has {} uses after its `let`; one is needed", uses.len()));
        };
        let at = *at;
        let site = crate::pattern::Site { lo, hi, binds: Vec::new() };
        let (whole, _) = Eval::elem_bytes(src, &site, true);
        let (vlo, vhi) = src.tok_range(&NodeOrToken::Node(value.syntax().clone()));
        let (start, end) = src.tokens.bytes(at, at + 1);
        let cut = Eval::cut(place, whole, id);
        let (vstart, vend) = src.tokens.bytes(vlo, vhi);
        let parts = if matches!(src.name_use(at), NameUse::Shorthand { .. }) {
            vec![Part::Old(start, end), Part::Text(": ".to_string()), Part::Old(vstart, vend)]
        } else {
            vec![Part::Old(vstart, vend)]
        };
        let put = Edit {
            file: place.file.clone(),
            start,
            end,
            stmt: id,
            parts,
            order: None,
            origin: None,
            claim: None,
        };
        Ok((
            vec![cut, put],
            vec![self.site_line(place, Side::Old, lo), self.site_line(place, Side::Old, at)],
        ))
    }
}
