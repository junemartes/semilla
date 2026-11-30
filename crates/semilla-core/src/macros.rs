//! [R118-1] The reader of the macro record of the driver (design 117 and 118).
//!
//! The driver writes two files for each unit: the index `<unit>.macros.json` (the files, the
//! expansions, the definitions, and the regions with a digest) and the code
//! `<unit>.macros.nodes` (one JSON line for each region inside no other region: its mark, its
//! marked text, and one row for each node). The index is small, and [`MacroRecord::read`] reads
//! it in full. The code file is large: [`MacroRecord::codes`] reads only the lines of the
//! regions that a caller names. The reader gives the data of the compiler. It decides nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// A place of the record: the index of the file, the start, and the end (bytes in the file).
pub type Place = (usize, usize, usize);

/// One macro expansion of the index.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Expansion {
    /// `bang`, `attr`, `derive`, `pass`, or `desugar`.
    pub k: String,
    /// The name of the macro, as the compiler gives it.
    pub n: String,
    /// The index of the definition of the macro.
    #[serde(default)]
    pub d: Option<usize>,
    /// The call site.
    #[serde(default)]
    pub c: Option<Place>,
    /// The index of the expansion that has the call, or `None` for a call in the source.
    #[serde(default)]
    pub p: Option<usize>,
}

/// One macro definition of the index.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Definition {
    /// `rules`, `proc`, or `builtin`.
    pub k: String,
    /// The def path.
    pub p: String,
    /// The crate name.
    pub c: String,
    /// The place of the definition.
    #[serde(default)]
    pub s: Option<Place>,
    /// The identity: `text D`, `tokens D`, or `crate H`.
    pub i: String,
}

/// One region of the index: the code of one expansion that starts at one node.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Region {
    /// The expansion of the region.
    pub x: usize,
    /// The kind of the first node: `e`, `p`, `b`, `i`, `s`, or `n`.
    pub k: String,
    /// The mark of the first node.
    pub m: usize,
    /// The mark of the first node of the region that has this region inside it.
    #[serde(default)]
    pub o: Option<usize>,
    /// The digest of the tokens of the region with no mark.
    pub h: String,
}

/// The index file of a unit.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Index {
    /// The version of the format.
    pub v: u32,
    #[serde(default)]
    pub f: Vec<String>,
    #[serde(default)]
    pub x: Vec<Expansion>,
    #[serde(default)]
    pub d: Vec<Definition>,
    #[serde(default)]
    pub r: Vec<Region>,
    /// [R119-9] The definitions that the names of the expanded code name.
    #[serde(default)]
    pub n: Vec<Named>,
    /// [R119-12] The name and the hash of each crate that the unit loads.
    #[serde(default)]
    pub c: Vec<(String, String)>,
}

/// [R119-9] One definition that a name of the expanded code names: its def path (with the
/// crate name first), its name, and its place.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Named {
    pub p: String,
    #[serde(default)]
    pub n: String,
    #[serde(default)]
    pub s: Option<Place>,
}

/// One row of a node: the kind, the expansion of the region, the expansion of the syntax
/// context, the relation of the span (`a`, `d`, `c`, or `x`), the place, and for a name the
/// target that the resolver gives (R119-9: an index in [`Index::n`], `-1` for a local, `-2` for
/// a name whose meaning only the type check gives).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Row(
    pub String,
    pub usize,
    pub Option<usize>,
    pub String,
    pub Option<Place>,
    #[serde(default)] pub Option<i64>,
);

impl Row {
    /// The kind of the node.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.0
    }

    /// The expansion of the syntax context of the span, or `None` for a span of the source.
    #[must_use]
    pub fn context(&self) -> Option<usize> {
        self.2
    }

    /// The relation of the span to the expansion of its context.
    #[must_use]
    pub fn relation(&self) -> &str {
        &self.3
    }

    /// The place of the span.
    #[must_use]
    pub fn place(&self) -> Option<Place> {
        self.4
    }

    /// [R119-9] The target of a name that the resolver gives.
    #[must_use]
    pub fn target(&self) -> Option<i64> {
        self.5
    }
}

/// One line of the code file: the marked text of a region inside no other region, and the row
/// of each mark from `m`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Code {
    pub m: usize,
    pub t: String,
    pub n: Vec<Row>,
}

impl Code {
    /// The row of the mark `mark`, if the text has it.
    #[must_use]
    pub fn row(&self, mark: usize) -> Option<&Row> {
        mark.checked_sub(self.m).and_then(|index| self.n.get(index))
    }
}

/// The macro record of one unit: the index, and the path of the code file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacroRecord {
    pub index: Index,
    code: PathBuf,
}

impl MacroRecord {
    /// Reads the index file `<unit>.macros.json`. The code file is the file with the same stem
    /// and the extension `nodes`. `None`: no index, or an index that is not of this form.
    #[must_use]
    pub fn read(index: &Path) -> Option<MacroRecord> {
        let text = std::fs::read_to_string(index).ok()?;
        Self::parse(&text, index.with_extension("nodes"))
    }

    /// The record of an index text, with the path of its code file.
    #[must_use]
    pub fn parse(text: &str, code: PathBuf) -> Option<MacroRecord> {
        let index: Index = serde_json::from_str(text).ok()?;
        Some(MacroRecord { index, code })
    }

    /// The code lines of the regions with the marks `marks`, by mark. The read parses only the
    /// lines that start with one of these marks; a mark of a region inside a region has no line.
    #[must_use]
    pub fn codes(&self, marks: &BTreeSet<usize>) -> BTreeMap<usize, Code> {
        let Ok(text) = std::fs::read_to_string(&self.code) else {
            return BTreeMap::new();
        };
        text.lines()
            .filter(|line| Self::line_mark(line).is_some_and(|mark| marks.contains(&mark)))
            .filter_map(|line| serde_json::from_str::<Code>(line).ok())
            .map(|code| (code.m, code))
            .collect()
    }

    /// The mark of a code line: the line starts with `{"m":N,`.
    fn line_mark(line: &str) -> Option<usize> {
        let rest = line.strip_prefix("{\"m\":")?;
        rest[..rest.find(',')?].parse().ok()
    }

    /// The expansion `index`.
    #[must_use]
    pub fn expansion(&self, index: usize) -> Option<&Expansion> {
        self.index.x.get(index)
    }

    /// The chain of an expansion, from the outside (a call in the source) to the inside.
    #[must_use]
    pub fn chain(&self, index: usize) -> Vec<usize> {
        let mut chain: Vec<usize> = std::iter::successors(Some(index), |at| self.expansion(*at).and_then(|expansion| expansion.p))
            .take_while(|at| *at < self.index.x.len())
            .take(self.index.x.len())
            .collect();
        chain.reverse();
        chain
    }

    /// The file of a place.
    #[must_use]
    pub fn file(&self, place: Place) -> Option<&str> {
        self.index.f.get(place.0).map(String::as_str)
    }

    /// The regions inside no other region.
    pub fn outermost(&self) -> impl Iterator<Item = &Region> {
        self.index.r.iter().filter(|region| region.o.is_none())
    }
}

#[cfg(test)]
#[path = "macros_tests.rs"]
mod tests;
