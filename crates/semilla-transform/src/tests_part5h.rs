//! The tests of part 5h: the image of an anchor in the result is the node that the old
//! anchor became, and the cover of the claims of a statement with a place.

use crate::coarse::Checker;
use crate::files::Files;
use crate::tests::Case;

/// The kind of a statement that puts a node at a place.
#[derive(Clone, Copy, Debug)]
enum Kind {
    AddNode,
    AddItem,
    /// An `add` of the attribute `#[inline]` before the anchor: in the result it is a part of
    /// the anchor item.
    AddAttr,
    Move,
}

/// The list that holds the anchor: items of a file (anchor `fn a`, node `fn x`), or the
/// statements of a body (anchor `let a = g(1, 2);`, node `x();`).
#[derive(Clone, Copy, Debug)]
enum Family {
    Item,
    Stmt,
}

/// What a different statement does to the anchor.
#[derive(Clone, Copy, Debug)]
enum State {
    Kept,
    Add,
    Replace,
    Rename,
    Rewrite,
    MovedHere,
    MovedAway,
    Removed,
}

/// The side of the anchor that the statement names: `None` is a statement with no anchor,
/// which takes its place from the old partner of its neighbor, the anchor.
#[derive(Clone, Copy, Debug)]
enum Side {
    Before,
    After,
    None,
}

/// A file of a cell: its path and its text.
type Named = (&'static str, String);

/// One cell of the cover table.
#[derive(Clone, Copy, Debug)]
struct Cell {
    family: Family,
    kind: Kind,
    state: State,
    side: Side,
}

/// The texts of one family: the element before the anchor, the old anchor, the element after
/// it, the node, the pattern of the anchor, and the pattern of the node.
struct Texts {
    p: &'static str,
    a: &'static str,
    q: &'static str,
    x: &'static str,
    anchor: &'static str,
    node: &'static str,
}

const ITEMS: Texts = Texts {
    p: "fn p() {}\n\n",
    a: "fn a(g: u8) -> u8 {\n    g + 1\n}\n\n",
    q: "fn q() {}\n",
    x: "fn x() {}\n\n",
    anchor: "{ fn a(g: u8) -> u8 { … } }",
    node: "{ fn x() {} }",
};

const STMTS: Texts = Texts {
    p: "    p();\n",
    a: "    let a = g(1, 2);\n",
    q: "    q();\n",
    x: "    x();\n",
    anchor: "{ let a = g(1, 2); }",
    node: "{ x(); }",
};

impl Cell {
    fn texts(self) -> &'static Texts {
        match self.family {
            Family::Item => &ITEMS,
            Family::Stmt => &STMTS,
        }
    }

    /// The text of the anchor in the new tree, and the statement that changes it in place.
    fn anchor(self) -> (&'static str, &'static str) {
        match (self.family, self.state) {
            (_, State::Kept | State::MovedHere | State::MovedAway | State::Removed) => (self.texts().a, ""),
            (Family::Item, State::Add) => ("fn a(g: u8, h: u8) -> u8 {\n    g + 1\n}\n\n", "in fn a { add { h: u8 } }"),
            (Family::Item, State::Replace) => ("fn a(g: u8) -> u8 {\n    g + 2\n}\n\n", "replace { g + 1 } => { g + 2 }"),
            (Family::Item, State::Rename) => ("fn b(g: u8) -> u8 {\n    g + 1\n}\n\n", "rename a => b"),
            (Family::Item, State::Rewrite) => ("fn a(g: u8) -> u8 {\n    g * 2\n}\n\n", "rewrite { g + 1 } => { g * 2 }"),
            (Family::Stmt, State::Add) => ("    let a = g(1, 2, 3);\n", "add { 3 }"),
            (Family::Stmt, State::Replace) => ("    let a = g(1, 5);\n", "replace { 2 } => { 5 }"),
            (Family::Stmt, State::Rename) => ("    let a = h(1, 2);\n", "rename g => h"),
            (Family::Stmt, State::Rewrite) => ("    let a = g(1, 7);\n", "rewrite { g($x, 2) } => { g($x, 7) }"),
        }
    }

    /// The node in the text of the new tree.
    fn x(self) -> &'static str {
        match self.kind {
            Kind::AddAttr => "#[inline]\n",
            _ => self.texts().x,
        }
    }

    /// The anchor with the node on its side, in the order of the new tree.
    fn pair(self, anchor: &str) -> String {
        match self.side {
            Side::Before => format!("{}{anchor}", self.x()),
            Side::After | Side::None => format!("{anchor}{}", self.x()),
        }
    }

    /// The text of a file of the family around its list.
    fn file(self, list: &str) -> String {
        match self.family {
            Family::Item => list.to_string(),
            Family::Stmt => format!("fn f() {{\n{list}}}\n"),
        }
    }

    /// The old files, the new files, and the intent text.
    fn trees(self) -> (Vec<Named>, Vec<Named>, String) {
        let t = self.texts();
        let (anchor, change) = self.anchor();
        let x_old = if matches!(self.kind, Kind::Move) { t.x } else { "" };
        let mut old = vec![("src/lib.rs", self.file(&format!("{}{}{}{x_old}", t.p, t.a, t.q)))];
        let lib = match self.state {
            State::MovedHere => format!("{}{}{}", t.p, t.q, self.pair(anchor)),
            State::MovedAway => format!("{}{}", t.p, t.q),
            State::Removed => format!("{}{}{}", t.p, self.x(), t.q),
            _ => format!("{}{}{}", t.p, self.pair(anchor), t.q),
        };
        let mut new = vec![("src/lib.rs", self.file(&lib))];
        let moved = match self.state {
            State::MovedHere => format!("move {} to after {{ {} }}", t.anchor, t.q.trim()),
            State::MovedAway => {
                old.push(("src/b.rs", "fn z() {}\n".to_string()));
                new.push(("src/b.rs", format!("fn z() {{}}\n\n{}", self.pair(anchor))));
                format!("move {} to file \"src/b.rs\" at end", t.anchor)
            }
            State::Removed => format!("remove {}", t.anchor),
            _ => change.to_string(),
        };
        let side = match self.side {
            Side::Before => format!(" before {}", t.anchor),
            Side::After => format!(" after {}", t.anchor),
            Side::None => String::new(),
        };
        let placed = match self.kind {
            Kind::AddNode => format!("add {}{side}", t.node),
            Kind::AddItem => format!("add fn x{side}"),
            Kind::AddAttr => format!("add {{ #[inline] }}{side}"),
            Kind::Move => format!("move {} to{side}", t.node),
        };
        (old, new, format!("{placed}\n{moved}\n"))
    }

    /// True for a cell that the table holds. A move needs an anchor; an attribute goes only
    /// before an item and needs its anchor; an item and an attribute are no statements; a
    /// statement does not move to a different file; a removed anchor has no item for an
    /// attribute.
    fn real(self) -> bool {
        let kind = match self.kind {
            Kind::Move => !matches!(self.side, Side::None),
            Kind::AddAttr => matches!(self.side, Side::Before) && !matches!(self.state, State::Removed),
            Kind::AddNode => true,
            Kind::AddItem => matches!(self.family, Family::Item),
        };
        let family = matches!(self.family, Family::Item) || !matches!(self.kind, Kind::AddAttr) && !matches!(self.state, State::MovedAway);
        kind && family
    }

    fn files(list: &[(&str, String)]) -> Files {
        let mut files = Files::default();
        files
            .texts
            .extend(list.iter().map(|(path, text)| ((*path).to_string(), text.clone().into())));
        files
    }

    /// The words that the check of the cell must print when the expected result is FALSE, or
    /// `None` when the check must accept the cell. A statement with no anchor next to a
    /// neighbor that a move brings from a different file has no old partner of that
    /// neighbor: the writer gives the place with `after { OLD }`.
    fn expected(self) -> Option<&'static str> {
        matches!((self.state, self.side), (State::MovedAway, Side::None))
            .then_some("add: FALSE: the node of new line 7 is at a wrong place: the result has it between `fn z` and `fn a`")
    }

    /// The check text of the cell and true when the check accepts it.
    fn check(self) -> (String, bool) {
        let (old, new, text) = self.trees();
        let (old, new) = (Cell::files(&old), Cell::files(&new));
        crate::tests_order::Orders {
            old: &old,
            new: &new,
            text: &text,
        }
        .same();
        let checked = Checker {
            old: &old,
            new: &new,
            text: &text,
        }
        .run();
        (format!("{text}{}", checked.text), checked.accepted)
    }
}

/// Each statement kind with a place, each thing that a different statement does to the
/// anchor, and each side, for an anchor that is an item and for one that is a statement.
#[test]
fn each_claim_follows_the_image_of_its_anchor() {
    let kinds = [Kind::AddNode, Kind::AddItem, Kind::AddAttr, Kind::Move];
    let states = [
        State::Kept,
        State::Add,
        State::Replace,
        State::Rename,
        State::Rewrite,
        State::MovedHere,
        State::MovedAway,
        State::Removed,
    ];
    let sides = [Side::Before, Side::After, Side::None];
    let cells: Vec<Cell> = [Family::Item, Family::Stmt]
        .iter()
        .flat_map(|family| kinds.iter().map(move |kind| (*family, *kind)))
        .flat_map(|(family, kind)| states.iter().map(move |state| (family, kind, *state)))
        .flat_map(|(family, kind, state)| {
            sides.iter().map(move |side| Cell {
                family,
                kind,
                state,
                side: *side,
            })
        })
        .filter(|cell| cell.real())
        .collect();
    let failed: Vec<String> = cells
        .iter()
        .map(|cell| (cell, cell.check()))
        .filter(|(cell, (text, accepted))| match cell.expected() {
            None => !accepted,
            Some(words) => *accepted || !text.contains(words),
        })
        .map(|(cell, (text, _))| format!("{cell:?}\n{text}"))
        .collect();
    assert!(
        failed.is_empty(),
        "{} of {} cells fail:\n{}",
        failed.len(),
        cells.len(),
        failed.join("\n")
    );
}

/// The regression of part 5g: an anchor that a different statement changes in its place (a
/// leaf added into a `use` item, a parameter added into a function) is still the anchor.
/// The attribute before a function is a part of the function in the result.
#[test]
fn an_anchor_that_a_different_statement_changes_in_place_is_still_the_anchor() {
    let old = "use depot::{Gauge};\n\npub fn level(g: &Gauge) -> usize {\n    g.size()\n}\n";
    Case {
        old,
        new: "mod setup;\n\nuse depot::{Gauge, Level};\n\npub fn level(g: &Gauge) -> usize {\n    g.size()\n}\n",
        intent: "add { mod setup; } before { use depot::{Gauge}; }\nadd { Level }",
    }
    .equal();
    Case {
        old,
        new: "use depot::{Gauge};\n\n#[inline]\npub fn level(g: &Gauge, n: usize) -> usize {\n    g.size()\n}\n",
        intent: "add { #[inline] } before { pub fn level(g: &Gauge) -> usize { g.size() } }\nin fn level { add { n: usize } }",
    }
    .equal();
    // Control: the anchor moves, and the new tree has the node at the old place of the
    // anchor. The node goes with its anchor, so the result differs and the add is false.
    Case {
        old: "fn f() {\n    a();\n    b();\n    c();\n}\n",
        new: "fn f() {\n    a();\n    x();\n    c();\n    b();\n}\n",
        intent: "move { b(); } to after { c(); }\nadd { x(); } before { b(); }",
    }
    .not_equal("add: FALSE");
}

/// A node that a statement moves out of its own anchor carries text of the anchor; that text
/// is no image of the anchor. Here the anchor block goes away whole.
#[test]
fn a_node_that_leaves_its_anchor_is_no_image_of_the_anchor() {
    Case {
        old: "fn f() {\n    let x = 1;\n    {\n        let a = x + 1;\n        g(a);\n    }\n}\n",
        new: "fn f() {\n    let x = 1;\n    g(a);\n}\n",
        intent: "move { g(a); } to before { { let a = x + 1; g(a); } }\nremove { { let a = x + 1; g(a); } }",
    }
    .equal();
}

/// A move takes the comment at the end of the line of its node. A statement that writes the
/// comment again makes a second one, and the file line names the two statements.
#[test]
fn a_comment_that_a_move_carries_and_a_statement_writes_names_both_statements() {
    let (old, new) = ("fn f() {\n    a();\n    b(); // note\n}\n", "fn f() {\n    b(); // note\n    a();\n}\n");
    Case {
        old,
        new,
        intent: "move { b(); } to before { a(); }\nadd comment \"// note\" after { b(); }",
    }
    .not_equal("(result line 5: statement 2 writes it; result line 2: statement 1 moves it with its node); a comment at the end of the line");
    Case {
        old,
        new,
        intent: "move { b(); } to before { a(); }",
    }
    .equal();
}
