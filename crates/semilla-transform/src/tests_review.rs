//! The tests of the review view: the exact view of three small pairs, one for each rule of
//! the view (the frame of the intent file, the own edits of a statement, moved and new code,
//! a file that is not Rust, and the flags).

use crate::coarse::Checker;
use crate::files::Files;
use crate::review::Review;

/// An old tree, a new tree, and an intent file.
pub(crate) struct View {
    pub(crate) old: &'static [(&'static str, &'static str)],
    pub(crate) new: &'static [(&'static str, &'static str)],
    pub(crate) intent: &'static str,
}

impl View {
    fn files(list: &[(&str, &str)]) -> Files {
        let mut files = Files::default();
        files
            .texts
            .extend(list.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string().into())));
        files
    }

    /// The review view of an accepted file.
    pub(crate) fn text(&self) -> String {
        self.text_with(crate::viewfold::ViewFold::default())
    }

    /// The review view of an accepted file in its short form (`review --folded`).
    pub(crate) fn folded(&self) -> String {
        self.text_with(crate::viewfold::ViewFold::Large)
    }

    /// The review view of an accepted file with the folds of `fold`.
    fn text_with(&self, fold: crate::viewfold::ViewFold) -> String {
        let (old, new) = crate::Mapping {
            old: &View::files(self.old),
            new: &View::files(self.new),
            text: self.intent,
        }
        .read();
        let checked = Checker {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .run();
        assert!(checked.accepted, "{}", checked.text);
        crate::tests_named::Named { checked: &checked }.images_one_to_one();
        crate::tests_named::Viewed {
            old: &old,
            new: &new,
            text: self.intent,
            checked: &checked,
        }
        .each_changed_line_prints();
        let pairs = checked.pairs.as_ref().unwrap_or_else(|| panic!("{}", checked.text));
        Review {
            pairs,
            entries: &checked.entries,
            text: self.intent,
            old: &old,
            new: &new,
            warnings: &[],
        }
        .text_with(fold)
    }
}

const PA: View = View {
    old: &[
        (
            "Cargo.toml",
            r#"[package]
name = "pa"
version = "0.1.0"

[features]
default = ["std"]
std = []
"#,
        ),
        (
            "src/lib.rs",
            r"pub fn total(xs: &[u32]) -> u32 {
    let mut sum = 0;
    for x in xs {
        sum += x;
    }
    sum
}
",
        ),
    ],
    new: &[
        (
            "Cargo.toml",
            r#"[package]
name = "pa"
version = "0.1.0"

[features]
default = ["use_std"]
use_std = []
"#,
        ),
        (
            "src/lib.rs",
            r"pub fn total(xs: &[u32]) -> u32 {
    let mut sum = 0;
    if !xs.is_empty() {
        for x in xs {
            sum += x;
        }
    }
    sum
}

/// The mean of the values, or `None` for an empty slice.
pub fn mean(xs: &[u32]) -> Option<u32> {
    let n = u32::try_from(xs.len()).ok()?;
    if n == 0 {
        return None;
    }
    Some(total(xs) / n)
}
",
        ),
    ],
    intent: r#"step "The total skips the loop for an empty slice, and a new public function `mean` divides the total by the count of values." {
    file "src/lib.rs" {
        in fn total {
            // the loop stays as it is; only the guard is new
            wrap { for x in xs { sum += x; } } => { if !xs.is_empty() { … } }
        }
        add fn mean   // None for an empty slice
    }
}

step "The feature `std` gets the name `use_std`: a user that names `std` must change." {
    file "Cargo.toml" changed
}
"#,
};

const PA_VIEW: &str = r#"review: 2 files; 3 statements (add 1, file changed 1, wrap 1); lines: new 10, removed 0, changed -2 +2, moved 3, copied 0
flags: none

contents:
step "The total skips the loop for an empty slice, and a new public function `mean` divides the total by the count of values."
  [1] wrap { for x in xs { sum += x; } } => { if !xs.is_empty() { … } }  (new 2, moved 3)
  [2] add fn mean  (new 8)
step "The feature `std` gets the name `use_std`: a user that names `std` must change."
  [3] "Cargo.toml" changed  (changed -2 +2)

step "The total skips the loop for an empty slice, and a new public function `mean` divides the total by the count of values."
  file "src/lib.rs"
    in fn total
      [1] // the loop stays as it is; only the guard is new
          wrap { for x in xs { sum += x; } } => { if !xs.is_empty() { … } }
          + src/lib.rs:3-7 fn total
          +    3  if !xs.is_empty() {
                 … 3 lines, moved from src/lib.rs:3-5 …
          +    7  }
    [2] add fn mean // None for an empty slice
        + src/lib.rs:11-18 fn mean
        +   11  /// The mean of the values, or `None` for an empty slice.
        +   12  pub fn mean(xs: &[u32]) -> Option<u32> {
        +   13      let n = u32::try_from(xs.len()).ok()?;
        +   14      if n == 0 {
        +   15          return None;
        +   16      }
        +   17      Some(total(xs) / n)
        +   18  }

step "The feature `std` gets the name `use_std`: a user that names `std` must change."
  [3] "Cargo.toml" changed
      Cargo.toml
           4  
           5  [features]
      -    6  default = ["std"]
      -    7  std = []
      +    6  default = ["use_std"]
      +    7  use_std = []
"#;

/// The view of a pair: the new code around the kept loop, the body of the new function, and the hunks of the manifest.
#[test]
fn a_wrap_a_new_function_and_a_manifest_show_their_code() {
    assert_eq!(PA.text(), PA_VIEW);
}

const PB: View = View {
    old: &[(
        "src/lib.rs",
        r#"pub fn parse(s: &str) -> Result<u32, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err("empty".to_string());
    }
    let v = t.parse::<u32>().map_err(|e| e.to_string())?;
    let w = v + 1;
    Ok(w)
}

pub fn helper(v: u32) -> u32 {
    let a = v * 2;
    let b = a + 1;
    let c = b * 3;
    c - 1
}
"#,
    )],
    new: &[
        (
            "src/lib.rs",
            r#"mod util;

pub fn parse(s: &str) -> Result<u32, String> {
    let t = s.trim_start();
    if t.is_empty() {
        return Err("empty input".to_string());
    }
    let v = t.parse::<u32>().map_err(|e| e.to_string())?;
    let w = v + 2;
    Ok(w)
}
"#,
        ),
        (
            "src/util.rs",
            r"/// The helper value of `v`.
pub fn helper(v: u32) -> u32 {
    let a = v * 2;
    let b = a + 1;
    let c = b * 4;
    c - 1
}
",
        ),
    ],
    intent: r#"step "parse trims only the start of the text, names the empty input in its error, and adds 2 in place of 1." {
    file "src/lib.rs" {
        in fn parse {
            replace { s.trim() } => { s.trim_start() }
            replace { "empty" } => { "empty input" }
            replace { v + 1 } => { v + 2 }
        }
        add { mod util; }
    }
}

step "helper moves to the new module util, gets a doc line, and multiplies by 4." {
    move { pub fn helper … } to file "src/util.rs" {
        doc fn helper   // the doc line is new
        replace { b * 3 } => { b * 4 }
    }
}
"#,
};

const PB_VIEW: &str = r#"review: 2 files; 7 statements (add 1, doc 1, move 1, replace 4); lines: new 2, removed 0, changed -4 +4, moved 6, copied 0
flags: none

contents:
step "parse trims only the start of the text, names the empty input in its error, and adds 2 in place of 1."
  [1] replace { s.trim() } => { s.trim_start() }  (changed -1 +1)
  [2] replace { "empty" } => { "empty input" }  (changed -1 +1)
  [3] replace { v + 1 } => { v + 2 }  (changed -1 +1)
  [4] add { mod util; }  (new 1)
step "helper moves to the new module util, gets a doc line, and multiplies by 4."
  [5] move { pub fn helper … } to file "src/util.rs"  (moved 6)
    [6] doc fn helper  (new 1)
    [7] replace { b * 3 } => { b * 4 }  (changed -1 +1)

step "parse trims only the start of the text, names the empty input in its error, and adds 2 in place of 1."
  file "src/lib.rs"
    in fn parse
      [1] replace { s.trim() } => { s.trim_start() }
          src/lib.rs:2 -> 4 fn parse
          -    2  let t = s.«trim»();
          +    4  let t = s.«trim_start»();
      [2] replace { "empty" } => { "empty input" }
          src/lib.rs:4 -> 6 fn parse
          -    4  return Err(«"empty"».to_string());
          +    6  return Err(«"empty input"».to_string());
      [3] replace { v + 1 } => { v + 2 }
          src/lib.rs:7 -> 9 fn parse
          -    7  let w = v + «1»;
          +    9  let w = v + «2»;
    [4] add { mod util; }
        + src/lib.rs:1 mod util
        +    1  mod util;

step "helper moves to the new module util, gets a doc line, and multiplies by 4."
  [5] move { pub fn helper … } to file "src/util.rs" {
      moved src/lib.rs:11-16 fn helper -> src/util.rs:1-7 fn helper
      [6] doc fn helper // the doc line is new
          + src/util.rs:1 fn helper
          +    1  /// The helper value of `v`.
      [7] replace { b * 3 } => { b * 4 }
          src/lib.rs:14 fn helper -> src/util.rs:5 fn helper
          -   14  let c = b * «3»;
          +    5  let c = b * «4»;
"#;

/// The view of a pair: three statements in one function each show their own line; a move shows the lines that change on the way, one time.
#[test]
fn statements_inside_one_function_and_a_move_show_each_edit_once() {
    assert_eq!(PB.text(), PB_VIEW);
}

const PC: View = View {
    old: &[
        (
            "src/inner.rs",
            r"pub fn hidden(a: u32) -> u32 {
    a.checked_sub(1).unwrap()
}

pub fn low(a: u32) -> u32 {
    a.checked_div(2).unwrap()
}
",
        ),
        (
            "src/lib.rs",
            r#"mod inner;

pub fn area(w: u32, h: u32) -> u32 {
    w.checked_mul(h).unwrap()
}

#[cfg(feature = "std")]
pub fn side(a: u32) -> u32 {
    a.checked_add(1).unwrap()
}

#[cfg(test)]
mod tests {
    #[test]
    fn area_one() {
        assert_eq!(super::area(1, 1), 1);
    }

    #[test]
    fn side_one() {
        assert_eq!(super::side(1), 2);
    }
}
"#,
        ),
    ],
    new: &[
        (
            "src/inner.rs",
            r#"pub fn hidden(a: u32) -> u32 {
    a.checked_sub(1).expect("checked")
}

pub fn low(a: u32) -> u32 {
    a.checked_div(2).expect("checked")
}

pub fn hidden_two(a: u32) -> u32 {
    a + 2
}
"#,
        ),
        (
            "src/lib.rs",
            r#"mod inner;

pub fn area(w: u32, h: u32) -> u32 {
    w.checked_mul(h).expect("checked")
}

#[cfg(any(feature = "std", test))]
pub fn side(a: u32) -> u32 {
    a.checked_add(1).expect("checked")
}

pub(crate) fn twice(a: u32) -> u32 {
    a.checked_mul(2).expect("checked")
}

#[cfg(test)]
mod tests {
    #[test]
    fn area_one() {
        assert_eq!(super::area(1, 1), 1);
    }

    pub fn helper() -> u32 {
        1
    }
}
"#,
        ),
    ],
    intent: r#"step "Each `unwrap` gets a message with the name of its function." {
    rewrite { $a.unwrap() } => { $a.expect("checked") }
}

step "side is also built for the tests; two crate-private helpers are new; a test goes away." {
    file "src/lib.rs" {
        rewrite { #[cfg(feature = "std")] } => { #[cfg(any(feature = "std", test))] }
        add fn twice
        in mod tests {
            remove fn side_one
            add fn helper
        }
    }
    file "src/inner.rs" {
        add fn hidden_two
    }
}
"#,
};

const PC_VIEW: &str = r#"review: 2 files; 6 statements (add 3, remove 1, rewrite 2); lines: new 9, removed 4, changed -4 +5, moved 0, copied 0
flags:
  [2] a `cfg` condition changes: #[cfg(feature = "std")] -> #[cfg(any(feature = "std", test))] on src/lib.rs fn side

contents:
step "Each `unwrap` gets a message with the name of its function."
  [1] rewrite { $a.unwrap() } => { $a.expect("checked") }  (changed -4 +4)
step "side is also built for the tests; two crate-private helpers are new; a test goes away."
  [2] rewrite { #[cfg(feature = "std")] } => { #[cfg(any(feature = "std", test))] }  (changed -0 +1)
  [3] add fn twice  (new 3)
  [4] remove fn side_one  (removed 4)
  [5] add fn helper  (new 3)
  [6] add fn hidden_two  (new 3)

step "Each `unwrap` gets a message with the name of its function."
  [1] rewrite { $a.unwrap() } => { $a.expect("checked") }
      src/inner.rs:2 -> 2 fn hidden
      -    2  a.checked_sub(1).«unwrap»()
      +    2  a.checked_sub(1).«expect»(«"checked"»)
      src/inner.rs:6 -> 6 fn low
      -    6  a.checked_div(2).«unwrap»()
      +    6  a.checked_div(2).«expect»(«"checked"»)
      src/lib.rs:4 -> 4 fn area
      -    4  w.checked_mul(h).«unwrap»()
      +    4  w.checked_mul(h).«expect»(«"checked"»)
      src/lib.rs:9 -> 9 fn side
      -    9  a.checked_add(1).«unwrap»()
      +    9  a.checked_add(1).«expect»(«"checked"»)

step "side is also built for the tests; two crate-private helpers are new; a test goes away."
  file "src/lib.rs"
    [2] rewrite { #[cfg(feature = "std")] } => { #[cfg(any(feature = "std", test))] }
        src/lib.rs:7 -> 7 fn side
        +    7  #[cfg(«any(»feature = "std"«, test)»)]
        ! a `cfg` condition changes: #[cfg(feature = "std")] -> #[cfg(any(feature = "std", test))] on src/lib.rs fn side
    [3] add fn twice
        + src/lib.rs:12-14 fn twice
        +   12  pub(crate) fn twice(a: u32) -> u32 {
        +   13      a.checked_mul(2).expect("checked")
        +   14  }
    in mod tests
      [4] remove fn side_one
          - src/lib.rs:19-22 mod tests > fn side_one
          -   19  #[test]
          -   20  fn side_one() {
          -   21      assert_eq!(super::side(1), 2);
          -   22  }
      [5] add fn helper
          + src/lib.rs:23-25 mod tests > fn helper
          +   23  pub fn helper() -> u32 {
          +   24      1
          +   25  }
  file "src/inner.rs"
    [6] add fn hidden_two
        + src/inner.rs:9-11 fn hidden_two
        +    9  pub fn hidden_two(a: u32) -> u32 {
        +   10      a + 2
        +   11  }
"#;

/// The view of a pair: a rewrite at four places shows the changed lines of each; the only flag is the `cfg` condition of kept code (no public API flag, no flag for a removed test).
#[test]
fn the_flags_are_the_cfg_of_kept_code_and_no_public_api() {
    assert_eq!(PC.text(), PC_VIEW);
}
