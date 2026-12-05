//! The sites of a pattern in the input of a macro call. Semilla does not know the grammar of a
//! macro: it reads each element of a macro input as Rust code when the element parses as the
//! body of a block. So a site there can be a node of a different grammar (the alternative
//! `A | B` of `matches!`, the quoted tokens of `quote!`), and the answer of the statement names
//! those sites apart.

use crate::eval::Eval;
use crate::ops::{Found, Side};
use crate::scope::Place;

impl Eval<'_> {
    /// Adds a note to statement `id` that names its sites in the input of a macro call, when it
    /// has such a site.
    pub(crate) fn note_macro_sites(&mut self, id: usize, ctx: &[Place], found: &[Found]) {
        let inside: Vec<Found> = found
            .iter()
            .filter(|f| self.old_src(&ctx[f.place]).in_macro_input(f.site.lo))
            .cloned()
            .collect();
        if inside.is_empty() {
            return;
        }
        let note = format!(
            "{} sites in the input of a macro call: {}; Semilla reads a macro input as Rust code, so when the file differs there, the macro can read its input in a different way: leave such a site out with `except in` the statement or the item that holds it (`except in let x`, `except in stmt {{ HEAD }}`)",
            inside.len(),
            self.show_lines(ctx, &inside, Side::Old)
        );
        self.hints.entry(id).or_default().push(note);
    }
}
