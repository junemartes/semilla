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
            .extend(list.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())));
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
        let (old, new) = (View::files(self.old), View::files(self.new));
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

/// The view of each pair passes the two checks of the view (a plain line diff and the marks)
/// in the default form and in the short form.
#[test]
fn each_view_of_the_pairs_passes_the_two_checks() {
    for view in [PA, PB, PC] {
        assert!(view.text().starts_with("review: ") && view.folded().starts_with("review: "));
    }
}
