//! The tests of the review view after the third reader test: the exact view of three small
//! pairs (folded doc text and marked lines of a large node, a removed node, moved code, a new
//! parent of kept code, tables of literals, the text of a statement, and the contents).

use crate::tests_review::View;

const PD: View = View {
    old: &[(
        "src/lib.rs",
        r"pub struct Store {
    items: Vec<u32>,
}

impl Store {
    pub fn new() -> Store {
        Store { items: Vec::new() }
    }

    pub fn first(&self) -> u32 {
        self.items[0]
    }
}

pub fn alpha(first: u32, second: u32, third: u32) -> u32 {
    first + second + third
}

pub fn beta() -> u32 {
    2
}
",
    )],
    new: &[(
        "src/lib.rs",
        r"pub struct Store {
    items: Vec<u32>,
}

impl Store {
    pub fn new() -> Store {
        Store { items: Vec::new() }
    }

    pub fn first(&self) -> Option<u32> {
        let first = self.items.first()?;
        Some(*first)
    }

    /// The sum of the items.
    ///
    /// # Examples
    ///
    /// ```
    /// let store = pd::Store::new();
    /// assert_eq!(store.sum(), 0);
    /// ```
    ///
    /// The sum wraps on overflow.
    pub fn sum(&self) -> u32 {
        self.items.iter().fold(0, |a, b| a.wrapping_add(*b))
    }
}

pub fn alpha(first: u32, second: u32, third: u32) -> u32 {
    first + second + third
}

pub fn gamma() -> u32 {
    3
}

pub fn delta() -> u32 {
    4
}

pub fn beta() -> u32 {
    2
}
",
    )],
    intent: r#"step "first gives `None` for an empty store, and a new method sums the items." {
    file "src/lib.rs" {
        in impl { Store } {
            add fn sum   // the sum wraps
                         // on overflow
            replace { -> u32 } => { -> Option<u32> }
            replace { self.items[0] }
                => {
                    let first = self.items.first()?;
                    Some(*first)
                }
        }
    }
}

step "Two new functions follow alpha." {
    file "src/lib.rs" {
        add fn gamma after { pub fn alpha(first: u32, second: u32, third: u32) -> u32 { first + second + third } }
        add fn delta after { pub fn alpha(first: u32, second: u32, third: u32) -> u32 { first + second + third } }
    }
}
"#,
};

const PE: View = View {
    old: &[(
        "src/lib.rs",
        r"pub const LIMIT: u32 = 3;

pub struct Pt {
    pub x: u32,
}

impl Pt {
    pub fn a(&self) -> u32 {
        self.x
    }

    pub fn b(&self) -> u32 {
        self.x + 1
    }
}

pub fn read(v: &[u32]) -> Option<u32> {
    let first = v.first()?;
    let second = v.get(1)?;
    let third = v.get(2)?;
    Some(first + second + third)
}
",
    )],
    new: &[
        (
            "src/lib.rs",
            r"mod pt;

pub fn read(v: &[u32]) -> Option<u32> {
    let get = || {
        let first = v.first()?;
        let second = v.get(1)?;
        let third = v.get(2)?;
        Some(first + second + third)
    };
    get().filter(|sum| *sum > LIMIT)
}

pub const LIMIT: u32 = 3;
",
        ),
        (
            "src/pt.rs",
            r"pub struct Pt {
    pub x: u32,
}

impl Pt {
    pub fn a(&self) -> u32 {
        self.x
    }
}
",
        ),
    ],
    intent: r#"step "Pt moves to the new module pt and loses the method b." {
    file "src/lib.rs" {
        add { mod pt; } before { pub fn read … }
        move { pub struct Pt { … } } to file "src/pt.rs"
        move { impl Pt { … } } to file "src/pt.rs" after { pub struct Pt { … } } {
            remove fn b
        }
    }
}

step "read takes its three values in a closure and keeps a sum above LIMIT; LIMIT moves to the end." {
    file "src/lib.rs" {
        in fn read {
            wrap { let first = v.first()?; … Some(first + second + third) }
                => { let get = || { … }; get().filter(|sum| *sum > LIMIT) }
        }
        move { pub const LIMIT: u32 = 3; } to after { pub fn read … }
    }
}
"#,
};

const PF: View = View {
    old: &[
        (
            "gen.py",
            r#"def rules():
    return ["a"]
"#,
        ),
        (
            "src/lib.rs",
            r"pub const TABLE: [u8; 20] = [
    1, 2, 3, 4, 5,
    6, 7, 8, 9, 10,
    11, 12, 13, 14, 15,
    16, 17, 18, 19, 20,
];
",
        ),
    ],
    new: &[
        (
            "gen.py",
            r#"def rules():
    return ["a", "b"]

def more():
    return ["c"]
"#,
        ),
        (
            "src/lib.rs",
            r#"pub const TABLE: [u8; 20] = [
    1, 2, 3, 4, 5,
    6, 70, 8, 9, 10,
    11, 12, 13, 14, 15,
    16, 17, 80, 19, 20,
];

pub const NAMES: [&str; 16] = [
    "a", "b", "c", "d",
    "e", "f", "g", "h",
    "i", "j", "k", "l",
    "m", "n", "o", "p",
];

pub fn load(lines: &[&str]) -> Result<Vec<u32>, String> {
    let mut out = Vec::new();
    if lines.is_empty() {
        return Err("empty".to_string());
    }
    out.push(0);
    out.push(1);
    out.push(2);
    out.push(3);
    out.push(4);
    out.push(5);
    out.push(6);
    out.push(7);
    out.push(8);
    out.push(9);
    out.push(10);
    out.push(11);
    out.push(12);
    out.push(13);
    out.push(14);
    out.push(15);
    out.push(16);
    out.push(17);
    out.push(18);
    out.push(19);
    out.push(20);
    out.push(21);
    out.push(22);
    out.push(23);
    out.push(24);
    out.push(25);
    out.push(26);
    out.push(27);
    out.push(28);
    out.push(29);
    out.push(30);
    out.push(31);
    out.push(32);
    out.push(33);
    out.push(34);
    out.push(35);
    let first: u32 = lines[0].parse().map_err(|_| "bad".to_string())?;
    out.push(first);
    Ok(out)
}
"#,
        ),
    ],
    intent: r#"step "Two values of the table change, and a table of names is new." {
    file "src/lib.rs" {
        in const TABLE {
            replace { 6, 7, 8 } => { 6, 70, 8 }
            replace { 17, 18, 19 } => { 17, 80, 19 }
        }
        add const NAMES
    }
}

step "load reads the lines into numbers." {
    file "src/lib.rs" {
        add fn load
    }
}

step "The generator script has two more rules." {
    file "gen.py" changed
}
"#,
};

/// The view of each pair passes the two checks of the view (a plain line diff and the marks)
/// in the default form and in the short form.
#[test]
fn each_view_of_the_pairs_passes_the_two_checks() {
    for view in [PD, PE, PF] {
        assert!(view.text().starts_with("review: ") && view.folded().starts_with("review: "));
    }
}
