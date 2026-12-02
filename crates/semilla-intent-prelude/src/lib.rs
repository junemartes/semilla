//! The intent language of Semilla: you tell Semilla what your change does, and Semilla checks it.
//!
//! An intent file is plain Rust with no macro: each function `fn NAME(s: &mut Step)` is a group,
//! and each line in it is one call of a method of [`Step`], one statement about the diff.
//! Rustc compiles the file against the two versions of the code (`before::` is the old tree,
//! `after::` is the new tree), so each name, type, and closure is checked as normal Rust.
//! Semilla reads the calls from the compiled file and checks each statement against the diff;
//! it never runs the file.
//!
//! **The rule (R130-1).** Each statement is a form that Semilla checks on the syntax trees of the
//! two versions. A text is a reason, never a statement of Rust code: the last argument `why` of
//! each form is the reason, and a text alone states only the lines of a file that is not Rust
//! code. For an edit that no form can state, write [`Step::new_construct`]: it proposes the form
//! that the language needs.
//!
//! # How to write an intent file
//!
//! 1. Put the file outside the production code, for example `.semilla/intent/step.rs`.
//! 2. Write one group function for each part of your change. Its doc comment is the sentence of
//!    the group. Its generic parameters are the type holes of the statements in it.
//! 3. In each group, write one call `s.METHOD(…);` for each change that you know. The last
//!    argument of each method is `why`: one sentence for the reviewer.
//! 4. Run `semilla remaining --intent .semilla/intent/step.rs` on the stored step (no build), or
//!    `semilla step "<intent>" --intent .semilla/intent/step.rs`. The output gives, for each
//!    statement, the block "what it proves" (see below). Correct a false statement, add a
//!    statement for each hunk of the remaining diff that is part of your intent, and run again.
//! 5. Read each proposal of Semilla (`proposed by Semilla, not confirmed by the agent: …; to
//!    confirm it: STATEMENT`). A proposal is a guess: a pair by similarity, an added or a removed
//!    item, an edit inside a body, a spotlight. Its statement is the form of the edit (for an
//!    edit inside a body, the pair of code with the old code and the new code). Copy it into your
//!    file, check that it says what you intend, and write the reason. To refuse a pair, run `semilla pair refuse OLD NEW --reason '…'` or
//!    state the correct pair. A spotlight needs [`Step::reason_for`].
//! 6. Stop when the last line is `remaining diff: 0 hunk(s), 0 of T changed line(s) with no
//!    proposal; 0 proposed by Semilla (0 statements)`.
//! 7. Store the final file on the stored step: `semilla fact --step N --intent
//!    .semilla/intent/step.rs` (no new build). It stores the file only when no statement is
//!    false; with a false statement it stores nothing (exit code 1), and the stored step keeps its
//!    earlier file. `semilla remaining --intent FILE` never stores the file.
//!
//! The exit codes: `semilla remaining --intent FILE` gives 0 when no statement of the file is
//! false, and 1 when a statement is false (the last line lists the place of each false
//! statement). `semilla step --intent FILE` makes a new step from the changes since the last
//! stored step: with a false statement it gives 1 and stores no step (the stored steps stay as
//! they were, and the working tree keeps its changes). With no change since the last stored step
//! it is an error (exit code 2): use `semilla fact`. Do not run `semilla undo` and then `semilla
//! step` to store a file: with a false statement no step is stored at the end (the undo removed
//! the step, and the rejected step stores nothing).
//!
//! The build configurations: the file compiles against a checked configuration of the step,
//! with its features. An item behind a feature (`#[cfg(feature = "extra")]`) has a path only when
//! the step checks that feature: give `--features extra` to `semilla step` (the stored step keeps
//! it, and `semilla remaining` uses it). A path to an item that no checked configuration compiles
//! is an error of rustc with the note "no checked configuration of the step compiles this item
//! (the feature `extra`); `--features extra` on `semilla step` checks it".
//!
//! A spotlight (a change that Semilla does not check, such as a build setting) is a proposal: it
//! never rejects a step. A spotlight with a changed line of Rust code prints the form of its
//! edit: the form confirms it. Each other spotlight (a file mode, a file that is not Rust code)
//! prints [`Step::reason_for`]: the reason confirms it, in the file or with the option
//! `--reason 'KEY=TEXT'`. A reason on Rust code is removed (R130-18): the step keeps no text,
//! and the spotlight is no open item. A spotlight of Rust code with no changed line (an indirect
//! change, a compiled body with no source item) prints no statement: it needs no answer.
//!
//! A body holds only these calls. An `if`, a loop, a `let`, a call of a helper, or a macro is an
//! error (`S0140`): Semilla reads this file and does not run it.
//!
//! ```
//! # extern crate semilla_intent_prelude as semilla_intent;
//! # use semilla_intent::prelude::*;
//! # mod before { pub mod shop {
//! #     pub fn double(x: u32) -> u32 { x.wrapping_mul(2) }
//! #     pub fn total(x: u32) -> u32 { double(x) }
//! # } }
//! # mod after { pub mod shop {
//! #     pub fn double(x: u32) -> u32 { x.wrapping_mul(2) }
//! #     pub fn clamp(x: u32) -> u32 { x.min(100) }
//! #     pub fn total(x: u32) -> u32 { double(clamp(x)) }
//! # } }
//! /// The intent of the step.
//! pub fn step(s: &mut Step) {
//!     s.intent("Clamp the input of the total to 100.");
//! }
//!
//! /// The total clamps its input first.
//! pub fn clamp_first(s: &mut Step) {
//!     s.added(after::shop::clamp, "The new limit of an input.");
//!     s.rewritten(
//!         |x: u32| before::shop::double(x),
//!         |x: u32| after::shop::double(after::shop::clamp(x)),
//!         "A large input now gives the total of 200.",
//!     );
//! }
//! # fn main() {}
//! ```
//!
//! Semilla adds `use semilla_intent::prelude::*;` to each intent file: [`Step`] needs no `use`
//! line.
//!
//! A statement says only what the change is (the old code and the new code, or the old item and
//! the new item) and why. It never says if the behavior stays the same: Semilla derives that
//! judgment from its own checks, and the output gives it for each statement.
//!
//! # How a statement names a thing
//!
//! | The thing | How you write it | What rustc checks |
//! |---|---|---|
//! | a function, a method, a constant, a static, a variant | its path as a normal argument: `after::shop::total`, `<after::shop::Cart as core::fmt::Display>::fmt` | the path names an item, with correct type arguments |
//! | a generic item | its path with the generic parameters of the group as type arguments: `fn g<K, V>(s: &mut Step)`, then `after::shop::Map::<K, V>::get` | the bounds of the item hold for the holes |
//! | a type | a closure that takes it and gives `()`: `\|_: &after::shop::Cart\| ()` | the type exists |
//! | a field | a closure that reads it: `\|c: &after::shop::Cart\| c.count` | the field exists |
//! | a piece of code | the two closures of [`Step::rewritten`] | the full type check of the code |
//! | a module, a macro, a test function, an `impl` block, a file, a manifest key | a string: `"shop::util"`, `"tests/clamp.rs"`, `"Cargo.toml: dependencies.serde"` | nothing; Semilla checks that it is present |
//!
//! - Each path starts with its version: `after::` for an item of the new tree and `before::` for
//!   an item of the old tree. A path with no version is the error `S0146`. An item that changes
//!   in its place has the same path in the two trees: write `after::`.
//! - The first part after `before::` or `after::` is the crate name (the name of the library
//!   with `_` in place of `-`), not `crate`: `after::my_shop::total` for the package `my-shop`.
//! - A type parameter of an item is a hole of the group, also when it has a default
//!   (`struct Map<K, V, S = RandomState>` is `after::shop::Map::<K, V, S>` with
//!   `fn g<K, V, S>(s: &mut Step)`).
//! - Write the definition path of an item: the path of the module where the item is defined. A
//!   path through a re-export names the same item: Semilla reads the definition that rustc
//!   resolves, and the output names the item by its definition path.
//! - A private item, an item behind a feature that the step checks, and a method of a trait impl
//!   (`<after::shop::Cart as core::fmt::Display>::fmt`) are paths as each other item.
//! - An argument that is not an item (`s.became(1, 2, …)`) is the error `S0142`.
//! - An error of rustc in the file (a missing bound, a wrong type) makes each statement that
//!   needs the compiled file `false`, with the cause; `semilla intent check FILE` gives each
//!   error of rustc with its place.
//!
//! # What it proves: the output of each statement
//!
//! For each statement, the output has one block of at most four lines:
//!
//! ```text
//! what each statement proves:
//!   s.rewritten at .semilla/intent/step.rs:10 (group `clamp_first`, a1): the form holds; only it explains 2 changed line(s): src/lib.rs:14, src/lib.rs:-14
//!     check: the closure pair fits 1 site(s), each with one binding (R97.2-2): `shop::total` (src/lib.rs:-14); at the first site the parameter `x` binds to `x`; case table: 1 changed
//!     judgment: different: case 1 (each input): changed (the result: `double(x)` → `double(clamp(x))`)
//!   s.became at .semilla/intent/step.rs:18 (group `names`, a2): false; only it explains 0 changed line(s)
//!     cause: Semilla derives no rename `shop::sum` → `shop::summe` from the syntax tree
//! no proposal: 0 of 9 changed line(s) before the file, 0 after it
//! step 0: changed lines: 9; stated: 2 (form: 2, sentence only: 0; 2 statements); for Semilla: 7; guaranteed by Semilla: 5 (2 entries); proposed by Semilla: 2 (1 statement); no proposal: 0 (0 hunks)
//! ```
//!
//! - The first line: the statement (`s.METHOD` and its group, or the attribute as the file
//!   writes it), its place, its number in the step (`a1` or `i1`), the result of its form check,
//!   and the changed lines that only this statement explains. The number is the order of the
//!   statement in the files (`a1` is the first statement that is not the intent), the same in
//!   each part of the output and in each run of the same file.
//! - The result of the form check: `the form holds` (the sites fit, the pair holds, the thing is
//!   present); `stated` (a text on a file that is not Rust code: Semilla has no form check for
//!   it); `removed` (a text on Rust code: it is not a statement of the language, and it states no line,
//!   rejects no step, and changes no other statement, R130-1); `new construct` (R130-4: the
//!   lines have no form and no check); `false` (the form does not hold: no site, not a pair, not
//!   present); `not checked` (the file has a compiler error that does not touch this statement,
//!   and Semilla has no data for it); `shown` (the intent).
//!   A `false` statement rejects the step. Semilla never drops a statement with no message.
//! - `judgment:` is what Semilla derives about the behavior, only from its checks:
//!   `equal code` (the compiled code was compared and is equal under the maps: each case is
//!   "equal code" or "undefined on the two sides"); `different: …` (each case that differs for
//!   sure: a case with no partner, "accepts more", "accepts less", another constant or place, an
//!   exit of another kind); `not decided: …` (the cause, for example "the old code calls `A`, and
//!   the new code calls `B`, `C`", or "a sentence has no form check"). A judgment never makes a
//!   statement false.
//! - `check:` gives each site with its file and line, the binding of the holes at the first site,
//!   the pair, and the case table in short form; `cause:` gives the cause of a false statement
//!   and the nearest candidate. Read the sites: a site that you did not intend shows here.
//! - "Only it explains" counts the changed lines that this statement explains and nothing else
//!   explains (`src/lib.rs:14` is line 14 of the new tree, `src/lib.rs:-14` is line 14 of the old
//!   tree; each place of the old tree has the `-` sign). A statement that explains 0 lines is not
//!   an error: Semilla derives those lines alone. The count line counts each statement of the
//!   file and says how many explain no line.
//! - The hints of the remaining diff and of the step are calls of a form (for example
//!   `s.rewritten_in(after::shop::total, |x: u32| x + 1, |x: u32| x + 2, "");`): copy one into a
//!   group, check it, and write the reason.
//! - The count line: `sentence only` counts the lines of files that are not Rust code that a text
//!   states; the part `no form (a new construct is proposed by the agent): C` counts the lines of
//!   each [`Step::new_construct`]. These lines are neither stated by a form nor for Semilla.
//! - After a compiler error, the output prints each message of rustc (the code, the place in
//!   your file, the text, the help) above the blocks.
//! - The last lines: the remaining diff before and after the file, and the count line.
//!
//! # The attribute form (it stays as input for one batch)
//!
//! The method form says the same as these attributes, and Semilla gives the same result and the
//! same block for the two forms. Use the method form for new files.
//!
//! # The claims (attributes on a function)
//!
//! `same`, `change`, `different`, `new`, `removed`, `invariant`, `relation`, `lemma`,
//! `contract`, `loop_relation`, `assume`, and the hints `rename`, `moved`, `rewrite`. The scope
//! of each claim is a list of paths that rustc resolves (see the crate `semilla_intent_macros`).
//! A claim is a function whose body returns `bool`: it is true for each value of its parameters
//! in each checked configuration, with no panic outside [`panics`], [`panics_with`],
//! [`returns`], and [`same_outcome`].

pub use semilla_intent_macros::{
    assume, change, contract, different, extract, inlined, invariant, lemma, loop_relation, moved, new, relation, removed, rename, rewrite, same,
};

/// Gives the intent of the change, for the reviewer. Semilla does not check it.
#[macro_export]
macro_rules! intent {
    ($text:literal) => {
        const _: &str = $text;
    };
}

/// The state of a loop at a place, for `#[loop_relation]` (batch 13d).
#[macro_export]
macro_rules! loop_state {
    ($($tokens:tt)*) => {
        ()
    };
}

/// True if the call panics.
pub fn panics<R>(call: impl FnOnce() -> R) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)).is_err()
}

/// True if the call panics with this message.
pub fn panics_with<R>(call: impl FnOnce() -> R, message: &str) -> bool {
    let _ = message;
    panics(call)
}

/// True if the call returns (no panic).
pub fn returns<R>(call: impl FnOnce() -> R) -> bool {
    !panics(call)
}

/// True if the two calls have the same outcome: the same value, or a panic of the same kind, and
/// the same effects (R82.2-2: a write through a `&mut` capture is an effect).
pub fn same_outcome<A, B>(first: impl FnOnce() -> A, second: impl FnOnce() -> B) -> bool {
    let _ = (first, second);
    false
}

/// The ordered effects of a call (design 82, R82.2-1): its effects on the world in their order
/// (the calls with an effect of design 64), and the value of each place that the closure writes
/// through a `&mut` capture, after the call. A claim compares two of them with [`same`].
pub fn effects<R>(call: impl FnOnce() -> R) -> Effects {
    let _ = call;
    Effects(())
}

/// True if the two calls have the same effects in the same order (design 82, R82.2-2): the same
/// effects on the world, and the same values (or related values, with the `#[relation]`
/// functions) of the places that each closure writes through its `&mut` captures. The results
/// and the panics of the calls are not effects: [`same_outcome`] compares them, with the effects.
pub fn same_effects<A, B>(first: impl FnOnce() -> A, second: impl FnOnce() -> B) -> bool {
    let _ = (first, second);
    false
}

/// The effects of a call, for [`effects`].
pub struct Effects(());

/// The structural equality of two values, also of an old and a new type (design 78, R78.4-3):
/// each field is equal, through the `#[relation]` functions where the types differ. Rust has no
/// `==` between `before::T` and `after::T`, so a claim says `same(&a, &b)`.
pub fn same<A: ?Sized, B: ?Sized>(first: &A, second: &B) -> bool {
    let _ = (first, second);
    false
}

/// [R106.3-4] A value of a type of one version as the value of the same type of the other version,
/// in a conversion of `reshaped` or `#[relation]` (design 106): `same_item(&mut new.entries)`
/// gives the field of the new value to a field of the old type when the two types have one path
/// and the step does not change their declarations. Rustc sees two types (`before::shop::Bucket`
/// and `after::shop::Bucket`), and the function gives one as the other. Semilla checks the paths
/// and the declarations (else the statement is false, with the cause); it never runs the
/// function.
///
/// ```
/// # extern crate semilla_intent_prelude as semilla_intent;
/// # use semilla_intent::prelude::*;
/// # mod before { pub mod shop { pub struct Bucket(pub u32); pub struct View<'a> { pub entries: &'a mut Vec<Bucket> } } }
/// # mod after { pub mod shop { pub struct Bucket(pub u32); pub struct Core { pub entries: Vec<Bucket> } } }
/// /// The view goes away; `Bucket` is the same type in the two versions.
/// fn view<'a>(s: &mut Step) {
///     s.reshaped(
///         |new: &'a mut after::shop::Core| before::shop::View { entries: same_item(&mut new.entries) },
///         "The view of the entries goes away.",
///     );
/// }
/// # fn main() {}
/// ```
// The intent files pass the value by value: this signature is the public API of the prelude.
#[allow(clippy::needless_pass_by_value)]
pub fn same_item<A, B>(value: A) -> B {
    let _ = value;
    unreachable!("Semilla never runs an intent file")
}

/// The value of an argument before the call, in an `ensures` of a contract (batch 13d).
pub fn old<T>(value: T) -> T {
    value
}

/// The statements of an intent file. Each method is one kind of statement; a group function
/// `fn NAME(s: &mut Step)` calls them on `s`.
///
/// Semilla never makes a value of this type and never runs a method: it reads each call from
/// the compiled intent file. The signature of a method is the shape of the statement, so rustc
/// refuses a call with a missing argument, an argument of a wrong type, or a closure with a
/// type error.
///
/// Which method to use:
///
/// Each statement is a form that Semilla checks on the syntax trees; a text is a reason, never a
/// statement of Rust code (R130-1).
///
/// | Your change | The method |
/// |---|---|
/// | the intent of the whole step | [`Step::intent`] |
/// | an edit inside a body (also a default body of a trait method) | [`Step::rewritten_in`], [`Step::rewritten`] |
/// | an item has a new name or a new place (or the two) | [`Step::became`] |
/// | code moves between functions (an extract, an inline, a split, a merge) | [`Step::moved_code`] |
/// | a type becomes another type; a field has a new type | [`Step::reshaped`] |
/// | an item, a field, a variant, a parameter, a trait method, an impl block, a `macro_rules!`, a test, or a file is new | [`Step::added`] |
/// | the same things are gone | [`Step::removed`] |
/// | a dependency of a manifest is new, gone, or changed | [`Step::dependency_added`], [`Step::dependency_removed`], [`Step::dependency_changed`] |
/// | a feature of a manifest is new, gone, or changed | [`Step::feature_added`], [`Step::feature_removed`], [`Step::feature_changed`] |
/// | a file that is not Rust code changes | [`Step::changed`] with the file |
/// | the head of an item changes (the item with no body): a parameter, a return type, generics, a bound, a lifetime, an attribute, a visibility, a constant value, a type alias, an impl head, a `use` line | [`Step::head_changed`] |
/// | a body gets statements, or loses statements | [`Step::inserted_in`], [`Step::deleted_in`] |
/// | a body is rewritten as a whole (statements move under a new condition, and new statements come between them) | [`Step::body_changed`] |
/// | the doc tests of an item are new, gone, or changed | [`Step::doc_test_added`], [`Step::doc_test_removed`], [`Step::doc_test_changed`] |
/// | a change that no form can state: the rules of a `macro_rules!`, the input of a macro call | [`Step::new_construct`] |
///
/// Semilla guarantees only same code of an item of the two trees, a syntax-only edit with a
/// compare (layout, comments), and a line that follows another entry. Each other entry is a
/// proposal of Semilla (a rename or a move by similarity, an added or a removed item, an edit
/// inside a body, a spotlight): its line prints the statement that confirms it. The remaining
/// diff shows only a tie and code that is not mapped, each hunk with its cause.
pub struct Step(());

impl Step {
    /// The intent of the step: one or more sentences for the reviewer.
    ///
    /// **What it means.** The goal of the whole change. Write it one time, in the first group.
    ///
    /// **What Semilla checks.** Nothing: the text is free. The argument is a string literal.
    ///
    /// **What the output shows.** The text, above the results of the step. The intent explains
    /// no changed line: each line needs a statement or a derived entry.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// /// The intent of the step.
    /// pub fn step(s: &mut Step) {
    ///     s.intent("Clamp the input of the total to 100.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn intent(&mut self, text: &str) {
        let _ = text;
    }

    /// A text on a file that is not Rust code (a guide, a data file): it states the lines of that
    /// file. Use it only there.
    ///
    /// **What it means.** The file `item` changes, and `why` says how. A file that is not Rust code
    /// has no form, so its text is its statement (R130-2). On Rust code (a path, an item, a
    /// module, a Rust file) a text is not a statement of the language (R130-1): state each edit
    /// with its form, or with [`Step::new_construct`] when no form exists. A Cargo manifest is no
    /// free text: state a dependency or a feature with its form ([`Step::dependency_added`],
    /// [`Step::feature_added`]).
    ///
    /// **What Semilla checks.** The place is present in a tree and has an edit (else `false`); the
    /// result is `stated`. On Rust code the result is `removed`: the call states no line, changes
    /// no count, rejects no step, and its message names the forms to use. A file is Rust code when
    /// a tree says so: its name ends with `.rs`, a target or a module of cargo reaches it, it is
    /// Rust code that the loader does not parse (a build script, an example), or `include!` reads
    /// it.
    ///
    /// **What the output shows.** The lines of the file that only this statement explains (in the
    /// count line: `sentence only`), the result, and the judgment `not decided: a text has no form
    /// check`.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// /// The guide names the new limit.
    /// fn guide(s: &mut Step) {
    ///     s.changed("README.md", "The guide gives the limit of 100.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn changed<Item>(&mut self, item: Item, why: &str) {
        let _ = (item, why);
    }

    /// The item `old` of the old tree is the item `new` of the new tree: a rename, a move, or the
    /// two.
    ///
    /// **What it means.** The two items are one pair. Semilla names the kind from the two
    /// paths: a rename (a new name in the same module), a move (the same name in another
    /// module), or a move with a new name.
    ///
    /// **What Semilla checks.** The pair check of the step: the two items are one pair (a rename, a
    /// move, or the two; also with a new `cfg` gate), and each use of the old item is a use of the
    /// new item. A pair that Semilla cannot make is `false`, with the cause. The judgment is the
    /// state of the pair: `equal code` (each compiled body of the pair is equal under the name
    /// map), `different: N other entries: …` (each other difference has its own entry), or `not
    /// decided: not compared: …` (a body of the pair is on one side of the compare only).
    ///
    /// **What the output shows.** The pair, its kind, the judgment, and the lines that only this
    /// statement explains (the old item, the new item, and each use).
    ///
    /// **When it holds.** The two items have the same kind (a function and a function, a type and
    /// a type), and one of these is true: the two declarations are similar (70 % of their tokens
    /// or more, with the name of each as one token), or a reference follows the pair (a use of the
    /// old name is now a use of the new name, or a `use` line or a path changes only its name).
    /// Else the statement is `false` with the cause "no reference follows the move, and the
    /// declarations are not similar. A stated move needs one of the two". A function that becomes
    /// a method with a new body is often no pair: state its new body with [`Step::rewritten_in`]
    /// and the two items with [`Step::added`] and [`Step::removed`].
    ///
    /// Use it only where Semilla does not find the pair alone: a tie (the remaining diff lists
    /// each candidate), or a pair with low confidence.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod before { pub mod shop { pub fn sum(x: u32) -> u32 { x } } }
    /// # mod after { pub mod shop { pub fn total(x: u32) -> u32 { x } } }
    /// /// The names follow the words of the shop.
    /// fn names(s: &mut Step) {
    ///     s.became(before::shop::sum, after::shop::total, "The function has a new name.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn became<Old, New>(&mut self, old: Old, new: New, why: &str) {
        let _ = (old, new, why);
    }

    /// Code moves between the functions `old` (of the old tree) and the functions `new` (of the
    /// new tree): an extract, an inline, a split, or a merge.
    ///
    /// **What it means.** `old` and `new` are tuples of paths: the bodies of the old tree and the
    /// bodies of the new tree that the code moves between. The shapes:
    /// - `(A,)` and `(A, B)`: a part of `A` is now the function `B` (an extract);
    /// - `(A,)` and `(A, B, C)` or `(B, C)`: `A` is split into `B` and `C` (a split);
    /// - `(A, B)` and `(A,)`, or `(B, C)` and `(A,)`: the code of the others is now in `A` (an inline,
    ///   a merge);
    /// - `(A,)` and `(B,)`: a block of `A` moves into `B` (a move between two bodies).
    ///
    /// **What Semilla checks.** The map check of the step (each inner function goes in at its calls;
    /// an element that is equal on the two sides is moved code). A map with no moved code is
    /// `false`, with the cause. The judgment: `equal code` when each element place is moved code;
    /// else `not decided`, with the count of the places that differ (the real edits inside the
    /// map, each with its own entry).
    ///
    /// **What the output shows.** The count of the moved element places, the result, the judgment,
    /// and the lines that only this statement explains.
    ///
    /// **When it holds.** Each path of the two tuples names a function body of its tree (`old`:
    /// `before::`, `new`: `after::`), the shape is one of the shapes above, and the map check
    /// finds moved code: at least one element of the old bodies is equal to an element of the new
    /// bodies when each inner function goes in at its calls. A body that only calls through
    /// another path (for example `x.inner().f()` that becomes `x.f()`) has no equal element: the
    /// statement is `false` with the cause "the map check finds no moved code: no element of … is
    /// equal under the maps". State such a change with [`Step::rewritten`] or [`Step::rewritten_in`].
    ///
    /// Semilla finds most extracts and inlines alone. Use this statement for a tie, or to give
    /// the reason.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod before { pub mod shop { pub fn total(x: u32) -> u32 { x.min(100) * 2 } } }
    /// # mod after { pub mod shop {
    /// #     pub fn clamp(x: u32) -> u32 { x.min(100) }
    /// #     pub fn total(x: u32) -> u32 { clamp(x) * 2 }
    /// # } }
    /// /// The limit gets a name.
    /// fn limit(s: &mut Step) {
    ///     s.moved_code(
    ///         (before::shop::total,),
    ///         (after::shop::total, after::shop::clamp),
    ///         "The clamp moves into its own function.",
    ///     );
    /// }
    /// # fn main() {}
    /// ```
    pub fn moved_code<Old, New>(&mut self, old: Old, new: New, why: &str) {
        let _ = (old, new, why);
    }

    /// One conversion of code: each changed place whose old code fits the closure `old` now
    /// has the code of the closure `new`.
    ///
    /// **What it means.** "This old code became this new code", at each place where it occurs.
    /// A parameter of a closure is a hole for a value. A hole pairs by its name: a parameter with
    /// the same name in the two closures is one hole, with one type and one value at each site.
    /// Each closure has only the parameters that its code reads: a parameter on one side only is
    /// a value that only that side reads (for example a new condition). The generic parameters
    /// of the group function are holes for types.
    ///
    /// **How it finds its places (the sites).**
    /// 1. A site is only a changed place: the old region fits the old closure, the region that
    ///    the map of the diff pairs with it fits the new closure, and each shared hole binds one
    ///    value. Code that has the form and does not change is never a site.
    /// 2. A changed place that fits only one of the two closures is not a site.
    /// 3. This method has no limit: each changed body of the step can have a site. To limit the
    ///    statement to one item, use [`Step::rewritten_in`].
    /// 4. To select one of two changed places with one form in one item, put more of the code
    ///    around the place into the two closures.
    /// 5. The output lists each site with its file, its line, and its binding: check that each
    ///    site is a place that you intend.
    ///
    /// **What Semilla checks.** The sites (a statement with no site is `false`, with the nearest
    /// candidates), then the case table of the two closures: one case for each path of a closure
    /// (an arm of a `match`, a side of an `if`), with the labels "equal code", "changed",
    /// "undefined on the two sides", "accepts more", "accepts less", "new", and "removed". The
    /// judgment comes from the table: `equal code`, `different` (with each case that differs for
    /// sure), or `not decided` (for example: the two sides call two other functions). A closure calls the items of its version: `before::` in `old`,
    /// `after::` in `new`. Two closures can have no parameter (a pair of code with no hole).
    ///
    /// **How the code fits.** Semilla checks the statement on the syntax trees of the two
    /// versions: at each site the old code is the old closure body and the new code is the new
    /// closure body, node for node, with one value for each parameter. A parameter binds one
    /// expression or type of the code; `mut v` is the parameter `v`. A path fits by the item that
    /// it names. A closure with a block body (`{ let t = o; t.unwrap_or(0) }`) fits the statements
    /// of one block. A name that the closure binds (after `let`, in an arm pattern) fits another
    /// name of the code, the same name at each use. A literal through a `let` of the code is
    /// another node: copy the `let` into the closure. The compiled code gives only the judgment;
    /// it never makes the statement false.
    ///
    /// **Code in an unsafe context.** When the code of a site is inside an `unsafe` block or an
    /// `unsafe fn`, the closure needs its own `unsafe` block to compile. An `unsafe` block that
    /// is the whole body of a closure (`|r| unsafe { … }`, also `|r| { unsafe { … } }`) is the
    /// unsafe context of the site: its statements fit the code, and the output names this rule
    /// (R129-1). Each other `unsafe` block is code: an `unsafe` block of the code (for example a
    /// new block around one call) fits only an `unsafe` block at the same place of the closure.
    /// A statement with no site names the nearest place and the first token of the closure that
    /// does not fit (R129-2).
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod before { pub mod shop { pub unsafe fn read(p: *const u32) -> u32 { unsafe { *p } } } }
    /// # mod after { pub mod shop { pub unsafe fn read_one(p: *const u32) -> u32 { unsafe { *p + 1 } } } }
    /// /// The code `let v = read(p);` is inside a large `unsafe` block of the function.
    /// fn read_one(s: &mut Step) {
    ///     s.rewritten(
    ///         |p: *const u32| unsafe { before::shop::read(p) },
    ///         |p: *const u32| unsafe { after::shop::read_one(p) },
    ///         "Each read adds one.",
    ///     );
    /// }
    /// # fn main() {}
    /// ```
    ///
    /// **The limit of a closure.** An operation whose two operands can change their order (`+`,
    /// `*`, `&`, `|`, `^`, `==`, `!=`) gives two forms when one operand is a hole. A closure can
    /// have at most 4 such operations with a hole; with more, the statement is `false` with the
    /// cause "the closure has more than 4 symmetric operations". Split such code into two
    /// statements, or put a constant in place of a hole.
    ///
    /// **What the output shows.** Each site with its binding, the case table in short form, the
    /// result, the judgment, and the lines that only this statement explains.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod before { pub mod shop { pub fn fee(x: u32) -> u32 { x / 10 } } }
    /// # mod after { pub mod shop {
    /// #     pub fn fee(x: u32) -> u32 { x / 10 }
    /// #     pub fn low_fee(x: u32) -> u32 { x / 20 }
    /// # } }
    /// /// A customer with a card pays the low fee.
    /// fn card_fee(s: &mut Step) {
    ///     s.rewritten(
    ///         |x: u32| before::shop::fee(x),
    ///         |x: u32, card: bool| if card { after::shop::low_fee(x) } else { after::shop::fee(x) },
    ///         "The new code reads `card`; with no card the fee stays the same.",
    ///     );
    /// }
    /// # fn main() {}
    /// ```
    ///
    /// A generic form with a type hole:
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// /// A missing value gives the default value of its type.
    /// fn or_default<T: Default>(s: &mut Step) {
    ///     s.rewritten(
    ///         |o: Option<T>| match o {
    ///             Some(v) => v,
    ///             None => T::default(),
    ///         },
    ///         |o: Option<T>| o.unwrap_or_default(),
    ///         "`unwrap_or_default` says the same in one call.",
    ///     );
    /// }
    /// # fn main() {}
    /// ```
    ///
    /// A path of an item behind a feature that the step checks (`semilla step … --features
    /// fast`):
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod before { pub mod shop { pub mod fast { pub fn sum(a: u32, b: u32) -> u32 { a.wrapping_add(b) } } } }
    /// # mod after { pub mod shop { pub mod fast { pub fn sum(a: u32, b: u32) -> u32 { a.saturating_add(b) } } } }
    /// /// The fast sum stops at the largest value.
    /// fn fast_sum(s: &mut Step) {
    ///     s.rewritten(
    ///         |a: u32, b: u32| a.wrapping_add(b),
    ///         |a: u32, b: u32| a.saturating_add(b),
    ///         "A sum that overflows gives `u32::MAX`, not a small value.",
    ///     );
    /// }
    /// # fn main() {}
    /// ```
    pub fn rewritten<Old, New>(&mut self, old: Old, new: New, why: &str) {
        let _ = (old, new, why);
    }

    /// The same statement as [`Step::rewritten`], with its sites only in the item `at`.
    ///
    /// **What it means.** One conversion of code in one item. Use it when the same old form
    /// changes in other items in another way, or to make the statement narrow.
    ///
    /// **What Semilla checks.** The rules of [`Step::rewritten`], with each site in `at`. The item
    /// `at` is a path (`after::shop::total`).
    ///
    /// **What the output shows.** The same block as [`Step::rewritten`].
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod before { pub mod shop { pub fn fee(x: u32) -> u32 { x / 10 } pub fn web(x: u32) -> u32 { fee(x) } } }
    /// # mod after { pub mod shop {
    /// #     pub fn fee(x: u32) -> u32 { x / 10 }
    /// #     pub fn low_fee(x: u32) -> u32 { x / 20 }
    /// #     pub fn web(x: u32) -> u32 { low_fee(x) }
    /// # } }
    /// /// The web shop pays the low fee.
    /// fn web_fee(s: &mut Step) {
    ///     s.rewritten_in(
    ///         after::shop::web,
    ///         |x: u32| before::shop::fee(x),
    ///         |x: u32| after::shop::low_fee(x),
    ///         "Only the web shop gets the low fee.",
    ///     );
    /// }
    /// # fn main() {}
    /// ```
    pub fn rewritten_in<At, Old, New>(&mut self, at: At, old: Old, new: New, why: &str) {
        let _ = (at, old, new, why);
    }

    /// The type `Old` becomes the type `New`; the closure converts an old value to a new value.
    ///
    /// **What it means.** A change of the shape of the data: a tuple becomes a struct, a field
    /// is added, removed, or has a new type. The closure says which old part becomes which new
    /// part.
    ///
    /// **What Semilla checks.** The pair of types (design 103): the field table of the conversion
    /// (each field of the new type maps an old field, or is new, or is computed), and each use of
    /// the old type whose new code is only the conversion ("follows"). A conversion that does
    /// not fit the two types is `false`, with the cause. Give the new type as the return type of
    /// the closure (`-> after::shop::Bits<I>`) when the body does not name it, and the type holes
    /// as generic parameters of the group.
    ///
    /// **What the output shows.** The two types, the count of the field lines and of the nodes
    /// that follow, the result, and the lines that only this statement explains.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod before { pub mod shop { pub struct Pair(pub u32, pub u32); } }
    /// # mod after { pub mod shop { pub struct Span { pub start: u32, pub end: u32 } } }
    /// /// A span names its two ends.
    /// fn span(s: &mut Step) {
    ///     s.reshaped(
    ///         |old: before::shop::Pair| after::shop::Span { start: old.0, end: old.1 },
    ///         "The tuple becomes a struct with named fields.",
    ///     );
    /// }
    /// # fn main() {}
    /// ```
    ///
    /// **The other direction** (design 106, R106.3-3). When the old type holds references to the
    /// fields of the new type (a view that goes away), no closure makes the new value from the
    /// old value. Give the closure from a reference to the new value to the old value, with the
    /// lifetime as a generic parameter of the group. Each field line says "maps, through a
    /// borrow", and a moved method whose only difference is the access through the reference is
    /// equal code under the maps.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod before { pub mod shop { pub struct View<'a> { pub items: &'a mut Vec<u32>, pub count: &'a mut usize } } }
    /// # mod after { pub mod shop { pub struct Core { pub items: Vec<u32>, pub count: usize } } }
    /// /// The view of the two fields goes away: its methods are methods of `Core`.
    /// fn view<'a>(s: &mut Step) {
    ///     s.reshaped(
    ///         |new: &'a mut after::shop::Core| before::shop::View { items: &mut new.items, count: &mut new.count },
    ///         "The view of two fields goes away.",
    ///     );
    /// }
    /// # fn main() {}
    /// ```
    pub fn reshaped<Old, New>(&mut self, convert: impl Fn(Old) -> New, why: &str) {
        let _ = (convert, why);
    }

    /// The item, the test, the file, or the manifest key `what` is new: it has no old partner.
    ///
    /// **What it means.** New code with no counterpart in the old tree, with its members (for a
    /// type: its fields and its impl blocks).
    ///
    /// **What Semilla checks.** The thing is in the new tree and not in the old tree; else the
    /// statement is `false`, with the cause. A string names a file (`"tests/clamp.rs"`), a
    /// manifest key (`"Cargo.toml: dependencies.serde"`), or an item path of the syntax tree (a
    /// module, a test function, an `impl` block).
    ///
    /// A member of an item is a thing too: a field (`|p: &after::shop::Point| p.y`, or the string
    /// `"shop::Point.y"`), a variant (`after::shop::Shape::Line`), an associated item, a
    /// parameter of a function (the string `"shop::scale/sig/param[k]"`: the path of the
    /// function, then `/sig/param[` and the name of the parameter). With `removed`, the closure
    /// of a field takes the old type (`|p: &before::shop::Point| p.y`). A statement that holds
    /// states the code of the member; the code that a derive or another macro makes from it
    /// follows (a consequence). A use of the member in another item (a struct literal, a
    /// pattern, a `match` arm, a call) is an edit of its own: state it with its own statement.
    ///
    /// **What the output shows.** The lines that only this statement explains, and the result.
    ///
    /// Semilla derives most added items alone. Use it to give the reason, or for an added item
    /// that Semilla shows in the remaining diff.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod after { pub mod shop { pub fn clamp(x: u32) -> u32 { x.min(100) } } }
    /// /// The limit of an input.
    /// fn limit(s: &mut Step) {
    ///     s.added(after::shop::clamp, "The new limit of an input.");
    ///     s.added("tests/clamp.rs", "Tests of the limit.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn added<What>(&mut self, what: What, why: &str) {
        let _ = (what, why);
    }

    /// The item, the test, the file, or the manifest key `what` is gone: it has no new partner.
    ///
    /// **What it means.** Old code with no counterpart in the new tree.
    ///
    /// **What Semilla checks.** The thing is in the old tree and not in the new tree; else the
    /// statement is `false`, with the cause. A path starts with `before::`.
    ///
    /// **What the output shows.** The lines that only this statement explains, and the result.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod before { pub mod shop { pub fn legacy(x: u32) -> u32 { x } } }
    /// /// The old API goes.
    /// fn cleanup(s: &mut Step) {
    ///     s.removed(before::shop::legacy, "No caller uses it.");
    ///     s.removed("Cargo.toml: dependencies.colors", "No code uses this dependency.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn removed<What>(&mut self, what: What, why: &str) {
        let _ = (what, why);
    }

    /// The reason for a spotlight of Semilla: `key` is the key that the spotlight prints (an
    /// item path, a file, or `kind:KIND` for each spotlight of one kind).
    ///
    /// **What it means.** A spotlight is a proposal of Semilla with its cause (a new attribute,
    /// a changed build input, code that no checked configuration compiles). The reason confirms
    /// it. A spotlight with no reason never rejects a step: its lines are "proposed by Semilla".
    ///
    /// **What Semilla checks.** Nothing of the reason: it is the text for the reviewer, the same
    /// as the option `--reason 'KEY=WHY'`. A key that no spotlight of the step has gets a note.
    /// A reason is a text (R130-2): use it only for a spotlight of a file that is not Rust code. On
    /// Rust code it is not a statement of the language (the result `removed`, R130-1, R130-18):
    /// the step keeps no text, and the spotlight stays a proposal of Semilla, with the form of
    /// its edit.
    ///
    /// **What the output shows.** The spotlight with the reason; its lines of a file that is not
    /// Rust code in the group "stated" (`sentence only`).
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// /// The build gets a new feature gate.
    /// fn gate(s: &mut Step) {
    ///     s.reason_for("kind:cfg-attribute", "The fast path builds only with the feature `fast`.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn reason_for(&mut self, key: &str, why: &str) {
        let _ = (key, why);
    }

    /// A change that no form can state: the writer marks the place and proposes the construct
    /// that the language needs (R130-4).
    ///
    /// **What it means.** The place `item` has an edit that no method of this list can state (for
    /// example the rules of a `macro_rules!`, the input of a macro call). `what` says what the new form must
    /// be able to say. The proposals are the input for the next forms of the language.
    ///
    /// **What Semilla checks.** The place is present in a tree and has an edit (else `false`).
    /// Semilla never states and never checks its lines, and it never rejects a step for it.
    ///
    /// **What the output shows.** The result `new construct`; its lines in the group `no form (a
    /// new construct is proposed by the agent): C` of the count line (not "stated", not "for
    /// Semilla"); and the line `aN new construct on PLACE: …; the construct: WHAT`.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// /// The macro takes a second form.
    /// fn rules(s: &mut Step) {
    ///     s.new_construct(
    ///         "shop::square",
    ///         "a new rule of a `macro_rules!`: `($x:expr, $y:expr) => …` in `shop::square!`",
    ///         "The macro squares two values.",
    ///     );
    /// }
    /// # fn main() {}
    /// ```
    pub fn new_construct<Item>(&mut self, item: Item, what: &str, why: &str) {
        let _ = (item, what, why);
    }

    /// The head of the item `item` changes from `old` to `new` (R132-1).
    ///
    /// **What it means.** The head of an item is the item with no body and no doc comment: the
    /// attributes, the visibility, and the signature of a function (no block); the head of a
    /// struct, an enum, a trait, an impl block, or a module (no fields, variants, or items); the
    /// full item when it has no body (a constant with its value, a static, a type alias, a `use`
    /// line). `old` and `new` are the two heads as Rust code in a string. A `…` in a head is a
    /// hole: it stands for a run of tokens that is the same on the two sides.
    ///
    /// **What Semilla checks.** The tokens of `old` are the tokens of the head of the item in the
    /// old tree, and the tokens of `new` are the tokens of its head in the new tree (space,
    /// comments, and a comma before a closing bracket do not count). Each hole takes the same
    /// tokens on the two sides. `item` is a path, or a string: an item path of the tree (also of a
    /// test target: `"shop (test \"api\")::check"`), a file, or a module; for a file or a module,
    /// the item can have another path in the two trees (a `use` line), and its old head is not in
    /// the new tree. Else the statement is `false`, with the heads of the item.
    ///
    /// **What the output shows.** The two heads, the result, and the lines of the two heads as
    /// lines stated by a form.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod after { pub mod shop { pub fn total(x: u64) -> u64 { x } } }
    /// /// The total takes a wide value.
    /// fn wide(s: &mut Step) {
    ///     s.head_changed(after::shop::total, "pub fn total(x: u32) -> u32", "pub fn total(x: u64) -> u64", "A cart can hold more items.");
    ///     s.head_changed("src/lib.rs", "use std::fmt;", "use std::{fmt, io};", "The cart writes to a stream.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn head_changed<Item>(&mut self, item: Item, old: &str, new: &str, why: &str) {
        let _ = (item, old, new, why);
    }

    /// A body of `scope` gets the statements `code` (R132-3).
    ///
    /// **What it means.** A run of statements (and the tail expression of a block, if it is the
    /// last part of the run) that a body of the new tree has more times than the same body of the
    /// old tree. `scope` is an item, a file, or a module: one statement states the same new
    /// statements in each body of the scope. `code` is the statements as Rust code in a string.
    ///
    /// **What Semilla checks.** The tokens of `code` are the tokens of a run of statements of one
    /// block of a body of the scope in the new tree, and the same item of the old tree has that
    /// run fewer times (a new item is [`Step::added`]). Else `false`, with the cause.
    ///
    /// **What the output shows.** The bodies, the result, and the lines of each new run as lines
    /// stated by a form.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod after { pub mod shop { pub fn total(x: u32) -> u32 { x } } }
    /// /// The total logs its input.
    /// fn log(s: &mut Step) {
    ///     s.inserted_in(after::shop::total, "log::debug!(\"total of {x}\");", "The log shows each total.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn inserted_in<Scope>(&mut self, scope: Scope, code: &str, why: &str) {
        let _ = (scope, code, why);
    }

    /// A body of `scope` loses the statements `code` (R132-3).
    ///
    /// **What it means.** The reverse of [`Step::inserted_in`]: a run of statements that a body of
    /// the old tree has more times than the same body of the new tree.
    ///
    /// **What Semilla checks.** The tokens of `code` are the tokens of a run of statements of a
    /// body of the scope in the old tree, and the same item of the new tree has that run fewer
    /// times (a removed item is [`Step::removed`]). Else `false`, with the cause.
    ///
    /// **What the output shows.** The bodies, the result, and the lines of each run in the old
    /// tree.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod before { pub mod shop { pub fn total(x: u32) -> u32 { x } } }
    /// /// The total does not log.
    /// fn quiet(s: &mut Step) {
    ///     s.deleted_in(before::shop::total, "println!(\"{x}\");", "The log was noise.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn deleted_in<Scope>(&mut self, scope: Scope, code: &str, why: &str) {
        let _ = (scope, code, why);
    }

    /// The body of the item `item` changes from `old` to `new` (R132-7).
    ///
    /// **What it means.** The body of an item (the block of a function; the fields, variants, or
    /// items of a type, a trait, an impl block, or a module) as Rust code in a string, in the two
    /// trees. A `…` is a hole: it stands for a run of tokens that is the same on the two sides,
    /// so a statement that keeps its text under a new condition is a hole. Use it when the pair of
    /// code of [`Step::rewritten_in`] cannot state the edit (a large rewrite).
    ///
    /// **What Semilla checks.** The item has the same path in the two trees; the tokens of `old`
    /// are the tokens of its old body and the tokens of `new` are the tokens of its new body (space
    /// and comments do not count); hole k takes the same tokens on the two sides. Else `false`.
    ///
    /// **What the output shows.** The result and the lines of the two bodies as lines stated by a
    /// form.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod after { pub mod shop { pub fn total(x: &[u32]) -> u32 { x.iter().sum() } } }
    /// /// The total of an empty cart is not written.
    /// fn guard(s: &mut Step) {
    ///     s.body_changed(
    ///         after::shop::total,
    ///         "{ let total = … ; write!(out, \"{total}\").unwrap(); total }",
    ///         "{ let total = … ; if total > 0 { write!(out, \"{total}\").unwrap(); } total }",
    ///         "An empty cart writes nothing.",
    ///     );
    /// }
    /// # fn main() {}
    /// ```
    pub fn body_changed<Item>(&mut self, item: Item, old: &str, new: &str, why: &str) {
        let _ = (item, old, new, why);
    }

    /// The doc text of `item` gets doc tests (R132-6).
    ///
    /// **What it means.** A doc test is code of a code block of a doc comment that `cargo test
    /// --doc` compiles and runs. `item` is an item, or a module for its inner doc text (`//!`).
    ///
    /// **What Semilla checks.** The doc test record of rustdoc of each tree (R123-13): the item has
    /// doc tests in the new tree only. Else `false`, with what the record shows.
    ///
    /// **What the output shows.** The result and the doc lines of the item as lines stated by a
    /// form.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod after { pub mod shop { pub fn total(x: u32) -> u32 { x } } }
    /// /// The total has an example.
    /// fn example(s: &mut Step) {
    ///     s.doc_test_added(after::shop::total, "The example shows the total of one item.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn doc_test_added<Item>(&mut self, item: Item, why: &str) {
        let _ = (item, why);
    }

    /// The doc tests of `item` change (R132-6).
    ///
    /// **What it means.** A doc test of the item has another code or other attributes in the new
    /// tree (a doc test that only moves is the same doc test).
    ///
    /// **What Semilla checks.** The doc test record of rustdoc of each tree: the item has doc
    /// tests in the two trees, and they differ. Else `false`.
    ///
    /// **What the output shows.** The result and the doc lines of the item.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod after { pub mod shop { pub fn total(x: u32) -> u32 { x } } }
    /// /// The example uses the new name.
    /// fn example(s: &mut Step) {
    ///     s.doc_test_changed(after::shop::total, "The example calls the new function.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn doc_test_changed<Item>(&mut self, item: Item, why: &str) {
        let _ = (item, why);
    }

    /// The doc text of `item` loses its doc tests (R132-6).
    ///
    /// **What it means.** The reverse of [`Step::doc_test_added`]: the item has doc tests only in
    /// the old tree.
    ///
    /// **What Semilla checks.** The doc test record of rustdoc of each tree: the item has doc
    /// tests in the old tree only. Else `false`.
    ///
    /// **What the output shows.** The result and the doc lines of the item.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// # mod after { pub mod shop { pub fn total(x: u32) -> u32 { x } } }
    /// /// The example goes to the guide.
    /// fn example(s: &mut Step) {
    ///     s.doc_test_removed(after::shop::total, "The guide has the example now.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn doc_test_removed<Item>(&mut self, item: Item, why: &str) {
        let _ = (item, why);
    }

    /// The dependency `name` is new in a manifest of the step (R130-3).
    ///
    /// **What it means.** A dependency (of each kind: normal, dev, build, and of each target) that
    /// the old manifest does not have. `name` is the key of the dependency (`"serde"`), or the
    /// manifest and the key for one manifest of a workspace (`"crates/shop/Cargo.toml: serde"`).
    ///
    /// **What Semilla checks.** The facts of the two parsed manifests: the dependency is in the new
    /// manifest and not in the old one. Else the statement is `false`, with the fact of the same
    /// name (for example "the dependency `serde` is changed in `Cargo.toml` (not added)").
    ///
    /// **What the output shows.** The fact, the result, and the lines of the dependency as lines
    /// stated by a form.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// /// The cart is a JSON text now.
    /// fn json(s: &mut Step) {
    ///     s.dependency_added("serde_json", "The cart writes JSON.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn dependency_added(&mut self, name: &str, why: &str) {
        let _ = (name, why);
    }

    /// The dependency `name` is gone from a manifest of the step (R130-3).
    ///
    /// **What it means.** A dependency that the new manifest does not have.
    ///
    /// **What Semilla checks.** The dependency is in the old manifest and not in the new one; else
    /// `false`, with the fact of the same name.
    ///
    /// **What the output shows.** The fact, the result, and the lines of the dependency.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// /// No code uses colors.
    /// fn cleanup(s: &mut Step) {
    ///     s.dependency_removed("colors", "No code uses this dependency.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn dependency_removed(&mut self, name: &str, why: &str) {
        let _ = (name, why);
    }

    /// The dependency `name` changes in a manifest of the step (R130-3).
    ///
    /// **What it means.** A dependency of the two manifests with another value: the version, the
    /// features, `optional`, `default-features`, the source, the kind (normal, dev, build), or the
    /// target.
    ///
    /// **What Semilla checks.** The two parsed manifests have the dependency with different values;
    /// else `false`. The check gives each changed value (`kind normal: version "1" → "2"`).
    ///
    /// **What the output shows.** The fact with its changed values, the result, and the lines of
    /// the dependency in the two manifests.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// /// The new log version has the macro `log_enabled`.
    /// fn log(s: &mut Step) {
    ///     s.dependency_changed("log", "The code uses `log_enabled`.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn dependency_changed(&mut self, name: &str, why: &str) {
        let _ = (name, why);
    }

    /// The feature `name` is new in the `[features]` table of a manifest of the step (R130-3).
    ///
    /// **What it means.** A feature that the old manifest does not have.
    ///
    /// **What Semilla checks.** The feature is in the new manifest and not in the old one; else
    /// `false`, with the fact of the same name.
    ///
    /// **What the output shows.** The fact, the result, and the lines of the feature.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// /// The fast path is optional.
    /// fn fast(s: &mut Step) {
    ///     s.feature_added("fast", "The fast sum builds only with this feature.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn feature_added(&mut self, name: &str, why: &str) {
        let _ = (name, why);
    }

    /// The feature `name` is gone from the `[features]` table of a manifest of the step (R130-3).
    ///
    /// **What it means.** A feature that the new manifest does not have.
    ///
    /// **What Semilla checks.** The feature is in the old manifest and not in the new one; else
    /// `false`, with the fact of the same name.
    ///
    /// **What the output shows.** The fact, the result, and the lines of the feature.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// /// The slow path goes.
    /// fn slow(s: &mut Step) {
    ///     s.feature_removed("slow", "No build uses it.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn feature_removed(&mut self, name: &str, why: &str) {
        let _ = (name, why);
    }

    /// The feature `name` has another list in the `[features]` table of a manifest (R130-3).
    ///
    /// **What it means.** A feature of the two manifests that turns on another list of features
    /// and optional dependencies.
    ///
    /// **What Semilla checks.** The two parsed manifests have the feature with different lists;
    /// else `false`. The check gives the two lists.
    ///
    /// **What the output shows.** The fact, the result, and the lines of the feature.
    ///
    /// ```
    /// # extern crate semilla_intent_prelude as semilla_intent;
    /// # use semilla_intent::prelude::*;
    /// /// The fast path logs.
    /// fn fast(s: &mut Step) {
    ///     s.feature_changed("fast", "The feature turns on `log`.");
    /// }
    /// # fn main() {}
    /// ```
    pub fn feature_changed(&mut self, name: &str, why: &str) {
        let _ = (name, why);
    }
}

/// The prelude: each item of this crate.
pub mod prelude {
    pub use crate::Step;
    pub use crate::{
        Effects, assume, change, contract, different, effects, extract, inlined, invariant, lemma, loop_relation, moved, new, old, panics,
        panics_with, relation, removed, rename, returns, rewrite, same, same_effects, same_item, same_outcome,
    };
    pub use crate::{intent, loop_state};
}
