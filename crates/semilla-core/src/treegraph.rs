//! [R154-1] The graph changes of a body under the statements of the body. A graph change (a
//! point or an arrow that the graph compare adds, removes, or changes) has places: the span of
//! its MIR statement or terminator on its side, or the outermost macro call when the span is in
//! a macro expansion. The change belongs to the statement whose pair holds a place of the
//! change: the smallest pair of code of a statement of the body that shares a byte with the
//! place. A change at no such pair is a change outside the changed lines: kept code whose
//! compiled form changes because of a change at a different place. Each graph change of a body
//! shows one time in the judgment: under its statement, or under the first statement of the
//! body when it is outside the changed lines.

use crate::report::ChangePlace;
use crate::treejudge::PairPlaces;

/// The graph changes of one body with a compiled difference and the statements of the body.
pub(crate) struct BodyLines<'a> {
    /// The pairs of the intent file that are not kept.
    pub(crate) pairs: &'a [PairPlaces],
    /// The statements of the body, in the order of the numbers.
    pub(crate) statements: &'a [usize],
    /// The lines of the full diff of the body: a result line, then a line for each graph change.
    pub(crate) details: &'a [String],
    /// The places of each line of `details`.
    pub(crate) at: &'a [Vec<ChangePlace>],
}

/// The owner of one line of the diff of a body.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    /// A result line: it shows under the first statement of the body.
    Result,
    /// A graph change at a pair of the statement.
    Statement(usize),
    /// A graph change at no pair of a statement of the body.
    Outside,
}

impl BodyLines<'_> {
    /// The lines under the statement `number`, with no indent: the result lines and the graph
    /// changes that it owns; under the first statement of the body, the changes outside the
    /// changed lines; and a line with the count of the changes under the other statements.
    pub(crate) fn lines(&self, number: usize) -> Vec<String> {
        let owners: Vec<Owner> = (0..self.details.len()).map(|index| self.owner(index)).collect();
        let first = self.statements.first().copied() == Some(number);
        let own = self
            .details
            .iter()
            .zip(&owners)
            .filter(|(_, owner)| **owner == Owner::Statement(number) || first && **owner == Owner::Result)
            .map(|(line, _)| line.clone());
        let outside: Vec<String> = self
            .details
            .iter()
            .zip(&owners)
            .filter(|(_, owner)| first && **owner == Owner::Outside)
            .map(|(line, _)| line.clone())
            .collect();
        let head = (!outside.is_empty()).then(|| format!("{} outside the changed lines:", outside.len()));
        own.chain(head).chain(outside).chain(self.more(number, &owners)).collect()
    }

    /// `3 more under [7], [9]`: the count of the graph changes of the body under the other
    /// statements, and those statements. None when no other statement has a change.
    fn more(&self, number: usize, owners: &[Owner]) -> Option<String> {
        let first = self.statements.first().copied();
        let others: Vec<usize> = owners
            .iter()
            .filter_map(|owner| match owner {
                Owner::Statement(other) => Some(*other),
                Owner::Outside => first,
                Owner::Result => None,
            })
            .filter(|other| *other != number)
            .collect();
        let mut under: Vec<usize> = others.clone();
        under.sort_unstable();
        under.dedup();
        let list: Vec<String> = under.iter().map(|other| format!("[{other}]")).collect();
        (!others.is_empty()).then(|| format!("{} more under {}", others.len(), list.join(", ")))
    }

    /// The owner of the line `index`: a line with no indent is a result line; a graph change goes
    /// to the statement of the smallest pair of code that holds one of its places.
    fn owner(&self, index: usize) -> Owner {
        if !self.details[index].starts_with("  ") {
            return Owner::Result;
        }
        let places = self.at.get(index).map_or(&[][..], Vec::as_slice);
        self.pairs
            .iter()
            .filter(|pair| pair.code)
            .filter_map(|pair| {
                let statement = pair.statements.iter().copied().filter(|number| self.statements.contains(number)).min()?;
                let size = places.iter().filter_map(|place| BodyLines::shared(pair, place)).min()?;
                Some((size, statement))
            })
            .min()
            .map_or(Owner::Outside, |(_, statement)| Owner::Statement(statement))
    }

    /// The byte length of the smallest place of the pair that shares a byte with the place of a
    /// change. A place with no byte (an empty span) is the byte at its start.
    fn shared(pair: &PairPlaces, place: &ChangePlace) -> Option<usize> {
        let end = place.bytes.1.max(place.bytes.0 + 1);
        pair.places
            .iter()
            .zip(&pair.bytes)
            .filter(|(lines, (start, stop))| lines.old == place.old && lines.file == place.file && *start < end && place.bytes.0 < *stop)
            .map(|(_, (start, stop))| stop - start)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::treejudge::Lines;

    /// A pair of code of one statement at a byte range of the new tree.
    fn pair(statement: usize, bytes: (usize, usize)) -> PairPlaces {
        PairPlaces {
            statements: vec![statement],
            places: vec![Lines {
                old: false,
                file: "src/lib.rs".into(),
                first: 1,
                last: 1,
            }],
            bytes: vec![bytes],
            code: true,
            ..PairPlaces::default()
        }
    }

    fn at(start: usize, end: usize) -> Vec<ChangePlace> {
        vec![ChangePlace {
            old: false,
            file: "src/lib.rs".into(),
            bytes: (start, end),
        }]
    }

    #[test]
    fn each_graph_change_shows_under_the_statement_of_its_place() {
        let pairs = [pair(1, (10, 20)), pair(2, (30, 40)), pair(3, (0, 100))];
        let details: Vec<String> = [
            "graph changes: +3 calls",
            "  + call `a`",
            "  + call `b`",
            "  + arrow call `a` → call `c`",
            "  + call `d`",
        ]
        .map(String::from)
        .to_vec();
        let places = vec![Vec::new(), at(12, 14), at(35, 36), at(50, 51), Vec::new()];
        let body = BodyLines {
            pairs: &pairs[..2],
            statements: &[1, 2],
            details: &details,
            at: &places,
        };
        assert_eq!(
            body.lines(1),
            [
                "graph changes: +3 calls",
                "  + call `a`",
                "2 outside the changed lines:",
                "  + arrow call `a` → call `c`",
                "  + call `d`",
                "1 more under [2]"
            ]
        );
        assert_eq!(body.lines(2), ["  + call `b`", "3 more under [1]"]);
        // The smallest pair that holds the place wins over a pair that holds it too.
        let nested = BodyLines {
            pairs: &pairs,
            statements: &[1, 2, 3],
            ..body
        };
        assert_eq!(nested.lines(3), ["  + arrow call `a` → call `c`", "3 more under [1], [2]"]);
        // Negative: a pair of a statement that is not a statement of the body owns no change.
        let other = BodyLines { statements: &[1], ..body };
        assert_eq!(other.lines(1).last().map(String::as_str), Some("  + call `d`"));
    }
}
