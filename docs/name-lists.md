# The registry of the name lists

Batch 10n (design 65.5, R65.5-1). Each name list of `crates/*/src` (a constant `&[&str]` or `[&str; N]`, and each `matches!` with three or more text patterns) has a row here with its reason. The test `crates/semilla/tests/names.rs` fails for a list with no row and for a row with no list.

The kinds of a reason:

- `language`: a fact of the Rust language (keywords, tokens, built-in attributes, the prelude).
- `tool`: a fact of a tool (cargo, git, rustc, rustdoc, the model of the check, the own data and options of Semilla). An allow list whose missing name gives the safe result is here too.
- `default mode`: an approximation of the default mode, which has no data of the compiler. The reason names the rule of the compiled mode.

The decisions of batch 10n for each list of the audit are in design 65.3 and 65.4. Batch 11b (design 70) removed `STD_FACADE`: the trait reference of the compiler identifies an impl (R70.2-1, part d).

| File | List | Kind | Reason |
|---|---|---|---|
| `crates/semilla-core/src/names.rs` | `const IMPLICIT_TRAITS` | language | the traits that the compiler calls with no call in the text (lang items `Drop`, `Deref`, `DerefMut`); the shared list (R65.4-1); the compiled mode: the MIR of the drop glue and of each call |
| `crates/semilla-core/src/names.rs` | `const STD_CRATES` | language | the crates of the standard library (a fact of the tool chain); the shared list of the verifier; the driver asks the compiler for the crates of the sysroot (R65.3-1) |
| `crates/semilla-core/src/front.rs` | `fn add_exports "u"` | tool | the marks of the front end record of the driver for a name of an import (`u` a `use` line, `g` a glob import, `e` an `extern crate` line; the own data of Semilla, R114-6) |
| `crates/semilla-core/src/ops.rs` | `const RETIRED` | tool | the names of the claim operations that Semilla does not accept any more (its own options) |
| `crates/semilla-core/src/report.rs` | `const CAUSES` | tool | the names of the evidence rules of Semilla (its own data) |
| `crates/semilla-core/src/report.rs` | `const FILLED_GROUPS` | tool | the names of the groups of the report (its own data) |
| `crates/semilla-core/src/report.rs` | `const ENTRY_SECTIONS` | tool | the names of the sections of the one list of the entries of design 90 (its own data) |
| `crates/semilla-intent/src/lib.rs` | `fn cfg_expr "all"` | language | the operators of a `cfg` predicate (`all`, `any`, `not`) of the Rust reference; the option `cfg = "…"` of a claim (design 67) |
| `crates/semilla-intent/src/heads.rs` | `const OPTIONS` | tool | the options of a claim attribute of the intent language (`cfg`, `reason`, `except`; the own data of Semilla: its language, design 78), for the fix of a wrong option name |
| `crates/semilla-intent/src/prelude.rs` | `const EXCEPT` | tool | the observations of `except = […]` that the check of the intent language knows (the own data of Semilla: its language, design 67); each other name gives "claimed" (the safe side) |
| `crates/semilla-mir/src/config.rs` | `const FREE_ALIASES` | tool | type aliases of the standard library with one definition and no `cfg` in the source of the pinned tool chain; the driver cannot see the `cfg` of another crate; an alias outside the list is opaque (the safe side) |
| `crates/semilla-mir/src/config.rs` | `const NOT_CONFIG` | tool | the built-in macros of the compiler (`#[rustc_builtin_macro]`) whose value is a file or a place, not the build configuration: no spotlight, the value stays opaque (never a proof); the names are the built-in names of the compiler |
| `crates/semilla-mir/src/config.rs` | `const PURE_BUILTIN` | tool | the built-in macros of the compiler whose value comes only from their input; each other built-in macro is not configuration-free (an allow list: the safe side) |
| `crates/semilla-mir/src/config.rs` | `fn is_fixed_int_const "MIN"` | language | the associated constants `MIN`, `MAX`, and `BITS` of the integer types with a fixed width have one value in each build |
| `crates/semilla-mir/src/effects.rs` | `const PURE_INTRINSICS` | tool | the intrinsics of the compiler with no effect; the compiler has no mark of purity, and an intrinsic outside the list is the world (the safe side) |
| `crates/semilla-mir/src/effects.rs` | `fn drop_is_free "std::vec::Vec"` | tool | `Vec`, `String`, and `Box` of the global allocator own their memory and only free it; the compiler has no mark for a destructor that only frees owned memory (`#[may_dangle]` is not one: `Rc` has it and writes a shared count); each other type with drop glue is the world (the safe side) |
| `crates/semilla-mir/src/ir.rs` | `fn modeled "core::option::Option"` | tool | the types of the standard library that the model of the check has (`Option`, `Result`, `Ordering`, `ControlFlow`, `Range`); each other type of the standard library is opaque |
| `crates/semilla-mir/src/main.rs` | `const TRACKED_ENV` | tool | the environment variables of the driver itself |
| `crates/semilla-mir/src/main.rs` | `fn inherited_checks ""` | tool | the texts of a true value of an environment variable of Semilla |
| `crates/semilla-mir/src/parts.rs` | `const NAMES` | tool | the words of the parts of the time of the driver in its timing line (R93.5-1; the own data of Semilla: the driver and its reader in Semilla read the words, and a word changes no record) |
| `crates/semilla-mir/src/rival.rs` | `const KEEP` | tool | the names of the fields of a record of the driver that the rival check keeps (its own data) |
| `crates/semilla-mir/src/term.rs` | `fn rvalue "eq"` | language | the comparison operators of the MIR (`eq`, `le`, `ge`) with a symmetric form |
| `crates/semilla-normal/src/cargo.rs` | `fn run_check_once "n0"` | tool | the levels of the compiled check of Semilla (its own data) |
| `crates/semilla-normal/src/cargo/units.rs` | `fn is_library "lib"` | tool | the target kinds of the unit graph of cargo that a crate can depend on (`lib`, `rlib`, `proc-macro`; the data of cargo, R126-1) |
| `crates/semilla-normal/src/elements.rs` | `const SYMMETRIC` | language | the MIR operators whose two operands can swap (`Add`, `Mul`, `Eq`, …) |
| `crates/semilla-normal/src/elements.rs` | `fn diff_inner "return"` | language | the MIR terminators that end a body (`return`, `resume`, `unreachable`) |
| `crates/semilla-normal/src/transform.rs` | `const BORROWS` | tool | the texts of a borrow in the canonical MIR text of the driver (`&shared`, `&mut`, `&raw Mut`, `reborrow Mut`, …): a mention of a local after one of them is a borrow (design 94) |
| `crates/semilla-normal/src/transform.rs` | `const PRIMITIVES` | language | the primitive types of the language (`bool`, `char`, `str`, the integers, the floats): a generic parameter with such a name hides the type in the text (R95.3-1), a scalar has no destructor (R95.3-1), and a symmetric operation of an integer, `bool`, or `char` has the order of the printer (R95.6-1) |
| `crates/semilla-normal/src/transform.rs` | `fn class "return"` | language | the MIR terminators that jump with no value (`return`, `resume`, `unreachable`, `abort`): a part of a new order that is a jump depends on each other part (R94.4-3) |
| `crates/semilla-normal/src/sandbox.rs` | `const SYSTEM_READ` | tool | the system folders that the sandbox lets a build read |
| `crates/semilla-syntax/src/diff.rs` | `fn apply_fields "if"` | language | the keywords of the Rust language |
| `crates/semilla-syntax/src/diff.rs` | `fn same_kind "let"` | tool | the kinds of the statement nodes of the syntax tree of Semilla |
| `crates/semilla-syntax/src/flow.rs` | `fn block "if"` | language | the block expressions of the Rust language (the node kinds of the syntax tree) |
| `crates/semilla-syntax/src/flow.rs` | `fn block "return"` | language | the jump expressions of the Rust language |
| `crates/semilla-syntax/src/flow.rs` | `fn returns_error "closure"` | language | the expressions that start a new body (a closure, an `async` block) |
| `crates/semilla-syntax/src/load.rs` | `fn load_packages "lib"` | tool | the target kinds of cargo |
| `crates/semilla-syntax/src/metadata.rs` | `fn path_kind "bin"` | tool | the target kinds of cargo that are not a library (`bin`, `test`, `example`, `bench`, `custom-build`) |
| `crates/semilla-syntax/src/load.rs` | `fn module_dir "lib"` | language | the module files that own their folder (`lib.rs`, `main.rs`, `mod.rs`) |
| `crates/semilla-syntax/src/mapper.rs` | `const KEYWORDS` | language | the keywords of the Rust language |
| `crates/semilla-syntax/src/mapper.rs` | `fn pattern_names "("` | language | the tokens after a name that make it a path or a call, not a binding |
| `crates/semilla-syntax/src/sites.rs` | `fn keyword "as"` | language | the keywords of the Rust language |
| `crates/semilla-syntax/src/sites.rs` | `fn lex "r"` | language | the prefixes of the raw and byte string literals of the Rust language |
| `crates/semilla-syntax/src/sites.rs` | `fn places "fn"` | language | the item keywords of the Rust language |
| `crates/semilla-syntax/src/tree.rs` | `const BLOCK_LIKE` | tool | the kinds of the block nodes of the syntax tree of Semilla |
| `crates/semilla-syntax/src/tree.rs` | `fn display_tokens "r"` | language | the prefixes of the raw and byte string literals of the Rust language |
| `crates/semilla-syntax/src/tt.rs` | `const COMPOUND` | language | the compound punctuation tokens of the Rust language |
| `crates/semilla-syntax/src/tt.rs` | `const SHIFTS` | language | the shift tokens of the Rust language |
| `crates/semilla-syntax/src/tt.rs` | `fn build "("` | language | the open delimiters of the Rust language |
| `crates/semilla-syntax/src/tt.rs` | `fn flat_layout "("` | language | the open delimiters of the Rust language |
| `crates/semilla-syntax/src/tt.rs` | `fn flat_layout ")"` | language | the close delimiters of the Rust language |
| `crates/semilla-syntax/src/tt.rs` | `fn joins "("` | language | the delimiters of the Rust language |
| `crates/semilla-ui/src/api.rs` | `fn path "1"` | tool | the texts of a true value of an option of the review server |
| `crates/semilla-ui/src/search.rs` | `const KEYS` | tool | the keys of the search of the review page (its own options) |
| `crates/semilla-verify/src/records.rs` | `fn test_target_file "test"` | tool | the target kinds of `cargo metadata` whose code is a test, a bench, or an example (`test`, `bench`, `example`; R114-8) |
| `crates/semilla-verify/src/agent.rs` | `fn plain_names "self"` | language | the keywords that are not names of items (`self`, `true`, `false`, `_`) |
| `crates/semilla-verify/src/astmap/fit.rs` | `fn type_path "mut"` | language | the words of Rust before the path of a type (`mut`, `dyn`, `impl`); the path of a type of a hole and of a parameter has no such word (R110.3-7) |
| `crates/semilla-verify/src/astmap/types.rs` | `fn names_new "crate"` | language | the path keywords of Rust (`crate`, `self`, `super`) before the parts of a path of the new type; the syntax site of a stated pair of types (R106.20-1); pass B gives the definitions |
| `crates/semilla-verify/src/checks.rs` | `fn check_add_statement "let"` | tool | the kinds of the statement nodes of the syntax tree of Semilla |
| `crates/semilla-verify/src/checks.rs` | `fn check_add_statement "return"` | language | the jump expressions of the Rust language |
| `crates/semilla-verify/src/checks.rs` | `fn check_compound "add-arm"` | tool | the names of the claim operations of Semilla (its own options) |
| `crates/semilla-verify/src/checks.rs` | `fn check_compound "for"` | language | the loop expressions of the Rust language |
| `crates/semilla-verify/src/checks.rs` | `fn check_wrap_expression "call"` | tool | the kinds of the expression nodes of the syntax tree of Semilla |
| `crates/semilla-verify/src/checks.rs` | `fn declares "fn"` | language | the item keywords of the Rust language |
| `crates/semilla-verify/src/checks.rs` | `fn names_owner "crate"` | language | the path keywords of the Rust language (`crate`, `self`, `super`) |
| `crates/semilla-verify/src/diffmap.rs` | `fn node_kind "body"` | tool | the parts of the facts of Semilla that are not the rename or the move of an item (a renamed local, a renamed parameter, a change of the compiled code with no edit; its own data, design 90) |
| `crates/semilla-verify/src/diffmap/control.rs` | `fn guard "then"` | tool | the roles of the anchor paths of Semilla for the blocks of a branch, a loop, and an arm; each other role of an enclosing node is a head (the safe result: no guarantee, R111.1-1) |
| `crates/semilla-verify/src/facts.rs` | `const DOC_PAGE_KEYS` | tool | the keys of `doc(…)` of rustdoc that change only the doc pages |
| `crates/semilla-verify/src/facts.rs` | `fn attribute_macro "derive"` | language | the attributes of the language that read the item and are no attribute macro (`derive`, `repr`, `cfg`, `cfg_attr`); each other name that is not a built-in attribute of the shared list (R65.4-1) can be an attribute macro (R65.9-2); with the name record, an attribute that the compiler keeps on the item (a derive helper, a tool attribute) is no macro (R70.2-1, part f) |
| `crates/semilla-verify/src/facts.rs` | `fn is_fact_edit "struct"` | tool | the kinds of the item nodes of the syntax tree of Semilla |
| `crates/semilla-verify/src/facts.rs` | `fn marks_of "r"` | language | the prefixes of the raw and byte string literals of the Rust language |
| `crates/semilla-verify/src/facts.rs` | `fn members_fact "struct"` | tool | the kinds of the item nodes of the syntax tree of Semilla |
| `crates/semilla-verify/src/facts.rs` | `fn reordered "struct"` | tool | the kinds of the item nodes of the syntax tree of Semilla |
| `crates/semilla-verify/src/files.rs` | `const DESCRIPTIVE` | default mode | the package keys of cargo that do not change the build; a key that the code reads through `CARGO_PKG_<KEY>` is a build input (R65.3-5, a scan of the text); the compiled mode: a changed expansion with the source "the environment variable" (R65.1-2) |
| `crates/semilla-verify/src/files.rs` | `fn dependency "dependencies"` | tool | the dependency tables of cargo |
| `crates/semilla-verify/src/files.rs` | `fn is_inert_file "md"` | default mode | the kinds of files that no tool reads to build or to test (docs, texts, images), unless the code reads the file (R65.3-4, a scan of the text); the compiled mode: the files that the compiler reads (R63.9-6, R65.1-2) |
| `crates/semilla-verify/src/files.rs` | `fn is_set_array "workspace.members"` | tool | the array keys of cargo whose order has no meaning |
| `crates/semilla-verify/src/files.rs` | `fn spotlight "package.edition"` | tool | the package keys of cargo that change the build |
| `crates/semilla-verify/src/files.rs` | `fn spotlight "profile"` | tool | the tables of cargo that change the build |
| `crates/semilla-verify/src/hints.rs` | `fn only_local_uses ":"` | language | the tokens after a name in a field or a binding |
| `crates/semilla-verify/src/identity.rs` | `fn name_targets "self"` | language | the path keywords of the Rust language |
| `crates/semilla-verify/src/identity.rs` | `fn without_free_parts "crate"` | language | the visibility path keywords of the Rust language (`pub(crate)`, `pub(in …)`) |
| `crates/semilla-verify/src/lib.rs` | `fn declaration_part "generics"` | tool | the names of the parts of a declaration fact of Semilla (its own data) |
| `crates/semilla-verify/src/lib.rs` | `fn line_counts "add-item"` | tool | the names of the claim operations of Semilla (its own options) |
| `crates/semilla-verify/src/lib.rs` | `fn verify_core "no-io"` | tool | the names of the claim operations of Semilla (its own options) |
| `crates/semilla-verify/src/linediff.rs` | `const REMOVED_ENV` | tool | the environment variables of git that change the repository of a command |
| `crates/semilla-verify/src/methods.rs` | `const SYNTAX_KINDS` | tool | the kinds of statement whose result comes from the syntax trees only, so a compiler error of the intent file gives only their judgment (design 110, R110.1-2, R110.2-5; each other kind needs the compiled intent file, R105.7-3) |
| `crates/semilla-verify/src/methods.rs` | `const KEEPS` | tool | the two labels of the case table of Semilla that keep the behavior (design 105, R105.5-1: `Same` holds when each case has one of them) |
| `crates/semilla-verify/src/opaque.rs` | `const DOC_FEATURES` | tool | the features of the compiler that change only the documentation |
| `crates/semilla-verify/src/opaque.rs` | `const NUMERIC` | language | the numeric types of the Rust language |
| `crates/semilla-verify/src/opaque.rs` | `const PLAIN` | language | the primitive types of the Rust language with no drop code |
| `crates/semilla-verify/src/opaque.rs` | `const PRELUDE_FNS` | default mode | the functions and the variants of the prelude of the standard library (`drop`, `Some`, `None`, `Ok`, `Err`): a call with one of these names can mean the prelude item; the compiled mode compares the MIR of each configuration |
| `crates/semilla-verify/src/opaque.rs` | `const STD_TYPES` | default mode | the types of the standard library that an `impl` under `cfg` can name as its self type, by their short names; the compiled mode compares the MIR of each configuration |
| `crates/semilla-verify/src/opaque.rs` | `const TRUSTED_CRATES` | language | the crates of the standard library (the shared list `STD_CRATES`): their derive names have their meaning; `serde` and `serde_derive` are not on the list any more (R65.3-7) |
| `crates/semilla-verify/src/opaque.rs` | `const WORDS` | language | the keywords and the primitive types of the Rust language: words that are not names of items |
| `crates/semilla-verify/src/owners.rs` | `fn remote_form "path"` | tool | the kinds of the nodes of the syntax tree of Semilla |
| `crates/semilla-verify/src/positions.rs` | `const DELIMITERS` | language | the delimiter tokens of the Rust language |
| `crates/semilla-verify/src/positions.rs` | `fn assign "["` | language | the tokens before an expression in a list |
| `crates/semilla-verify/src/rewrites.rs` | `const STD_CRATES` | tool | the crates of the standard library (`std`, `alloc`, `core`): the printer of the driver gives an item of the standard library the path that the printing crate sees (`std::ops::Range` in the intent crate, `core::ops::Range` in a crate with only `core`), so the checks of a site read the three names as one (design 97, R97.2-4) |
| `crates/semilla-verify/src/rewrites.rs` | `const SYMMETRIC` | language | the MIR operators whose two operands can swap (`Add`, `Mul`, `Eq`, …): the list of `semilla-normal/src/elements.rs` again, for the two orders of the operands of a closure of `#[rewrite]` (design 97, R97.6-1) |
| `crates/semilla-verify/src/scope.rs` | `const PLAIN_TYPES` | tool | the modules of the standard library whose types hold no code (no trait object, no function pointer); a type outside the list can hold code (the safe side) |
| `crates/semilla-verify/src/scope.rs` | `const STD_NO_IO` | default mode | the modules of the standard library with no input or output; each other function of `std` counts as I/O (the safe side); the compiled mode: the effect summary of each call (R64.3-1) |
| `crates/semilla-verify/src/sites.rs` | `fn block_path "crate"` | language | the path keywords of the Rust language (`crate`, `self`, `super`) |
| `crates/semilla-verify/src/sites.rs` | `fn resolve "crate"` | language | the path keywords of the Rust language (`crate`, `self`, `super`) |
| `crates/semilla-verify/src/sites.rs` | `fn use_path "crate"` | language | the path keywords of the Rust language (`crate`, `self`, `super`) |
| `crates/semilla-verify/src/srcconfig.rs` | `const KEYWORDS` | language | the keywords of the Rust language (each edition) |
| `crates/semilla-verify/src/srcconfig.rs` | `const LOCAL` | language | the path keywords of the Rust language (`crate`, `self`, `super`) |
| `crates/semilla-verify/src/views.rs` | `fn text_report_lists "partial"` | tool | the names of the proof kinds of Semilla (its own data) |
| `crates/semilla/src/background.rs` | `const OLD` | tool | the old names of the categories of Semilla, for old stores |
| `crates/semilla/src/app_treeform.rs` | `const NO_CODE` | tool | the kinds of statement of the tree intent file that write only comments and docs (`comment`, `text`, `doc`): their pairs are never the place of a compiled difference (design 140, R140-2) |
| `crates/semilla/src/buildcode.rs` | `fn is_plain_manifest_key "opt-level"` | tool | the keys of a cargo profile |
| `crates/semilla/src/git.rs` | `const EMPTY_TREES` | tool | the hashes of the empty tree of git (SHA-1 and SHA-256) |
| `crates/semilla/src/git.rs` | `const REMOVED_ENV` | tool | the environment variables of git that change the repository of a command |
| `crates/semilla/src/git.rs` | `const SAFE_CONFIG` | tool | the git configuration that each command of Semilla sets |
| `crates/semilla/src/git.rs` | `fn tree_entries "100644"` | tool | the file modes of git |
| `crates/semilla/src/onestep.rs` | `const CLAIMS` | tool | the names of the claims of the one-step command (its own options) |
| `crates/semilla/src/onestep.rs` | `const STORED_CLAIMS` | tool | the names of the stored claims of the one-step command (its own options) |
| `crates/semilla/src/plan.rs` | `fn collapse_expression_claims "replace-expression"` | tool | the names of the claim operations of Semilla (its own options) |
| `crates/semilla/src/relocate.rs` | `const NO_PLACE` | tool | the members of the body record of the Semilla driver with no place (its own record format, design 99.8) |
| `crates/semilla-transform/src/addsite.rs` | `fn open_list "{"` | language | the open brackets of Rust (`{`, `(`, `[`), where an added node goes into an empty list |
| `crates/semilla-transform/src/files.rs` | `fn item_head "#"` | language | the tokens of Rust before the kind of an item (attributes, visibility, qualifiers); the kind and the name of an added item come after them |
| `crates/semilla-transform/src/intent.rs` | `const KINDS` | language | the item kinds of Rust that a target of the tree intent file names (`fn`, `struct`, `enum`, …; the grammar of design 137) |
| `crates/semilla-transform/src/modfile.rs` | `fn paths "lib.rs"` | language | the file names of Rust whose child modules are files in their own folder (`lib.rs`, `main.rs`, `mod.rs`); the module file of `mod a;` in any other file is under a folder with the stem of that file |
| `crates/semilla-transform/src/narrow.rs` | `const KIND_WORDS` | language | the item kinds of Rust whose name follows the kind word directly in the code (`fn x`, `struct X`); a file with such an item holds the two words |
| `crates/semilla-transform/src/narrow.rs` | `const NAME_WORDS` | language | the words of the tree intent file before a name that the code holds at any place (`static`, `macro`, `variant`, `field`, `let`, `rename`) |
| `crates/semilla-transform/src/narrow.rs` | `const PATTERN_WORDS` | language | the words of the tree intent file before a pattern on the tree (a site, an anchor, an impl header) |
| `crates/semilla-transform/src/narrow.rs` | `fn after_paths ","` | language | the tokens of the tree intent file between `file` and the `{` of its entry (strings, `,`, `=>`) |
| `crates/semilla-transform/src/intent.rs` | `const STARTS` | tool | the words that start a statement of the tree intent file (the own language of Semilla, design 137) |
| `crates/semilla-transform/src/lex.rs` | `const OPS` | language | the operators of Rust with more than one character (the Rust reference) |
| `crates/semilla-transform/src/lex.rs` | `fn is_close ")"` | language | the close delimiters of Rust |
| `crates/semilla-transform/src/main.rs` | `fn parse "check"` | tool | the commands of the binary `spike-transform` (its own options) |
| `crates/semilla-transform/src/pattern.rs` | `fn depth "("` | language | the open delimiters of Rust, for the count of open groups |
| `crates/semilla-transform/src/pattern.rs` | `fn depth ")"` | language | the close delimiters of Rust, for the count of open groups |
| `crates/semilla-transform/src/pattern.rs` | `fn trailing ")"` | language | the close delimiters of Rust, before which a `,` does not count |
| `crates/semilla-transform/src/place.rs` | `fn join ","` | language | the `,` and the close delimiters of Rust after an insertion point |
| `crates/semilla-transform/src/renames.rs` | `const PATHS` | language | the item kinds of Rust that a path segment before `::` can name |
| `crates/semilla-transform/src/renames.rs` | `const VALUES` | language | the kinds of a Rust value (`fn`, method, `const`, `static`, `let`) |
| `crates/semilla-transform/src/source.rs` | `fn end_commas ")"` | language | the close delimiters of Rust, before which a `,` ends a list |
| `crates/semilla-transform/src/tests_review2.rs` | `const NAMES` | tool | test data: the text of a Rust file in a test of the review view, not a list of the code |
| `crates/semilla-transform/src/viewfold.rs` | `const MARKS` | tool | the tokens that the review view of the tree form shows in a folded node (its own data: a reviewer must not miss them) |
| `crates/semilla-transform/src/viewmove.rs` | `const CONTROL` | language | the Rust tokens whose meaning depends on the loop, closure, or function around them |
| `crates/semilla-transform/src/viewmove.rs` | `const HEADS` | language | the first tokens of the head of a Rust function, loop, or closure |
| `crates/semilla-transform/src/viewtable.rs` | `fn tables "["` | language | the open delimiters of Rust in a table of list elements |
