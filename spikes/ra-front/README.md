# Spike: rust-analyzer as the front end of pass A

The question: can the crates of rust-analyzer (`ra_ap_*`) parse, expand, resolve, and fit
a pair of code for pass A? The crate is not a member of the main workspace. It has its own
lock file. Its results and integration plan below describe the experiment with the pinned
versions. The product uses `ra_ap_syntax` for parsing and compiler records for semantic facts;
it does not use this spike's full rust-analyzer database.

## Build and run

```sh
cd spikes/ra-front
CARGO_BUILD_JOBS=4 nice -n 10 cargo build --release --locked
ra_front_work=$(mktemp -d)
touch "$ra_front_work/.ra-front-work"
RUSTUP_TOOLCHAIN=nightly-2026-10-25 \
RA_FRONT_PROC_MACRO_SRV="$(rustc --print sysroot)/libexec/rust-analyzer-proc-macro-srv" \
RA_FRONT_BIN="$PWD/target/release/ra-front" RA_FRONT_WORK="$ra_front_work" ./cases.sh
```

Commands: `fit OLD NEW 'OLD_CLOSURE' 'NEW_CLOSURE'` (Q1, Q3), `ssr OLD NEW 'P' 'Q'` (the
structural search), `expand DIR` (each expansion: its chain and the origin of each token),
`names DIR FILE…` (Q2), `load DIR` (Q4). `compare_names.py` compares `names` with the name
records of rustc. Each case is `cases/NAME/{old,new}` with the files `fact` and `expect`.

## Q1. The fit on nodes: yes

A hole binds one node (an expression or a type). A path of the pattern resolves in the scope of
the code (`SemanticsScope::speculative_resolve`), and a path of the code resolves with
`Semantics::resolve_path`; the two definitions must be equal. A local of the closure binds one
name that the code binds (`resolve_bind_pat_to_const` tells a binding from a constant).

| Case | Result | Why |
|---|---|---|
| `precedence` (`a + b * 2` → `a + b << 1`) | false (correct) | old `x` = `b`, new `x` = `a + b` |
| `wrong_path` (fact on `a::norm`, code calls `b::norm`) | false (correct) | the definitions differ |
| `precedence_control`, `wrong_path_control` | holds | |
| `hole_by_value_mut` | holds | the hole is the name node of `mut v` |
| `hole_by_reference` | holds | |
| `let_in_closure` | holds (2 sites) | the run of 2 statements, and the block that holds them: no dedupe yet |
| `renamed_local` | holds | the local `v` binds `value` |
| `callee_two_paths` | holds | `crate::shop::fee` and `low_fee` resolve to the definitions |
| `literal_through_let` | false (as today) | no data flow on nodes either |

Hand-made rules of `fit/tok.rs` and their state on nodes:

- Outer parentheses (R110.3-6): no rule needed. The node inside the parentheses is a site.
- `unsafe { }` against a plain block (R110.3-2): no counterpart. The node kinds differ. A
  decision: keep it as a rule of the form, or the agent writes the `unsafe` block.
- A `let` that the closure does not state: false, as today. No change of the decision.
- The last `;` of a run: the spike keeps one rule (a tail expression of the pattern fits an
  expression statement). The last comma of a group: a pattern with no last comma does not fit
  a `match` with one. A decision is necessary: normalize the comma, or demand the exact form.
- A method name and a field name compare by text: the pattern has no types. The hole types of
  the closure (R110.3-7, not built here) can resolve them.

The structural search (`ra_ap_ide_ssr`): in part. It refuses the two wrong facts and holds for
`callee_two_paths`, `hole_by_reference`, `macro_call_arg`. Missing in its public interface:
`Match` gives only its text (the range and the placeholder values are `pub(crate)`; the spike
reads them through `edits()` with a template that is a tuple of the placeholders); a name of
the pattern must resolve, so it has no locals (`renamed_local`: "Failed to resolve path `v`");
it finds no match whose tokens come from a macro definition (`macro_arm`: 0 matches); it has no
run of statements. So the fit uses `Semantics` directly.

## Q3. Macros: in part

| Kind | 1. Origin of each token | 2. Chain of the calls | 3. Definition equal? |
|---|---|---|---|
| `macro_rules!`, code in the call (`assert_eq!`) | exact: each token to the call | exact, with the arm | exact: the text of the definition |
| `macro_rules!` arm edit, 3 calls | exact: `*`, `2` to the arm, the argument to the call; an `$a:expr` gets two parentheses with the origin `$` | exact, arm 0 | exact |
| a macro that calls a macro (inner edit) | exact: the argument to the outermost call | exact: outer then inner, each arm | exact |
| arguments and definition in one step | exact | exact | exact |
| built-in derive (`Clone`, `Debug`, `PartialEq`) | missing: no syntax (`BuiltinDeriveImplId`, no expansion) | missing | the tool chain only |
| proc-macro derive and attribute of the workspace | coarse: a token that the macro makes from text maps to the macro function with no real range | exact: the crate and the kind (the function as an `AstId`) | coarse: the crate and its version; its files are in the database |
| `serde_derive` (a dependency, offline) | coarse: 245 of 258 tokens map to the macro definition, 3 to the call | exact (also inside a `macro_rules!` call) | coarse: the crate version |
| built-in fn-like (`format!`, `line!`, `cfg!`, `include_str!`) | exact for the arguments | exact | the tool chain |
| `cfg` that is off | no expansion; `to_def` gives no item | - | - |
| an error in the expansion | a partial expansion; the chain gives `Mbe(LeftoverTokens)` | exact | exact |

(a) Works: the fit holds in the expansion and maps to the line of the call.
(b) Works: the fit holds at the three calls; the operator maps to the arm, the argument to the
call. (c) Does not work: rust-analyzer 0.0.358 makes no syntax for a built-in derive. The
proc-macro server of the tool chain works with 0.0.358. (d) Works in part (coarse origins).
The case with an edit of the arguments and of the definition is false: the hole binds `x` and
`(x + 0)`, so the edit of the argument needs a fact of its own.
(e) Differs from rustc: `line!()` gives `0u32`, `include_str!` gives `""`, `format_args!`
and `cfg!` stay `builtin # …` (not evaluated), an expansion with an error gives code. So pass A
needs these rules: a site in an expansion with an error is not a site; a built-in macro keeps
its call as a unit; a site under a `cfg` that is off is code that the compiler does not see.

## Q2. Names: yes, with two known classes

`names` resolves each name token of the changed files ("go to definition"), also through the
macro calls. Compared with the name records of rustc of the new tree:

| PR | Equal | Different | Not resolved by rust-analyzer | Not in the rustc record |
|---|---|---|---|---|
| hashbrown (1 file) | 3378 | 85 | 9 | 1095 |
| bitflags (4 files) | 667 | 129 | 1 | 403 |
| winnow (29 files) | 14410 | 1073 | 282 | 7284 |

Each difference is of one of three classes, and no class is a different item:

- a call of a trait method: rustc gives the trait item (`Iterator::next`), rust-analyzer the
  item of the impl (`RawIter::next`): 37, 48, 386;
- an item in a function body: the printed path of the spike has no function: 44, 81, 645;
- the name place of a definition with no name (a tuple field, an impl that a derive makes):
  rustc gives the place of a type or of `Clone`: 4, 0, 42.

Not resolved: a range of rustc over a full test item (6, 1, 170), a tuple field `.0` (the
spike reads no number tokens: 62 in winnow), a name in a format string (3, 0, 46), and 4 calls
of `peek_slice` that rust-analyzer does not resolve (a gap of its type inference). Not in the
record: built-in types, macro names, and names of definitions that rustc gives only in `d.i`.

## Q4. The cost of one process for each step

One version (release binary; times in seconds; memory is the peak resident size):

| PR | load, no build scripts | load, cold | load, warm | load + names of the changed files | rustc of Semilla: check of the new tree; step |
|---|---|---|---|---|---|
| hashbrown | 0.5 (146 MB) | 1.0 | 0.4 | 10.0 (751 MB) | 4.2; step 18.8 (643 MB) |
| bitflags | 0.4 (148 MB) | 4.1 (299 MB) | 0.7 | 8.6 (789 MB) | 4.0; step 20.6 (425 MB) |
| winnow | 1.5 (218 MB) | 10.4 (292 MB) | 0.8 | 14.7 (1124 MB) | 38.5; step 93 (2.2 GB) |

The load is lazy: most of the time is the analysis of the standard library and the type
inference of the changed bodies. Two versions double it. rust-analyzer keeps its analysis only
in memory (salsa); a new process does the full analysis again. `cargo metadata` and the build
scripts can stay on disk (warm load under 1 s). A load of only the changed crate is not
possible with `load_workspace_at`: the crate graph is complete, with the sysroot. The front end
record of Semilla has no timer of its own; the sum of "rustc before the driver" is 0.9, 1.35,
and 24.3 s for the new tree.

## Q5. The build

- At the time of this experiment, `ra_ap_*` 0.0.360 exists only for `ra_ap_syntax` and its parts. The full set (`hir`,
  `ide_ssr`, `load-cargo`, `project_model`) exists at 0.0.358. So the spike uses 0.0.358.
- The lock file has 180 packages, 28 of them `ra_ap_*`. Two pins by hand: `salsa`,
  `salsa-macros`, `salsa-macro-rules` at 0.28.5 (0.28.6 and 0.28.7 do not compile with
  0.0.358), and `unicode-properties` at 0.1.4 (else the lexer fails at compile time).
- Clean build with 4 jobs: debug 2 min 12 s, release 2 min 10 s. Binary: release 25 MB,
  debug 407 MB. It builds with `nightly-2026-10-25`.
- The `ra_ap_*` crates depend on one exact version of each other. The main workspace must go
  from `ra_ap_syntax` 0.0.360 to 0.0.358 (or to a later version with a full set), so that the
  tree types of the parser and of the semantics are one type.

## Q6. The answer

| Part | rust-analyzer as the source for pass A | What stays for rustc |
|---|---|---|
| Parsing | yes (it is the parser today) | - |
| Expansion of `macro_rules!` and proc macros | yes | the expansion record confirms after the build |
| Expansion of built-in derives and built-in macros | no | rustc (the expansion record) |
| Names | yes, before the build | the name record confirms after the build |
| The fit of a pair of code | yes (on nodes, with `Semantics`) | - |
| The origin of expanded tokens | in part: exact for `macro_rules!`, coarse for proc macros | - |

The rule for a difference: rust-analyzer gives the first answer; rustc wins after the build. A
trait item of rustc and an impl item of rust-analyzer agree when the impl item implements the
trait item. Any other difference makes the fact "not placed", with the two definitions.

The plan, in order:

1. Move the main workspace to one `ra_ap_*` version with a full set (small; the risk is the
   parser API between 0.0.358 and 0.0.360).
2. Replace the token fit (`fit.rs`, `fit/tok.rs`) by the node fit, with decisions on
   `unsafe`, the last comma, and method names (medium; the cases of `facts110/` and `map97/`).
3. Resolve the paths of pass A with `Semantics`, and compare with the name record after the
   build (medium; rows N1, N3, N4).
4. Check a fact on the expansion of `macro_rules!` and proc macros, with the origin of each
   token (large: a new site kind; built-in derives stay with rustc).
5. Measure the cost per step again: 9 to 15 s and up to 1.1 GB for each version is more than
   the build check for small crates.

## Not tested

- The hole types (R110.3-7) and two statements on one site: not built.
- The SSR command on `hole_by_value_mut` and `let_in_closure`: not run (a run of statements
  has no SSR form).
- Q4 with no proc-macro server alone (only "no build scripts and no server"); the cold time of
  the first analysis of the standard library apart from the load.
- Q2 with a print of the function of an item in a body: the printed path of the spike omits it.
