# Code style

These rules apply to every Rust crate in this workspace, the spikes included. Check new
code against all of them before you open a pull request. `just style` runs the
mechanical checks. The judgment rules have no linter: read the diff against this list.

Rust source text that is test data is exempt: the case files under `spikes/s1/cases/`
and the source strings in the tests. Semilla reads that text as input, so its form is
part of the test.

## Rules

| id | rule |
|---|---|
| R1 | A comment is self-contained. It states the invariant, the safety argument, or the protocol rule in present tense. It carries no history: no issue numbers, no phase names, no batch names, no "used to", no spec document names. A comment on self-explanatory code is deleted. |
| R2 | A function over 100 code lines is split into helpers. One between 51 and 100 is split case by case: split it when it has more than one concern or a repeated shape. |
| R3 | A file has at most 500 code lines, blank and comment-only lines excluded. Inline test modules move to a sibling file first. |
| R4 | No manual `drop(x)`. A helper function or a block scope ends the value. A channel sender that must close to signal EOF lives in one named helper. |
| R5 | No mutex where a channel works. No channel or mutex where ownership works. Every sync primitive that stays has a cross-thread reason or a measured performance reason. |
| R6 | No dynamic dispatch. Use generics. A seam between two components gets one more associated type on the trait that joins them, and builders return named structs, not `impl Trait`. Where the set of implementations is closed, use an enum with one variant per case. |
| R7 | No pile of type parameters on one item. Group the bounds into a supertrait with associated types. |
| R8 | No `pub` field or item that nothing outside needs. Binaries default to `pub(crate)`. |
| R9 | No defensive checks in a function body, and no `debug_assert!` guards. Parse once at the boundary into a typed value so the type carries the guarantee. |
| R10 | Functional style over imperative loops and mutable accumulators, where the result is clearer and the iteration order of a hash-fed collection does not change. |
| R11 | `clippy::pedantic` passes. Group method arguments into structs. No `allow(clippy::too_many_arguments)`. Every `allow` carries a one-line reason. |
| R12 | Safe arithmetic everywhere it costs no performance: `checked_*` with an error for values from a file, the command line, a JSON record, the output of git or the compiler, a clock, or a growing counter; `saturating_*` or `wrapping_*` only where that is the meaning, with a comment; `try_from` for narrowing casts. Plain arithmetic only on a proven hot path with the bound stated. |
| R13 | A value that must not be zero is a `NonZero*` type, or a newtype around one, parsed once at its boundary. No `.max(1)` fixups. No `assert!(x > 0)`. |
| R14 | Less code. Two places with the same shape become one helper: exact copies, the same steps on different types, hand-rolled standard functions, forwarding wrappers, repeated test fixtures. |
| R15 | Methods, not standalone functions. Attach behavior to a struct with `impl`. Builder methods that return `Self` are fine. Pass a method's inputs as struct state, not as loose parameters. |
| R16 | No nested control flow around a loop, in either direction. A loop inside another loop, an `if`, an `else`, or a `match` arm counts as nested, and so does an `if`, `else`, or `match` inside a loop body. Prefer iterators: the loop becomes an iterator chain (`filter`, `map`, `filter_map`, `try_for_each`, and so on). If a loop must stay, its body is one step: one call to a named helper, and the dispatch on its result (`return`, `break`, or `continue`). Everything else moves into the helper. |

## Writing

Write comments, doc comments, commit messages, and pull request text in Simplified
Technical English: short sentences, active voice, present tense, simple words, one
instruction per sentence.

## Behavior preservation during refactors

- The only intended behavior changes in a style refactor are documented defect fixes,
  each with a test.
- Never change the iteration order over a map or set that feeds a hash, a stored
  record, a JSON text, or printed output.
- Keep early-return and side-effect order when a loop becomes an iterator chain.
- Keep the verifier result for each input: a refactor of the verifier changes no
  judgment of a statement, no compiled difference, no cause, and no spotlight.
- Keep the text of each printed line: the facts, the notes, the warnings, the result
  line, and the error messages. Agents and tests read them.
- Keep the CLI commands, flags, and exit codes, the MCP tool names and fields, the JSON
  keys and their order, the git note format, and the stored files under `.semilla/`.
- Keep the sandbox limits of a check build and the order in which they apply. Keep the
  drop order of a child process, a temporary folder, and a server handle. Keep lock
  scopes. Keep the point at which a channel sender closes.

## Mechanical checks

`just style` runs, for the whole workspace:

1. `cargo clippy --workspace --all-targets --locked -- -D warnings -W clippy::pedantic -D unreachable_pub`
   (R11, R8, and R2 through `too_many_lines` at the threshold in `clippy.toml`)
2. `cargo fmt --all -- --check`, with `max_width = 150` from `rustfmt.toml`
3. A grep that fails on `debug_assert!`, `.max(1)`, `dyn`, and
   `allow(clippy::too_many_arguments)` in production code (R9, R13, R6, R11), and on the name
   of a language (`Lang::Python`) outside `crates/semilla-syntax/src/lang`: other code asks
   `Lang` for the fact that it needs (R6)
4. `scripts/level-boundary.py`, which fails when a crate of `crates/` outside the group of the
   compiled level (`semilla-mir`, `semilla-normal`, `semilla-verify`, `semilla-compiled`) depends
   on a crate of the group (design 160). The optional dependency of the program on
   `semilla-compiled` and the dependencies of the tests are not findings

The judgment rules (R1, R3, R4, R5, R6, R7, R9, R10, R14, R15, R16) are reviewed by
reading.

`scripts/style-check.sh --list` prints each open finding of the four checks, one for each
line, with the file and with no line number. `scripts/style-check.sh --new BASE HEAD`
compares two such lists: it prints each finding that the list HEAD has more times than the
list BASE, and it fails if there is one. A finding that only moves in its file is not new.
A finding whose text changes is new: correct a finding when you change its code.

## Status

The full tree passes the mechanical checks. The `style` job enforces them on each pull
request and each push to `main`. The `test` job, all four `cases` jobs, `style`, and
`style-new` must be green before a merge.

Each rule applies to each change. The `style-new` job also compares the findings of the
new tree with its parent and rejects any increase. When a change adds code to a file over
the R3 limit, put the new code in a sibling module where the split is clean.
