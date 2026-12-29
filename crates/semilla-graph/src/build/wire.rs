//! The form of the data in the JSON files of the page.

use std::collections::{BTreeMap, BTreeSet};

use serde::ser::{Serialize, SerializeSeq, Serializer};

use super::boxes::{CardFlow, RowBox, RowChain, RowLane};
use super::shown::{Shown, SignedRows};
use super::signs::{More, RowSign};
use crate::flow::{BoxKind, Exit};

/// The file `index.json`.
#[derive(serde::Serialize)]
pub(super) struct Index<'a> {
    pub(super) title: &'a str,
    pub(super) moves: Vec<MoveEnds<'a>>,
    pub(super) groups: Vec<Vec<usize>>,
    /// The count of the characters on one line.
    pub(super) cols: usize,
    pub(super) steps: Vec<StepOf<'a>>,
    pub(super) files: Vec<FileOf<'a>>,
    pub(super) nodes: Vec<NodeOf<'a>>,
    pub(super) members: Vec<MemberOf<'a>>,
}

#[derive(serde::Serialize)]
pub(super) struct MoveEnds<'a> {
    #[serde(rename = "f")]
    pub(super) from: MoveEnd<'a>,
    #[serde(rename = "t")]
    pub(super) to: MoveEnd<'a>,
}

/// The member, the file, the first line, the last line, and the rows.
#[derive(serde::Serialize)]
pub(super) struct MoveEnd<'a>(
    pub(super) usize,
    pub(super) &'a str,
    pub(super) u32,
    pub(super) u32,
    pub(super) SignedRows<'a>,
);

/// A step of the intent file.
#[derive(serde::Serialize)]
pub(super) struct StepOf<'a> {
    #[serde(rename = "n")]
    pub(super) number: usize,
    #[serde(rename = "t")]
    pub(super) text: &'a str,
    /// The changed members, in the order of the substeps.
    #[serde(rename = "m")]
    pub(super) members: Vec<usize>,
    #[serde(rename = "p", skip_serializing_if = "Vec::is_empty")]
    pub(super) substeps: Vec<SubstepOf<'a>>,
}

/// A step in a step of the intent file.
#[derive(serde::Serialize)]
pub(super) struct SubstepOf<'a> {
    /// The numbers of the substeps to this one: `[2, 1]` is the first substep in the second one.
    #[serde(rename = "n")]
    pub(super) numbers: Vec<usize>,
    #[serde(rename = "t")]
    pub(super) text: &'a str,
    #[serde(rename = "m")]
    pub(super) members: Vec<usize>,
}

#[derive(serde::Serialize)]
pub(super) struct FileOf<'a> {
    #[serde(rename = "p")]
    pub(super) path: &'a str,
    #[serde(rename = "r")]
    pub(super) region: &'a str,
    #[serde(rename = "n")]
    pub(super) nodes: &'a [usize],
    #[serde(rename = "c")]
    pub(super) changed: usize,
    /// 1 for a file of a library.
    #[serde(rename = "x", skip_serializing_if = "Option::is_none")]
    pub(super) library: Option<u8>,
}

#[derive(serde::Serialize)]
pub(super) struct NodeOf<'a> {
    #[serde(rename = "f")]
    pub(super) file: usize,
    #[serde(rename = "k")]
    pub(super) kind: String,
    #[serde(rename = "n")]
    pub(super) name: &'a str,
    #[serde(rename = "m")]
    pub(super) members: &'a [usize],
    #[serde(rename = "c")]
    pub(super) changed: usize,
    #[serde(rename = "st")]
    pub(super) steps: BTreeSet<usize>,
}

/// A card. The page has it as a list with the fields in this order.
pub(super) struct MemberOf<'a> {
    pub(super) node: usize,
    pub(super) kind: String,
    pub(super) name: &'a str,
    pub(super) file: usize,
    pub(super) line: u32,
    /// The added, the deleted, the moved in, and the moved out lines.
    pub(super) counts: [usize; 4],
    pub(super) steps: BTreeSet<usize>,
    pub(super) calls: &'a [usize],
    pub(super) uses: &'a [usize],
    pub(super) new_calls: &'a [usize],
    /// The rows, the boxes, and the variables. An item with no change has them in the file of
    /// its source file.
    pub(super) shown: Option<Shown<'a>>,
    pub(super) status: semilla_core::view::Status,
    pub(super) implemented_trait: &'a str,
}

/// The file `names.json`.
#[derive(serde::Serialize)]
pub(super) struct NamesFile<'a> {
    pub(super) notes: BTreeMap<String, String>,
    pub(super) heads: BTreeMap<usize, String>,
    pub(super) parts: Vec<PartOf<'a>>,
}

/// The name of a part, its signature, the member with its definition, and the members that use
/// it.
#[derive(serde::Serialize)]
pub(super) struct PartOf<'a>(
    pub(super) &'a str,
    pub(super) String,
    pub(super) Option<usize>,
    pub(super) BTreeSet<usize>,
);

impl Serialize for MemberOf<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let shown = self.shown.as_ref();
        let mut list = serializer.serialize_seq(Some(15))?;
        list.serialize_element(&self.node)?;
        list.serialize_element(&self.kind)?;
        list.serialize_element(self.name)?;
        list.serialize_element(&self.file)?;
        list.serialize_element(&self.line)?;
        list.serialize_element(&self.counts)?;
        list.serialize_element(&self.steps)?;
        list.serialize_element(self.calls)?;
        list.serialize_element(self.uses)?;
        list.serialize_element(self.new_calls)?;
        list.serialize_element(&shown.map(|shown| &shown.rows))?;
        list.serialize_element(&shown.and_then(|shown| shown.flow.as_ref()))?;
        list.serialize_element(&self.status)?;
        list.serialize_element(&shown.map(|shown| &shown.variables))?;
        list.serialize_element(self.implemented_trait)?;
        list.end()
    }
}

impl Serialize for Shown<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (&self.rows, &self.flow, &self.variables).serialize(serializer)
    }
}

impl Serialize for SignedRows<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(|(row, signs)| {
            let indent = row.code.indent;
            RowOf(row.class.number(), indent, row.html(), signs)
        }))
    }
}

/// The class, the indent, the HTML text, and the signs of a row. A row with no sign has three
/// fields.
struct RowOf<'r, 'a>(u8, usize, String, &'r [RowSign<'a>]);

impl Serialize for RowOf<'_, '_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let RowOf(class, indent, html, signs) = self;
        if signs.is_empty() {
            (class, indent, html).serialize(serializer)
        } else {
            (class, indent, html, signs).serialize(serializer)
        }
    }
}

impl Serialize for RowSign<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.more {
            More::Nothing => (self.at, self.size, self.letter).serialize(serializer),
            More::Word(word) => (self.at, self.size, self.letter, word).serialize(serializer),
            More::Pieces(pieces) => {
                let pieces: Vec<[usize; 3]> = pieces.iter().map(|&(row, [first, last])| [row, first, last]).collect();
                (self.at, self.size, self.letter, pieces).serialize(serializer)
            }
        }
    }
}

impl Serialize for CardFlow<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let pieces: Vec<[usize; 3]> = self.pieces.iter().map(|&(row, [first, last])| [row, first, last]).collect();
        (&self.entry, &self.boxes, &self.inner_returns, pieces).serialize(serializer)
    }
}

/// The word of the page for a kind of a box.
struct KindOf(BoxKind);

impl Serialize for KindOf {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self.0 {
            BoxKind::Run => "b",
            BoxKind::If => "if",
            BoxKind::Match => "match",
            BoxKind::Loop => "loop",
            BoxKind::Chain => "chain",
            BoxKind::Closure => "fn",
            BoxKind::Definition => "def",
            BoxKind::Scope => "scope",
        })
    }
}

/// The word of the page for an exit. The number 0 is the way to the next box, and the number 1
/// is the end of a chain that leaves.
struct ExitOf(Exit);

impl Serialize for ExitOf {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Exit::Next => serializer.serialize_u8(0),
            Exit::Leaves => serializer.serialize_u8(1),
            Exit::Return => serializer.serialize_str("return"),
            Exit::Break => serializer.serialize_str("break"),
            Exit::Continue => serializer.serialize_str("continue"),
            Exit::Stop => serializer.serialize_str("stop"),
        }
    }
}

/// A run of statements has no lanes and no chains, so its list is shorter.
impl Serialize for RowBox<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (kind, exit) = (KindOf(self.kind), ExitOf(self.exit));
        match (self.kind, self.chains.is_empty()) {
            (BoxKind::Run, _) => (kind, &self.head, exit).serialize(serializer),
            (_, true) => (kind, &self.head, &self.lanes, exit).serialize(serializer),
            (_, false) => (kind, &self.head, &self.lanes, exit, &self.chains).serialize(serializer),
        }
    }
}

/// The empty lists at the end of a lane are not on the page. The number of a lane has the bit 1 when
/// the lane ends, and the bit 2 when the case runs on into the next case.
impl Serialize for RowLane<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (label, head, boxes, ends) = (self.label, &self.head, &self.boxes, u8::from(self.ends) + 2 * u8::from(self.falls));
        match (self.tail.is_empty(), self.chains.is_empty()) {
            (true, true) => (label, head, boxes, ends).serialize(serializer),
            (false, true) => (label, head, boxes, ends, &self.tail).serialize(serializer),
            (_, false) => (label, head, boxes, ends, &self.tail, &self.chains).serialize(serializer),
        }
    }
}

impl Serialize for RowChain<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (&self.calls, &self.after).serialize(serializer)
    }
}
