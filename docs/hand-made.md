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
file does not go deep into such a row.

## What is not in the register

The reading saw these parts, and they are not hand-made in this sense: the compiler has no such
fact, because it sees one version only.

- The diff of the two syntax trees (`semilla-syntax/src/diff.rs`, `net.rs`, `mapper.rs`).
- The fit of a token tree with holes (`semilla-verify/src/astmap/fit.rs`, `fit/tok.rs`).
- The pairs of the items of the two versions (`identity.rs` `candidates`, `similarity`;
  `semilla-core/src/matcher.rs`).
- The map of the diff and the map from a MIR element to a node (`diffmap.rs`, `mirmap.rs`):
  `mirmap.rs` starts from the spans of the driver.
- The count of the lines, the cover check, the positions (`positions.rs`, `linediff.rs`).
- The text of the output.
- The items of the expanded code (`made.rs`): the driver gives each item with its place.

## Class 1: names

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| N1 | `semilla-verify/src/astmap/syntax.rs` | The definition of each path of an intent file, by the item tree of each version. | Pass A; yes (design 110: the fast run has no build). | Name record `p` and `d`; the front end record of design 112. | **In work.** | 322 | **In work.** |
| N2 | `semilla-verify/src/identity/paths.rs` | The path of an item by its definition, and the self type of an inherent method through the `use` lines of its module. | Pass A, pass B join (R110.6-1, R110.6-2); yes. | Name record `d` (def path, `t`); query `impl_trait_header`, `type_of` of the impl. | **In work.** | 145 | **In work.** |
| N3 | `semilla-verify/src/sites.rs` (`ItemScan::resolve`, `resolve_from`, `step`, `in_module`, `use_path`, `glob_lookup`, `classify`) and `sites/resolve.rs` (`resolve`, `by_name`) | The class of each token with the old name of a renamed item: a sure site, a sure other thing, or a site "by name". | Pass A (the rename map of a pair), the output (the note "N site(s) by name"); the first answer prints before the build, the result does not need to. | Name record `p`: each resolved name of the source, also in a `use` line and in a macro input, with its definition. | A member after `.` and a path through a type alias are "by name" (the module comment, class 4; example E5). A token in the input of a macro that the tree cannot read is "by name". Two imports of one name give no target. | about 1,000 | Medium: the record has no answer for code under a false `cfg`; the text rule stays there. |
| N4 | `semilla-verify/src/identity.rs` (`target_in`, `name_targets`, `use_names`, `module_of`) | The item of the workspace that a name of an item text means, through the `use` lines, to a depth of 8. | `sites.rs`, `opaque.rs` (the hard names), pass A; yes for pass A. | Name record `p`. | Two imports of one name (two name spaces, or a `cfg`) give no target. A crate outside the workspace gives no target. A glob import and the prelude are not read. A name in a macro call is skipped. | 110 | Small. |
| N5 | `semilla-verify/src/srcconfig.rs` (`Scan::call`, `Scan::hidden`, `Scan::workspace_macro`) | The definition of each macro call of a changed body: a workspace macro, a standard macro, or a macro that Semilla "cannot see into". | Pass B (the build configuration rule of a body); no. | Expansion record: the def path of the macro of each call (`ExpnKind::Macro`, `ExpnData::macro_def_id`). | `#[macro_use]` and a glob import from a crate outside the workspace make each name "hidden" (the wide rule). A macro path through a re-export is "not known". | 200 | Small for the compiled code; the rule for the code of another configuration stays (C5). |
| N6 | `semilla-verify/src/paths.rs` | The compare of two item paths that an agent writes, part by part. | The facts of the agent (`--same`, `--change`); yes (the check of the input). | The intent crate: rustc resolves each path of an intent file (design 78). | No error found for the forms that the module lists. A path through a re-export or an alias is a different path. | 400 (part) | Small, after N1. |

## Class 2: expansion

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| X1 | `semilla-syntax/src/load.rs` (`load_declared`) | The modules that a macro call makes: each `mod NAME;` line in the input of a macro call gets a file and a module. | Pass A (the item tree); yes: the tree is the input of the diff. | Name record `d` (each module with its file); unit record (the files of the source map). | A macro that makes a `mod` line from other tokens (a name made by `concat_idents!` or by a procedural macro) gives no module. A macro that drops its input gives a module that the compiler does not have. | 100 | Stays for pass A; add a check against the unit record after the build (small). |
| X2 | `semilla-verify/src/facts.rs` (`attribute_macro`, `order_inputs`, `attribute_macro_moves`) | If an attribute is an attribute macro: each name that is not on the list of built-in attributes, of lint tools, or `derive`, `repr`, `cfg`, `cfg_attr`. | The facts (the order rule of a type, R65.9-1), the spotlight; no. | Expansion record: each attribute macro call (`MacroKind::Attr`) with its def path; name record `d.h` (the inert attributes that the compiler keeps). | An inert attribute of a tool (`#[serde(...)]` as a helper) is a macro when the record has no `h` for the item (code under a false `cfg`, a tree with no record). | 80 | Small. |
| X3 | `semilla-verify/src/opaque/shadow.rs` (`Shadow::of`) and `opaque.rs` `TRUSTED_CRATES` | If a `derive` name means the derive of the standard library, by the imports of the file. | Pass B (the opaque inputs); no. | Expansion record: the def path of each derive macro (`core::fmt::macros::Debug` against another crate). | A derive from another crate with the name of a standard derive needs the import scan; a re-export of it is not seen. | 278 | Small for the compiled code. |
| X4 | `semilla-core/src/names.rs` (`STD_MACROS`, `std_macro`, `has_expressions`, `panics`, `reads_file`, `depends_on_file_path`, `cfg_free_macro`) | The meaning of each standard macro by its name: it panics, it reads a file, it reads the build configuration. | `srcconfig.rs`, `made.rs`, `lib.rs` `panic_sites`, phase 1; partly yes (phase 1 prints before the build). | Expansion record: the def path of the macro; the driver already decides the built-in macros by `#[rustc_builtin_macro]` (`config.rs` `PURE_BUILTIN`, `NOT_CONFIG`). | A workspace macro with a standard name (`macro_rules! panic`) has the standard meaning when `Scan::hidden` does not see it. The list is an array of structs, so `docs/name-lists.md` has no row for it and the name list test does not see it. | 120 | Small for the compiled code; the phase 1 answer stays. |
| X5 | `semilla-syntax/src/doc.rs` | The code part of a doc text: a superset of the code blocks that rustdoc finds. | The facts (a doc change that changes a doc test); yes for the facts of phase 1. | rustdoc (`cargo test --doc -- --list`), not the build of the check. | No error found: the reader is a superset by its design, so a difference with the Markdown reader of rustdoc cannot hide a test. | 172 | Stays (see "Rows that stay hand-made"). |

## Class 3: conditions

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| C1 | `semilla-syntax/src/load.rs` (`is_cfg_test`) and the field `Item::test` | If a module is test code: a `cfg` attribute whose text contains `test`. | `lib.rs` `api_reach`, `impl_reach`, `is_public`, `panic_sites`, `tested-by`; `astmap.rs` `test_code` (R79.3-2); `made.rs`; yes for phase 1. | Unit record: the unit of the library has no `test` in its `cfg` set; name record `c` (the value of each `cfg`). An item is test code when no unit without `test` compiles it. | `#[cfg(not(test))]` and `#[cfg(feature = "contest")]` on a module make each item of the module test code (example E1). A function uses the attribute name (`#[test]`), so a function has no such error. | 3 (and the users) | Small: `cfgcond::eval` with the atom `test` gives the answer from the text for phase 1, and the unit record decides after the build. |
| C2 | `semilla-verify/src/agent.rs` (`bench_file`), `astmap.rs` (`test_code`) | If an item is in a bench, a test, or an example target: a folder named `benches`, or the text ` (test "` in the path. | The facts of the agent, the templates of pass A; yes. | `cargo metadata` target kinds (already in `Workspace::targets`); unit record (the root of each unit). | A library module in `src/benches/` is a bench file. A bench target with a `path` outside `benches/` is not. | 10 | Small. |
| C3 | `semilla-verify/src/cfgcond.rs` (`parse`, `eval`, `atoms`, `conditions`, `own_conditions`, `Cover::covers`) | The value of a `cfg` condition in each checked unit, from the text of the condition and the true `cfg` set of the unit. | Pass B (the cover of the conditions, `joint.rs`); no. | Name record `c`: the value of each `cfg` and `cfg_attr` that the compiler evaluated, in each checked unit. | `version(…)`, `accessible(…)`, and each other form that `parse` does not know are "not covered" (the safe side). A condition inside code that an outer false `cfg` removes is never evaluated by the compiler, so the record has no value there. | about 650 | Medium: keep `eval` only for a condition that the compiler did not evaluate. |
| C4 | `semilla-verify/src/uncompiled.rs` (`regions`, `condition`, `check`, `dead_edits`, `whole_check`) and `uncompiled/spotlight.rs` | If a changed token is dead: no checked unit reads its file, or no unit makes each `cfg` around it true. | Pass B (the spotlight "inactive code"); no. | Name record `c` (the place of each false `cfg` and the item that it removes); unit record (the files of each unit). | A token in a macro input with a `cfg` condition is dead unless one condition is true and false in the units (the module comment). The regions come from a token scan, so a `cfg` that a macro makes is not seen. | about 1,000 | Medium. |
| C5 | `semilla-verify/src/srcconfig.rs` (`Scan::stream`, `Scan::uses`, `apply`, `free_parts_only`, `token_reader`) | The uses of the build configuration in the token text of a changed body: each `cfg`, `cfg_attr`, and each macro or attribute that Semilla cannot see into. | Pass B (a body proof holds only for the checked configurations); no. | Name record `c` and the expansion record for the compiled code. No source for the code of a configuration that the step does not build. | An attribute outside the allow lists makes the body "not known". A text that does not lex gives "text that Semilla cannot read". | about 600 | Partly stays (see "Rows that stay hand-made"); the macro part goes with N5. |
| C6 | `semilla-verify/src/opaque.rs` and its modules (`build.rs`, `close.rs`, `roots.rs`, `root_kinds.rs`, `apply.rs`), with the lists `PRELUDE_FNS`, `STD_TYPES` (kind "default mode" in `docs/name-lists.md`), `WORDS`, `NUMERIC`, `PLAIN` | The items under a `cfg` whose other alternative can change a proof: the hard names, the opaque types, the opaque callees, the soft names. | Pass B (no proof for a body that names them); no. | No source for the alternative that the step does not build. Name record `p` for the meaning of a name in the compiled code (the module comment: the driver gives the resolved items of each body). | A name with the text of a hard name is hard also when it means a different item (the default is opaque). `PRELUDE_FNS` and `STD_TYPES` decide by the short name. | about 4,000 | Stays in its core; the name parts go with N3, N4 (medium). |
| C7 | `semilla-normal/src/cargo.rs` (`feature_state`, `missing_features`) | The features of each workspace package for a feature selection, from the feature tables of `cargo metadata --no-deps`. | The list of the configurations (two selections with one state are one build, batch 5s); yes, before the builds start. | `cargo metadata --features … --format-version 1` with the dependency graph: `resolve.nodes[].features`. It runs before the build and needs no compile. | A feature that a different member or a dependency turns on (the feature unification of cargo) is not in the state. A `dep:` entry and a `pkg?/feature` entry are not followed (not read in full). | 80 | Small. |
| C8 | `semilla/src/app_confignote.rs` (`add_features_off`) | The features of a package that no checked configuration turns on, from the text of its `Cargo.toml`. | The output (the note of the configurations); no. | `cargo metadata`: `packages[].features` (it has each implicit feature of an optional dependency). | An optional dependency with no `[features]` entry (an implicit feature) is not in the note. | 30 | Small. |
| C9 | `semilla/src/oracle_predict.rs` (`predicted_truth`, `new_target_roots`) | The `cfg` set of each unit of a configuration that the step does not build: the checked set with the feature atoms of the configuration. | The output (an option in a line; never a result, R85.4-1); no. | No compiler record for a configuration that is not built. The feature part: `cargo metadata --features` (C7). | A `cfg` that a build script sets from a feature (`cargo:rustc-cfg`) is not in the prediction. | 70 | Stays as a prediction; the feature part goes with C7. |

## Class 4: the crate and its files

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| F1 | `semilla-syntax/src/load.rs` (`manifest_targets`, `find_packages`, `find_manifests`, `manifest_edition`, `load_manifests_with`) | The packages, the targets, and the edition from the text of each `Cargo.toml`, with the rules of cargo for the default targets. | `Workspace::load` (with no metadata), and each package of the tree that is not a member (a `path` dependency) in the app; yes. | `cargo metadata --format-version 1` (with the dependencies): each package of the tree with its targets, kinds, `src_path`, and edition. | `required-features` is not read. A `proc-macro` library is the kind `lib`. A target table with no `path` takes the first file that exists. The auto rules of the 2015 edition are not copied (not read in full). | 180 | Small. |
| F2 | `semilla-syntax/src/load.rs` (`CodeWalk::modules`, `CodeWalk::visit`, `mod_files_with`, `module_dir`, `module_files`) | The module tree of a target: each `mod x;` line to its file (also with `#[path]`), and each file of `include!`. | Pass A (the item tree of each version); yes: the tree is the input of the diff. | Unit record: the files of the source map of each unit; name record `d` (each module with its file). | `include!` comes from a text search (`match_indices("include!")`): a comment or a string with it adds a file, and a computed path (`concat!`) adds none. `module_files` parses with the 2021 edition. | 120 | Stays for pass A; add a check against the unit record (small). |
| F3 | `semilla-verify/src/srcconfig.rs` (`file_roots`) | The crate roots of each file, by the module items. | `lib.rs` `in_library`, `Scan::hidden`; no. | Unit record: `root` and `files` of each unit. | The result can have more roots than the compiler (the comment). A file with no module item has no entry, and the callers use the wide rule. | 30 | Small. |
| F4 | `semilla-verify/src/files.rs` (`is_inert_file`, `DESCRIPTIVE`, `spotlight`) | If a changed file or a manifest key can change the build: by the extension and the name of the file, and by the key, unless a text scan finds a read. | The file facts and the manifest facts; yes for phase 1. | Unit record (the files of the source map, also the files of `include_str!`); the dep-info of the compiler (`file_depinfo`, `env_depinfo`: each environment variable that `env!` reads). | A file with a listed extension that the code reads through a computed path is inert by the text rule. In the run of example E3 the expansion record gave the right line, so the output had no error. | 60 | Small. |
| F5 | `semilla-syntax/src/load.rs` (`compiled_path`, `target_end`, `target_root`) | The crate name of a target (`-` to `_`) and the path form ` (KIND "NAME")`. | Pass A and pass B join; yes. | `cargo metadata` target name; query `crate_name`. | No error found: the rule of cargo is the same. | 40 | Small (low effect). |

## Class 5: types and signatures

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| T1 | `semilla-verify/src/bounds.rs` | The normal form of the bounds of a declaration: a set of pairs of token text. | The facts (a changed declaration, the public API note); yes for phase 1. | Query `predicates_of` (or `explicit_predicates_of`) of the def in each version, printed with the def paths. | No name resolution (the module comment): `T: fmt::Debug` and `T: Debug` are different pairs (example E2). An alias of a trait is a different bound. | 211 | Medium: a new record of the predicates of each changed item. |
| T2 | `semilla-verify/src/diffmap.rs` (`is_type_change`), `edits.rs` (`type_change`) | If the change of a declaration is a "type change": each changed signature, member list, or field. | The label of the entry (R90.2-4); yes for phase 1. | Queries `type_of` and `fn_sig` of the def in each version (the driver calls both now). | A new value of a constant has the label "type change" (example E4: the type `u32` stays). A new bound with the same predicates has the label too (E2). | 110 | Medium: a record of the type of each changed def. |
| T3 | `edits.rs` (the words of a kind), `equiv.rs` (line 377), `checks.rs` (line 3070), `sites.rs` (`sure_binding`), `typepair.rs` (lines 617, 2301, 3004) | The kind of a name (a type or a value) by the case of its first letter. | The facts, the rename sites, the pair of types; yes for phase 1. | Name record `d.k` (the def kind), and `p` for a use. | A type with a lower-case name, or a constant or a variant with an upper-case name in a pattern. | 20 | Small. |

## Class 6: the public API

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| A1 | `semilla-verify/src/lib.rs` (`api_reach`, `member_reach`, `declaration_reach`, `impl_reach`, `assoc_reach`, `use_leaves`, and the notes `visibility_api_change`, `item_api_note`, `impl_api_note`, `derive_api_note`, `identity_api_change`) | If a different crate can name an item: the effective visibility from `pub`, the `pub use` lines, the macros, and `#[path]`. | The facts (the note "the public API can change"), the spotlight "public API"; yes for phase 1. | Name record `d.v` (query `effective_visibilities`). The function reads it, but only after three early returns: `item.test` (C1), `in_library` (A3), and a `vis` text that is not `pub`. | An item of a module with `#[cfg(not(test))]` is never public (example E1). A `pub use` through a macro or a glob gives "Maybe". | about 350 | Small: ask the record first; keep the text rule only with no record. |
| A2 | `semilla-verify/src/lib.rs` (`is_public`, `public_names`, `pub_use_changes`, `pub_use_gives`) | The re-exports of a module, by a word search in the text of each `pub use` line. | The facts (a changed re-export); yes for phase 1. | Query `module_children` (the exports of a module, with the re-exports); name record `d.v`. | A word of any `pub use` line of the crate with the name of the item makes it public, also in a different module. A glob re-export is not followed. | about 120 | Small. |
| A3 | `semilla-verify/src/lib.rs` (`in_library`) | If a file can be a part of a library: a target root of the file is not a bin, test, example, bench, or build script. | `api_reach`, `impl_reach`; yes for phase 1. | Unit record: a unit of a library target reads the file. | It uses `file_roots` (F3), so a file with no known root counts as a library file. | 12 | Small. |

## Class 7: calls and control flow from the syntax

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| K1 | `semilla-syntax/src/graph.rs` (`collect_calls`, `resolve_call`) | The call graph of the workspace: a call goes to a function whose path ends with the name; a method call goes to one of at most three methods with the name. | The review page (the graph, the callers, the call paths in `semilla-ui/src/graph.rs`); the property claims in `lib.rs` (the local calls); no. | The symbol record of design 44 (`semilla-mir/src/symbols.rs`: the def of each call of each MIR body); query `optimized_mir` call terminators. | A method name with four or more methods gives no edge. A path suffix picks the shortest path of the same crate, also when it is a different item. A call through a trait object, a closure, or an operator gives no edge. | 300 | Medium: the page reads the graph of the record of the last step. |
| K2 | `semilla-syntax/src/flow.rs` (`flow_view`) | The flow view of a function from the statements of its syntax. | The review page and `views.rs`; no. | The graph of each body of the driver (`g`, design 60). | A `?`, a `match` guard, a drop, and a panic path are not points of the view. | 490 | Medium (a view only). |
| K3 | `semilla-verify/src/lib.rs` (`panic_sites`), `checks.rs` (`item_panic_sites`) | The panic sites of a body: a method call named `unwrap` or `expect`, a panic macro by name (X4), an index. | The panic count; the spotlight "test without an assertion"; no. | MIR: each `Assert` terminator and each call of a panic lang item (query `lang_items`). | A method named `unwrap` of a user type counts. An overflow check does not count (the comment). A panic through a callee does not count. | 40 | Small. |
| K4 | `semilla-verify/src/scope.rs` (`STD_NO_IO`, kind "default mode" in `docs/name-lists.md`; `io_class`) | If a function of the standard library has input or output, by its module. | The property claim `no-io`; no. | The effect summary of each call of the driver (design 64, `semilla-mir/src/effects.rs`). | Each function outside the list counts as I/O (the safe side). | 40 | Small. |

## Class 8: identity

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| I1 | `semilla-syntax/src/load.rs` (`impl_owner`, `without_arguments`, `without_lifetimes`) | The key of an impl block: the text of its self type and its trait path (`<T as Trait>`). | Pass A (the item tree), the pairs of items; yes. | Name record `d.t` (the trait reference of the compiler); `identity.rs` `trait_path_pairs` already pairs by it when both trees have a record. | `impl fmt::Display for X` and `impl Display for X` have two keys; with no record, they are a removed and an added impl. | 40 | Small (after N2). |
| I2 | `semilla-syntax/src/load.rs` (the twin suffix `#N`), `semilla-verify/src/identity.rs` (`twin_keys`, `cfg_key`, `twin_identities`, `twin_pairs`) | The identity of two items of one path under different `cfg` attributes, by the text of their `cfg` attributes. | Pass A (the pairs of twins); yes. | Partly: the name record of each configuration has the variant that it compiles (`d`, `c`). No compile has the two variants together. | A new text of an equal condition (`cfg(unix)` → `cfg(all(unix))`) is a new key. | about 400 | Stays in its core (see "Rows that stay hand-made"). |

## Class 9: the language itself

| Id | Place | Computes | Users; before the build? | Source of the compiler | Wrong or not complete | Size | Replacement |
|---|---|---|---|---|---|---|---|
| L1 | `semilla-syntax/src/tt.rs` (`lex`, `TokenStream::from_str`, `COMPOUND`, `SHIFTS`) | A lexer of Rust text by hand, next to the lexer of `ra_ap_syntax`. | Each text check of the verifier (`cfgcond`, `srcconfig`, `uncompiled`, `opaque`); yes. | The lexer of `ra_ap_syntax` (the parser library that Semilla uses); `rustc_lexer` for the driver. | Not read in full. A text that does not lex gives "text that Semilla cannot read". | about 300 | Medium (the parser library, not the compiler). |
| L2 | `semilla-syntax/src/sites.rs` (`lex`, `keyword`, `places`) and `sites/scan.rs` | A second lexer by hand for the places of a name in a text. | The rename sites (N3); yes. | The tokens of the lossless tree (`cover.rs` takes them from the tree with no text search). | Not read in full. | about 400 | Medium. |
| L3 | The keyword lists: `srcconfig.rs` `KEYWORDS`, `mapper.rs` `KEYWORDS`, `opaque.rs` `WORDS`, `sites.rs` `keyword`, `diff.rs` `apply_fields`, and the path keywords (`crate`, `self`, `super`) of `checks.rs`, `lib.rs`, `sites.rs`, `identity.rs`, `astmap/types.rs`, `astmap/fit/tok.rs` | The keywords of the language. | Many; yes. | `rustc_span::symbol::kw` (the driver links it); the `SyntaxKind` of `ra_ap_syntax`. | No error found for the lists that the reading compared. Each list has a row in `docs/name-lists.md`. | 40 | Stays (a fact of the language). |
| L4 | `semilla-core/src/names.rs` (`BUILTIN_ATTRIBUTES`, `attribute_no_mir`, `attribute_no_cfg`) | The built-in attributes of the compiler and their effect. | X2, `srcconfig.rs`; yes for phase 1. | `rustc_feature::BUILTIN_ATTRIBUTES` of the pinned tool chain. | Not compared with the compiler list in this reading. The list is an array of structs: `docs/name-lists.md` has no row, and the name list test does not see it. | 40 | Small: a test that compares the list with the list of the compiler. |
| L5 | `semilla-core/src/names.rs` (`IMPLICIT_TRAITS`, `STD_CRATES`) | The traits that the compiler calls with no call in the text, and the crates of the standard library. | Phase 1; yes. | Query `lang_items`; the crates of the sysroot (`semilla-mir/src/stdlib.rs` asks the compiler already). | No error found. | 10 | Stays (rows in `docs/name-lists.md`). |

## Class 10: spans

The reading found no row. `mirmap.rs`, `made.rs`, and `expand.rs` start from the spans of the
driver, also through a macro expansion. `records.rs` `item_place` turns a line and a column of
the tree into a byte offset; this is a conversion, not a guess.

## The count of the rows

| Class | Rows | In work |
|---|---|---|
| 1 names | 6 | 2 |
| 2 expansion | 5 | 0 |
| 3 conditions | 9 | 0 |
| 4 the crate and its files | 5 | 0 |
| 5 types and signatures | 3 | 0 |
| 6 the public API | 3 | 0 |
| 7 calls and control flow | 4 | 0 |
| 8 identity | 2 | 0 |
| 9 the language | 5 | 0 |
| 10 spans | 0 | 0 |
| **All** | **42** | **2** |

By crate: `semilla-verify` 25, `semilla-syntax` 11, `semilla-core` 3, `semilla` 2,
`semilla-normal` 1.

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

## The plan

The batches go by the source of the compiler, in the order of the effect and the risk.

1. **The name record that exists (design 70).** Rows C1, A1, A3, A2, T3, N4, N3, I1. The record
   has the answers now; the change makes the code ask the record, and the text rule goes.
   Where the record has no answer (code under a false `cfg`, a tree with no record), the
   output says that the compiler did not see the code. Effect: high
   (E1, E5, each public API note). Risk: small to medium (N3 is the largest).
2. **The `cfg` record and the unit record that exist.** Rows C3, C4, F3, F4, and the checks of
   X1 and F2 against the unit files. The record `c` gives the value of each evaluated condition;
   `eval` goes: a condition that the compiler did not evaluate has no value. Effect: medium. Risk:
   medium.
3. **The expansion record that exists (design 63, 65).** Rows N5, X2, X3, X4. The def path of
   each macro call replaces the name lists for the compiled code. Effect: medium. Risk: small.
4. **A new record of the type check.** Rows T1 (`predicates_of`), T2 (`type_of`, `fn_sig`), K3
   (the `Assert` terminators and the panic lang items), K1 (the calls of the symbol record for
   the page), K2 (the graph `g` for the page). The driver writes the predicates and the type of
   each def of the crate in the name record, or in a new record next to it. Effect: high for T1
   and T2 (E2, E4), low for K1 and K2. Risk: medium (a new record and its store).
5. **`cargo metadata` with the dependency graph.** Rows C7, C8, F1, F5, and the feature part of
   C9. `cargo metadata` runs before the build and needs no compile. Effect: medium (a wrong
   feature state skips a configuration). Risk: small.

Rows N1, N2, and N6 go with the change of design 110 and 112.

## No row stays hand-made

The words of the user (2026-11-30): "We shouldn't keep anything hand made. We can use rust docs
for the docs." So no row of this register ends as "stays". Each row ends as "replaced" (the code
asks the compiler, cargo, or rustdoc) or as "removed" (no answer where they have none). The
first reading proposed to keep the rows below; each one has its source here.

- **F2, X1 (the module tree, the modules of a macro call):** the unit record gives the files of
  each unit, and the front end record gives the place of each item. Before the record of a
  version exists, a fact about that version waits for the build.
- **C5, C6, I2 (the code of a configuration that the step does not build):** no hand-made
  analysis. The output says that the compiler did not see the code, with the `cfg` text. A
  build of the configuration that compiles the change gives the data of the compiler.
- **C9 (the prediction of a configuration that is not built):** the features come from
  `cargo metadata`. A part of the prediction with no source in cargo or in the compiler goes.
- **X5 (the doc tests) and each reader of a doc text:** rustdoc.
- **L1, L2 (the lexers):** removed. The tokens come from the parser library (the parser of
  rust-analyzer; its lexer is the lexer crate of the compiler). The parser library is the one
  part that is not the compiler: it gives the tokens, the comments, and the layout of a file,
  which the tree of the compiler does not keep. It gives no fact about the meaning of the code.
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

- Not read: `semilla-intent`, `semilla-intent-macros`, `semilla-intent-prelude`, `semilla-smt`,
  and `semilla-ui` (only the head of `graph.rs`).
- `semilla-mir`: only the header of `names.rs` and the list of the queries that the driver calls.
  The driver reads the compiler, so it has few rows; its name lists have rows in
  `docs/name-lists.md`.
- `semilla-normal`: only the feature functions of `cargo.rs`.
- `semilla`: only `buildcode.rs` (its head), `oracle_predict.rs`, and `app_confignote.rs`.
- `semilla-verify`: not read: `typepair.rs`, `rewrites.rs`, `checks.rs` (except two lines),
  `joint.rs`, `expand.rs`, `owners.rs`, `transforms.rs`, `flow.rs`, `hints.rs`, `links.rs`,
  `inputs.rs`, `equiv.rs`, `remaining.rs`, `methods.rs`, `codemap.rs`, `template.rs`,
  `comments.rs`, `organize.rs`, `cases.rs`. `agent.rs`, `astmap.rs`, and `facts.rs` only in the
  functions of their rows.
- `semilla-syntax`: not read: `mapper.rs`, `diff.rs`, `tree.rs`, `comments.rs`, `stored.rs`,
  `rs.rs` (except its head).
- So the register is complete for the classes 3, 4, and 6 in the files that it names. Other rows
  of the classes 1, 5, 7, and 9 can be in the parts that the reading did not cover.
