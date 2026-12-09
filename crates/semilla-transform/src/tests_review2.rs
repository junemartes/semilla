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

const PD_VIEW: &str = r#"review: 1 files; 5 statements (add 3, replace 2); lines: new 19, removed 0, changed -2 +3, moved 0, copied 0
flags: none

contents:
step "first gives `None` for an empty store, and a new method sums the items."
  [1] add fn sum  (new 13)
  [2] replace { -> u32 } => { -> Option<u32> }  (changed -1 +1)
  [3] replace { self.items[0] } => { let first = self.items.first()?; Some(*first) }  (changed -1 +2)
step "Two new functions follow alpha."
  [4] add fn gamma after { pub fn alpha(first: u32, second: u32, third: u32) -> u32 {  …  (new 3)
  [5] add fn delta after the same anchor as [4]  (new 3)

step "first gives `None` for an empty store, and a new method sums the items."
  file "src/lib.rs"
    in impl {  Store  }
      [1] add fn sum // the sum wraps
          // on overflow
          + src/lib.rs:15-27 impl Store > fn sum
          +   15  /// The sum of the items.
                 … 9 more doc lines
          +   25  pub fn sum(&self) -> u32 {
          +   26      self.items.iter().fold(0, |a, b| a.wrapping_add(*b))
          +   27  }
      [2] replace { -> u32 } => { -> Option<u32> }
          src/lib.rs:10-12 -> 10-13 impl Store > fn first
          -   10  pub fn first(&self) -> u32 {
          +   10  pub fn first(&self) -> Option<u32> {
              11      let first = self.items.first()?;
              12      Some(*first)
      [3] replace { self.items[0] }
          => {
          let first = self.items.first()?;
          Some(*first)
          }
          src/lib.rs:11 -> 11-12 impl Store > fn first
          -   11  self.items[0]
          +   11  let first = self.items.first()?;
          +   12  Some(*first)

step "Two new functions follow alpha."
  file "src/lib.rs"
    [4] add fn gamma after { pub fn alpha(first: u32, second: u32, third: u32) -> u32 { first + second +
        third } }
        + src/lib.rs:34-36 fn gamma
        +   34  pub fn gamma() -> u32 {
        +   35      3
        +   36  }
    [5] add fn delta after the same anchor as [4]
        + src/lib.rs:38-40 fn delta
        +   38  pub fn delta() -> u32 {
        +   39      4
        +   40  }
"#;

/// A doc text above the limit shows its first paragraph and the body; a long NEW side, a comment that goes on, and a long anchor show one time.
#[test]
fn folded_docs_and_the_statement_text_show_each_part_once() {
    assert_eq!(PD.folded(), PD_VIEW);
}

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

const PE_VIEW: &str = r#"review: 2 files; 6 statements (add 1, move 3, remove 1, wrap 1); lines: new 4, removed 3, changed -0 +0, moved 17, copied 0
flags: none

contents:
step "Pt moves to the new module pt and loses the method b."
  [1] add { mod pt; } before { pub fn read … }  (new 1)
  [2] move { pub struct Pt { … } } to file "src/pt.rs"  (moved 3)
  [3] move { impl Pt { … } } to file "src/pt.rs" after { pub struct Pt { … } }  (moved 9)
    [4] remove fn b  (removed 3)
step "read takes its three values in a closure and keeps a sum above LIMIT; LIMIT moves to the end."
  [5] wrap { let first = v.first()?; … Some(first + second + third) } => { let get = | …  (new 3, moved 4)
  [6] move { pub const LIMIT: u32 = 3; } to after { pub fn read … }  (moved 1)

step "Pt moves to the new module pt and loses the method b."
  file "src/lib.rs"
    [1] add { mod pt; } before { pub fn read … }
        + src/lib.rs:1 mod pt
        +    1  mod pt;
    [2] move { pub struct Pt { … } } to file "src/pt.rs"
        moved src/lib.rs:3-5 struct Pt -> src/pt.rs:1-3 struct Pt
             1  pub struct Pt {
             2      pub x: u32,
             3  }
    [3] move { impl Pt { … } } to file "src/pt.rs" after { pub struct Pt { … } } {
        moved src/lib.rs:7-15 impl Pt -> src/pt.rs:5-9 impl Pt
             7          self.x
             8      }
             9  }
        [4] remove fn b
            - src/lib.rs:12-14 impl Pt > fn b
            -   12  pub fn b(&self) -> u32 {
            -   13      self.x + 1
            -   14  }

step "read takes its three values in a closure and keeps a sum above LIMIT; LIMIT moves to the end."
  file "src/lib.rs"
    in fn read
      [5] wrap { let first = v.first()?; … Some(first + second + third) }
          => { let get = || { … }; get().filter(|sum| *sum > LIMIT) }
          + src/lib.rs:4-9 fn read
          +    4  let get = || {
                 … 4 lines, moved from src/lib.rs:18-21; now inside a new closure at src/lib.rs:4 …
               5      let first = v.first()?;
               6      let second = v.get(1)?;
               7      let third = v.get(2)?;
          +    9  };
          +   10  get().filter(|sum| *sum > LIMIT)
    [6] move { pub const LIMIT: u32 = 3; } to after { pub fn read … }
        moved src/lib.rs:1 const LIMIT -> src/lib.rs:13 const LIMIT
            13  pub const LIMIT: u32 = 3;
"#;

/// A removed method shows its code; a small move shows its code; kept code in a new closure shows its `?` lines.
#[test]
fn a_remove_a_small_move_and_a_new_closure_show_their_code() {
    assert_eq!(PE.text(), PE_VIEW);
}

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

const PF_VIEW: &str = r#"review: 2 files; 5 statements (add 2, file changed 1, replace 2); lines: new 51, removed 0, changed -3 +7, moved 0, copied 0
flags: none

contents:
step "Two values of the table change, and a table of names is new."
  [1] replace { 6, 7, 8 } => { 6, 70, 8 }  (changed -1 +1)
  [2] replace { 17, 18, 19 } => { 17, 80, 19 }  (changed -1 +1)
  [3] add const NAMES  (new 6)
step "load reads the lines into numbers."
  [4] add fn load  (new 45)
step "The generator script has two more rules."
  [5] "gen.py" changed  (changed -1 +5)

step "Two values of the table change, and a table of names is new."
  file "src/lib.rs"
    in const TABLE
      [1] replace { 6, 7, 8 } => { 6, 70, 8 }
          src/lib.rs:1-6 -> 1-6 const TABLE
               1  pub const TABLE: [u8; 20] = [
                 … table, lines 2-5 -> 2-5: 20 -> 20 elements, 2 differ: `7` -> `70` (element 7), `18` -> `80` (element 18)
      [2] replace { 17, 18, 19 } => { 17, 80, 19 }
          src/lib.rs:1-6 -> 1-6 const TABLE
                 … table, lines 2-5 -> 2-5: 20 -> 20 elements, 2 differ: `7` -> `70` (element 7), `18` -> `80` (element 18)
               6  ];
    [3] add const NAMES
        + src/lib.rs:8-13 const NAMES
        +    8  pub const NAMES: [&str; 16] = [
               … table of 16 literals, lines 9-12: `"a"`, `"b"`, `"c"`, …
        +   13  ];

step "load reads the lines into numbers."
  file "src/lib.rs"
    [4] add fn load
        + src/lib.rs:15-59 fn load
        +   15  pub fn load(lines: &[&str]) -> Result<Vec<u32>, String> {
        +   16      let mut out = Vec::new();
        +   17      if lines.is_empty() {
        +   18          return Err("empty".to_string());
        +   19      }
        +   20      out.push(0);
        +   21      out.push(1);
        +   22      out.push(2);
        +   23      out.push(3);
        +   24      out.push(4);
               … 31 more lines
        +   56      let first: u32 = lines[0].parse().map_err(|_| "bad".to_string())?;
               … 3 more lines

step "The generator script has two more rules."
  [5] "gen.py" changed
      gen.py
           1  def rules():
      -    2      return ["a"]
      +    2      return ["a", "b"]
      +    3  
      +    4  
      +    5  def more():
      +    6      return ["c"]
"#;

/// A table of literals is one line; a large new function shows its head and its marked lines; a script shows each hunk.
#[test]
fn tables_and_a_large_function_show_one_line_each() {
    assert_eq!(PF.folded(), PF_VIEW);
}

/// Moving a gate onto a call changes its owner even inside the same function.
#[test]
fn cfg_moves_from_function_to_call() {
    let review = View {
        old: &[("a.rs", "#[cfg(feature = \"probe\")]\npub fn force() {\n    detect();\n}\n")],
        new: &[("a.rs", "pub fn force() {\n    #[cfg(feature = \"probe\")]\n    detect();\n}\n")],
        intent: r#"in fn force { move { #[cfg(feature = "probe")] } to before { detect(); } }"#,
    }
    .text();
    assert!(
        review.contains("a `cfg` condition moves: #[cfg(feature = \"probe\")] from a.rs:2 fn force to a.rs:3 statement"),
        "{review}"
    );
}

/// An attribute that travels with its function guards the same code in the new file.
#[test]
fn cfg_stays_on_relocated_function() {
    let review = View {
        old: &[("a.rs", "#[cfg(test)]\nfn probe() {}\nfn other() {}\n"), ("b.rs", "fn start() {}\n")],
        new: &[("a.rs", "fn other() {}\n"), ("b.rs", "fn start() {}\n#[cfg(test)]\nfn probe() {}\n")],
        intent: r#"file "a.rs" { move { fn probe … } to file "b.rs" }"#,
    }
    .text();
    assert!(review.contains("flags: none"), "{review}");
}
