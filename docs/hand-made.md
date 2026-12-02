# The register of the hand-made logic

Semilla takes each fact that the compiler knows from the compiler (design 113). This file lists
each place where Semilla computes such a fact by hand, from the source text or from the syntax
tree. Each row gives the reason, the source of the compiler, and the plan.

A fact is "hand-made" when rustc (through the driver `semilla-mir-driver`) or cargo computes it
exactly, and Semilla computes it again from the text. The mandatory build check of a step runs
the compiler in any case. So a fact of the compiler costs no extra build.

## How to read a row

- **Id**: the class letter and a number. The id stays when the row changes.
- **Place**: the file and the function.
- **Computes**: what the function computes, in one sentence.
- **Users; before the build?**: pass A, pass B, the driver, or the output; and if the answer must
  be there before the build ends, with the reason.
- **Source of the compiler**: the exact source. "Name record" is the record of design 70
  (`semilla-mir/src/names.rs`): `d` (each definition with its def path, kind `k`, effective
  visibility `v`, `cfg` mark `c`, trait reference `t`), `p` (each resolved name: its place and
  its definition), `c` (each evaluated `cfg` and `cfg_attr`, with its value, and the item that a
  false `cfg` removes). "Unit record" is the record of each compile unit (`main.rs` of the
  driver): its true `cfg` set and the files of its source map. "Expansion record" is the record
  of each macro call (design 63, 65). A query name is a query of `rustc_middle` of the pinned
  tool chain.
- **Wrong or not complete**: the cases that the code shows (an early return, a comment, a name
  list, a note of the output). "No error found" when the reading found none.
- **Size**: the lines of code that go away (an estimate from the line numbers).
- **Replacement**: the risk and the size of the work: small, medium, or large.

The status "in work" marks a row that a different change replaces now (design 110, 112). This
file does not go deep into such a row. In work now: N2, N6 (the name resolution of pass A; N1 is replaced);
C1, A1, A3 (the test code and the public API; A2, F3, C2, C11, and A4 are replaced too); F1, C7, C8, F5, C9
(the manifests and the features). The cells of these rows keep the text of the first reading.

## What is not in the register

The reading saw these parts, and they are not hand-made in this sense: the compiler has no such
fact, because it sees one version only.

- The diff of the two syntax trees (`semilla-syntax/src/diff.rs`, `net.rs`, `mapper.rs`).
- The search for the pairs of two versions (which site of the old tree goes with which site of
  the new tree). The rules of the fit itself on a list of tokens (where a hole ends, which
  name a pattern binds) are a fact of the syntax of Rust: they are rows of class 12.
- The pairs of the items of the two versions (`identity.rs` `candidates`, `similarity`;
  `semilla-core/src/matcher.rs`).
- The map of the diff and the map from a MIR element to a node (`diffmap.rs`, `mirmap.rs`):
  `mirmap.rs` starts from the spans of the driver.
- The count of the lines, the cover check, the positions (`positions.rs`, `linediff.rs`).
- The text of the output.
- The second reading saw these parts of the same kind: the substitution of the def paths of the
  rename and move map in a MIR text (`semilla-normal/src/paths.rs`), the element compare and the
  transformations of the records (`semilla-normal`), the case table (`cases.rs`), and the lines
  of the review page (`semilla-ui`).
- The items of the expanded code (`made.rs`): the driver gives each item with its place.

## Class 1: names

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| N1 | `semilla-verify/src/astmap/syntax.rs` | The definition of each path of an intent file, by the item tree of each version. | Pass A; yes (design 110: the fast run has no build). | The front end record of design 112 (R112.2-1) and the name record (design 70); a command with no build reads the two records from the store with one reader (R112.2-6). | Before the record, a name waits for the front end (R112.2-5). | 322 | **Replaced** (R112.2-7): `by_tree`, `trait_method`, the `cfg` guess of `resolve`, `siblings`, the plain path of `one_side`, and the oracle of the fit of a pair of code for a tree with no record (`Records::Oracle`) are removed. With no record, the fit waits. |
| N2 | `semilla-verify/src/identity/paths.rs` | The path of an item by its definition, and the self type of an inherent method. | Pass A, pass B join (R110.6-1, R110.6-2, R122-1); yes. | Name record `d` (def path, `t`, and the bounds `b` of an impl, `clauses_of`). | Not measured. | 170 | **Replaced (R122-1):** the head of the impl block of a method comes from the name record (the self type, the trait, the bounds), and the compiled name is the def path of the record. The `use` lines are not read. With no record of a tree, an item keeps its path (the answer waits). Before the front end record of each version, a rename or a move fact waits (R112.2-10), so the rule gives no answer before the record. |
| N3 | `semilla-verify/src/sites.rs` (`ItemScan::resolve`, `resolve_from`, `step`, `in_module`, `use_path`, `glob_lookup`, `classify`) and `sites/resolve.rs` (`resolve`, `by_name`) | The class of each token with the old name of a renamed item: a sure site, a sure other thing, or a site "by name". | Pass A (the rename map of a pair), the output (the note "N site(s) by name"); the first answer prints before the build, the result does not need to. | Name record `p`: each resolved name of the source, also in a `use` line and in a macro input, with its definition. | A member after `.` and a path through a type alias are "by name" (the module comment, class 4; example E5). A token in the input of a macro that the tree cannot read is "by name". Two imports of one name give no target. | about 1,000 | Medium: the record has no answer for code under a false `cfg`; the text rule goes, and the output says that the compiler did not see the code. |
| N4 | `semilla-verify/src/identity.rs` (`target_in`, `name_targets`, `use_names`, `module_of`) | The item of the workspace that a name of an item text means, through the `use` lines, to a depth of 8. | `sites.rs`, `opaque.rs` (the hard names), pass A; yes for pass A. | Name record `p`. | Two imports of one name (two name spaces, or a `cfg`) give no target. A crate outside the workspace gives no target. A glob import and the prelude are not read. A name in a macro call is skipped. | 110 | Small. |
| N5 | `semilla-verify/src/srcconfig.rs` (`Scan::call`, `Scan::hidden`, `Scan::workspace_macro`) | The definition of each macro call of a changed body: a workspace macro, a standard macro, or a macro that Semilla "cannot see into". | Pass B (the build configuration rule of a body); no. | Expansion record: the def path of the macro of each call (`ExpnKind::Macro`, `ExpnData::macro_def_id`). | `#[macro_use]` and a glob import from a crate outside the workspace make each name "hidden" (the wide rule). A macro path through a re-export is "not known". | 200 | Small for the compiled code; the rule for the code of another configuration is removed (C5). |
| N6 | `semilla-verify/src/paths.rs` | The compare of two item paths that an agent writes, part by part. | The facts of the agent (`--same`, `--change`); yes (the check of the input). | The intent crate: rustc resolves each path of an intent file (design 78); the front end record resolves a written path (R112.2-1). | No error found for the forms that the module lists. A path through a re-export or an alias is a different path. | 400 (part) | **Open:** not replaced. Before the front end record of each version, a `change`, rename, or move fact waits (R112.2-10), so the compare gives no answer before the record. With the record, the compare stays: the record resolves a full path only, and the agent forms of design 54.10 (a loose path such as `only_here` or `<Price as Scale>::scale`, the twin mark `#0`) have no answer in the record. The removal changes the forms of an agent path: large. |
| N7 | `semilla-verify/src/remaining.rs` (`type_blocks`) | The impl blocks that a statement on a type covers: each impl block whose self type text ends with the last name of the type (with two types of one name, only the blocks of its module). | Pass A (the scope of a sentence, R106.7-1), the remaining diff; yes in the fast run. | Query `inherent_impls` and `trait_impls_of` of the def; the front record (design 112) with the self type def of each impl (`type_of` of the impl, `ty_adt_def`). | An impl through a type alias (`impl Basket` with `type Basket = model::Cart`) is not in the scope (example E7: the step is rejected). An impl of a different type with the same last name in the module is in the scope. `Self` and a path through a `use` with `as` are not read. | 60 | Small. |
| N8 | `semilla-verify/src/astmap/fit/tok.rs` (`Tok::names`) | If a path of a statement names a path of the code: the code path, with no `crate`, `self`, `super`, or `Self`, is a suffix of the statement path; a single word is equal to the last part. | The fit of a pair of code (R106.17-1) in pass A; pass B does not change the site (R110.1-1); yes. | Name record `p`: the definition of each path of the code at its span; the front end record gives the definition of the statement path (design 112). | Example E8: a call `norm(x)` of `b::norm` fitted the statement path `before::g3::a::norm`. | 25 | **Replaced** (design 116, R116-3): the path of a closure fits a path of the code when the front end record and the name record give one definition. `Tok::names` is removed. |
| N9 | `semilla-verify/src/owners.rs` (`macro_cause` after its first two returns, `is_derived`, `assoc_const`, `assoc_text_owners`, the `is_const_fn` reach) | The owner of a changed MIR body: the macro call by the macro name and a word search for the function name in the call text; a derived impl by the `derive` text of the type; an associated constant by its line and its last name; the `const fn` callees by a word search in the changed text. | Pass B (the owner of each changed body, invariants I1, I2); no. | Expansion record (the place of the call of each body, already the first answer); the expansion of a derive on the impl (`ExpnKind::Macro(MacroKind::Derive)`); name record `d` (the def path and the place of an associated constant); symbol record (the callees of each `const` body). | A word that is equal to the function name in an unrelated macro call makes the call the owner. A method of a different `const fn` with the same last name is reached. A derive through a re-export or a macro is not seen. Not read in full. | about 250 | Medium. |
| N10 | `semilla-verify/src/typepair.rs` (lines 617-640, 1216-1230, 1513) | The item that a word of a type text names: a struct, an enum, or an alias with that last name. | The pair of types (design 103); yes. | Name record `p` of the intent crate (each type path of the relation with its definition, R103.6-1 already gives the def path of each item). | Two types of one last name in different modules. Not read in full. | 40 | Small. |
| N11 | `semilla-smt/src/mir/claim.rs` (`Compare::Workspace` in the compare of two values, `std_path`, the `Option` and `Result` test by the names of the variants) | The `PartialEq::eq` body of a type: the first known body name that starts with `<BASE as `, has `PartialEq`, and ends with `>::eq`; `Option` and `Result` by the names `None`, `Some`, `Ok`, `Err` and a path that starts with `std::` or `core::`. | The check of a claim (`==` in a statement); no. | Query `resolve_instance` of `PartialEq::eq` for the type; the diagnostic items `Option` and `Result` (`get_diagnostic_name` of the ADT). | `impl PartialEq<Other> for T` is found for `T == T`. A type whose printed name has `<` cuts the base. A workspace enum with the variants `None` and `Some` in a crate named `std_*` is no concern, but a re-export of the standard type with another printed path is not `Option`. | 40 | Small. |
| N12 | `semilla-ui/src/summary.rs` (`module_of` with no graph node) | The module of an item: the path segments up to the first segment with an upper-case letter. | The review page (the groups); no. | Name record `d`: the def kind of each parent of the def path (`def_kind`). | A type with a lower-case name, a function in a module (`a::b::f` gives `a::b` and drops `f` only when no segment is upper case). It uses the graph of K1 first. | 30 | Small. |
| N13 | `semilla-verify/src/checks.rs` (`module_imports`, `use_line_names`, `imports_follow_map`, the `use` part of the forced edits) | The names that each private `use` line of a module imports, by the text of the line (`crate`, `self`, `super`, an item of the module), to decide if a `use` edit follows a rename or a move. | The facts of a rename or a move (the forced `use` edits); yes for phase 1. | Front end record: the names of each module with `u` (the place of the import) and the item of each name (R114-6). | A path through a different `use` line, a glob, or a macro import is not followed; a path of a dependency stays as the text. | about 150 | Medium: the forced edit compares the names of the import at the place of each line in the two versions. |

## Class 2: expansion

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| X1 | `semilla-syntax/src/load.rs` (`load_declared`) | The modules that a macro call makes: each `mod NAME;` line in the input of a macro call gets a file and a module. | Pass A (the item tree); yes: the tree is the input of the diff. | Name record `d` (each module with its file); unit record (the files of the source map). | A macro that makes a `mod` line from other tokens (a name made by `concat_idents!` or by a procedural macro) gives no module. A macro that drops its input gives a module that the compiler does not have. | 100 | Replaced: the unit record and the front record give each module with its file (small). |
| X2 | `semilla-verify/src/facts.rs` (`attribute_macro`, `order_inputs`, `attribute_macro_moves`) | If an attribute is an attribute macro: each name that is not on the list of built-in attributes, of lint tools, or `derive`, `repr`, `cfg`, `cfg_attr`. | The facts (the order rule of a type, R65.9-1), the spotlight; no. | Expansion record: each attribute macro call (`MacroKind::Attr`) with its def path; name record `d.h` (the inert attributes that the compiler keeps). | An inert attribute of a tool (`#[serde(...)]` as a helper) is a macro when the record has no `h` for the item (code under a false `cfg`, a tree with no record). | 80 | Small. |
| X3 | `semilla-verify/src/opaque/shadow.rs` (`Shadow::of`) and `opaque.rs` `TRUSTED_CRATES` | If a `derive` name means the derive of the standard library, by the imports of the file. | Pass B (the opaque inputs); no. | Expansion record: the def path of each derive macro (`core::fmt::macros::Debug` against another crate). | A derive from another crate with the name of a standard derive needs the import scan; a re-export of it is not seen. | 278 | Small for the compiled code. |
| X4 | `semilla-core/src/names.rs` (`STD_MACROS`, `std_macro`, `has_expressions`, `panics`, `reads_file`, `depends_on_file_path`, `cfg_free_macro`) | The meaning of each standard macro by its name: it panics, it reads a file, it reads the build configuration. | `srcconfig.rs`, `made.rs`, `lib.rs` `panic_sites`, phase 1; partly yes (phase 1 prints before the build). | Expansion record: the def path of the macro; the driver already decides the built-in macros by `#[rustc_builtin_macro]` (`config.rs` `PURE_BUILTIN`, `NOT_CONFIG`). | A workspace macro with a standard name (`macro_rules! panic`) has the standard meaning when `Scan::hidden` does not see it. The list is an array of structs, so `docs/name-lists.md` has no row for it and the name list test does not see it. | 120 | Small for the compiled code; the phase 1 answer goes (the fact waits for the build). |
| X5 | `semilla-syntax/src/doc.rs` (removed: `code_part`, `doc_test_change`) | The code part of a doc text: a superset of the code blocks that rustdoc finds. | The facts (a doc change that changes a doc test); yes for the facts of phase 1. | rustdoc (`--output-format=doctest`) in the build check of each version (R123-12). | Two wrong results on real pull requests: a continuation line of a list (4 spaces) counted as a doc test; the doc tests of the methods in the doc text of a trait. | 172 | Replaced (R123-12, R123-13): the doc test record of rustdoc; a doc test belongs to the innermost item that holds its line; with no record the doc tests wait. |

## Class 3: conditions

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| C1 | `semilla-syntax/src/load.rs` (`is_cfg_test`) and the field `Item::test` | If a module is test code: a `cfg` attribute whose text contains `test`. | `lib.rs` `api_reach`, `impl_reach`, `is_public`, `panic_sites`, `tested-by`; `astmap.rs` `test_code` (R79.3-2); `made.rs`; yes for phase 1. | Unit record: the unit of the library has no `test` in its `cfg` set; name record `c` (the value of each `cfg`). An item is test code when no unit without `test` compiles it. | `#[cfg(not(test))]` and `#[cfg(feature = "contest")]` on a module make each item of the module test code (example E1). A function uses the attribute name (`#[test]`), so a function has no such error. | 3 (and the users) | **Replaced** (design 114, R114-1): an item is test code when each unit that compiles it is a test build (name record `d`, the unit kind `test`); `records::test_code`, `Workspace::test_code`. Each user asks it: `panic_sites`, `tested-by`, `astmap::test_code`, `agent.rs` `is_test`, the test groups and `index.json` of `app.rs`, `plan_draft.rs`, the page graph. `is_cfg_test`, `has_attr`, and `Item::test` are removed. With no record there is no test mark: it waits for the build. |
| C2 | `semilla-verify/src/agent.rs` (`bench_file`), `astmap.rs` (`test_code`) | If an item is in a bench, a test, or an example target: a folder named `benches`, or the text ` (test "` in the path. | The facts of the agent, the templates of pass A; yes. | `cargo metadata` target kinds (already in `Workspace::targets`); unit record (the root of each unit). | A library module in `src/benches/` is a bench file. A bench target with a `path` outside `benches/` is not. | 10 | **Replaced** (design 114, R114-8): `records::test_target_code` and `test_target_file`: test code by the compiler, or the kinds of `cargo metadata` of the targets whose units compile the file. `bench_file`, the path form, and the `#[bench]` text rule are gone; with no record, no mark |
| C3 | `semilla-verify/src/cfgcond.rs` (`parse`, `eval`, `atoms`, `conditions`, `own_conditions`, `Cover::covers`) | The value of a `cfg` condition in each checked unit, from the text of the condition and the true `cfg` set of the unit. | Pass B (the cover of the conditions, `joint.rs`); no. | Name record `c`: the value of each `cfg` and `cfg_attr` that the compiler evaluated, in each checked unit. | `version(…)`, `accessible(…)`, and each other form that `parse` does not know are "not covered" (the safe side). A condition inside code that an outer false `cfg` removes is never evaluated by the compiler, so the record has no value there. | about 650 | Medium: keep `eval` only for a condition that the compiler did not evaluate. |
| C4 | `semilla-verify/src/uncompiled.rs` (`regions`, `condition`, `check`, `dead_edits`, `whole_check`) and `uncompiled/spotlight.rs` | If a changed token is dead: no checked unit reads its file, or no unit makes each `cfg` around it true. | Pass B (the spotlight "inactive code"); no. | Name record `c` (the place of each false `cfg` and the item that it removes); unit record (the files of each unit). | A token in a macro input with a `cfg` condition is dead unless one condition is true and false in the units (the module comment). The regions come from a token scan, so a `cfg` that a macro makes is not seen. | about 1,000 | Medium. |
| C5 | `semilla-verify/src/srcconfig.rs` (`Scan::stream`, `Scan::uses`, `apply`, `free_parts_only`, `token_reader`) | The uses of the build configuration in the token text of a changed body: each `cfg`, `cfg_attr`, and each macro or attribute that Semilla cannot see into. | Pass B (a body proof holds only for the checked configurations); no. | Name record `c` and the expansion record for the compiled code. No source for the code of a configuration that the step does not build. | An attribute outside the allow lists makes the body "not known". A text that does not lex gives "text that Semilla cannot read". | about 600 | The compiled part: name record `c`; the macro part goes with N5; the rest is removed (see "No row stays hand-made"). |
| C6 | `semilla-verify/src/opaque.rs` and its modules (`build.rs`, `close.rs`, `roots.rs`, `root_kinds.rs`, `apply.rs`), with the lists `PRELUDE_FNS`, `STD_TYPES` (kind "default mode" in `docs/name-lists.md`), `WORDS`, `NUMERIC`, `PLAIN` | The items under a `cfg` whose other alternative can change a proof: the hard names, the opaque types, the opaque callees, the soft names. | Pass B (no proof for a body that names them); no. | No source for the alternative that the step does not build. Name record `p` for the meaning of a name in the compiled code (the module comment: the driver gives the resolved items of each body). | A name with the text of a hard name is hard also when it means a different item (the default is opaque). `PRELUDE_FNS` and `STD_TYPES` decide by the short name. | about 4,000 | Removed in its core (no answer for an alternative that is not built); the name parts go with N3, N4 (medium). |
| C9 | `semilla/src/oracle_predict.rs` (`predicted_truth`, `new_target_roots`) | The `cfg` set of each unit of a configuration that the step does not build: the checked set with the feature atoms of the configuration. | The output (an option in a line; never a result, R85.4-1); no. | No compiler record for a configuration that is not built. The feature part comes from `cargo metadata` with the dependency graph of the selection (design 115). | A `cfg` that a build script sets from a feature (`cargo:rustc-cfg`) is not in the prediction. With no graph of cargo for the selection, the prediction is not known (design 115). | 50 | The feature part is replaced (design 115); the rest of the row is not of design 115. |
| C10 | `semilla-mir/src/config.rs` (`FREE_ALIASES`) | The type aliases of the standard library that are equal in each build configuration: a list of five def paths. | The driver (a value of such an alias is configuration-free); no. | `type_of` of the alias in each checked unit; no source for a configuration that the step does not build. | A new tool chain that moves an alias makes it opaque (the safe side). No error found for the pinned tool chain. | 10 | Removed: the alias is free only where each checked unit gives one `type_of`. |
| C11 | `semilla-ui/src/summary.rs` (`is_test_item` with no graph node) | If an item is test code: a path segment `tests` or a segment that ends with `_tests`. | The review page (the test groups); no. | Unit record (no unit without `test` compiles the item); name record `c`. | A module `tests` under no `cfg(test)`; a test module with another name. | 5 | **Replaced** (design 114, R114-10): the page graph has the test mark of the compiler and the mark `waits`; an item with no answer gives the note that the test mark waits. The path rule is gone |

## Class 4: the crate and its files

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| F2 | `semilla-syntax/src/load.rs` (`CodeWalk::modules`, `CodeWalk::visit`, `CodeWalk::includes`, `walk_includes`, `mod_files_with`, `module_dir`, `module_files`) | The module tree of a target: each `mod x;` line to its file (also with `#[path]`), and each file of `include!`, also of a file that the loader parses (R130-10). | Pass A (the item tree of each version); yes: the tree is the input of the diff. | Unit record: the files of the source map of each unit; name record `d` (each module with its file). | `include!` comes from a text search (`match_indices("include!")`): a comment or a string with it adds a file, and a computed path (`concat!`) adds none. `module_files` parses with the 2021 edition. | 120 | Replaced: the unit record (the files of the source map) and the front record (small). |
| F3 | `semilla-verify/src/srcconfig.rs` (`file_roots`) | The crate roots of each file, by the module items. | `lib.rs` `in_library`, `Scan::hidden`; no. | Unit record: `root` and `files` of each unit. | The result can have more roots than the compiler (the comment). A file with no module item has no entry, and the callers use the wide rule. | 30 | **Replaced** (design 114, R114-7): the name index keeps the root of each unit (`NameIndex::rooted`, `roots`); `Scan::hidden` asks it. `file_roots` is gone |
| F4 | `semilla-verify/src/files.rs` (`is_inert_file`, `DESCRIPTIVE`, `spotlight`) | If a changed file or a manifest key can change the build: by the extension and the name of the file, and by the key, unless a text scan finds a read. | The file facts and the manifest facts; yes for phase 1. | Unit record (the files of the source map, also the files of `include_str!`); the dep-info of the compiler (`file_depinfo`, `env_depinfo`: each environment variable that `env!` reads). | A file with a listed extension that the code reads through a computed path is inert by the text rule. In the run of example E3 the expansion record gave the right line, so the output had no error. | 60 | Small. |
| F5 | `semilla-syntax/src/load.rs` (`compiled_path`, `target_end`, `target_root`) | The crate name of a target (`-` to `_`) and the path form ` (KIND "NAME")`. | Pass A and pass B join; yes. | `cargo metadata` target name; query `crate_name`. | No error found: the rule of cargo is the same. | 40 | Small (low effect). **Open:** not done in design 115. The source is the crate name that cargo gives to the compiler (`--crate-name`, the name of each record file of the driver). The same rule is in `metadata.rs` `Package::crate_name` and in the dependency names of `load.rs` `load_with_store`. |
| F6 | `semilla-normal/src/cargo.rs` (`unit_name`, `failed_units`, `package_name`, `outside_files`) | The name of each build unit and the units that fail, from the human text of the output of cargo (`error: could not compile …`, `Permission denied`). | The build check, the list of the failed units, the sandbox note; no. | The JSON messages of cargo (`--message-format=json`): `compiler-artifact` (the package, the target with its kinds, `profile.test`), `compiler-message` (the errors of a unit), `build-script-executed`, `build-finished`. | A new wording of cargo breaks the match. The text form of a package id has three forms (the comment). | 120 | Small. |
| F7 | `semilla-verify/src/inputs.rs` (lines 132-200: the package of a file by the nearest folder with `Cargo.toml`; the packages of `Cargo.lock` read with `toml::Table`) | The package that owns a file, and the identity of each package outside the tree. | The owner of a derived line (R73.1-1, R73.2-1); no. | `cargo metadata`: `packages[].manifest_path`, the targets of each package, and `resolve` with the source of each package id. The checksum has no field in the metadata: the lock file of cargo is the source for it. | A `Cargo.toml` that is no member (an excluded folder, a test fixture) owns the files below it. | 60 | Small. |
| F8 | `semilla/src/buildcode.rs` (`is_plain_manifest_key`, `package_of`) and `buildcode_scan.rs` (`names`, `code_files`) | The build code of a tree: a changed file is build code when the text of a configuration file has its file name; a manifest key names a program unless it is on a list; the files of a build script by its module tree. | The test "changed build code" (design 28); yes: no code of the tree may run before it (the security gate). | Cargo: the values of each configuration key (`cargo config get --format json-value`, an unstable option of the pinned cargo); `cargo metadata` (the build script targets and their `src_path`); the dep-info of a compile of each build script and proc macro crate (`--emit=dep-info`: a compile runs no code of the tree). | A file name in a comment or in an unrelated value of a configuration file makes the file build code (example E9). A file that a value names through a folder is not seen. | about 150 | Medium (the gate must stay before each run). |
| F9 | `semilla/src/oracle.rs` (`feature_sets`, `list_setting`) and `configs.rs` (`setting`) | The settings `feature-sets` and `configurations` of `[workspace.metadata.semilla]` or `[package.metadata.semilla]`, from the text of the root `Cargo.toml`. | The list of the configurations; yes, before the builds start. | `cargo metadata`: `metadata` (the workspace table) and `packages[].metadata` of the root package. | The root manifest only: a setting of a member manifest is not read. A text that does not parse gives no setting, with no error. | 40 | Small. |
| F10 | `semilla/src/app.rs` (`metadata_key`) | The files that `cargo metadata` reads: each `Cargo.toml`, `Cargo.lock`, each file of a `.cargo` folder, and each `rust-toolchain` file; the path of each other entry. The key of the stored output. | The store of the metadata; yes. | No source: cargo has no list of the files that it reads. The tree hash is a key with no such list (one run for each new tree). | A manifest outside the tree (`path = "../x"`) is not in the key. | 15 | Keep as a key, or use the tree hash (one more cargo run for each new tree). |
| F11 | `semilla/src/buildcode.rs` (`HostInfo::from_metadata`, `lock_checksums`) | The checksum of each host package, from the text of `Cargo.lock`. | The build code facts; no. | `cargo metadata` has no checksum. Not read in full. | Not read in full. | not known | Not known. |

## Class 5: types and signatures

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| T1 | `semilla-verify/src/bounds.rs` | The normal form of the bounds of a declaration: a set of pairs of token text. | The facts (a changed declaration, the public API note); yes for phase 1. | Query `predicates_of` (or `explicit_predicates_of`) of the def in each version, printed with the def paths. | No name resolution (the module comment): `T: fmt::Debug` and `T: Debug` are different pairs (example E2). An alias of a trait is a different bound. | 211 | Medium: a new record of the predicates of each changed item. |
| T2 | `semilla-verify/src/diffmap.rs` (`is_type_change`), `edits.rs` (`type_change`) | If the change of a declaration is a "type change": each changed signature, member list, or field. | The label of the entry (R90.2-4); yes for phase 1. | Queries `type_of` and `fn_sig` of the def in each version (the driver calls both now). | A new value of a constant has the label "type change" (example E4: the type `u32` stays). A new bound with the same predicates has the label too (E2). | 110 | Medium: a record of the type of each changed def. **Partly replaced:** a `const` or a `static` reads its type from the record (R120.7-1); an impl header reads its head from the record (the self type, the trait, the bounds `b`, R122-1): an equal head is no type change. |
| T3 | `edits.rs` (the words of a kind), `equiv.rs` (line 377), `checks.rs` (line 3070), `sites.rs` (`sure_binding`), `typepair.rs` (lines 617, 2301, 3004) | The kind of a name (a type or a value) by the case of its first letter. | The facts, the rename sites, the pair of types; yes for phase 1. | Name record `d.k` (the def kind), and `p` for a use. | A type with a lower-case name, or a constant or a variant with an upper-case name in a pattern. | 20 | Small. |
| T4 | `semilla-smt/src/lib.rs` (`classify_condition`, `equivalent`, `equivalent_no_panic`, `check_rule`), `encode.rs`, `lower.rs`, `types.rs` | The SMT encoding of two Rust expressions from their syntax: the type inference of an expression, `RustType::parse` of a type text, a constant by an upper-case name (`is_constant_name`). | No user in the product: only the tests of the crate call it. The MIR checks (`semilla-smt/src/mir`) read the records of the driver. | Removed: the MIR check on the records of the driver gives each such answer. | The type of a field, of a call, or of a generic is "unknown" (a mathematical integer); `MAX_LEN` is a constant also when it is a variable of another kind. | 2,125 of the source and 434 of the tests | Removed (design 113): no product user. `build.rs` (the build configurations of the encoding) and the dependency on `semilla-syntax` went with it. |
| T5 | `semilla-intent/src/methods.rs` (`made_type`, `type_path`, `plain_type`, `side_type`) | The type that the body of a conversion closure makes (the path of a struct literal or of a call), and the type of a hole by a text replace of `before::` and `after::`. | The lowering of `s.reshaped` to a relation (R103.1-1); yes (before the intent compile). | The type check of the intent crate: the type of the body of the closure (`typeck` of the closure, `node_type` of its body), the signature of the closure. | A call of a constructor function (`after::g5::make(old.n)`) gives the type `after::g5::make`: rustc gives `error[E0573]` and the step is rejected (example E10). An alias, `Self`, or a block with a `let` give no type. | 40 | Medium: the lowering needs a first compile of the closure. |
| T6 | `semilla-smt/src/mir.rs` (`type_key`, R80.1-1) | The key of a type of two versions: the last part of each path (`std::option::Option<shop::Cart>` is `Option<Cart>`), then the structure decides. | The check of a claim (two values of two versions); no. | The def path of each ADT with no trimmed path (`def_path_str` under `with_no_trimmed_paths`), and the map of the def paths of the two versions (renames, moves). | Two types `a::Cart` and `b::Cart` with one structure are one type. | 30 | Small. |
| T7 | `semilla-verify/src/remaining.rs` (`method_sentence`) | If an item has no generic parameter: its signature text has no `NAME<`, no `impl `, and no ` where `. | The printed statement form (a path or a string); no. | Query `generics_of` of the def (`count`), with the parent generics. | A method of a generic impl has no `<` in its own signature. Only the form of a printed template changes. | 15 | Small. |
| T8 | The kind of a name by the case of its first letter, the places that the first reading did not list: `semilla-verify/src/agent.rs` (line 343), `flow.rs` (line 134), `opaque/root_kinds.rs` (lines 118, 133), `astmap/fit/tok.rs` (line 187), `semilla-syntax/src/mapper.rs` (line 223), `semilla-mir/src/rival.rs` (line 954), `semilla-smt/src/lower.rs` (line 341), `semilla-ui/src/summary.rs` (line 730) | A module, a binding, a constant, or a type by the case of the first letter. | Many; partly yes. | Name record `d.k` and `p` (as T3). | As T3. | 30 | Small, with T3. |

## Class 6: the public API

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| A1 | `semilla-verify/src/lib.rs` (`api_reach`, `member_reach`, `declaration_reach`, `impl_reach`, `assoc_reach`, `use_leaves`, and the notes `visibility_api_change`, `item_api_note`, `impl_api_note`, `derive_api_note`, `identity_api_change`) | If a different crate can name an item: the effective visibility from `pub`, the `pub use` lines, the macros, and `#[path]`. | The facts (the note "the public API can change"), the spotlight "public API"; yes for phase 1. | Name record `d.v` (query `effective_visibilities`). The function reads it, but only after three early returns: `item.test` (C1), `in_library` (A3), and a `vis` text that is not `pub`. | An item of a module with `#[cfg(not(test))]` is never public (example E1). A `pub use` through a macro or a glob gives "Maybe". | about 350 | **Replaced** (design 114, R114-3): `api_reach` is the effective visibility `d.v` of the name record; no early return, no `vis` text, no `Maybe`. With no record the answer waits (no note, `api_level` is `None`); with a record and no definition the note is "the public API is not known: the compiler did not see the code: `cfg(…)` is false". `member_reach`, `impl_reach`, `item_public`, `removed_name` are removed. An item of the expanded code of a macro call gets the effective visibility of its made item (`MadeItem.public`, R114-5). A `use` line has no definition: its declared `pub` is still read from the text (row A2). |
| A2 | `semilla-verify/src/lib.rs` (`is_public`, `public_names`, `pub_use_changes`, `pub_use_gives`) | The re-exports of a module, by a word search in the text of each `pub use` line. | The facts (a changed re-export); yes for phase 1. | Query `module_children` (the exports of a module, with the re-exports); name record `d.v`. | A word of any `pub use` line of the crate with the name of the item makes it public, also in a different module. A glob re-export is not followed. | about 120 | **Replaced** (design 114, R114-6): the driver writes the visibility `v` and the import place `u` of each name of the front end record; the facts read the export tables of the two versions (`semilla-verify/src/reexport.rs`). `public_names`, `pub_use_changes`, `pub_use_gives`, and `use_reach` are gone; with no record, the answer waits |
| A3 | `semilla-verify/src/lib.rs` (`in_library`) | If a file can be a part of a library: a target root of the file is not a bin, test, example, bench, or build script. | `api_reach`, `impl_reach`; yes for phase 1. | Unit record: a unit of a library target reads the file. | It uses `file_roots` (F3), so a file with no known root counts as a library file. | 12 | **Replaced** (design 114, R114-2): `NameIndex::place_units` (the kinds of the units that compile a place: the innermost definition, else the file tables of the units). `in_library` is removed. |
| A4 | `semilla-syntax/src/graph.rs` (`add_items`) | The entries of the page graph: a function with the name `main`. | The page graph; no. | Query `entry_fn` (the main function of a binary unit). | A function `main` of a module or of a library is an entry. The test mark and the public part of the rule ask the record now (R114-1, R114-3). | 1 | **Replaced** (design 114, R114-9): the name record marks the entry function (`d.e`, query `entry_fn`); the graph asks `Workspace::entry_fn`. The name rule `main` is gone |

## Class 7: calls and control flow from the syntax

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| K1 | `semilla-syntax/src/graph.rs` (`collect_calls`, `resolve_call`) | The call graph of the workspace: a call goes to a function whose path ends with the name; a method call goes to one of at most three methods with the name. | The review page (the graph, the callers, the call paths in `semilla-ui/src/graph.rs`); the property claims in `lib.rs` (the local calls); no. | The symbol record of design 44 (`semilla-mir/src/symbols.rs`: the def of each call of each MIR body); query `optimized_mir` call terminators. | A method name with four or more methods gives no edge. A path suffix picks the shortest path of the same crate, also when it is a different item. A call through a trait object, a closure, or an operator gives no edge. | 300 | Medium: the page reads the graph of the record of the last step. |
| K2 | `semilla-syntax/src/flow.rs` (`flow_view`) | The flow view of a function from the statements of its syntax. | The review page and `views.rs`; no. | The graph of each body of the driver (`g`, design 60). | A `?`, a `match` guard, a drop, and a panic path are not points of the view. | 490 | Medium (a view only). |
| K3 | `semilla-verify/src/lib.rs` (`panic_sites`), `checks.rs` (`item_panic_sites`) | The panic sites of a body: a method call named `unwrap` or `expect`, a panic macro by name (X4), an index. | The panic count; the spotlight "test without an assertion"; no. | MIR: each `Assert` terminator and each call of a panic lang item (query `lang_items`). | A method named `unwrap` of a user type counts. An overflow check does not count (the comment). A panic through a callee does not count. | 40 | Small. |
| K4 | `semilla-verify/src/scope.rs` (`STD_NO_IO`, kind "default mode" in `docs/name-lists.md`; `io_class`) | If a function of the standard library has input or output, by its module. | The property claim `no-io`; no. | The effect summary of each call of the driver (design 64, `semilla-mir/src/effects.rs`). | Each function outside the list counts as I/O (the safe side). | 40 | Small. |
| K5 | `semilla-mir/src/rival.rs` | A copy of the rank order of the method lookup of rustc (`rustc_hir_typeck::method::probe`: the steps, the three positions, inherent before trait, unstable after stable): the items that a different configuration can make the winner of a call. | Pass B (the rival rule); no. The README says that the rule gives no output now. | The winner in each checked configuration is in the type check results (`typeck`, `type_dependent_def`). No source for a configuration that the step does not build. | An over-approximation by its design ("open" for each case that it does not know). A change of the probe in a new tool chain is not seen. | about 1,000 | Removed: no answer where the compiler has none; the checked configurations give the winner. |

## Class 8: identity

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| I1 | `semilla-syntax/src/load.rs` (`impl_owner`, `without_arguments`, `without_lifetimes`) | The key of an impl block: the text of its self type and its trait path (`<T as Trait>`). | Pass A (the item tree), the pairs of items; yes. | Name record `d.t` (the trait reference of the compiler); `identity.rs` `trait_path_pairs` already pairs by it when both trees have a record. | `impl fmt::Display for X` and `impl Display for X` have two keys; with no record, they are a removed and an added impl. | 40 | Small (after N2). |
| I2 | `semilla-syntax/src/load.rs` (the twin suffix `#N`), `semilla-verify/src/identity.rs` (`twin_keys`, `cfg_key`, `twin_identities`, `twin_pairs`) | The identity of two items of one path under different `cfg` attributes, by the text of their `cfg` attributes. | Pass A (the pairs of twins); yes. | Partly: the name record of each configuration has the variant that it compiles (`d`, `c`). No compile has the two variants together. | A new text of an equal condition (`cfg(unix)` → `cfg(all(unix))`) is a new key. The namespace of a name (R128-15: a module and a type in the type namespace, a function, a constant, and a static in the value namespace) is a table of Semilla on the item kinds of the syntax; the compiler has the namespace of each definition, and no record gives it to the item tree yet. | about 400 | Removed in its core: the name record of each checked configuration gives the variant that it compiles (see "No row stays hand-made"). |
| I3 | `semilla-verify/src/checks.rs` (`find_item_by`, `find_indexed`) | The item of the tree of a MIR body: the smallest function at the line of the span, in a file whose path ends with the file of the span; else a constant or a static with the same last name at that line. | The claim checks, the owners; no. | Name record `d` and the front record: each def with its def path and its place, so the body name gives the item with no search. | Two files that end with the same path (the comment names `tests/lib.rs`); a closure or a nested function at the line. | 70 | Small. |
| I4 | `semilla-mir/src/effects.rs` (`SeqCallee`: `vec_method`, `vec_eq`, `vec_index`, `slice_method`, `trait_vec`) | The model of a callee of the standard library by the text of its printed path (`vec::partial_eq::<impl …>::eq`, `core::ops::Index<I>>::index`). | The driver (the sequence model of a call, R80.1-6); no. | The def id of the callee in the driver: `get_diagnostic_name`, `lang_items`, the trait of an impl item (`trait_of_item`, `impl_trait_ref`). | A new printed form of a tool chain removes the model (the safe side). No error found for the pinned tool chain. The texts are definition paths now (design 111.8), so they do not depend on the crate that reads the callee. | 100 | Small. |
| I5 | `semilla-mir` (each printed path of the records: callees, trait paths of impl bodies, types, instances) | The name of an item of a different crate by its visible path from the crate that reads it (`std::cmp::min` with `std`, `core::cmp::min` with `#![no_std]`; `facade::f` for `pub use base::f`). | Each compare, pair, and key of the names of two trees; no. | The definition of the compiler: the print mode "no visible paths" (`with_no_visible_paths!`), the crate and the def path of the definition. | One item had two names across a step that changes the crate graph: false changed call targets and bodies with no pair. | 15 | **Replaced** (design 111.8, R111.8-1). |
| I6 | `semilla-normal/src/lib.rs` (`Side::replacer`, the content hash of N1) | The identity of a callee by the content hash of its body: two definitions with one body were one callee. | The body compare (N1), so the mark `equal` of a node and the guarantee "same code"; no. | The definition of the compiler (the def path of the callee) and the rename map of the step. | A call of a different definition with an equal body was "same code" (7 cases of the case set, design 111.8). | 20 | **Replaced** in its core (R111.8-5): a callee with a definition of its name in the other version keeps its def path; only a removed and an added definition with one body and no other candidate keep the content hash. |

## Class 9: the language itself

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| L1 | `semilla-syntax/src/tt.rs` (`lex`, `TokenStream::from_str`, `COMPOUND`, `SHIFTS`) | A lexer of Rust text by hand, next to the lexer of `ra_ap_syntax`. | Each text check of the verifier (`cfgcond`, `srcconfig`, `uncompiled`, `opaque`); yes. | The lexer of `ra_ap_syntax` (the parser library that Semilla uses); `rustc_lexer` for the driver. | Not read in full. A text that does not lex gives "text that Semilla cannot read". | about 300 | Medium (the parser library, not the compiler). |
| L2 | `semilla-syntax/src/sites.rs` (`lex`, `keyword`, `places`) and `sites/scan.rs` | A second lexer by hand for the places of a name in a text. | The rename sites (N3); yes. | The tokens of the lossless tree (`cover.rs` takes them from the tree with no text search). | Not read in full. | about 400 | Medium. |
| L3 | The keyword lists: `srcconfig.rs` `KEYWORDS`, `mapper.rs` `KEYWORDS`, `opaque.rs` `WORDS`, `sites.rs` `keyword`, `diff.rs` `apply_fields`, and the path keywords (`crate`, `self`, `super`) of `checks.rs`, `lib.rs`, `sites.rs`, `identity.rs`, `astmap/types.rs`, `astmap/fit/tok.rs` | The keywords of the language. | Many; yes. | `rustc_span::symbol::kw` (the driver links it); the `SyntaxKind` of `ra_ap_syntax`. | No error found for the lists that the reading compared. Each list has a row in `docs/name-lists.md`. | 40 | Replaced: a table record from `rustc_span::symbol::kw` (small). |
| L4 | `semilla-core/src/names.rs` (`BUILTIN_ATTRIBUTES`, `attribute_no_mir`, `attribute_no_cfg`) | The built-in attributes of the compiler and their effect. | X2, `srcconfig.rs`; yes for phase 1. | `rustc_feature::BUILTIN_ATTRIBUTES` of the pinned tool chain. | Not compared with the compiler list in this reading. The list is an array of structs: `docs/name-lists.md` has no row, and the name list test does not see it. | 40 | Small: a test that compares the list with the list of the compiler. |
| L5 | `semilla-core/src/names.rs` (`IMPLICIT_TRAITS`, `STD_CRATES`) | The traits that the compiler calls with no call in the text, and the crates of the standard library. | Phase 1; yes. | Query `lang_items`; the crates of the sysroot (`semilla-mir/src/stdlib.rs` asks the compiler already). | No error found. | 10 | Replaced: a table record from `lang_items` and the sysroot crates (small). |

## Class 10: spans

The reading found no row. `mirmap.rs`, `made.rs`, and `expand.rs` start from the spans of the
driver, also through a macro expansion. `records.rs` `item_place` turns a line and a column of
the tree into a byte offset; this is a conversion, not a guess. The second reading found no row
in the files that it read.

## Class 11: docs

Row X5 (the doc tests) is the row of this class; rustdoc gives the list of the doc tests
(`cargo test --doc -- --list`) and the docs and the intra-doc links of each item (the JSON
output of rustdoc on the nightly tool chain: `docs`, `links`). The second reading found no other
reader of a doc text. `semilla-syntax/src/comments.rs` attaches the comments to the nodes: this
is layout (the parser library). The search for a reader of an intra-doc link was a text search
only.

## Class 12: syntax rules on tokens

A rule about the syntax of Rust on a list of tokens or on a text is hand-made, also with no name
and no type in it. The source column says what gives the structure: the nodes of the parser
library for code that it parses (a hole binds a node, not a run of tokens); the expanded code of
the compiler for the inside of a macro call; the parser of macro definitions of the compiler for
the arms of a `macro_rules!` macro. The column "Node?" says if the parser library has the node at
that place now (then the token rule copies what the tree has).

The first reading has rows of this class in other tables: L1 and L2 (the lexers), C5
(`token_reader`), C4 (the regions from a token scan), F2 (the `include!` text search).

| Id | Place | Computes | Users; before the build? | Source; node? | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| S1 | `semilla-verify/src/astmap/fit/tok.rs` (`Tok::fit`, `separates`, `fits_in`) | Where a hole of a statement ends: a hole binds each run of tokens that does not cross `,`, `;`, or `=>`, and the rest of the pattern must fit after it. | The sites and the result of `s.rewritten` (R106.17-1, R110.1-1); yes. | The nodes of the parser library: a hole binds one expression node. | Example E6: `x * 2` with `x` = `a + b` fitted `a + b * 2`. | 60 | **Replaced** (design 116, R116-1): a hole binds one node of the parser library; the fit of moved code (R106.18-1, R110.6-3) uses the same nodes. The three functions are removed. |
| S2 | `astmap/fit/tok.rs` (`unsafe_block`, `Tok::list`: `NAME :: NAME` folded into one path) and `astmap/fit.rs` (R110.3-6: the outer parentheses; R110.3-2: `unsafe { }` fits a plain block) | The block, the path, and the parenthesized expression of a token list. | The fit; yes. | Nodes `BlockExpr` (with its `unsafe` modifier), `Path`, `ParenExpr`. | An `unsafe` block fitted a plain block. | 40 | **Replaced** (design 116, R116-2): the fit compares nodes; `unsafe` is a token of the node `BlockExpr`, and the node inside `ParenExpr` is a node of the site. `unsafe_block` is removed. `Tok::list` stays for the readers of row S6. |
| S3 | `astmap/fit/tok.rs` (`with_locals`, `bound_names`, `arm_patterns`, `pattern_names`, `PATTERN_WORDS`) | The names that a closure body binds: a name after `let`, and each name of a `match` arm pattern that starts with a lower-case letter and that no `(`, `{`, or `:` follows. | The locals of a fit (R110.3-3); yes. | Nodes `IdentPat` of the parser library; name record `p` (a local against a constant). | A constant in a pattern with a lower-case name bound a name. | 90 | **Replaced** (design 116, R116-3): each `IdentPat` of a closure is a local; the name record `p` says if a name of the code is a local or a definition. The functions are removed. |
| S4 | `semilla-syntax/src/mapper.rs` (`pattern_names`, `bindings`, lines 210-240) | The same rule as S3 on a text split into tokens, with a bracket count for the `:` of a type. | The map of the diff (the locals of a body); yes. | Nodes `IdentPat` (node: yes), name record `p`. | As S3. | 40 | Small. **Open**: the map of the diff runs before the build and has no name record; a change of its locals changes the renames of the diff. Not done in design 116. |
| S5 | `semilla-verify/src/astmap/fit.rs` (`param_type`, `type_path`) | The type of a parameter from the text of a signature: the end of the parameter list by a bracket count over `(`, `<`, `[`; the path of a type by a split at `<` and a removal of `&`, `mut`, `dyn`, `impl`. | The type rule of a hole (R110.3-7); yes. | The node `ParamList` of the parser library (node: yes) for the place; `fn_sig` of the def for the type (the name record gives the def). | The `>` of `->` in an earlier parameter (`g: impl Fn() -> u32`) ends the list: the later parameters have no type, and the rule does not apply. A type through an alias is a different path. | 45 | Small. Before the records of a version, a hole of a type of a version waits (R112.2-10). With the records, the path of the type of the parameter still resolves through the `use` lines of the module (`sites::path_item`): the name record `p` at the place of the type gives the definition. |

Rows of design 116 (open):

| Id | Place | Computes | Users; before the build? | Source; node? | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| S6 | `astmap/fit/tok.rs` (`Tok::list`, `paths`), `astmap/types.rs`, `astmap/moved.rs` (`calls`, `found_in`, `tokens_at`) | The tokens of a text for the pair of types and for the moved code: a call of a callee by its last name, a node whose token text is a part of a body. | Pass A (R106.18-1, R106.20-1); yes. | The nodes of the parser library; name record `p` (the definition of a call). Node: yes. | A call of another function with the same last name is a call of the callee. | 300 | Medium: the readers of the pair of types read nodes. |
| S7 | `astmap/fit/node.rs` (`Matcher::name_ref`: the node `NAME_REF` of a method call and of a field) | A method name and a field name of a closure fit the code by their text. | The fit (R116-4); yes. | Name record `p`: the driver writes the method of each call and the field of each access from the type check (`type_dependent_def_id`, `opt_field_index`). | A method of another trait with the same name fits. | 0 (a rule of the matcher) | Small. Before the name record of the version, the name waits (R112.2-10). With the record, the text compare stays: the method of the closure needs a record of the intent crate (S8). |
| S8 | `astmap/fit/node.rs` (`Matcher::path` with no facade, `Matcher::ident_pat` with a definition) | A path of a closure with no facade of a version (the standard library, a dependency, the prelude) and the name of a constant in a pattern fit the code by their text. | The fit (R116-4); yes. | The intent crate: rustc resolves each path of the intent file (design 78); a record of its names. | `Vec::new` of a type alias `Vec` of the crate fits `Vec::new` of the standard library. | 0 (a rule of the matcher) | Medium: a name record of the intent crate. |

Not read in full for this class: `astmap/moved.rs`, `pattern.rs`, `template.rs`, `equiv.rs`,
`rewrites.rs`, `transforms.rs`, and `codemap.rs`. The heads of `rewrites.rs`, `transforms.rs`,
and `codemap.rs` say that they read the element compare of the MIR (design 90) and the checks of
`semilla-normal`; `pattern.rs` works on the nodes of the tree.

## The count of the rows

| Class | First reading | Second reading | All | In work |
|---|---|---|---|---|
| 1 names | 6 | 6 | 12 | 3 |
| 2 expansion | 5 | 0 | 5 | 0 |
| 3 conditions | 9 | 2 | 11 | 4 |
| 4 the crate and its files | 5 | 3 | 8 | 3 |
| 5 types and signatures | 3 | 5 | 8 | 0 |
| 6 the public API | 3 | 1 | 4 | 3 |
| 7 calls and control flow | 4 | 1 | 5 | 0 |
| 8 identity | 2 | 4 | 6 | 0 |
| 9 the language | 5 | 0 | 5 | 0 |
| 10 spans | 0 | 0 | 0 | 0 |
| 11 docs | 0 (X5 is in class 2) | 0 | 0 | 0 |
| 12 syntax rules on tokens | 0 | 5 (and 3 open rows of design 116) | 8 | 0 |
| **All** | **42** | **25** | **67** | **13** |

Done: 3 rows of 67. T4 is removed (2,125 lines of the source, 434 lines of the tests). I5 and I6 are replaced (design 111.8).

The row A4 comes from design 114. By crate, all rows: `semilla-verify` 37 (25 + 12), `semilla-syntax` 13 (11 + 2), `semilla-smt` 3,
`semilla-mir` 3, `semilla-core` 3, `semilla` 3 (2 + 1), `semilla-normal` 3 (1 + 2), `semilla-ui`
2, `semilla-intent` 1. The row T8 has places in five crates; the count puts it in
`semilla-verify`. `semilla-intent-macros` and `semilla-intent-prelude` have no row: the macros
add doc links that the resolver of rustc resolves, and the prelude is the documented surface of
the language.

By the source of the replacement (each row counts one time, by its main source):

| Source | Rows |
|---|---|
| A record of the driver that exists (the name record, the `cfg` record, the unit record, the expansion record, the front record, the symbol record, the effect record, the graph) | 33: N1-N10, N12, X1-X4, C1-C4, C11, F2-F4, A1-A3, K1, K2, K4, I1, I3, T3, T8 |
| A new record of the type check or of the tables of the compiler | 13: T1, T2, T5, T6, T7, K3, N11, I4, S5, L3, L4, L5, A4 |
| Cargo (`cargo metadata`, the JSON messages, the configuration values, dep-info) | 8: C7, C8, C9, F1, F5, F6, F7, F8 |
| rustdoc | 1: X5 |
| The nodes of the parser library and the name record `p` | 4: S1-S4 |
| Removed: no answer where the compiler has none | 8: C5, C6, C10, I2, K5, T4, L1, L2 |

The lines of hand-made code that go away, as an estimate from the sizes: about 12,700 in the rows
of the first reading and about 4,200 in the rows of the second reading, so about 16,900 in all.
Not all of it goes: the code that asks a record is new code (an estimate: one tenth of the
size). The largest parts: C6 (about 4,000), T4 (about 1,850; removed: 2,125), K5, N3, and C4
(about 1,000 each).

## Replaced

Each replaced row has its commit rule: the code asks the source, and the hand-made code is gone.

- **N1 (design 112, R112.2-7):** each name of a statement and each name of the fit of a pair of
  code comes from the front end record and the name record of the compiler. A version with no
  record waits for the front end; no rule of the item tree answers in its place. A command with
  no build reads the two records of each stored version (R112.2-6).
- **N8 (design 116, R116-3):** a path of a closure fits a path of the code when the two records
  give one definition. `Tok::names` is gone.

- **F1 (design 115):** the packages, the targets, the kinds, and the editions come from `cargo
  metadata` (`semilla-syntax/src/metadata.rs`, `Workspace::load_with_store`). The app runs it
  with the dependency graph, so each `path` package of the tree is in it. The manifest reader
  (`find_packages`, `manifest_targets`, `manifest_edition`, `find_manifests`, `read_manifest`)
  and `Workspace::load` are gone. A tree for which cargo fails gives the error of cargo. A
  manifest that is not in the graph of cargo gives no package.
- **C7 (design 115):** the feature state of a selection is `resolve.nodes[].features` of `cargo
  metadata` with the feature arguments of the selection (`app.rs` `selection_metadata`). The
  features of a selection that cargo does not find come from the error of cargo
  (`semilla-normal` `MissingFeatures`). `feature_state` and `missing_features` are gone.
- **C8 (design 115):** the features of a member are `packages[].features` of `cargo metadata`
  (with the implicit feature of each optional dependency, `StepConfigs::features`). The text
  scan of `[features]` is gone.
- **A2 (design 114, R114-6):** a changed re-export comes from the export tables of the front
  end record of the two versions: each name with its item, its visibility, and the place of its
  import. The word search of the `pub use` lines is gone.
- **F3 (design 114, R114-7):** the crate roots of a file are the roots of the units whose file
  table has the file. `file_roots` is gone.
- **C2 (design 114, R114-8):** the code of a test, a bench, or an example comes from the units
  and the target kinds of `cargo metadata`. The folder and path rules are gone.
- **C11 (design 114, R114-10):** the review page reads the test mark of the compiler, and says
  that it waits with no record. The path rule is gone.
- **A4 (design 114, R114-9):** the entry of the page graph is the entry function of the
  compiler (`entry_fn`). The name rule is gone.

## The examples

Each example is a crate of one file with one step. The runs used the release binary of this
tree, `semilla step "INTENT"` with no intent file, and the configuration `dev`.

**E1 (rows C1, A1): a public module with `#[cfg(not(test))]`.** The step changes `u32` to `u64`
in `api::limit` (under `#[cfg(not(test))]`) and in `open::limit` (no `cfg`). The output:

```
MIR changes with no claim: `e1::api::limit` (src/lib.rs:3): no template: test, bench, or example code (the intent crate links the libraries only, design 78)
◆ f1 type change (…): type `u32` → `u64` in 2 places: parameter `x` of `e1::api::limit`, return type of `e1::api::limit` [declaration · code different]
◆ f2 type change (…): … of `e1::open::limit` (the public API can change: a d…
    ! public API: the compare does not cover the code of a different crate
```

The compiler knows: the library unit has no `test` in its `cfg` set, so it compiles
`api::limit`, and its effective visibility is public (name record `d.v`). The fact f1 has no
public API note, and the body gets no template.

**E2 (rows T1, T2): a bound with a shorter path.** `fn show<T: fmt::Debug>` becomes
`fn show<T: Debug>` (with `use std::fmt::Debug`). The output:

```
◆ f1 type change (…): generics of `e2::show` `<T: fmt::Debug>` → `<T: Debug>` (the public API can change: a different crate can use the item) [declaration · code equal]
    ! public API: the compare does not cover the code of a different crate
```

The compiler knows: the predicates of `show` are equal (`predicates_of`: `T: core::fmt::Debug`
in the two versions). No type changes, and the public API does not change.

**E3 (row F4): a text file that the code reads through a computed path.** `include_str!(concat!("da", "ta.txt"))`, and the step changes `src/data.txt`. The output:

```
◆ f1 replace (…): src/data.txt: changed [file · code different]
    expansion: `include_str!(concat!("da", "ta.txt"))` at `e3::banner/tail` (src/lib.rs:2): expansion changed: only the context of the call changes: the file `src/data.txt` …
```

The output has no error: the expansion record of the compiler gives the line. The text rule of
`is_inert_file` stays a risk only where no record exists.

**E4 (row T2): a new value of a constant.** `pub const LIMIT: u32 = 10;` becomes `= 12;`. The
output:

```
◆ f1 type change (Semilla; R90.2-4, a changed declaration; …): value of `e4::LIMIT` changed: 10 → 12 (the public API can change: …) [semantics · code different]
```

The compiler knows: `type_of(LIMIT)` is `u32` in the two versions. Only the value changes.

**E5 (row N3): a rename of a method that a call names through a type alias.** `inner::Helper::run`
becomes `start`, and the call `H::run(x)` (with `pub type H = inner::Helper;`) becomes
`H::start(x)`. The output:

```
◆ f1 rename (…): renamed `e5::inner::Helper::run` → `e5::inner::Helper::start` [rename · code equal]
    note: 1 site(s) by name (the syntax tree does not give the type of the receiver or the target of the path)
```

The compiler knows: the name record `p` resolves `H::run` at `src/lib.rs:13` to
`e5::inner::Helper::run`. So the site is a sure site.

The examples E6 to E10 are from the second reading. Each one is a crate of one file in a git
repository with one commit, and one step `semilla step TITLE --intent .semilla/intent/step.rs`
with a small intent file of the method form, the release binary of this tree, and the
configuration `dev`.

**E6 (row S1): a hole across a precedence.** `a + b * 2` becomes `a + b << 1`. The statement is
`s.rewritten(|x: u32| x * 2, |x: u32| x << 1, …)`. The output:

```
accepted: step 0 "use a shift" stored in group G1 "use a shift"
  ✓ a1 same: rewrite `fn shift__rewritten_1` (…) (holds: the closure pair fits 1 site(s) by the syntax, each with one binding (R110.1-1): `g1::f` (src/lib.rs:-2))
  s.rewritten at .semilla/intent/step.rs:8 (group `shift`, a1): the form holds; only it explains 2 changed line(s): src/lib.rs:2, src/lib.rs:-2
```

The compiler knows: the old code is `a + (b * 2)` and the new code is `(a + b) << 1`. No binding
of `x` gives the two sides, so the statement is false. The judgment line of the same output says
"not decided" and the case table has 2 removed and 2 new cases, but the form "holds" and the
statement explains the 2 lines.

**E7 (row N7): an impl through a type alias.** `type Basket = model::Cart;` and `impl Basket {
fn total }`; the body of `total` changes. The statement is `s.changed("g2::model::Cart", …)`. The
output:

```
rejected: step 0 "double the total" is not stored
  ✗ a1 change: `g2::model::Cart` "Each method of the cart doubles its result." (false: the tag `change` does not agree with the edit that Semilla sees)
  ◆ f1 replace (Semilla; …): changed expression `self.n` → `self.n * 2` at `g2::Basket::total/tail` [semantics · code different]
```

The compiler knows: the impl is an inherent impl of `g2::model::Cart` (`inherent_impls`), and the
method is `g2::model::Cart::total`. The statement is true.

**E8 (row N8): a call of a different function with the same last name.** The modules `a` and `b`
each have `norm`; the code calls `norm(x)` with `use b::norm;`, and the step adds `+ 1`. The
statement names `before::g3::a::norm`. The output:

```
accepted: step 0 "add one to the half" stored in group G1 "add one to the half"
  s.rewritten at .semilla/intent/step.rs:8 (group `half`, a1): the form holds; only it explains 2 changed line(s): src/lib.rs:9, src/lib.rs:-9
```

The compiler knows: the call at `src/lib.rs:9` resolves to `g3::b::norm` (name record `p`), not
to `g3::a::norm`. The statement names a different function.

**E9 (row F8): a file name in a comment of a configuration file.** `.cargo/config.toml` has the
comment `# The release notes are in notes.txt; no tool reads them.`, and the step changes
`notes.txt`. The output:

```
  ! build code changed in step 0: notes.txt (a configuration file of the tree has this file name). It runs in the sandbox during each check, and it can change each result from step 0 on. …
```

Cargo knows: no configuration value names the file (the file has no key). The file is no build
code.

**E10 (row T5): a conversion that calls a constructor.** The field `n` becomes `count`, a new
function `make` builds a `Cart`, and the statement is `s.reshaped(|old: before::g5::Cart|
after::g5::make(old.n), …)`. The output:

```
rejected: step 0 "rename the field" is not stored
  > error[E0573]: cannot find type `make` in crate `after::g5`
  s.reshaped at .semilla/intent/step.rs:9 (group `field`, a1): false; only it explains 0 changed line(s)
```

The compiler knows: the closure returns `after::g5::Cart` (the type check of the closure). The
lowering wrote the path of the call as the return type.

## The plan

One table of batches for all 66 rows. Each batch goes by its source. "New records" names what
the driver or the tool must record that it does not record today. "The wait" says what the
output of a step loses, or gets only after the build, when the batch is done: before the build no
text rule gives a first answer (R113-2).

| Order | Batch | Rows | Source | New records | Effect | Risk | The wait |
|---|---|---|---|---|---|---|---|
| 0 | The rows in work | N1, N2, N6; C1, A1, A2, A3, F3; F1, C7, C8, F5, C9 | The name record and the front record (design 110, 112); the unit record; `cargo metadata` | As the changes in work say. | High (E1, E5, each public API note). | Medium. | The fast run of pass A has no answer for a name before the front end ends. |
| 1 | Remove the code with no user | T4 | Removed | None. | No change of an output (no user). About 1,850 lines go. | Small. | None. |
| 2 | The name record and the front record that exist | N3, N4, N7, N8, N9 (the name part), N10, N12, T3, T8, I1, I3, C11 | Name record `p` and `d` (`d.k` for the kind); front record (design 112) | The front record gets the self type def of each impl (`type_of` of the impl, `ty_adt_def`) and the result of `inherent_impls`, `trait_impls_of`. The name record `p` gets each path of a pattern with its resolution (a local against a constant). | High: E5, E7, E8; each "by name" note; each kind by case. | Medium (N3 is the largest). | The scope of a statement on a type, the fit of a path, and a rename site wait for the front end. |
| 3 | Cargo | F6, F7, F8 (and C7, C8, F1, F5, C9 in batch 0) | `cargo metadata` with the dependency graph; the JSON messages of cargo; the configuration values (`cargo config get --format json-value`); dep-info of the build scripts and proc macro crates | The tool reads the JSON messages in place of the text of stderr; a compile with `--emit=dep-info` of each build script and proc macro crate (no run). | Medium: E9 (a false "build code" mark); the units of a failed build. | Small for F6, F7; medium for F8 (the gate stays before each run of code of the tree). | The gate waits for `cargo metadata` and the dep-info compile; both run no code of the tree. |
| 4 | The expansion record that exists | N5, X2, X3, X4, N9 (the macro and derive part) | Expansion record (design 63, 65): the def path of each macro call, `MacroKind::Derive` of each derived impl | The expansion record gets the derive origin of each impl (the expansion of its span), if it does not have it. | Medium. | Small. | The meaning of a macro call waits for the build (phase 1 shows the call only). |
| 5 | The `cfg` record and the unit record that exist | C3, C4, F2, F4, X1, C2, and the compiled part of C5 | Name record `c`; unit record (the files of the source map) | None. | Medium. | Medium. | A condition that no checked unit evaluates has no value: the output says that the compiler did not see the code. |
| 6 | A new record of the type check and of the tables of the compiler | T1, T2, T5, T6, T7, K3, N11, I4, S5, L3, L4, L5 | The queries `predicates_of`, `type_of`, `fn_sig`, `generics_of`; `typeck` of each closure of the intent crate (`node_type` of its body); `def_path_str` under `with_no_trimmed_paths`; `get_diagnostic_name`, `lang_items`, `trait_of_item`; `resolve_instance` of `PartialEq::eq`; the `Assert` terminators; `rustc_span::symbol::kw`, `rustc_feature::BUILTIN_ATTRIBUTES` | A record of the type of each changed def (its predicates, its type, its signature, its generics) next to the name record; the diagnostic name of each callee in the symbol record; for the intent crate a first compile that gives the type of each closure body before the lowering of `s.reshaped`; one table record of the keywords, the built-in attributes, the implicit traits, and the standard crates. | High: E2, E4, E10; each "type change" label. | Medium (a new record and its store; the lowering of the intent file needs a compile before it). | A label of a declaration and a relation wait for the build. |
| 7 | The fit on the nodes | S1, S2, S3, S4 | The nodes of the parser library; name record `p` for the names of a pattern; the expanded code of the compiler (the text of the expansion record, parsed by the parser library) for the inside of a macro call; the parser of macro definitions of the compiler for the arms of a `macro_rules!` macro | The expansion record already has the text of each expansion. No new record for code outside a macro. | High: E6 (a statement that "holds" for a change of the value). | Medium: each fit rule of design 106 and 110 changes. | A site inside a macro call waits for the expansion record. |
| 8 | Remove the answers for code that the compiler did not see | C5 (the other part), C6, C10, I2, K5, L1, L2 | Removed | None. The output says that the compiler did not see the code, with the `cfg` text; a build of the configuration that compiles the change gives the data. The tokens come from the parser library. | Medium: fewer proofs in code under a `cfg`; no wrong one. | Medium (C6 is about 4,000 lines; many cases change). | A proof for a configuration that the step does not build waits for a build of that configuration. |
| 9 | Pages from the records | K1, K2, K4 | The symbol record (design 44), the graph `g` (design 60), the effect record (design 64) | None. | Low (the review page). | Medium. | The page of a step waits for its build. |
| 10 | rustdoc | X5 | `cargo test --doc -- --list`; the JSON output of rustdoc (nightly): `docs`, `links` of each item | A rustdoc run of each version that a doc change touches. | Low. | Small. | A doc fact waits for the rustdoc run. |

**A note on the structural search of the parser library project (not a decision).** The project
of the parser library has a structural search engine: a pattern with placeholders matches syntax
nodes, and a placeholder binds a node. The fit of a pair of code (S1 to S3) can use the tree in
that way: a hole binds one expression node, so a precedence is never crossed (E6), a block, a
path, and parentheses are nodes (S2), and a pattern binding is an `IdentPat` node (S3). Open:

- The engine resolves the paths of a pattern with the semantic model of rust-analyzer. That
  model is a second front end, not the compiler: by R113-2 the paths come from the name record
  `p`, and only the syntax part of the engine fits.
- The inside of a macro call has no node in the tree of the file. The fit there needs the
  expanded code of the compiler, and the place of each expanded node in the source (the spans of
  the expansion record).
- The engine is a part of the analysis crates of rust-analyzer, not of the parser crate that
  Semilla uses. A new crate dependency needs a decision of the user.

## No row stays hand-made

The words of the user (2026-11-30): "We shouldn't keep anything hand made. We can use rust docs
for the docs." So no row of this register ends as "stays". Each row ends as "replaced" (the code
asks the compiler, cargo, or rustdoc) or as "removed" (no answer where they have none). The
first reading proposed to keep the rows below; each one has its source here.

- **F2, X1 (the module tree, the modules of a macro call):** the unit record gives the files of
  each unit, and the front end record gives the place of each item. Before the record of a
  version exists, a fact about that version waits for the build.
- **C5, C6, C10, I2, K5 (the code of a configuration that the step does not build, the copy of
  the method lookup):** no hand-made analysis. The output says that the compiler did not see the code, with the `cfg` text. A
  build of the configuration that compiles the change gives the data of the compiler.
- **C9 (the prediction of a configuration that is not built):** the features come from
  `cargo metadata`. A part of the prediction with no source in cargo or in the compiler goes.
- **X5 (the doc tests) and each reader of a doc text:** rustdoc.
- **L1, L2 (the lexers):** removed. The tokens come from the parser library (the parser of
  rust-analyzer; its lexer is the lexer crate of the compiler). The parser library is the one
  part that is not the compiler: it gives the tokens, the comments, and the layout of a file,
  which the tree of the compiler does not keep. It gives no fact about the meaning of the code.
- **S1 to S5 (the rules of the syntax on tokens):** the nodes of the parser library give the
  structure of the code that it parses; the expanded code of the compiler gives the inside of a
  macro call. No rule of the syntax of Rust on a list of tokens stays.
- **T4 (the SMT encoding from the syntax):** removed; it has no user in the product.
- **F8 (the gate of the build code):** it must decide before code of the tree runs. Its sources
  (`cargo metadata`, the configuration values of cargo, the dep-info of a compile) run no code
  of the tree, so the gate keeps its place and loses its text rules.
- **L3, L4, L5 (the keywords, the built-in attributes, the implicit traits, the standard
  crates):** a record that the driver writes from the tables of the compiler.
- **Code that does not compile:** a tree that does not pass the front end has no record. The
  build check rejects the step, and no text rule gives an answer in place of the compiler.
- **A first answer before the build:** there is none. A fact waits for the record. The diff of
  the two trees and the fit of tokens at a known place need no rule of the language, so they
  do not wait.

## The guard

A test `crates/semilla/tests/handmade.rs` (not built yet), in the style of
`crates/semilla/tests/names.rs`:

1. **Each row names code that exists.** The test reads the tables of this file. Each function
   in the column "Place" must exist in its file (a scan for `fn NAME`). A row with no function
   fails, so a removed copy removes its row.
2. **A scan for the known shapes of a hand-made copy.** Each match in `crates/*/src` (not in
   the tests) must be in a function that a row names:
   - a call of `parse_use`, `use_leaves`, or `use_names` (the resolution of a `use` line);
   - a text search for `cfg` or `test` in the text of an attribute (`attr.text.contains(`,
     `attr.path == "cfg"`);
   - a read of `Cargo.toml` or `Cargo.lock` text, or a `toml::Table` of a manifest, outside the
     file facts;
   - `starts_with(char::is_uppercase)` and `.is_some_and(char::is_uppercase)` (the kind of a
     name by its case);
   - a compare of `item.vis` with `"pub"`;
   - a call of `cfgcond::eval`;
   - a constant array of structs with a name field (`STD_MACROS`, `BUILTIN_ATTRIBUTES`): the
     name list test does not see such a list now.
3. **What a scan cannot find.** A new heuristic of a new shape (a suffix match on a path, a
   word search in a signature, a guess from a folder name) has no fixed text. For such code the
   review rule of design 113 applies: a pull request that adds a copy adds its row, with its
   reason.

## What the reading did not cover

The second reading read the parts of the earlier list by a scan for the known shapes (a split of
a path at `::`, the case of a first letter, a read of `Cargo.toml` or `Cargo.lock`, a compare
with a name of the standard library, a use of the parser library), and then the functions that
the scan found. It read the head of each file of the earlier list. So a row of a new shape can
still be in these parts:

- `semilla-verify`: `typepair.rs`, `checks.rs`, `owners.rs`, `remaining.rs`, `template.rs`,
  `hints.rs`, `expand.rs` only at the matches of the scan; `rewrites.rs`, `transforms.rs`,
  `codemap.rs`, `joint.rs`, `flow.rs`, `links.rs`, `equiv.rs`, `methods.rs`, `cases.rs`,
  `comments.rs`, `organize.rs`, `astmap/moved.rs`, `pattern.rs` only in their heads.
  `astmap/fit.rs` and `astmap/fit/tok.rs` are read in full for class 12.
- `semilla-syntax`: `diff.rs`, `tree.rs`, `comments.rs`, `stored.rs`, `rs.rs` only at the
  matches of the scan; `mapper.rs` at `pattern_names` and `bindings`.
- `semilla-mir`: the heads of each file, `config.rs` (its lists), `rival.rs`, and `effects.rs`
  (`SeqCallee`). The driver reads the compiler; `term.rs`, `normalize.rs`, `print.rs`, `ir.rs`,
  `reach.rs`, `expand.rs`, and `symbols.rs` are not read past their heads.
- `semilla-smt`: the head of `lib.rs`, the callers of its API, `lower.rs` and `types.rs` at the
  matches, `mir/claim.rs` at the matches. `mir.rs` (about 5,900 lines) only at the matches.
- `semilla-normal`: the heads, `cargo.rs` at its functions of the cargo output. The element
  compare and the transformations work on the records of the driver.
- `semilla`: `buildcode.rs`, `buildcode_scan.rs`, the earlier files; `app.rs`, `oracle.rs`,
  `intent.rs`, `recstore.rs`, and `git.rs` only at the matches of the scan.
- `semilla-ui`: `summary.rs` and `ctx.rs` at the matches; `export.rs`, `api.rs`, `search.rs`
  only at the matches.
- `semilla-intent`: the heads, `methods.rs` (its type texts), `prelude.rs` (its tables); the
  parser of the claim bodies (`parse.rs`, `parse/exprs.rs`) is the parser of the language of
  Semilla, not a copy of a fact of the compiler, but its use of the type texts is not read.
- `semilla-intent-macros` and `semilla-intent-prelude`: the heads only.
- Class 11: the search for a reader of an intra-doc link was a text search only.
