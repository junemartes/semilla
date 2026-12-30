# The registry of the name lists

Batch 10n (design 65.5, R65.5-1). Each name list of `crates/*/src` (a constant `&[&str]` or `[&str; N]`, and each `matches!` with three or more text patterns) has a row here with its reason. The test `crates/semilla/tests/names.rs` fails for a list with no row and for a row with no list.

The kinds of a reason:

- `language`: a fact of the Rust language (keywords, tokens, built-in attributes, the prelude), or of
  JavaScript, TypeScript, Python, Go, Java, C, or C++.
- `tool`: a fact of a tool (cargo, git, rustc, rustdoc, the model of the check, the own data and options of Semilla). An allow list whose missing name gives the safe result is here too.
- `default mode`: the historical registry label for a source approximation. There is no
  compiler-free step mode now: each step builds both trees. Rows with this label identify
  remaining source helpers; their reasons name the compiler-backed rule. The label stays
  part of the registry format checked by `tests/names.rs`.

The decisions of batch 10n for each list of the audit are in design 65.3 and 65.4. Batch 11b (design 70) removed `STD_FACADE`: the trait reference of the compiler identifies an impl (R70.2-1, part d).

| File | List | Kind | Reason |
|---|---|---|---|
| `crates/semilla-core/src/names.rs` | `const STD_CRATES` | language | the crates of the standard library (a fact of the tool chain); the shared list of the verifier; the driver asks the compiler for the crates of the sysroot (R65.3-1) |
| `crates/semilla-core/src/front.rs` | `fn add_exports "u"` | tool | the marks of the front end record of the driver for a name of an import (`u` a `use` line, `g` a glob import, `e` an `extern crate` line; the own data of Semilla, R114-6) |
| `crates/semilla-core/src/ops.rs` | `const RETIRED` | tool | the names of the claim operations that Semilla does not accept any more (its own options) |
| `crates/semilla-core/src/report.rs` | `const CAUSES` | tool | the names of the evidence rules of Semilla (its own data) |
| `crates/semilla-core/src/report.rs` | `const FILLED_GROUPS` | tool | the names of the groups of the report (its own data) |
| `crates/semilla-core/src/report.rs` | `const ENTRY_SECTIONS` | tool | the names of the sections of the one list of the entries of design 90 (its own data) |
| `crates/semilla-graph/src/build/layout.rs` | `const BEFORE_CLOSURE` | language | the Rust tokens before a `|` that starts the parameters of a closure; after each other token the sign is an operator |
| `crates/semilla-graph/src/build/packages.rs` | `fn module "mod"` | tool | the names of the source files that cargo and rustc give the path of their folder (`mod.rs`, `lib.rs`, `main.rs`) |
| `crates/semilla-graph/src/build/tokens.rs` | `const OPERATORS` | language | the Rust operators with two or three signs: a line break never splits one |
| `crates/semilla-graph/src/build/tokens.rs` | `fn visibility "crate"` | language | the places of a visibility in brackets (`pub(crate)`, `pub(super)`, `pub(self)`): a line break never splits one |
| `crates/semilla-graph/src/build/boxes.rs` | `fn is_closing ""` | language | the text after the word `else` on a row of its own: none, the brace of a block, or the `:` of Python. The label of the way shows the word |
| `crates/semilla-graph/src/facts/clang.rs` | `const TYPES` | tool | the marks of a type in the identity that the compiler clang gives an item (its Unified Symbol Resolution); a mark that is not here gives an item with no more facts |
| `crates/semilla-graph/src/facts/clang/database.rs` | `const FOLDERS` | tool | the options of a C or C++ compiler with a folder of headers. This is an allow list: an option that is not here can load a library into the compiler (R155-34) |
| `crates/semilla-graph/src/facts/clang/database.rs` | `const MACROS` | tool | the options of a C or C++ compiler that define or remove a macro, in the same allow list (R155-34) |
| `crates/semilla-graph/src/facts/go/modules.rs` | `const MANIFESTS` | tool | the files that name the modules of a Go project and their digests, as the program `go` defines them; an installation copies no other file of the change set (R155-25) |
| `crates/semilla-graph/src/facts/npm/manifest.rs` | `const DEPENDENCIES` | tool | the tables of a `package.json` that name packages, as npm defines them; a package in a different table is not installed, and its type is unknown (R155-18) |
| `crates/semilla-graph/src/facts/npm/manifest.rs` | `const LINKS` | tool | the forms of a version that name a folder: only a folder of the tree stays in the manifest (R155-18) |
| `crates/semilla-graph/src/facts/npm/manifest.rs` | `const PARTS` | tool | the parts of a `package.json` that an installation needs. This is an allow list: a part that is not here, such as `scripts`, can run a program (R155-18) |
| `crates/semilla-graph/src/facts/npm/manifest.rs` | `const REPLACEMENTS` | tool | the tables of a `package.json` that replace versions, for npm and for yarn (R155-18) |
| `crates/semilla-graph/src/facts/npm/manifest.rs` | `const SETTINGS` | tool | the settings of pnpm that name packages, versions, and folders. This is an allow list: a setting that is not here, such as `pnpmfile`, can run a program (R155-18) |
| `crates/semilla-graph/src/facts/uv/requirements.rs` | `const LOCKS` | tool | the lock files of Python with one form: a list `package` with names and versions. With a different lock file, the packages have no fixed versions (R155-33) |
| `crates/semilla-graph/src/facts/outline.rs` | `fn own_field "self"` | language | the words for the own object in a class: `self` and `cls` by the convention of Python, `this` in JavaScript and TypeScript; a field of an object with a different name has no own definition, and the server still gives its place (R155-14) |
| `crates/semilla-graph/src/facts/trees.rs` | `const SETTINGS` | tool | the files that rust-analyzer reads for its settings and for its project model. A setting can name a program, so the copy of a tree has none of these files (R155-6) |
| `crates/semilla-graph/src/flow/facts.rs` | `const GIVES_ITEMS` | tool | the naming rule of the standard library: `iter` and `iter_mut` of a type give each item one time, in the order of the type; the crate of the method must be a crate of the standard library, because the name is no proof in a project: `nodes_iter`, `sorted_iter`; a call with a different name or owner shows (the safe side) |
| `crates/semilla-graph/src/flow/paths.rs` | `const PRIMITIVES` | language | the primitive types of the language: the path `u8::max` keeps its type, and the path `module::max` shows only `max`; the index decides when it has the name, but it has no name for a primitive type and no name for a module of an unknown crate |
| `crates/semilla-graph/src/flow/quiet.rs` | `const NO_EFFECT` | language | the built-in attributes for diagnostics and for the code generation (the Rust reference): the flow does not show them; a built-in attribute has no definition, so the facts cannot have its kind; an attribute outside the list shows (the safe side) |
| `crates/semilla-graph/src/flow/types.rs` | `const OWNERSHIP` | tool | the words of the standard library for a call that changes only who owns a value (`clone`, `as_ref`, `into_owned`, …); the types before and after the call must agree too, but they are not sufficient: `trim`, `take`, and `to_lowercase` keep the type and change the value; a call with a different word shows (the safe side) |
| `crates/semilla-tools/src/check/typescript.rs` | `const PROJECTS` | tool | the names of a file with the settings of a project, as the compiler of TypeScript defines them; a project with a different name is checked when one of these files refers to it (R158-3) |
| `crates/semilla-tools/src/check/typescript.rs` | `const IMPORTS` | tool | the numbers of the errors of `tsc` about a module or a list of types that is missing. The author can have no copy of a package, so such an error does not reject a step (R158-5) |
| `crates/semilla-tools/src/check/typescript.rs` | `const NAMES` | tool | the numbers of the errors of `tsc` about an unknown name. More uses of a name that was unknown before the step do not reject it (R158-5) |
| `crates/semilla-tools/src/check/python.rs` | `const FOLDERS` | tool | the usual names of the folder with the virtual environment of a Python project; an environment with a different name is found through `VIRTUAL_ENV`, and with none the packages are unknown, so their imports reject no step (R158-2) |
| `crates/semilla-tools/src/check/python/modules.rs` | `const ENDS` | language | the ends of the files that Python reads for a module: a file or a package, each with its code or with its types |
| `crates/semilla-tools/src/check/python/modules.rs` | `const MAKERS` | language | the code with which a module of Python makes its names when it runs. With one of them, a missing name does not reject the step (R158-5) |
| `crates/semilla-tools/src/go.rs` | `const SERVERS` | tool | the settings of the user that say which servers `go` can ask. This is an allow list: a setting that is not here, such as `GOFLAGS`, can start a program (R155-25) |
| `crates/semilla-tools/src/go.rs` | `const FOLDERS` | tool | the settings of the user that name the folder of the Go modules, as the program `go` defines them |
| `crates/semilla-tools/src/setup.rs` | `const NETWORK` | tool | the files of the computer that a program needs to find a server by its name and to check its certificate; the script engine of npm does not start without the settings of OpenSSL (R155-18) |
| `crates/semilla-tools/src/standard.rs` | `const MODULES` | language | the modules of the standard library of Python 3.14: a folder such as `tests/json` is no import root for the name `json`, because `import json` means the standard module |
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
| `crates/semilla-normal/src/elements.rs` | `const SYMMETRIC` | language | the MIR operators whose two operands can swap (`Add`, `Mul`, `Eq`, …) |
| `crates/semilla-normal/src/elements.rs` | `fn diff_inner "return"` | language | the MIR terminators that end a body (`return`, `resume`, `unreachable`) |
| `crates/semilla-normal/src/transform.rs` | `const BORROWS` | tool | the texts of a borrow in the canonical MIR text of the driver (`&shared`, `&mut`, `&raw Mut`, `reborrow Mut`, …): a mention of a local after one of them is a borrow (design 94) |
| `crates/semilla-normal/src/transform.rs` | `const PRIMITIVES` | language | the primitive types of the language (`bool`, `char`, `str`, the integers, the floats): a generic parameter with such a name hides the type in the text (R95.3-1), a scalar has no destructor (R95.3-1), and a symmetric operation of an integer, `bool`, or `char` has the order of the printer (R95.6-1) |
| `crates/semilla-normal/src/transform.rs` | `fn class "return"` | language | the MIR terminators that jump with no value (`return`, `resume`, `unreachable`, `abort`): a part of a new order that is a jump depends on each other part (R94.4-3) |
| `crates/semilla-host/src/sandbox.rs` | `const SYSTEM_READ` | tool | the system folders that the sandbox lets a build read |
| `crates/semilla-syntax/src/datafiles.rs` | `fn is_inert_file "md"` | default mode | the kinds of files that no tool reads to build or to test (docs, texts, images), unless the code reads the file (R65.3-4, a scan of the text); the compiled mode: the files that the compiler reads (R63.9-6, R65.1-2) |
| `crates/semilla-syntax/src/datafiles.rs` | `fn is_set_array "workspace.members"` | tool | the array keys of cargo whose order has no meaning |
| `crates/semilla-syntax/src/load.rs` | `fn load_packages "lib"` | tool | the target kinds of cargo |
| `crates/semilla-syntax/src/metadata.rs` | `fn path_kind "bin"` | tool | the target kinds of cargo that are not a library (`bin`, `test`, `example`, `bench`, `custom-build`) |
| `crates/semilla-syntax/src/load.rs` | `fn module_dir "lib"` | language | the module files that own their folder (`lib.rs`, `main.rs`, `mod.rs`) |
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
| `crates/semilla-verify/src/checks.rs` | `fn declares "fn"` | language | the item keywords of the Rust language |
| `crates/semilla-verify/src/facts.rs` | `const DOC_PAGE_KEYS` | tool | the keys of `doc(…)` of rustdoc that change only the doc pages |
| `crates/semilla-verify/src/facts.rs` | `fn marks_of "r"` | language | the prefixes of the raw and byte string literals of the Rust language |
| `crates/semilla-verify/src/files.rs` | `const DESCRIPTIVE` | default mode | the package keys of cargo that do not change the build; a key that the code reads through `CARGO_PKG_<KEY>` is a build input (R65.3-5, a scan of the text); the compiled mode: a changed expansion with the source "the environment variable" (R65.1-2) |
| `crates/semilla-verify/src/files.rs` | `fn dependency "dependencies"` | tool | the dependency tables of cargo |
| `crates/semilla-verify/src/coreclaims.rs` | `fn properties "no-io"` | tool | the names of the claim operations of Semilla (its own options) |
| `crates/semilla-report/src/linediff.rs` | `const REMOVED_ENV` | tool | the environment variables of git that change the repository of a command |
| `crates/semilla-verify/src/opaque.rs` | `const DOC_FEATURES` | tool | the features of the compiler that change only the documentation |
| `crates/semilla-verify/src/opaque.rs` | `const NUMERIC` | language | the numeric types of the Rust language |
| `crates/semilla-verify/src/opaque.rs` | `const PLAIN` | language | the primitive types of the Rust language with no drop code |
| `crates/semilla-verify/src/opaque.rs` | `const PRELUDE_FNS` | default mode | the functions and the variants of the prelude of the standard library (`drop`, `Some`, `None`, `Ok`, `Err`): a call with one of these names can mean the prelude item; the compiled mode compares the MIR of each configuration |
| `crates/semilla-verify/src/opaque.rs` | `const STD_TYPES` | default mode | the types of the standard library that an `impl` under `cfg` can name as its self type, by their short names; the compiled mode compares the MIR of each configuration |
| `crates/semilla-verify/src/opaque.rs` | `const TRUSTED_CRATES` | language | the crates of the standard library (the shared list `STD_CRATES`): their derive names have their meaning; `serde` and `serde_derive` are not on the list any more (R65.3-7) |
| `crates/semilla-verify/src/opaque.rs` | `const WORDS` | language | the keywords and the primitive types of the Rust language: words that are not names of items |
| `crates/semilla-verify/src/positions.rs` | `const DELIMITERS` | language | the delimiter tokens of the Rust language |
| `crates/semilla-verify/src/positions.rs` | `fn assign "["` | language | the tokens before an expression in a list |
| `crates/semilla-verify/src/scope.rs` | `const PLAIN_TYPES` | tool | the modules of the standard library whose types hold no code (no trait object, no function pointer); a type outside the list can hold code (the safe side) |
| `crates/semilla-verify/src/scope.rs` | `const STD_NO_IO` | default mode | the modules of the standard library with no input or output; each other function of `std` counts as I/O (the safe side); the compiled mode: the effect summary of each call (R64.3-1) |
| `crates/semilla-verify/src/sites.rs` | `fn use_path "crate"` | language | the path keywords of the Rust language (`crate`, `self`, `super`) |
| `crates/semilla-verify/src/srcconfig.rs` | `const KEYWORDS` | language | the keywords of the Rust language (each edition) |
| `crates/semilla-verify/src/srcconfig.rs` | `const LOCAL` | language | the path keywords of the Rust language (`crate`, `self`, `super`) |
| `crates/semilla-report/src/views.rs` | `fn text_report_lists "partial"` | tool | the names of the proof kinds of Semilla (its own data) |
| `crates/semilla-report/src/words.rs` | `const RESULT_WORDS` | tool | the result words of a check of Semilla (its own data) |
| `crates/semilla/src/background.rs` | `const OLD` | tool | the old names of the categories of Semilla, for old stores |
| `crates/semilla/src/app_treeform.rs` | `const NO_CODE` | tool | the kinds of statement of the tree intent file that write only comments and docs (`comment`, `text`, `doc`): their pairs are never the place of a compiled difference (design 140, R140-2) |
| `crates/semilla-repo/src/buildcode.rs` | `fn is_plain_manifest_key "opt-level"` | tool | the keys of a cargo profile |
| `crates/semilla-repo/src/git.rs` | `const EMPTY_TREES` | tool | the hashes of the empty tree of git (SHA-1 and SHA-256) |
| `crates/semilla-repo/src/git.rs` | `const REMOVED_ENV` | tool | the environment variables of git that change the repository of a command |
| `crates/semilla-repo/src/git.rs` | `const SAFE_CONFIG` | tool | the git configuration that each command of Semilla sets |
| `crates/semilla-repo/src/git.rs` | `fn tree_entries "100644"` | tool | the file modes of git |
| `crates/semilla-compiled/src/relocate.rs` | `const NO_PLACE` | tool | the members of the body record of the Semilla driver with no place (its own record format, design 99.8) |
| `crates/semilla-transform/src/bulk.rs` | `fn new ""` | tool | An empty component, `.`, or `..` would make the selector directory ambiguous or reach outside its named subtree. |
| `crates/semilla-transform/src/addsite.rs` | `fn open_list "{"` | language | the open brackets of Rust (`{`, `(`, `[`), where an added node goes into an empty list |
| `crates/semilla-transform/src/convert.rs` | `const REFUSALS` | tool | the words of the answers of the own check that refuse a statement or the file |
| `crates/semilla-transform/src/eval.rs` | `const TYPES` | language | the item kinds of Rust that define a type (`struct`, `enum`, `union`, `trait`, `type`): a `rename` of one renames the name tokens of the header of an impl block |
| `crates/semilla-transform/src/files.rs` | `fn item_head "#"` | language | the tokens of Rust before the kind of an item (attributes, visibility, qualifiers); the kind and the name of an added item come after them |
| `crates/semilla-transform/src/intent.rs` | `const KINDS` | language | the item kinds of Rust that a target of the tree intent file names (`fn`, `struct`, `enum`, …; the grammar of design 137) |
| `crates/semilla-transform/src/intent.rs` | `const MEMBER_KINDS` | tool | the words of the tree intent file for a member of an item (`variant`, `field`) that `remove`, `rename`, and `doc` name (the own language of Semilla) |
| `crates/semilla-transform/src/intent.rs` | `const LOCAL_KINDS` | tool | the words of a scope below an item in the tree intent file (`let`, `stmt`, `arm`: the own language of Semilla) |
| `crates/semilla-transform/src/inventory.rs` | `fn end_comma ")"` | language | the close brackets of Rust (`)`, `]`, `}`): a `,` directly before one is the end `,` of a list, which the compare of the check does not count |
| `crates/semilla-transform/src/modfile.rs` | `fn paths "lib.rs"` | language | the file names of Rust whose child modules are files in their own folder (`lib.rs`, `main.rs`, `mod.rs`); the module file of `mod a;` in any other file is under a folder with the stem of that file |
| `crates/semilla-transform/src/narrow.rs` | `const KIND_WORDS` | language | the item kinds of Rust whose name follows the kind word directly in the code (`fn x`, `struct X`); a file with such an item holds the two words |
| `crates/semilla-transform/src/narrow.rs` | `const NAME_WORDS` | language | the words of the tree intent file before a name that the code holds at any place (`static`, `macro`, `variant`, `field`, `let`, `rename`, `var`) |
| `crates/semilla-transform/src/narrow.rs` | `const PATTERN_WORDS` | language | the words of the tree intent file before a pattern on the tree (a site, an anchor, an impl header) |
| `crates/semilla-transform/src/narrow.rs` | `fn after_paths ","` | language | the tokens of the tree intent file between `file` and the `{` of its entry (strings, `,`, `=>`) |
| `crates/semilla-transform/src/intent.rs` | `const STARTS` | tool | the words that start a statement of the tree intent file (the own language of Semilla, design 137) |
| `crates/semilla-transform/src/lex.rs` | `const OPS` | language | the operators of Rust with more than one character (the Rust reference) |
| `crates/semilla-transform/src/lex.rs` | `fn is_close ")"` | language | the close delimiters of Rust |
| `crates/semilla-transform/src/main.rs` | `fn parse "check"` | tool | the commands of the binary `spike-transform` (its own options) |
| `crates/semilla-transform/src/mapping.rs` | `const REFUSALS` | tool | the words of the answers of the own check that refuse a true statement (`COARSE`, `HOLE`, `SIMILAR`) |
| `crates/semilla-transform/src/notetexts.rs` | `fn release_file "changelog"` | tool | Semilla recognizes these file names when advising how to describe a step that only changes release notes. The names have no effect on replay. |
| `crates/semilla-transform/src/notetexts.rs` | `fn release_file "changelog.d"` | tool | Semilla also recognizes release note fragments by these path components, even when the file name is a ticket number. The same advisory applies. |
| `crates/semilla-transform/src/pattern.rs` | `fn depth "("` | language | the open delimiters of Rust, for the count of open groups |
| `crates/semilla-transform/src/pattern.rs` | `fn depth ")"` | language | the close delimiters of Rust, for the count of open groups |
| `crates/semilla-transform/src/pattern.rs` | `fn input_run "("` | language | the open delimiters and the separators `,` and `|` of Rust, after which an element of a macro input starts |
| `crates/semilla-transform/src/pattern.rs` | `fn input_run ")"` | language | the close delimiters and the separators `,` and `|` of Rust, before which an element of a macro input ends |
| `crates/semilla-transform/src/pattern.rs` | `fn trailing ")"` | language | the close delimiters of Rust, before which a `,` does not count |
| `crates/semilla-transform/src/place.rs` | `fn join ","` | language | the `,` and the close delimiters of Rust after an insertion point |
| `crates/semilla-transform/src/renames.rs` | `const BOUND` | language | the kinds of a `rename` that a `use` tree never names: a struct field and a local binding |
| `crates/semilla-transform/src/renames.rs` | `const PATHS` | language | the item kinds that a path segment before `::` or `.` can name: those of Rust, and the `class` and the `interface` of the other languages |
| `crates/semilla-transform/src/renames.rs` | `const VALUES` | language | the kinds of a value (`fn`, method, `const`, `static`, `let`), and the `var` of the other languages |
| `crates/semilla-transform/src/source.rs` | `fn end_commas ")"` | language | the close delimiters of Rust, before which a `,` ends a list |
| `crates/semilla-transform/src/setcompare.rs` | `const ANSWERS` | tool | the keys of the counts of the answers in a result line of a set (its own data: the runner of the same crate writes them) |
| `crates/semilla-transform/src/set.rs` | `const PROPERTIES` | tool | the keys of the properties in a result line of a set (its own data: the runner of the same crate writes them) |
| `crates/semilla-transform/src/similar.rs` | `const CLASSES` | tool | the names of the three classes of the candidates of the similarity of a whole thing (its own data: the measure of the same crate gives the classes in this order) |
| `crates/semilla-transform/src/tests_review2.rs` | `const NAMES` | tool | test data: the text of a Rust file in a test of the review view, not a list of the code |
| `crates/semilla-transform/src/tests_part44c.rs` | `const DOLLARS` | tool | test data: Rust code with a `$` in each token kind that can hold one (a literal, a macro input, a doc comment), not a list of the code |
| `crates/semilla-syntax/src/lang/rust.rs` | `const NOTABLE` | tool | the tokens that the review view of the tree form shows in a folded node (its own data: a reviewer must not miss them) |
| `crates/semilla-syntax/src/lang/rust.rs` | `fn condition "cfg"` | language | the two attributes of Rust that select code for some builds (`cfg`, `cfg_attr`); the review flags a change of one (R157-8) |
| `crates/semilla-transform/src/viewhead.rs` | `const TEXT_KINDS` | tool | the statement kinds of the intent language that change a part of a doc, a comment, or a string literal (the review view shows only the lines near their change) |
| `crates/semilla-syntax/src/lang/rust.rs` | `const CONTROL` | language | the Rust tokens whose meaning depends on the loop, closure, or function around them |
| `crates/semilla-syntax/src/lang/rust.rs` | `const HEADS` | language | the first tokens of the head of a Rust function, loop, or closure |
| `crates/semilla-transform/src/viewtable.rs` | `fn tables "["` | language | the open delimiters of Rust in a table of list elements |
| `crates/semilla-syntax/src/lang/script/ends.rs` | `const ENDED` | language | the statements of JavaScript and TypeScript that end with a `;`, by the node names of the tree-sitter grammars; the automatic semicolon ends the same ones |
| `crates/semilla-syntax/src/lang/script/ends.rs` | `const MEMBERS` | language | the members of a JavaScript class or a TypeScript interface that end with a `;` or a `,`, by the node names of the grammars |
| `crates/semilla-syntax/src/lang/script/statements.rs` | `fn export "export_clause"` | language | the forms of a JavaScript `export` that give names and no declaration (`{ a }`, `* as a`, `*`), by the node names of the grammars |
| `crates/semilla-syntax/src/lang/script/expressions.rs` | `fn param "decorator"` | language | the words before a TypeScript parameter (a decorator, `private`, `override`, `readonly`), by the node names of the grammar |
| `crates/semilla-syntax/src/lang/python/layout.rs` | `const COMPOUND` | language | the words that start a compound statement of Python: a `:` after one of them opens a block |
| `crates/semilla-syntax/src/lang/part.rs` | `const KINDS` | tool | the kinds of a typed hole `$x:KIND` (the own language of Semilla); another word after the `:` is code |
| `crates/semilla-syntax/src/lang/python/expressions.rs` | `fn node "integer"` | language | the number literals of Python and `...`, by the node names of the grammar |
| `crates/semilla-syntax/src/lang/scan.rs` | `const BEFORE_VALUE` | language | the words of JavaScript after which a `/` starts a regular expression |
| `crates/semilla-syntax/src/lang/scan.rs` | `fn step ")"` | language | the tokens of JavaScript after which a `/` is no start of a regular expression: a close bracket ends a value, and a `<` starts a tag |
| `crates/semilla-syntax/src/lang/python.rs` | `fn string ""` | language | the prefixes of a string literal of Python |
| `crates/semilla-transform/src/docs.rs` | `fn is_doc_text ";"` | language | the tokens before a statement of Python: a string alone after one of them is a doc text |
| `crates/semilla-transform/src/flowforms.rs` | `fn choice "?"` | language | the words that start a choice between two values or branches in JavaScript and Python (`?`, `if`, `elif`) |
| `crates/semilla-transform/src/layout.rs` | `fn bare_list "("` | language | the open brackets of a list; a list of Python with none of them takes no `,` at its end |
| `crates/semilla-syntax/src/lang/script.rs` | `fn module "."` | language | the parts of the path of a JavaScript module that name no directory (`.`, `..`, and an empty part) |
| `crates/semilla-transform/src/narrow.rs` | `fn holds_run ";"` | language | the tokens that the layout of JavaScript or Python can give in place of the text of a file, so a text search for them finds nothing |
| `crates/semilla-transform/src/regions.rs` | `const CODE_WORDS` | tool | the words of the intent file before a `{` that opens code (its own language); each other `{` opens a list of entries |
| `crates/semilla-transform/src/regions.rs` | `fn opens_code ">"` | tool | the ends of the signs `=>`, `==`, and `!=` of the intent file, after which a `{` opens code (its own language) |
| `crates/semilla-transform/src/tests_lang_matrix.rs` | `const MEMBERS` | tool | test data: the members of a TypeScript class that the test of the statement ends puts next to each other, not a list of the code |
| `crates/semilla-transform/src/tests_lang_matrix.rs` | `const MODULE` | tool | test data: the declarations of a TypeScript module for the same test, not a list of the code |
| `crates/semilla-transform/src/tests_lang_matrix.rs` | `const PYTHON` | tool | test data: the statements of Python for the same test, not a list of the code |
| `crates/semilla-transform/src/tests_lang_matrix.rs` | `const SCRIPT` | tool | test data: the statements of JavaScript for the same test, not a list of the code |
| `crates/semilla-transform/src/viewfold.rs` | `fn doc_folds "///"` | language | the lines of a doc text with no words (`///`, `//!`, `*`, an empty line): the first paragraph ends there |
| `crates/semilla-syntax/src/lang/script.rs` | `const EXTENSIONS` | language | the extensions of the files of JavaScript and TypeScript |
| `crates/semilla-syntax/src/lang/script.rs` | `const HEADS` | language | the tokens in the head of a function or a loop of JavaScript and TypeScript |
| `crates/semilla-syntax/src/lang/script.rs` | `const CONTROL` | language | the tokens of JavaScript and TypeScript whose meaning depends on the loop or the function around them |
| `crates/semilla-syntax/src/lang/script.rs` | `const NOTABLE` | tool | the tokens of JavaScript and TypeScript that the review view shows in a folded node: the exits of a function, and the code that runs a text (its own data, as `NOTABLE` of Rust) |
| `crates/semilla-syntax/src/lang/script.rs` | `const UNCHECKED` | tool | the comments that hide errors of the compiler of TypeScript, as `tsc` defines them; the review flags a new one, and a comment that is not here gets no flag |
| `crates/semilla-syntax/src/lang/python.rs` | `const EXTENSIONS` | language | the extensions of the files of Python |
| `crates/semilla-syntax/src/lang/python.rs` | `const HEADS` | language | the tokens in the head of a function or a loop of Python |
| `crates/semilla-syntax/src/lang/python.rs` | `const CONTROL` | language | the tokens of Python whose meaning depends on the loop or the function around them |
| `crates/semilla-syntax/src/lang/python.rs` | `const NEVER` | language | the types of the result of a Python function that does not return (`typing.Never`, `typing.NoReturn`) |
| `crates/semilla-syntax/src/lang/python.rs` | `const NOTABLE` | tool | the tokens of Python that the review view shows in a folded node: the exits of a function, and the code that runs a text (its own data, as `NOTABLE` of Rust) |
| `crates/semilla-syntax/src/lang/python.rs` | `const UNCHECKED` | tool | the comments that hide errors of a type checker of Python (mypy, pyright, ty, and pyre); the review flags a new one, and a comment that is not here gets no flag |
| `crates/semilla-syntax/src/lang/script.rs` | `const LOCALS` | language | the words that declare a variable of JavaScript (`const`, `let`, `var`) |
| `crates/semilla-syntax/src/lang/script.rs` | `const EACH` | language | the methods of an array of JavaScript that run a function for each item; the type of the method must be a list of a library too, and a method that is not here only gets no label |
| `crates/semilla-syntax/src/lang/rust.rs` | `const STOPS` | language | the macros of the standard prelude with the result type `!` (`panic!`, `unreachable!`, `todo!`, `unimplemented!`), for the exit of a box; the type of the call decides when the facts have it, and the signature decides for a function |
| `crates/semilla-syntax/src/lang/rust.rs` | `const EXTENSIONS` | language | the extension of the files of Rust |
| `crates/semilla-syntax/src/lang/c/statements.rs` | `const BLOCKS` | language | the block `{ … }` of C and C++, by the node names of the grammar |
| `crates/semilla-syntax/src/lang/c/statements.rs` | `const ATTRIBUTES` | language | the nodes before a declaration that are attributes of it, by the node names of the grammar: C and C++ have none in this form: the grammar reads `[[…]]` as a part of the declaration |
| `crates/semilla-syntax/src/lang/go/statements.rs` | `const BLOCKS` | language | the block `{ … }` of Go, by the node names of the grammar |
| `crates/semilla-syntax/src/lang/go/statements.rs` | `const ATTRIBUTES` | language | the nodes before a declaration that are attributes of it, by the node names of the grammar: Go has none |
| `crates/semilla-syntax/src/lang/java/statements.rs` | `const BLOCKS` | language | the block `{ … }` of Java, also the body of a constructor, by the node names of the grammar |
| `crates/semilla-syntax/src/lang/java/statements.rs` | `const ATTRIBUTES` | language | the nodes before a declaration that are attributes of it, by the node names of the grammar: the annotations of Java |
| `crates/semilla-syntax/src/lang/script/statements.rs` | `const BLOCKS` | language | the block `{ … }` of JavaScript, by the node names of the grammar |
| `crates/semilla-syntax/src/lang/script/statements.rs` | `const ATTRIBUTES` | language | the nodes before a declaration that are attributes of it, by the node names of the grammar: the decorators of JavaScript |
| `crates/semilla-syntax/src/lang/script/statements.rs` | `fn is_assigned_function "function_expression"` | language | the four forms of a function or a class that is a value, by the names of the grammar; such a value at a property of a module is an item |
| `crates/semilla-syntax/src/lang/c.rs` | `const EXTENSIONS` | language | the extensions of the files of C and C++ |
| `crates/semilla-syntax/src/lang/c.rs` | `const LOCALS` | language | the words that declare a local variable of C and C++ with no type (`auto`) |
| `crates/semilla-syntax/src/lang/c.rs` | `const HEADS` | language | the tokens in the head of a function or a loop of C and C++ |
| `crates/semilla-syntax/src/lang/c.rs` | `const CONTROL` | language | the tokens of C and C++ whose meaning depends on the loop or the function around them |
| `crates/semilla-syntax/src/lang/c.rs` | `const NOTABLE` | tool | the tokens of C and C++ that the review view shows in a folded node: the exits of a function, and the code with a risk of its own (its own data, as `NOTABLE` of Rust) |
| `crates/semilla-syntax/src/lang/go.rs` | `const EXTENSIONS` | language | the extensions of the files of Go |
| `crates/semilla-syntax/src/lang/go.rs` | `const HEADS` | language | the tokens in the head of a function or a loop of Go |
| `crates/semilla-syntax/src/lang/go.rs` | `const CONTROL` | language | the tokens of Go whose meaning depends on the loop or the function around them |
| `crates/semilla-syntax/src/lang/go.rs` | `const NOTABLE` | tool | the tokens of Go that the review view shows in a folded node: the exits of a function, and the code with a risk of its own (its own data, as `NOTABLE` of Rust) |
| `crates/semilla-syntax/src/lang/java.rs` | `const EXTENSIONS` | language | the extensions of the files of Java |
| `crates/semilla-syntax/src/lang/java.rs` | `const LOCALS` | language | the words that declare a local variable of Java with no type (`var`) |
| `crates/semilla-syntax/src/lang/java.rs` | `const HEADS` | language | the tokens in the head of a function or a loop of Java |
| `crates/semilla-syntax/src/lang/java.rs` | `const CONTROL` | language | the tokens of Java whose meaning depends on the loop or the function around them |
| `crates/semilla-syntax/src/lang/java.rs` | `const NOTABLE` | tool | the tokens of Java that the review view shows in a folded node: the exits of a function, and the code with a risk of its own (its own data, as `NOTABLE` of Rust) |
| `crates/semilla-syntax/src/lang/java.rs` | `const EACH` | language | the methods of a stream of Java that run a function for each item; the type of the method must be a stream of a library too, and a method that is not here only gets no label |
| `crates/semilla-syntax/src/lang/go.rs` | `fn has_end "empty_statement"` | language | the nodes of Go with no statement in them, by the node names of the grammar |
| `crates/semilla-syntax/src/lang/go/expressions.rs` | `fn composite "type_identifier"` | language | the types of a Go value `T{…}` that have a name, by the node names of the grammar |
| `crates/semilla-syntax/src/lang/java/statements.rs` | `fn case "switch_label"` | language | the parts of the head of an arm of a Java `switch`, by the node names of the grammar |
| `crates/semilla-syntax/src/lang/c/branches.rs` | `fn is_open "if"` | language | the words of C before a condition in brackets: a statement comes after the `)` |
| `crates/semilla-syntax/src/lang/c/branches.rs` | `fn is_list "="` | language | the tokens of C before a `{` that opens a list of values and no block |
| `crates/semilla-syntax/src/lang/c/branches.rs` | `fn is_part "else"` | language | the tokens of C that start no statement: a branch of an `#if` with one of them first continues the code before it |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `const BEFORE_TYPE` | language | the words of C and C++ before a type or a value and that are no type; a wrong guess about a macro changes the shape of a tree and no token of it |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `const STARTS` | language | the words of C and C++ that start a declaration or a type; a wrong guess about a macro changes the shape of a tree and no token of it |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn close_angle ";"` | language | the tokens of C++ that no list of template arguments has: a `<` before one of them is an operator |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn can_start "public"` | language | the words of an access section of a C++ class (`public:`) |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn can_start ";"` | language | the tokens of C after which a statement or a declaration starts |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn names_class "class"` | language | the words of C and C++ before the name of a type (`class`, `struct`, `union`, `enum`) |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn names_function "*"` | language | the tokens at the end of a type of C and C++ |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn follows_function "const"` | language | the words of C++ between the parameters of a function and its body |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn follows_function "return"` | language | the words of C++ before a value: a name after one of them is a call and no declaration |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn follows_function "*"` | language | the tokens of C++ before the name of a function that is declared |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn follows_variable "*"` | language | the tokens of C and C++ between a type and the name of a variable |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn follows_variable ";"` | language | the tokens of C after the name of a variable that is declared |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn stands_alone "#"` | language | the tokens of C and C++ that no operator is: a macro on the line before one of them is a statement of its own |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn leads "("` | language | the tokens of C and C++ before a macro that is a part of a declaration or a parameter |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn takes_code "new"` | language | the words of C++ that start a value: a macro with such an argument is a call |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn is_template ";"` | language | the tokens of C++ that end the search for the word `template` of a list of parameters |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn joins_string ","` | language | the tokens of C after a value: a name between a string and one of them is a part of the string (`"%" PRIu64`) |
| `crates/semilla-syntax/src/lang/c/macros.rs` | `fn unread ","` | language | the tokens of C++ after a parameter of a template |
| `crates/semilla-transform/src/tests_lang_matrix.rs` | `const GO` | tool | test data: the declarations of Go that the test of the statement ends puts next to each other, not a list of the code |
| `crates/semilla-transform/src/tests_lang_matrix.rs` | `const GO_BODY` | tool | test data: the statements of Go that the test of the statement ends puts next to each other, not a list of the code |
| `crates/semilla-transform/src/tests_lang_matrix.rs` | `const JAVA` | tool | test data: the declarations of Java that the test of the statement ends puts next to each other, not a list of the code |
| `crates/semilla-transform/src/tests_lang_matrix.rs` | `const JAVA_BODY` | tool | test data: the statements of Java that the test of the statement ends puts next to each other, not a list of the code |
| `crates/semilla-transform/src/tests_lang_matrix.rs` | `const C` | tool | test data: the declarations of C that the test of the statement ends puts next to each other, not a list of the code |
| `crates/semilla-transform/src/tests_lang_matrix.rs` | `const C_BODY` | tool | test data: the statements of C that the test of the statement ends puts next to each other, not a list of the code |
| `crates/semilla-transform/src/tests_lang_matrix.rs` | `const CPP` | tool | test data: the declarations of C++ that the test of the statement ends puts next to each other, not a list of the code |
