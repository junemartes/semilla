//! [R110.3-4] The cause of a pair of code with no site (design 110, 116): the nearest place
//! where a closure fits, the hole that binds two nodes, a path of another definition, a name
//! that waits for the record of the compiler, or a changed node inside a macro call.

use semilla_syntax::Edit;

use super::node::{OTHER_DEFINITION, WAITING};
use super::{Binds, Found, Pair, RULE_SYNTAX, Versions, place};

/// [R116-1] The rule of a hole that binds one node of the parser.
const RULE_NODE: &str = "R116-1";
/// [R116-3] The rule of a path that fits by its definition.
const RULE_PATH: &str = "R116-3";
/// [R116-5] The rule of a node inside a macro call.
const RULE_MACRO: &str = "R116-5";

impl Pair {
    /// The first fit of the closure of a side at a changed node, with the place of the node, its
    /// edit, and its bindings.
    fn first_fit<'e>(&self, versions: &Versions<'_>, side: usize, edits: &[(usize, &'e Edit)], lenient: bool) -> Option<(String, &'e Edit, Binds)> {
        edits.iter().find_map(|(_, edit)| {
            let anchor = [&edit.before, &edit.after][side].as_ref()?;
            let (_, binds) = self.side_fits(versions, side, anchor, &Binds::new(), lenient).into_iter().next()?;
            Some((place(versions.trees[side], side, anchor), *edit, binds))
        })
    }

    /// [R110.3-4] The cause of a pair with no site: the first changed node where the closure of
    /// one side fits and the code of the other side does not fit the other closure. [R116-1] A
    /// hole that binds two nodes names them. [R116-3] [R112.2-1] A diagnosis fit names a path
    /// of another definition, or a name that waits for the record of the compiler. [R116-5] A
    /// changed node inside a macro call has no fit.
    pub(super) fn miss(&self, versions: &Versions<'_>, edits: &[(usize, &Edit)]) -> String {
        let diagnosis = [0, 1].map(|side| self.first_fit(versions, side, edits, true));
        let note = |key: &str| diagnosis.iter().flatten().find_map(|(at, _, binds)| Some((at, binds.get(key)?)));
        if let Some((at, cause)) = note(WAITING) {
            return format!("not placed: no site by the syntax ({RULE_SYNTAX}): the closure fits {at} by the syntax; {cause}");
        }
        if let Some((at, cause)) = note(OTHER_DEFINITION) {
            return format!(
                "false: no site by the syntax ({RULE_SYNTAX}): the closure fits {at} only with another definition: {cause} ({RULE_PATH})"
            );
        }
        let near = match (self.first_fit(versions, 0, edits, false), self.first_fit(versions, 1, edits, false)) {
            (Some((at, edit, binds)), _) => format!(
                "the old closure fits {at}, and the new code at this place does not fit the new closure{}",
                self.other_binding(versions, 0, edit, &binds)
            ),
            (None, Some((at, edit, binds))) => format!(
                "the new closure fits {at}, and the old code at this place does not fit the old closure{}",
                self.other_binding(versions, 1, edit, &binds)
            ),
            (None, None) => return self.no_fit(versions, edits),
        };
        format!("false: no site by the syntax ({RULE_SYNTAX}): {near}")
    }

    /// [R116-1] The hole that binds one node in the old code and another node in the new code
    /// of an edit, as a part of a cause; or no text. `side` is the side of the fit with the
    /// bindings `own`: the closure of the other side fits the node of the edit, a node that holds
    /// it, or a node inside it, with no binding given.
    fn other_binding(&self, versions: &Versions<'_>, side: usize, edit: &Edit, own: &Binds) -> String {
        let other = 1 - side;
        let Some(anchor) = [&edit.before, &edit.after][other].as_ref() else {
            return String::new();
        };
        let around = self
            .side_fits(versions, other, anchor, &Binds::new(), false)
            .into_iter()
            .map(|(_, binds)| binds);
        let inside = semilla_syntax::resolve_node(versions.trees[other], anchor)
            .filter(|_| self.in_scope(other, &anchor.item))
            .and_then(|node| {
                let matcher = versions.matcher(&self.patterns[other], other, &anchor.item, false);
                versions
                    .code(other)
                    .at(&anchor.item, node)
                    .nodes()
                    .iter()
                    .find_map(|root| matcher.first_inside(root))
            });
        let words = |at: usize| if at == 0 { "old" } else { "new" };
        around
            .chain(inside)
            .find_map(|binds| {
                let (hole, value) = binds.iter().find(|(hole, value)| own.get(*hole).is_some_and(|known| known != *value))?;
                let mut values = [own[hole].clone(), value.clone()];
                if side == 1 {
                    values.swap(0, 1);
                }
                Some(format!(
                    ": the hole `{hole}` binds `{}` in the {} code and `{}` in the {} code ({RULE_NODE})",
                    values[0],
                    words(0),
                    values[1],
                    words(1)
                ))
            })
            .unwrap_or_default()
    }

    /// [R116-5] The cause of a pair that fits no changed node: a changed node inside a macro
    /// call is not placed (the fit reads no token tree), else the statement is false.
    fn no_fit(&self, versions: &Versions<'_>, edits: &[(usize, &Edit)]) -> String {
        let in_macro = edits.iter().find_map(|(_, edit)| {
            (0..2).find_map(|side| {
                let anchor = [&edit.before, &edit.after][side]
                    .as_ref()
                    .filter(|anchor| self.in_scope(side, &anchor.item))?;
                let node = semilla_syntax::resolve_node(versions.trees[side], anchor)?;
                match versions.code(side).at(&anchor.item, node) {
                    Found::Macro(name) => Some((name, place(versions.trees[side], side, anchor))),
                    Found::Nodes(_) => None,
                }
            })
        });
        match in_macro {
            Some((name, at)) => format!(
                "not placed: no site by the syntax ({RULE_SYNTAX}): the changed code at {at} is inside a macro call `{name}!`: Semilla checks it on the expanded code (not built yet) ({RULE_MACRO})"
            ),
            None => format!("false: no site by the syntax ({RULE_SYNTAX}): the old closure fits no changed node of the scope"),
        }
    }
}
