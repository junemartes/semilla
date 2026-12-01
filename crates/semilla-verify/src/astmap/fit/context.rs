//! [R129-1] The unsafe context of a closure (design 129): an `unsafe` block that is the whole
//! body of a closure is the unsafe context of its site, not a token of the code. The fit of a
//! side tries the closure as it is first, then the statements of the block; a site that fits
//! only by the second reading names the rule.

use semilla_core::Anchor;
use semilla_syntax::rs::{self, AstNode, SyntaxNode, ast};
use semilla_syntax::tt::compare_text;

use super::node::{Code, Named, Pattern};
use super::{Binds, Key, Pair, Versions};

/// [R129-1] The start of the key of the mark in the bindings of a side that fits only by the
/// unsafe context of its closure; the side ends the key. No name of a hole or a local starts
/// with `!`.
const CONTEXT: &str = "!unsafe-";
/// [R129-1] The rule of the unsafe context of a closure.
const RULE_CONTEXT: &str = "R129-1";

impl Pattern {
    /// [R129-1] The pattern with the reading of its unsafe context, when `body` is an `unsafe`
    /// block that is the whole body of the closure.
    pub(super) fn in_context(mut self, body: &SyntaxNode) -> Pattern {
        self.context = Self::unsafe_body(body).map(|list| Box::new(Self::of_parts(rs::statements(&list), self.holes().clone())));
        self
    }

    /// [R129-1] The pattern of the unsafe context of the closure, if its whole body is an
    /// `unsafe` block.
    pub(in crate::astmap) fn context(&self) -> Option<&Pattern> {
        self.context.as_deref()
    }

    /// [R129-1] The statements of an `unsafe` block with no label that is the whole body: the
    /// body itself, or the only statement of a plain block body (`{ unsafe { … } }`).
    fn unsafe_body(body: &SyntaxNode) -> Option<ast::StmtList> {
        let block = ast::BlockExpr::cast(body.clone()).filter(|block| block.label().is_none())?;
        match block.modifier() {
            Some(ast::BlockModifier::Unsafe(_)) => block.stmt_list(),
            None => match rs::statements(&block.stmt_list()?).as_slice() {
                [only] => Self::unsafe_body(
                    &ast::ExprStmt::cast(only.clone())
                        .and_then(|stmt| stmt.expr())
                        .map_or_else(|| only.clone(), |expr| expr.syntax().clone()),
                ),
                _ => None,
            },
            Some(_) => None,
        }
    }
}

impl Pair {
    /// [R129-1] The note of a site whose closure fits only by its unsafe context, or no text.
    pub(super) fn context_note(binds: &Binds) -> String {
        let words = match [0, 1].map(|side| binds.contains_key(&format!("{CONTEXT}{side}"))) {
            [true, true] => "the two closures",
            [true, false] => "the old closure",
            [false, true] => "the new closure",
            [false, false] => return String::new(),
        };
        format!("; the `unsafe` body of {words} is the unsafe context of the site ({RULE_CONTEXT})")
    }

    /// [R129-1] The fits of the closure of a side at the node of `anchor` and at each node that
    /// holds it (`Pair::pattern_fits`). With no fit of the closure as it is, the pattern of its
    /// unsafe context fits, and its bindings carry the mark of the side.
    pub(super) fn side_fits(&self, versions: &Versions<'_>, side: usize, anchor: &Anchor, binds: &Binds, lenient: bool) -> Vec<(Key, Binds)> {
        if !self.in_scope(side, &anchor.item) {
            return Vec::new();
        }
        let own = &self.patterns[side];
        let fits = self.pattern_fits(versions, own, side, anchor, binds, lenient);
        match own.context() {
            Some(context) if fits.is_empty() => self
                .pattern_fits(versions, context, side, anchor, binds, lenient)
                .into_iter()
                .map(|(key, mut found)| {
                    found.insert(format!("{CONTEXT}{side}"), String::new());
                    (key, found)
                })
                .collect(),
            _ => fits,
        }
    }
}

impl Code<'_> {
    /// [R129-2] The definition path of a path node by the records of the compiler: a path of a
    /// closure with the facade of this version by the front end record (`item` is `None`), a
    /// path of the code of `item` by the name record. `None`: no record names a definition.
    pub(super) fn definition_of(&self, item: Option<&str>, path: &SyntaxNode) -> Option<String> {
        let named = match item {
            None => {
                let text = compare_text(path).replace(' ', "");
                self.written(&crate::astmap::no_args(text.strip_prefix(crate::astmap::facade(self.side))?))
            }
            Some(item) => {
                let name = ast::Path::cast(path.clone())?.segment()?.name_ref()?;
                self.resolved(item, name.syntax().text_range())
            }
        };
        match named {
            Named::Def(definition) => Some(definition.path),
            Named::Local | Named::Waits(_) | Named::Unknown => None,
        }
    }
}
