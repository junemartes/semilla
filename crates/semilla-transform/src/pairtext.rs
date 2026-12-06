//! The text of the pairs, and the measure of the mapping.
//!
//! One unit on each line, in the order of the trees, indented by the depth of the new side:
//! `KIND OLD -> NEW by STATEMENTS`, where a side is `FILE:LINES PATH` or `-`. A run of kept
//! siblings is one line `kept xN`: its pairs are the old and the new runs in order.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::pairlist::{Pair, Place};
use crate::pairs::{At, Kind, Pairs};
use crate::trace::Prov;

/// The counts of the mapping.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Measure {
    /// Changed pairs of one element with one element, and of these the pairs that their
    /// statements change (`Record::stated`: own tokens, or a list of a shape that gets or
    /// loses an element).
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
    /// The removed elements with an equal added element under two statements that are no
    /// definition (a note).
    pub(crate) small: usize,
    /// Each such pair with its two places and the text of the new element.
    pub(crate) notes: Vec<String>,
    /// The units that move only with their file (`file "A" => "B"`, `folder`).
    pub(crate) with_file: usize,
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
    /// The text of each unit, with the numbers of its statements.
    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        PairText::of(&self.list(&crate::pairlist::Frame { entries: &[], text: "" }))
    }

    /// `FILE:LINES PATH` of a run of elements of one side, or `-`.
    pub(crate) fn side(&self, run: &[At], old: bool) -> String {
        PairText::side(&run.iter().map(|at| self.place(at, old)).collect::<Vec<_>>())
    }

    /// The counts of the mapping and of the changed lines.
    pub(crate) fn measure(&self) -> Measure {
        self.measure_without(&[])
    }

    /// The measure with no note "possibly moved" for the pairs of elements that a warning of
    /// the similarity covers (see [`crate::Warning::moved`]).
    pub(crate) fn measure_without(&self, warnings: &[crate::Warning]) -> Measure {
        let covered: BTreeSet<&(At, At)> = warnings.iter().flat_map(|warning| &warning.small).collect();
        let small: Vec<&(At, At)> = self.small.iter().filter(|pair| !covered.contains(pair)).collect();
        let mut measure = Measure::default();
        self.records.iter().for_each(|record| match record.kind {
            Kind::Changed => {
                measure.pairs.0 += 1;
                measure.pairs.1 += usize::from(record.stated);
            }
            Kind::Group => measure.groups.push((record.old.len(), record.new.len())),
            Kind::Added => measure.added += 1,
            Kind::Removed => measure.removed += 1,
            Kind::Moved if record.with_file.is_some() => measure.with_file += 1,
            Kind::Moved => measure.moved += 1,
            Kind::Copied => measure.copied += 1,
            Kind::Kept => {}
        });
        measure.coarse = (self.coarse.len(), self.coarse.iter().filter(|coarse| coarse.unique).count());
        let (lines, uncovered) = self.changed_lines();
        measure.lines = lines;
        measure.uncovered = uncovered;
        measure.small = small.iter().map(|(old, _)| old).collect::<BTreeSet<_>>().len();
        measure.notes = small.iter().map(|pair| self.note(pair)).collect();
        measure
    }

    /// The two places of a pair of a note, and the text of the new element.
    pub(crate) fn note(&self, (old, new): &(At, At)) -> String {
        let place = |(file, i): &At, old: bool| {
            let (els, src) = if old {
                (&self.old_els[file], &self.map.old[file])
            } else {
                (&self.new_els[file], &self.map.new[file])
            };
            let el = &els.list[*i];
            format!("{file}:{}", src.tokens.line(src.tokens.toks[el.lo].start))
        };
        let el = &self.new_els[&new.0].list[new.1];
        let text = self.map.new[&new.0].tokens.short(el.lo, el.hi, 10);
        format!("old {} = new {}: `{text}`", place(old, true), place(new, false))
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
        std::iter::successors(self.holder(old, file, tok), |i| els.list[*i].parent).find_map(|i| units.get(&(old, file.clone(), i)).copied())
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
        ) + &if self.with_file > 0 {
            format!("{} units move only with their file\n", self.with_file)
        } else {
            String::new()
        } + &if self.small > 0 {
            let list = self.notes.iter().fold(String::new(), |mut list, note| {
                let _ = writeln!(list, "  possibly moved: {note}");
                list
            });
            format!(
                "{} elements are removed and added with equal tokens under two statements (a note: code that possibly moved, no definition); say `move` where the code moved, or a statement inside an old element that stays and changes\n{list}",
                self.small
            )
        } else {
            String::new()
        }
    }
}

/// The text of a list of pairs.
pub(crate) struct PairText;

impl PairText {
    /// One line for each pair; a run of kept pairs under the same two parents is one line, and
    /// so is a run of pairs that move only with their file by the same statements.
    pub(crate) fn of(pairs: &[Pair]) -> String {
        let mut out = String::new();
        let mut kept: Option<(usize, Pair)> = None;
        for pair in pairs {
            PairText::line(pair, (&mut kept, &mut out));
        }
        PairText::flush(&mut kept, &mut out);
        out
    }

    fn line(pair: &Pair, (kept, out): (&mut Option<(usize, Pair)>, &mut String)) {
        if pair.kind == Kind::Kept || pair.with_file.is_some() {
            let joins = kept.as_ref().is_some_and(|(_, run)| {
                PairText::parents(run) == PairText::parents(pair) && run.with_file == pair.with_file && run.statements == pair.statements
            });
            if let (true, Some((count, run))) = (joins, kept.as_mut()) {
                *count += 1;
                run.old.extend(pair.old.clone());
                run.new.extend(pair.new.clone());
                return;
            }
            PairText::flush(kept, out);
            *kept = Some((1, pair.clone()));
            return;
        }
        PairText::flush(kept, out);
        let _ = writeln!(out, "{}", PairText::describe(pair, 1));
    }

    fn flush(kept: &mut Option<(usize, Pair)>, out: &mut String) {
        if let Some((count, run)) = kept.take() {
            let _ = writeln!(out, "{}", PairText::describe(&run, count));
        }
    }

    /// The parents of the first element of each side, as a key.
    fn parents(pair: &Pair) -> [Option<(&str, Option<usize>)>; 2] {
        [&pair.old, &pair.new].map(|side| side.first().map(|place| (place.file.as_str(), place.parent)))
    }

    /// One line: the kind, the two sides, the statements.
    fn describe(pair: &Pair, count: usize) -> String {
        let mut head = pair.kind.word().to_string();
        if pair.with_file.is_some() {
            head.push_str(" with its file");
        }
        if count > 1 {
            let _ = write!(head, " x{count}");
        }
        if pair.kind == Kind::Group {
            let _ = write!(head, " {} to {}", pair.old.len(), pair.new.len());
        }
        if matches!(pair.kind, Kind::Moved | Kind::Copied) && pair.changed {
            head.push_str(" and changed");
        }
        if pair.kind == Kind::Changed && !pair.own {
            head.push_str(" (in parts)");
        }
        let by: Vec<String> = pair.statements.iter().map(|statement| statement.number.to_string()).collect();
        let by = if by.is_empty() { String::new() } else { format!(" by {}", by.join(",")) };
        format!(
            "{}{head} {} -> {}{by}{}",
            "  ".repeat(pair.depth),
            PairText::side(&pair.old),
            PairText::side(&pair.new),
            if pair.small { " (small: equal tokens on the other side)" } else { "" }
        )
    }

    /// `FILE:LINES PATH` of a run of elements of one side, or `-`. A run over several files
    /// (the same code at a different place in each) has one part for each file, in order.
    fn side(run: &[Place]) -> String {
        if run.is_empty() {
            return "-".to_string();
        }
        let parts: Vec<String> = run.chunk_by(|a, b| a.file == b.file).map(PairText::file_part).collect();
        parts.join("; ")
    }

    /// `FILE:LINES PATH` of a run of elements of one file.
    fn file_part(run: &[Place]) -> String {
        let (Some(first), Some(last)) = (run.first(), run.last()) else {
            return "-".to_string();
        };
        let (lo, hi) = (first.lines.0, last.lines.1);
        let lines = if lo == hi { lo.to_string() } else { format!("{lo}-{hi}") };
        let path = if run.len() == 1 {
            first.path.clone()
        } else {
            format!("{} … {}", first.label, last.label)
        };
        format!("{}:{lines} {path}", first.file)
    }
}
