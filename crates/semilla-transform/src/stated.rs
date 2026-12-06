//! The pairs that a statement changes, for the judgment and the check answers.
//!
//! Two questions have two answers:
//! - The kind of a change in the view (`Record::own`, see `holders.rs`): a separator goes and
//!   comes with its list element, so a struct that gets a field on its own lines shows a new
//!   block, and the struct has no own change in the view.
//! - The pairs that a statement changes (`Record::stated`): a changed pair is changed by its
//!   statements when its own tokens change (`Record::own`), or when a list of a shape that it
//!   holds gets or loses an element. A list gets or loses an element when the old list and the
//!   new list have different counts, or when an element of one list has no partner in the
//!   other list (a removed or an added element, or an element that a move carries out or in).
//!   The rule reads the pairs of the elements only, never a separator.
//!
//! The lists of a shape: the fields of a struct, a union, an enum variant, and a struct
//! pattern or literal; the variants of an enum; the items of a trait; the parameters and the
//! generic parameters; the leaves of a `use` tree group. The other lists are not in it:
//! - The lists of code: the items of a file or a module, the statements of a block, and the
//!   arms of a match. Their holder only holds the changed pairs of its code.
//! - The items of an impl and of an extern block. The impl and the block have no name of their
//!   own: each item is a definition with its own pair, and the judgment reads a changed holder
//!   as a change of each definition in it.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::rs::{SyntaxKind, SyntaxNode};

use crate::elems::Els;
use crate::pairs::{At, Pairs, Record};

/// The kinds of the list nodes of a shape. A list of associated items is a shape only in a trait.
const SHAPES: &[SyntaxKind] = &[
    SyntaxKind::RECORD_FIELD_LIST,
    SyntaxKind::TUPLE_FIELD_LIST,
    SyntaxKind::VARIANT_LIST,
    SyntaxKind::PARAM_LIST,
    SyntaxKind::GENERIC_PARAM_LIST,
    SyntaxKind::USE_TREE_LIST,
    SyntaxKind::RECORD_PAT_FIELD_LIST,
    SyntaxKind::RECORD_EXPR_FIELD_LIST,
];

/// The elements of the lists of a shape of one side, by file and parent element, by list kind.
struct Lists(BTreeMap<At, BTreeMap<SyntaxKind, Vec<usize>>>);

impl Lists {
    fn of(side: &BTreeMap<String, Els>) -> Lists {
        let mut lists: BTreeMap<At, BTreeMap<SyntaxKind, Vec<usize>>> = BTreeMap::new();
        side.iter()
            .flat_map(|(file, els)| els.list.iter().enumerate().map(move |(i, el)| (file, i, el)))
            .filter_map(|(file, i, el)| {
                let list = el.node.as_ref()?.parent()?;
                let parent = el.parent?;
                Lists::shape(&list).then(|| ((file.clone(), parent), list.kind(), i))
            })
            .for_each(|(at, kind, i)| lists.entry(at).or_default().entry(kind).or_default().push(i));
        Lists(lists)
    }

    /// True for a list node of a shape (see `SHAPES`).
    fn shape(list: &SyntaxNode) -> bool {
        let trait_items = list.kind() == SyntaxKind::ASSOC_ITEM_LIST && list.parent().is_some_and(|owner| owner.kind() == SyntaxKind::TRAIT);
        trait_items || SHAPES.contains(&list.kind())
    }
}

/// The partners of each element: the elements on the other side of the records that hold it.
struct Partners {
    old: BTreeMap<At, BTreeSet<At>>,
    new: BTreeMap<At, BTreeSet<At>>,
}

impl Partners {
    fn of(records: &[Record]) -> Partners {
        let mut partners = Partners {
            old: BTreeMap::new(),
            new: BTreeMap::new(),
        };
        records
            .iter()
            .flat_map(|record| record.old.iter().flat_map(move |o| record.new.iter().map(move |n| (o, n))))
            .for_each(|(o, n)| {
                partners.old.entry(o.clone()).or_default().insert(n.clone());
                partners.new.entry(n.clone()).or_default().insert(o.clone());
            });
        partners
    }

    /// True when element `at` of one side (true for old) has a partner in `list` of file
    /// `other` on the other side.
    fn in_list(&self, old: bool, at: &At, (other, list): (&str, &[usize])) -> bool {
        let side = if old { &self.old } else { &self.new };
        side.get(at)
            .is_some_and(|found| found.iter().any(|(file, j)| file == other && list.contains(j)))
    }
}

impl Pairs {
    /// Sets the answer "the statements of the pair change it" of each record. The rule on lists:
    /// a list of a shape that gets or loses an element is changed by the statement that adds or
    /// removes (or carries) that element, and the pair that holds the list is changed by that
    /// statement. A pair is also changed by its statements when its own tokens change. The lists
    /// of a shape are in `SHAPES` and the items of a trait.
    pub(crate) fn stated(&mut self) {
        let (olds, news) = (Lists::of(&self.old_els), Lists::of(&self.new_els));
        let partners = Partners::of(&self.records);
        let answers: Vec<bool> = self
            .records
            .iter()
            .map(|record| record.own || Pairs::list_change(record, (&olds, &news), &partners))
            .collect();
        self.records.iter_mut().zip(answers).for_each(|(record, stated)| record.stated = stated);
    }

    /// True when a changed pair of one element with one element holds a list of a shape that
    /// gets or loses an element.
    fn list_change(record: &Record, (olds, news): (&Lists, &Lists), partners: &Partners) -> bool {
        // A pair with equal tokens keeps its lists.
        let (([o], [n]), true) = ((record.old.as_slice(), record.new.as_slice()), record.changed) else {
            return false;
        };
        let none = BTreeMap::new();
        let (a, b) = (olds.0.get(o).unwrap_or(&none), news.0.get(n).unwrap_or(&none));
        let kinds: BTreeSet<&SyntaxKind> = a.keys().chain(b.keys()).collect();
        kinds.into_iter().any(|kind| {
            let (old, new) = (a.get(kind).map_or(&[][..], Vec::as_slice), b.get(kind).map_or(&[][..], Vec::as_slice));
            old.len() != new.len()
                || !old.iter().all(|i| partners.in_list(true, &(o.0.clone(), *i), (&n.0, new)))
                || !new.iter().all(|j| partners.in_list(false, &(n.0.clone(), *j), (&o.0, old)))
        })
    }
}
