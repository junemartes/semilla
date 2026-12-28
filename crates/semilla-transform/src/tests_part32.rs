//! The tests of part 32: the places of a name for `rename` with a kind, the new side of an
//! inner statement of a move, and the finer forms of the rule of equal elements.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::Mapping;

/// Two trees with one file `src/lib.rs`.
struct Lib {
    old: Files,
    new: Files,
}

impl Lib {
    fn of(old: &str, new: &str) -> Lib {
        let files = |text: &str| Files::from_texts(BTreeMap::from([("src/lib.rs".to_string(), text.to_string())]));
        Lib {
            old: files(old),
            new: files(new),
        }
    }

    /// The report of a check.
    fn report(&self, text: &str) -> String {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check()
        .report()
        .to_string()
    }

    /// Asserts that the check accepts `text`.
    fn equal(&self, text: &str) {
        let report = self.report(text);
        assert!(report.contains("result: EQUAL") && !report.contains("COARSE"), "{report}");
    }

    /// Asserts that the check does not accept `text`, and returns the report.
    fn differs(&self, text: &str) -> String {
        let report = self.report(text);
        assert!(!report.contains("result: EQUAL"), "{report}");
        report
    }
}

/// `rename fn` renames a call of the function, never a field access of the same name with
/// no call.
#[test]
fn rename_fn_leaves_a_field_access() {
    let lib = Lib::of(
        "struct C { inside: Vec<u8> }\nimpl C {\n    fn inside(&self) -> usize { self.inside.len() }\n    fn f(&self) -> usize { self.inside() }\n}\n",
        "struct C { inside: Vec<u8> }\nimpl C {\n    fn nested(&self) -> usize { self.inside.len() }\n    fn f(&self) -> usize { self.nested() }\n}\n",
    );
    lib.equal("rename fn inside => nested\n");
    lib.differs("rename inside => nested\n");
}

/// A method call, a path to the function, and a `use` leaf are places of `fn`.
#[test]
fn rename_fn_takes_each_call_form() {
    let lib = Lib::of(
        "mod m { pub fn go() {} }\nuse m::go;\nstruct S;\nimpl S { fn go(&self) {} fn h(&self) { self.go(); S::go(self); let g = m::go; g(); go() } }\n",
        "mod m { pub fn run() {} }\nuse m::run;\nstruct S;\nimpl S { fn run(&self) {} fn h(&self) { self.run(); S::run(self); let g = m::run; g(); run() } }\n",
    );
    lib.equal("rename fn go => run\n");
}

/// `rename field` renames the definition, a field access, and a field of a struct expression
/// and of a struct pattern; a shorthand field keeps its value.
#[test]
fn rename_field_takes_field_places() {
    let lib = Lib::of(
        "struct S { at: u8 }\nfn at() -> u8 { 1 }\nfn f(s: &S) -> u8 { let at = at(); let S { at: b } = s; let t = S { at }; let S { at } = t; s.at + b + at }\n",
        "struct S { pos: u8 }\nfn at() -> u8 { 1 }\nfn f(s: &S) -> u8 { let at = at(); let S { pos: b } = s; let t = S { pos: at }; let S { pos: at } = t; s.pos + b + at }\n",
    );
    lib.equal("rename field at => pos\n");
}

/// `rename local` renames a binding and its uses, never a field of the same name.
#[test]
fn rename_local_leaves_a_field() {
    let lib = Lib::of(
        "struct S { n: u8 }\nfn f(s: S) -> S { let n = s.n; S { n } }\n",
        "struct S { n: u8 }\nfn f(s: S) -> S { let k = s.n; S { n: k } }\n",
    );
    lib.equal("rename local n => k\n");
}

/// An inner `doc` of a move names the moved item by its old name; its new side is the moved
/// item at the target, never a different item at the old place.
#[test]
fn doc_in_a_move_names_the_moved_item() {
    let lib = Lib::of(
        "struct C;\nstruct F;\nstruct P;\nimpl C {\n    /// a\n    fn m() {}\n}\nimpl F {}\n",
        "struct C;\nstruct F;\nstruct P;\nimpl P {\n    /// x\n    fn h() {}\n}\nimpl F {\n    /// b\n    fn r() {}\n}\n",
    );
    lib.equal("step \"s\" {\n    move fn m to impl { F } {\n        rename fn m => r\n        doc fn m\n    }\n    remove impl { C }\n    add { impl P … }\n}\n");
}

/// The same with a pattern and an anchor: the new side of the inner `doc` is the moved item.
#[test]
fn doc_in_a_pattern_move_names_the_moved_item() {
    let lib = Lib::of(
        "struct C;\nstruct F;\nstruct P;\nimpl C {\n    /// a\n    fn m() {}\n}\nimpl F {\n    fn s() {}\n}\n",
        "struct C;\nstruct F;\nstruct P;\nimpl P {\n    /// x\n    fn h() {}\n}\nimpl F {\n    /// b\n    fn r() {}\n    fn s() {}\n}\n",
    );
    lib.equal("step \"s\" {\n    move { fn m … } to before { fn s … } {\n        rename fn m => r\n        doc fn m\n    }\n    remove impl { C }\n    add { impl P … }\n}\n");
}

/// A moved item with a new name, where a different new item takes the old name: the inner
/// `doc` writes the doc of the moved item.
#[test]
fn doc_in_a_move_skips_a_new_item_of_the_old_name() {
    let lib = Lib::of(
        "struct C;\nstruct F;\nimpl C {\n    /// a\n    fn m() {}\n}\nimpl F {\n    fn s() {}\n}\n",
        "struct C;\nstruct F;\nimpl C {\n    /// x\n    fn m() {}\n}\nimpl F {\n    /// b\n    fn r() {}\n    fn s() {}\n}\n",
    );
    lib.equal("step \"s\" {\n    move { fn m … } to before { fn s … } {\n        rename fn m => r\n        doc fn m\n    }\n    add { /// x\n fn m() {} }\n}\n");
}

/// The count of the old tokens that a statement writes again: holes and `…` do not count.
#[test]
fn rewritten_counts_old_tokens_written_again() {
    use crate::coarse::Finer;
    assert_eq!(
        Finer::rewritten("replace { known: T } => { known }\n", semilla_syntax::lang::Lang::Rust),
        1
    );
    assert_eq!(Finer::rewritten("in let k { remove { : T } }\n", semilla_syntax::lang::Lang::Rust), 0);
    assert_eq!(
        Finer::rewritten(
            "replace { let $keep1: T = a(); } => { let $keep1 = b(); }\n",
            semilla_syntax::lang::Lang::Rust
        ),
        5
    );
    assert_eq!(
        Finer::written_texts(&crate::intent::Block::plain(
            "f($..a, $x:expr)".to_string(),
            (semilla_syntax::lang::Lang::Rust, 1)
        )),
        ["f", "(", ",", ")"]
    );
}
