//! The text of the pairs, and the measure of the mapping.
//!
//! One unit on each line, in the order of the trees, indented by the depth of the new side:
//! `KIND OLD -> NEW by STATEMENTS`, where a side is `FILE:LINES PATH` or `-`. A run of kept
//! siblings is one line `kept xN`: its pairs are the old and the new runs in order.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::pairs::{At, Kind, Pairs, Record};
use crate::trace::Prov;

/// The counts of the mapping.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Measure {
    /// Changed pairs of one element with one element, and of these the pairs whose own
    /// tokens change.
    pub(crate) pairs: (usize, usize),
    /// The sizes `(k, m)` of each group.
    pub(crate) groups: Vec<(usize, usize)>,
    pub(crate) added: usize,
    pub(crate) removed: usize,
    pub(crate) moved: usize,
    pub(crate) copied: usize,
    /// The changed lines by the kind of their innermost unit.
    pub(crate) lines: BTreeMap<&'static str, usize>,
    /// Changed tokens in no unit or in a kept unit: 0 when the cover holds.
    pub(crate) uncovered: usize,
    /// The coarse units, and of these the units whose finer pairs follow with no choice.
    pub(crate) coarse: (usize, usize),
    /// The removed elements with an equal added element under a different parent, below the
    /// limit of tokens of a pair across parents.
    pub(crate) small: usize,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Kept => "kept",
            Kind::Changed => "changed",
            Kind::Moved => "moved",
            Kind::Copied => "copied",
            Kind::Added => "added",
            Kind::Removed => "removed",
            Kind::Group => "group",
        }
    }
}

impl Pairs {
    /// The text of each unit.
    pub(crate) fn text(&self) -> String {
        let mut out = String::new();
        let mut kept: Option<(usize, Record)> = None;
        self.records.iter().for_each(|record| self.line(record, (&mut kept, &mut out)));
        self.flush(&mut kept, &mut out);
        out
    }

    fn line(&self, record: &Record, (kept, out): (&mut Option<(usize, Record)>, &mut String)) {
        let parents = (self.parent_of(record.old.first(), true), self.parent_of(record.new.first(), false));
        if record.kind == Kind::Kept {
            let joins = kept
                .as_ref()
                .is_some_and(|(_, run)| (self.parent_of(run.old.first(), true), self.parent_of(run.new.first(), false)) == parents);
            if joins {
                if let Some((count, run)) = kept.as_mut() {
                    *count += 1;
                    run.old.extend(record.old.clone());
                    run.new.extend(record.new.clone());
                }
                return;
            }
            self.flush(kept, out);
            *kept = Some((1, record.clone()));
            return;
        }
        self.flush(kept, out);
        let _ = writeln!(out, "{}", self.describe(record, 1));
    }

    fn flush(&self, kept: &mut Option<(usize, Record)>, out: &mut String) {
        if let Some((count, run)) = kept.take() {
            let _ = writeln!(out, "{}", self.describe(&run, count));
        }
    }

    /// The parent of the element of a side, as a key.
    fn parent_of(&self, at: Option<&At>, old: bool) -> Option<(String, Option<usize>)> {
        let (file, i) = at?;
        let els = if old { &self.old_els[file] } else { &self.new_els[file] };
        Some((file.clone(), els.list[*i].parent))
    }

    /// One line: the kind, the two sides, the statements.
    pub(crate) fn describe(&self, record: &Record, count: usize) -> String {
        let depth = record.new.first().map_or(0, |(file, n)| {
            std::iter::successors(self.new_els[file].list[*n].parent, |p| self.new_els[file].list[*p].parent).count()
        });
        let mut head = record.kind.word().to_string();
        if count > 1 {
            let _ = write!(head, " x{count}");
        }
        if record.kind == Kind::Group {
            let _ = write!(head, " {} to {}", record.old.len(), record.new.len());
        }
        if matches!(record.kind, Kind::Moved | Kind::Copied) && record.changed {
            head.push_str(" and changed");
        }
        if record.kind == Kind::Changed && !record.own {
            head.push_str(" (in parts)");
        }
        let by: Vec<String> = record.stmts.iter().map(usize::to_string).collect();
        let by = if by.is_empty() { String::new() } else { format!(" by {}", by.join(",")) };
        let small = self.small.iter().any(|(old, new)| record.old.contains(old) || record.new.contains(new));
        format!(
            "{}{head} {} -> {}{by}{}",
            "  ".repeat(depth),
            self.side(&record.old, true),
            self.side(&record.new, false),
            if small { " (small: equal tokens on the other side)" } else { "" }
        )
    }

    /// `FILE:LINES PATH` of a run of elements of one side, or `-`. A run over several files
    /// (the same code at a different place in each) has one part for each file, in order.
    pub(crate) fn side(&self, run: &[At], old: bool) -> String {
        if run.is_empty() {
            return "-".to_string();
        }
        let parts: Vec<String> = run.chunk_by(|a, b| a.0 == b.0).map(|part| self.file_part(part, old)).collect();
        parts.join("; ")
    }

    /// `FILE:LINES PATH` of a run of elements of one file.
    fn file_part(&self, run: &[At], old: bool) -> String {
        let (Some((file, first)), Some((_, last))) = (run.first(), run.last()) else {
            return "-".to_string();
        };
        let (els, src) = if old {
            (&self.old_els[file], &self.map.old[file])
        } else {
            (&self.new_els[file], &self.map.new[file])
        };
        let (a, b) = (&els.list[*first], &els.list[*last]);
        let (lo, hi) = (
            src.tokens.line(src.tokens.toks[a.lo].start),
            src.tokens.line(src.tokens.toks[b.hi - 1].start),
        );
        let lines = if lo == hi { lo.to_string() } else { format!("{lo}-{hi}") };
        let path = if run.len() == 1 {
            els.path(*first)
        } else {
            format!("{} … {}", els.list[*first].label, els.list[*last].label)
        };
        format!("{file}:{lines} {path}")
    }

    /// The counts of the mapping and of the changed lines.
    pub(crate) fn measure(&self) -> Measure {
        let mut measure = Measure::default();
        self.records.iter().for_each(|record| match record.kind {
            Kind::Changed => {
                measure.pairs.0 += 1;
                measure.pairs.1 += usize::from(record.own);
            }
            Kind::Group => measure.groups.push((record.old.len(), record.new.len())),
            Kind::Added => measure.added += 1,
            Kind::Removed => measure.removed += 1,
            Kind::Moved => measure.moved += 1,
            Kind::Copied => measure.copied += 1,
            Kind::Kept => {}
        });
        measure.coarse = (self.coarse.len(), self.coarse.iter().filter(|coarse| coarse.unique).count());
        let (lines, uncovered) = self.changed_lines();
        measure.lines = lines;
        measure.uncovered = uncovered;
        measure.small = self.small.iter().map(|(old, _)| old).collect::<BTreeSet<_>>().len();
        measure
    }

    /// The changed lines of both sides by the kind of their innermost unit, and the count of
    /// changed tokens with no unit that is not kept.
    fn changed_lines(&self) -> (BTreeMap<&'static str, usize>, usize) {
        let units = self.units_by_el();
        let new_toks = self.map.toks.iter().flat_map(|(file, (toks, _))| {
            toks.iter()
                .enumerate()
                .filter(|(_, prov)| matches!(prov, Prov::Made(_)))
                .map(move |(i, _)| (false, file, i))
        });
        let old_toks = self.map.deleters.iter().flat_map(|(file, (toks, _))| {
            toks.iter()
                .enumerate()
                .filter(|(_, stmt)| stmt.is_some())
                .map(move |(i, _)| (true, file, i))
        });
        let tagged: Vec<(bool, &String, usize, Option<Kind>)> = new_toks
            .chain(old_toks)
            .map(|(old, file, i)| (old, file, i, self.unit_kind(&units, (old, file, i))))
            .collect();
        let uncovered = tagged.iter().filter(|(_, _, _, kind)| matches!(kind, None | Some(Kind::Kept))).count();
        let lines: BTreeSet<(bool, &String, usize, &'static str)> = tagged
            .iter()
            .map(|(old, file, i, kind)| {
                let src = if *old { &self.map.old[*file] } else { &self.map.new[*file] };
                let word = match kind {
                    Some(Kind::Changed) => "one to one",
                    Some(kind) => kind.word(),
                    None => "outside",
                };
                (*old, *file, src.tokens.line(src.tokens.toks[*i].start), word)
            })
            .collect();
        let mut seen = BTreeSet::new();
        let counts = lines.iter().filter(|(old, file, line, _)| seen.insert((*old, *file, *line))).fold(
            BTreeMap::new(),
            |mut counts: BTreeMap<&'static str, usize>, (_, _, _, word)| {
                *counts.entry(*word).or_default() += 1;
                counts
            },
        );
        (counts, uncovered)
    }

    /// The kind of the unit of each element, by side, file, and index.
    fn units_by_el(&self) -> BTreeMap<(bool, String, usize), Kind> {
        let sides = self.records.iter().flat_map(|record| {
            let old = record.old.iter().map(move |(file, i)| ((true, file.clone(), *i), record.kind));
            old.chain(record.new.iter().map(move |(file, i)| ((false, file.clone(), *i), record.kind)))
        });
        sides.collect()
    }

    /// The kind of the innermost unit that holds a token.
    fn unit_kind(&self, units: &BTreeMap<(bool, String, usize), Kind>, (old, file, tok): (bool, &String, usize)) -> Option<Kind> {
        let els = if old { &self.old_els[file] } else { &self.new_els[file] };
        std::iter::successors(els.at_tok(tok), |i| els.list[*i].parent).find_map(|i| units.get(&(old, file.clone(), i)).copied())
    }
}

impl Measure {
    pub(crate) fn text(&self) -> String {
        let groups: Vec<String> = self.groups.iter().map(|(k, m)| format!("{k} to {m}")).collect();
        let lines: Vec<String> = self.lines.iter().map(|(word, count)| format!("{word} {count}")).collect();
        format!(
            "measure: changed one to one {} (own tokens {}); groups {}{}; added {}; removed {}; moved {}; copied {}\nchanged lines by unit: {}; tokens outside a unit that is not kept: {}; coarse units {} (unique alignment {})\n",
            self.pairs.0,
            self.pairs.1,
            self.groups.len(),
            if groups.is_empty() {
                String::new()
            } else {
                format!(" ({})", groups.join(", "))
            },
            self.added,
            self.removed,
            self.moved,
            self.copied,
            if lines.is_empty() { "none".to_string() } else { lines.join(", ") },
            self.uncovered,
            self.coarse.0,
            self.coarse.1
        ) + &if self.small > 0 {
            format!(
                "{} small elements are removed and added with equal tokens; say `move` where the code moved\n",
                self.small
            )
        } else {
            String::new()
        }
    }
}
