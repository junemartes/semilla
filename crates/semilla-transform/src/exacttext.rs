//! The text of the exact measure: one line for each statement, then the summary lines.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::exact::{Exact, ExactStmt, HiddenKind};

/// The count of the lines that a statement line names.
const SHOWN_LINES: usize = 4;

impl ExactStmt {
    /// True when the statement has no hidden token by the variant (L: true), no pasted token,
    /// and no site outside the diff in a file that it changes.
    #[must_use]
    pub fn exact(&self, variant_l: bool) -> bool {
        let hidden = (variant_l || !self.whole) && !(self.hidden_new.is_empty() && self.hidden_removed.is_empty());
        !hidden && self.pasted == 0 && self.outside.0 == 0
    }

    /// The hidden new tokens and hidden removed tokens by the variant (L: true).
    #[must_use]
    pub fn hidden(&self, variant_l: bool) -> (usize, usize) {
        if self.whole && !variant_l {
            return (0, 0);
        }
        (self.hidden_new.len(), self.hidden_removed.len())
    }

    fn lines(lines: &[(String, usize)]) -> String {
        let mut unique: Vec<String> = lines.iter().map(|(file, line)| format!("{file}:{line}")).collect();
        unique.dedup();
        let more = unique.len().saturating_sub(SHOWN_LINES);
        unique.truncate(SHOWN_LINES);
        let tail = if more > 0 { format!(" and {more} more") } else { String::new() };
        if unique.is_empty() {
            String::new()
        } else {
            format!(" ({}{tail})", unique.join(", "))
        }
    }

    fn line(&self) -> String {
        let says = |yes: bool| if yes { "yes" } else { "no" };
        format!(
            "statement {} (intent line {}) {}: sites {}; hidden new {}{}; hidden removed {}{}; pasted {}; outside the diff {} in its files, {} in other files; exact N: {}; exact L: {}; kind {}{}{}",
            self.id,
            self.line,
            self.kind,
            self.sites,
            self.hidden_new.len(),
            ExactStmt::lines(&self.hidden_new),
            self.hidden_removed.len(),
            ExactStmt::lines(&self.hidden_removed),
            self.pasted,
            self.outside.0,
            self.outside.1,
            says(self.exact(false)),
            says(self.exact(true)),
            self.hidden_kind.name(),
            if self.inner { "; inner statements" } else { "" },
            self.class_text()
        )
    }
}

impl Exact {
    /// The text: a line for each statement, then the summary lines that start with `exact`.
    #[must_use]
    pub fn text(&self) -> String {
        let lines = self.stmts.iter().map(|stmt| stmt.line() + &self.hole_text(stmt.id) + "\n");
        lines.collect::<String>() + &self.summary()
    }

    /// The summary lines.
    #[must_use]
    pub fn summary(&self) -> String {
        let count = |test: &counted::Test| self.stmts.iter().filter(|stmt| test.holds(stmt)).count();
        let sum = |variant_l: bool| {
            self.stmts.iter().fold((0, 0), |(new, removed), stmt| {
                let (n, r) = stmt.hidden(variant_l);
                (new + n, removed + r)
            })
        };
        let (n, l) = (sum(false), sum(true));
        let pasted: usize = self.stmts.iter().map(|stmt| stmt.pasted).sum();
        let mut text = format!(
            "exact: statements {}; exact N {}; exact L {}; hidden new N {} ({} statements); hidden removed N {} ({} statements); hidden new L {}; hidden removed L {}; pasted {} ({} statements); outside the diff {} in its files ({} statements), {} in other files ({} statements)\n",
            self.stmts.len(),
            count(&counted::Test::Exact(false)),
            count(&counted::Test::Exact(true)),
            n.0,
            count(&counted::Test::HiddenNew),
            n.1,
            count(&counted::Test::HiddenRemoved),
            l.0,
            l.1,
            pasted,
            count(&counted::Test::Pasted),
            self.stmts.iter().map(|stmt| stmt.outside.0).sum::<usize>(),
            count(&counted::Test::OutsideMine),
            self.stmts.iter().map(|stmt| stmt.outside.1).sum::<usize>(),
            count(&counted::Test::OutsideOther),
        );
        let _ = writeln!(
            text,
            "exact lines: changed old {} new {}; with a hidden token: N {}, L {}",
            self.changed.0, self.changed.1, self.hidden_lines.0, self.hidden_lines.1
        );
        text + &self.kinds() + &self.classes() + &self.holes_text()
    }

    /// The text of the rule of the mixed holes on the line of a statement: the count of its
    /// mixed holes, of their changed elements, and the elements that they keep; and the kept
    /// elements in the middle of its sites.
    fn hole_text(&self, id: usize) -> String {
        let mixed = self.holes.iter().find(|mixed| mixed.stmt == id).map_or_else(String::new, |mixed| {
            let words: Vec<String> = mixed.holes.iter().map(|hole| hole.kept.join(" ")).collect();
            format!(
                "; hole rule: refused; mixed holes {}; changed {}; kept elements {}: {}",
                mixed.holes.len(),
                mixed.changed(),
                mixed.kept_words(),
                words.join(" | ")
            )
        });
        let middle = self
            .middle
            .iter()
            .find(|(stmt, _)| *stmt == id)
            .map_or_else(String::new, |(_, elements)| {
                let all: Vec<String> = elements.iter().map(|(kind, line)| format!("{kind} line {line}")).collect();
                format!("; kept elements in the middle: {}", all.join(", "))
            });
        mixed + &middle
    }

    /// The summary lines of the rule of the mixed holes: the refused statements, their holes,
    /// the holes that keep at most 3 elements, the whole parts, the commands; the compare with the
    /// class `mixed` of the measure; and the `map:` line.
    fn holes_text(&self) -> String {
        let refused: BTreeMap<usize, &crate::holes::Mixed> = self.holes.iter().map(|mixed| (mixed.stmt, mixed)).collect();
        let holes: Vec<&crate::holes::MixedHole> = self.holes.iter().flat_map(|mixed| &mixed.holes).collect();
        let small = holes.iter().filter(|hole| hole.kept.len() <= 3).count();
        let small_stmts = self.holes.iter().filter(|mixed| mixed.kept_words() <= 3).count();
        let by_kind =
            self.stmts
                .iter()
                .filter(|stmt| refused.contains_key(&stmt.id))
                .fold(BTreeMap::new(), |mut map: BTreeMap<&str, usize>, stmt| {
                    *map.entry(stmt.kind.as_str()).or_default() += 1;
                    map
                });
        let kinds: Vec<String> = by_kind.iter().map(|(kind, n)| format!("{kind} {n}")).collect();
        let mixed = |stmt: &&ExactStmt| stmt.class == crate::exactclass::ExactClass::Mixed;
        let both = self.stmts.iter().filter(mixed).filter(|stmt| refused.contains_key(&stmt.id)).count();
        let class = self.stmts.iter().filter(mixed).count();
        format!(
            "exact holes: refused {}; mixed holes {}; holes with at most 3 kept elements {small} (statements {small_stmts}); whole parts {}; kept elements in the middle {} (statements {}); by command {}; class mixed {class}; mixed and refused {both}; mixed not refused {}; refused not mixed {}\nexact {}\n",
            refused.len(),
            holes.len(),
            self.map.whole_parts,
            self.map.elements,
            self.middle.len(),
            if kinds.is_empty() { "none".to_string() } else { kinds.join(", ") },
            class - both,
            refused.len() - both,
            self.map.line()
        )
    }

    /// The statements with a hidden token (variant N) by the kind of what is hidden, with the
    /// count of their hidden tokens and of those with an exact form, then the count of the
    /// statements by their kind.
    fn kinds(&self) -> String {
        let open = self.stmts.iter().filter(|stmt| stmt.hidden(false) != (0, 0));
        let by_kind = open.fold(BTreeMap::new(), |mut map: BTreeMap<String, (usize, usize, usize)>, stmt| {
            let kind = if stmt.hidden_new.is_empty() {
                "d-removed".to_string()
            } else {
                stmt.hidden_kind.name().to_string()
            };
            let entry = map.entry(kind).or_default();
            *entry = (
                entry.0 + 1,
                entry.1 + stmt.hidden_new.len() + stmt.hidden_removed.len(),
                entry.2 + usize::from(stmt.form.is_some()),
            );
            map
        });
        let kinds: Vec<String> = by_kind
            .iter()
            .map(|(kind, (n, tokens, forms))| format!("{kind} {n} ({tokens} tokens, {forms} forms)"))
            .collect();
        let whole = self
            .stmts
            .iter()
            .filter(|stmt| stmt.hidden_kind == HiddenKind::WholeItem && stmt.hidden(true) != (0, 0))
            .count();
        let stmts = self.stmts.iter().fold(BTreeMap::new(), |mut map: BTreeMap<&str, usize>, stmt| {
            *map.entry(stmt.kind.as_str()).or_default() += 1;
            map
        });
        let stmts: Vec<String> = stmts.iter().map(|(kind, n)| format!("{kind} {n}")).collect();
        format!(
            "exact hidden kinds N: {}; whole items hidden in L: {whole}\nexact statement kinds: {}\n",
            if kinds.is_empty() { "none".to_string() } else { kinds.join("; ") },
            stmts.join("; ")
        )
    }
}

/// The tests that the summary counts.
mod counted {
    use crate::exact::ExactStmt;

    pub(super) enum Test {
        Exact(bool),
        HiddenNew,
        HiddenRemoved,
        Pasted,
        OutsideMine,
        OutsideOther,
    }

    impl Test {
        pub(super) fn holds(&self, stmt: &ExactStmt) -> bool {
            match self {
                Test::Exact(variant_l) => stmt.exact(*variant_l),
                Test::HiddenNew => stmt.hidden(false).0 > 0,
                Test::HiddenRemoved => stmt.hidden(false).1 > 0,
                Test::Pasted => stmt.pasted > 0,
                Test::OutsideMine => stmt.outside.0 > 0,
                Test::OutsideOther => stmt.outside.1 > 0,
            }
        }
    }
}
