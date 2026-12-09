# Conditions and shared bindings on real intents

The comparison starts at commit `7d9d8fb59`. It uses the same old and new source commits
as the registered dogfood rows. Only the intent text changes. Each candidate is replayed,
and its rendered review is read against those source trees. The work does not include
control-flow or compiler conditions.

## Results of writing the intents

Counts below are for the complete intent files. Bytes are UTF-8 bytes, including spaces
and comments. A negative byte change means a shorter file.

| Row | Change | Statements before | Statements after | Byte change | Open warnings before / after |
|---|---|---:|---:|---:|---:|
| 229 | One constrained rewrite replaces two path rewrites | 484 | 483 | -13 | 5 / 5 |
| 233 | One binding shares the preserved variable between two replacements | 69 | 69 | +74 | 1 / 0 |
| 311 | One ordinary rewrite replaces four tuple replacements | 260 | 257 | -278 | 4 / 4 |
| 334 | One ordinary rewrite replaces five tuple replacements | 191 | 187 | -298 | 6 / 6 |
| Total | | 1,004 | 996 | -515 | 16 / 15 |

All four rewritten intents produce `EQUAL` and pass `named`, `origins`, `nodes`, `lines`,
`view-statements`, and `map-full`. Existing warnings are counted separately from replay.
Row 233 also passes with `--deny-warnings`. The other three rows still have unrelated
warnings from their original intents; this experiment does not claim a strict pass for
those complete rows.

### Where a condition helps

Row 229 removes the `super::` prefix from two imported types:

```text
rewrite { super::Names } => { Names }
rewrite { super::Made } => { Made }
```

The new form states the common operation once and lists its domain:

```text
rewrite { super::$name } => { $name } where $name in { Names, Made }
```

Removing the condition makes replay fail: the pattern also matches paths that must keep
`super::`, including `super::class`. The finite set is necessary for this generalization.
The saving is small, but a writer can extend one list instead of repeating both sides of
the transformation. The matcher checks the list; it is not an unchecked explanation.

### Where a binding helps, and what it costs

Row 233 changes the initializer of `class` and the assignment that consumes it. The new
intent captures its spelling from the old declaration:

```text
bind { let $class = class_of(line); } {
    replace { let $class = class_of(line); } => {
        let $class = match ($class, next) {
            (Class::Blank, Some(next @ Class::Carried(..))) if !text.trim().is_empty() => next,
            (Class::Blank, _) => last.clone(),
            ($class, _) => $class,
        };
    }
    replace { if $class != Class::Blank { *last = $class; } }
         => { *last = $class.clone(); }
}
```

The capture adds two lines and 74 bytes in the actual file. It removes no statement.
Using local holes for the preserved spelling also removes one similarity warning. Each
hole keeps its local token origin; the capture does not move the declaration's name token
into the assignment.

This is not evidence that a binding is generally shorter or easier to write. It adds a
unique-site requirement and another scope to read. The spelling `class` is already short.
The benefit here is the explicit relationship and the preservation of the unchanged parts.
It is a syntax relationship, not a proof of symbol identity across scopes. Removing the
`bind` wrapper while keeping the local holes also passes strict replay
with the old engine. The warning reduction therefore comes from the holes, not from
shared binding. This row stays as a real-source regression example of the new form; it
is not evidence of a simpler intent. The focused tests exercise the cases where a shared
value is necessary to exclude other matching sites.

### Where the old language is enough

Rows 311 and 334 first received finite-set conditions too. Removing those conditions
still produced `EQUAL`. The final intents therefore use the shorter existing forms:

```text
rewrite { ($name, $kind, &[]) } => { ($name, $kind) }
rewrite { (tb, $range, false) } => { (tb, $range) }
```

Seven of the eight removed statements come from these existing rewrites. They must not be
counted as a benefit of the new language. Conditions help when a generalized pattern also
matches code that stays; they add noise when every match changes in the same way.

## Recommendation

Use finite-set conditions for selective repeated changes. Keep changed code explicit:
a condition does not permit a hole over changed code. Use shared bindings when relating
several matches helps the reader, and prefer literal names when a capture adds no useful
information. Do not convert each existing intent mechanically.

These four cases measure replay, size, and review properties. They do not measure human
authoring time. No claim about faster checking follows from these runs: other work ran
on the machine at the same time.

## Reproduction

Build the binary with `cargo build --release --locked -p semilla-transform --bin spike-transform`.
Run `set` with `--only ID` for each of the four rows, an explicit `--git-dir`, and a shared
`--cache` folder. Omit `--only` to replay the complete registered set. Use `--timeout 900`
on a busy machine. The command fails if a source commit is missing.

To compare the original intents, read `list.tsv` and the intent files from the base commit
in a separate worktree. Run that list with both binaries and compare their result files
with `spike-transform compare BASE NEW`. The review digests check that existing intents
keep their rendered reviews, as well as their verdicts and six properties.

To test the need for a condition, remove only its `where` clause in a temporary intent and
run `check OLD_TREE NEW_TREE INTENT`. To read the result, run `review` on the same trees.
The writer guide documents the accepted syntax and its limits.

## Validation

- The library suite passes: 662 tests, with one pre-existing ignored test. The 20 new tests
  cover selection, malformed clauses, ambiguous captures, nested sites, run matching,
  scope leakage, unchanged files, deferred file entries, and safe review headers.
- All 92 original intents pass with both engines. The comparison finds zero changed
  verdicts, answer counts, review properties, or rendered-review digests.
- The four rewritten intents pass replay and all six review properties. The strict check
  of row 233 passes. The unchecked-condition and unbound alternatives described above
  are also tested against the original engine.
- Clippy passes for all targets of `semilla-transform` with warnings denied, pedantic
  lints, and `unreachable_pub`. The workspace style comparison adds no finding. All
  changed Rust files pass rustfmt.

The full replay times are 957 s before and 943 s after; 12 individual rows are flagged as
slower. A separate run of row 306 without review digests takes 122.53 s after and 55.07 s
before under changing machine load. The new process receives only about 33 s of CPU in
its first 113 s of elapsed time. These timings do not establish a speed improvement or
rule out overhead. Use a controlled benchmark for a performance conclusion.

The cached `set` runner is the same `SetList::run` used by the dogfood integration test.
It is used for the complete comparison to avoid duplicate temporary source-tree caches
on a nearly full filesystem. No row is skipped.

The subsequent [audit of all 92 intent files](BINDINGS.md) found a shorter shared
binding for two moves in row 237 and compared it with unbound alternatives.
