# The dogfood set

Each pull request of this repository that Semilla reviews is a test of the check. A writer
writes the tree intent file of the change, and the check accepts it. That file, with the two
trees of the pull request, must stay accepted with each later version of Semilla.

## The list format

A set of real pull requests is a list: a TSV file. A line that starts with `#` is a comment,
and an empty line is no row. Each row is one pull request, with six fields that a tab
separates, and a seventh field that is optional:

| Field      | Value |
|------------|-------|
| `id`       | The name of the row: one word of the characters `A-Z a-z 0-9 . _ -`, not empty. Each id of a list is unique. |
| `repo`     | The git repository that holds the two commits. `.` is the repository of the list: the git folder of the run (see the test and the command). Else a path relative to the folder of the list, for example a bare clone. |
| `old`      | The full hash of the commit of the old tree (40 or 64 digits `0-9 a-f`). |
| `new`      | The full hash of the commit of the new tree. |
| `intent`   | The accepted intent file, relative to the folder of the list. |
| `split`    | `open`: the writer of a file can read its check output. `validation`: a row that measures the check; its output is masked. |
| `upstream` | Optional: the address that the clone came from and the reference of the pull request. Free text for a human; the runner does not read it. |

So a row names its two trees by their commits, and each row can be made again from the list
and its repositories.

The row number is the place of the row in the list file as written, from 1. The comment lines
and the empty lines do not count. The key `row-N` of a masked row has this number, so the key
of a row changes when a row is added before it (see the compare).

An error of the list names the line of the file, from 1, and each line counts (the comment
lines too). A line that ends with a carriage return is an error: a list has only LF line ends.

This folder holds the list of this repository:

- `list.tsv`: one row for each pull request of this repository. The id is the number of the
  pull request, the repo is `.`, the new commit is the merge commit on `main`, the old commit
  is its first parent, and the split is `open`.
- `NNN.intent`: the accepted intent file of pull request NNN.

A list of real pull requests of other crates has the same format. The repo of a row is a bare
clone next to the list that holds the two commits, and the field `upstream` names its source.
The [external PR set](../upstream/README.md) tracks its list and reviewed intents. Its bare clones are a local cache.

## The trees are a cache

The runner uses `git archive` on each pinned tree object and unpacks it with `tar`.
Archiving the tree object preserves literal `export-subst` placeholders in tracked
files. By default, the runner removes the temporary trees after the run. With
`--cache DIR`, it stores each tree in `DIR/tree-v2/HASH` and reuses it on later runs.
The runner unpacks the archive in a temporary directory, then renames that directory
so a cache entry is complete or absent. A tree of
the cache can be removed at each time; the next run makes it again.

A tree has only the files of the commit. A file that a build writes and that the commit does
not have (for example an ignored `Cargo.lock`) is not in the tree, so an intent file has no
statement about it.

## The runner

One function of the library runs a list: `SetList::run`. Each row gets the same checks, and
one result line in one fixed format. The command `set` writes a header line before the rows:
`# list rows=N`, with N the count of the rows of the list (also with `--only` or `--split`).

```
ID WORD statements=N false=N coarse=N refused=N warnings=open:N,confirmed:N,runs:N named=Y origins=Y nodes=Y lines=Y view-statements=Y view-places=Y map-full=Y map=kept:N,removed:N,added:N,moved:N,over:N,context:N,middle:N,none:N view=HEX seconds=S
```

- `WORD`: `EQUAL`, `COARSE`, `HOLE`, `SIMILAR`, `UNLIKE`, `WARNING`, or `NOT-EQUAL` (the word of the result line of
  `check`); `PANIC` when a part of the row panics; `TIMEOUT` when the row takes more time than
  the limit; `ERROR` when the row cannot be read (no tree, no intent file, a commit that is
  not in the repository when the commits are required); `SKIPPED` for a missing commit that
  is not required. A line with
  `PANIC`, `TIMEOUT`, `ERROR`, or `SKIPPED` has only the time after the word.
- `statements`, `false`, `coarse`: the counts of the result line of `check`.
- `refused`: the sum of holes over a change and similar pairs at one place. It is not
  the count of open warnings or unmatched confirmations.
- `warnings=`: the open and the confirmed warnings of the similarity of `check`, and the open
  warnings of a run of code that one statement removes and a different one writes again.
- Each property is `yes` or `no`, and `no` when the check does not accept the file:
  `named` (each pair that is not kept names a statement), `origins` (the three origin
  properties), `nodes` (the image map is one to one), `lines` (the view prints each changed
  line exactly one time), `view-statements` (each statement that changes a line prints a line
  or a `see` line), `view-places` (the six properties of the places of the view lines: see
  "The places of the view lines" in the README of the crate), `map-full` (the full map has no token with no answer and no mixed hole).
- `map=`: the totals of the `map:` line of `check`.
- `view=`: a digest of the review texts of the three folds (`review`, `review --full`,
  `review --folded`): two binaries with the same digest print the same review. The digest is
  FNV-1a with 64 bits over the bytes of each text, with the byte 0xFF after each text. Its
  definition is fixed, so it stays the same across Rust releases and machines. `-` when the
  result is not the new tree. `off` when the run asks for no digest: on a large row the three
  texts cost about as much as the check.
- `seconds=`: the time of the row, from the load of the trees to the last property. The time
  to make a tree in the cache does not count.

A row passes when the check accepts the file and all seven review properties are `yes`.
An open row reports the first failed property and its diagnostic.

The line of a `validation` row is masked: the id is `row-N` (N is the row number), and the
line has no code, text, name, or file name. The reason of a failure prints only for an `open`
row.

A panic of a row does not stop the run, and the command and the test print no panic message:
the row gets the word `PANIC` and fails. The reason of an `open` row has the message of the
panic. A row over the time limit gets the word `TIMEOUT` and fails. The work of a row has no
point where it can stop, and a thread cannot be stopped from outside. So the runner waits for
the late answer, gives the row the word `TIMEOUT`, and then starts the next row of that thread.

## The test

```
cargo test -p semilla-transform --test dogfood
```

Every registered intent must replay with zero open similarity warnings and pass all seven
review properties. The test runs the same strict warning check that authors use on an open PR.

The test runs `list.tsv` with the runner and prints the result line of each row, with
`view=off`. Each row
must pass. A failure names the pull request and its reason: the result line of `check` and
the first false or coarse answer, a pair with no statement, the origin property that fails,
or the `map:` line of a map that is not full. The test runs one row on each core at the same
time, so the lines come in the order in which the rows end. The time limit of a row in the test is
1800 seconds: the CI runs the test in a debug build, about six times slower than a release build.
The limit ends a hang and does not measure speed. The command `set` keeps its default limit
of 300 seconds.

- `SEMILLA_DOGFOOD_GIT_DIR`: the git folder. Else the `.git` folder of the workspace root.
- `SEMILLA_DOGFOOD=required`: a missing commit (no git folder, or a commit that is not in it)
  is a failure. Else the row gets the word `SKIPPED`, and the test passes. The CI sets
  `required` and checks out the full history.
- `SEMILLA_DOGFOOD_ONLY=ID`: the test checks only the row with that id.

In a linked worktree, `.git` is a file. Set the directory explicitly before running the
test or registration script:

```sh
export SEMILLA_DOGFOOD_GIT_DIR="$(git rev-parse --path-format=absolute --git-common-dir)"
```

## The command `set`

```
spike-transform set LIST [--only ID] [--split open|validation] [--git-dir DIR] [--cache DIR] [--view yes|no] [--timeout SECONDS] [--out FILE] [--measure yes] [--deny-warnings]
```

`--deny-warnings` makes each open warning of a row an error (the word `WARNING`). `--measure yes`
adds `measure=` with the similarity of each whole item and file by the three measures,
and `same=` for added whole things with a candidate at the same place. These fields contain
only kind names and numbers, so a masked row can show them.

The command runs the rows of LIST with the same runner, prints the header line and each
result line, and writes the lines to FILE with `--out`. `--timeout` is the time limit of a row
(default 300 seconds, not 0). The reason of a failure of an `open` row goes to the standard
error. The exit code is 0 only when each row passes. A missing commit is always a failure.
The git folder of the repo `.` is `--git-dir`, else `SEMILLA_DOGFOOD_GIT_DIR`, else `.git`.
`--cache DIR` is the cache folder of the trees; it stays after the run. `--view no` writes
`view=off` in place of the digest of the review texts.

## The compare

```
spike-transform compare BASE NEW [--list-changed]
```

The command compares two result files of `set`, for example of the binary of `main` and of
a new binary. It prints one line for each change of a row, and a summary line:

- the rows that the base accepts (`EQUAL`) and the new binary does not, and the reverse;
- each property that changes from `yes` to `no`;
- each change of the word or of the counts of the answers;
- each change of the digest of the review text (not when one side is `off`);
- each row that is slower: more than two times the base time and more than 3 seconds;
- each row that is only in the base file (a lost row, or a run that did not end), and each
  row that is only in the new file.

A property is worse when the base has `yes` and the new file has `no` or no field (`-`). The
exit code is 0 only when no row loses its accept, no row is only in the base file, and no
property gets worse. A file with a row two times, or with no header line, is an error. Two
files whose header lines give other row counts are an error, because a key `row-N` can then
name another row: `--list-changed` compares them all the same. The lines of a masked row stay
masked.

## The writer

`WRITER.md` is the brief for the writer of the intent file of a row of any set.

## Review each pull request and keep its final intent

1. Open a draft PR to obtain its number. After the code change, read the diff against the
   branch point and write `NNN.intent` in this folder. An agent opening the PR owns this
   step, including the review and revisions below. Commit the intent on the PR. Its own addition
   takes one statement, `add file "crates/semilla-transform/tests/dogfood/NNN.intent"`.
   Semilla can check the presence of that file while reading its contents as the intent.
2. Build the reviewer with `cargo build --release --locked -p semilla-transform --bin spike-transform`.
   From the PR checkout run
   `scripts/dogfood-review.sh "$(git merge-base origin/main HEAD)" HEAD crates/semilla-transform/tests/dogfood/NNN.intent /tmp/NNN.review`.
   CI runs the same check on the prospective merge and its first parent.
   The script checks step explanations and requires checked edits to existing text files.
   It prints quality notes for the reviewer. Resolve possible transfers by inspecting
   both locations and naming any moved code in the intent.
3. Read `/tmp/NNN.review` against the diff. Each step should explain an observable change or
   the reason for a behavior-preserving refactor. Inspect the origin of moved or copied code
   and check that a changed condition, return value, or test expectation appears under the step
   that explains it. Use the commands in [the writer brief](WRITER.md) to inspect a failure.
4. Revise the intent and rerun after each code or intent edit. The script reads code from the
   two commits and the intent from the path you pass. You can iterate on intent wording in the
   working tree. Commit code changes before checking them against `HEAD`, then commit the final
   intent and check that head once more. Finish when strict replay returns
   `EQUAL`, all seven review properties say `yes`, and the author has checked the prose and
   the rendered changes. If an accurate move exposes an engine defect, keep the failing
   example, fix the engine with a regression test, and replay the PR and the existing set.
5. After merge, check the actual first parent and merged commit with the same script. Register
   those exact commits with `scripts/dogfood-add.sh NUMBER MERGE_COMMIT PATH_TO_INTENT`.
   Commit the list update with the next change. The intent already lives on main, so registration
   can reuse it. CI checks that the next PR registers each numbered intent already on its base.
   If merge resolution changed the diff, revise the intent against the merged
   trees and rerun before registering. The merged hash only exists after merge.
6. For an engine change, compare the set reports from before and after the change with
   `spike-transform compare BASE NEW`. Read unexpected changes in warnings and inspect the
   review of the affected rows. A reduced example belongs in the engine tests, and the full
   PR stays in the set.

### What to check in the rendered review

- Trace a moved expression from its old caller to its new owner. In PR 258 the code that
  reads a macro record leaves a nested callback and appears in `Side::of`. The move names both.
- Give each part of a step its own text. A step with more than three statements has a substep
  (`step "…" { … }` in the step) for each part, and the text says exactly what the part does.
  The script refuses an intent with a part in no substep, and three texts, one in the other, around
  the same statements. A substep can hold many statements: check that its text describes all of
  them.
- Read a changed branch as an input and an outcome. Verify the step sentence against the
  condition, return value, and test expectation. Replay checks structural statements. The
  author checks that the sentence explains what happens to that input.
- Read a repeated fragment in both callers before confirming a warning. In PR 338 one
  empty vector means no forms survived a split. The other means a scope lookup found no
  labels. If both sites perform the same operation on the same data, trace the move or copy.
- If an operation gives a different result, keep the old code, new code, intent, and first
  failed property together. Run the same example on the repaired engine before replaying
  the historical row.

## The rule for a change of an intent file

An intent file of the set changes only when its statements were wrong. Never change it to make
a new rule of the check pass without a reason in the commit message.

## Generated intent files

Pull requests 193, 194, and 195 change only case files of the test set
(`crates/semilla/tests/cases/GROUP/NAME.case`), and no Rust file. The script `cases-intent.sh`
wrote their intent files from the list of the changed files:

```
tests/dogfood/cases-intent.sh OLD_DIR NEW_DIR > NNN.intent
```

Each group gets one step for each kind of edit, with one statement for each file. Such a file
is honest for these reasons:

- The generated statements name the individual data files in the original changes.
- The script stops for a file that is not a case file, so it never writes a statement about
  Rust code.
- The sentence of a step of changed cases is "N case(s) of the group G get a tree intent file".
  The script checks it: each changed case has `.semilla/intent/step.intent` in its new text
  and not in its old text. A step of removed cases only counts them.

For a new change that makes the same literal substitution in every selected data file, use
`files under "tests/cases" ending ".case" changed "old" => "new"`. The checker verifies the
substitution separately in every matching old file, including files in subdirectories.
Use individual statements for additional edits in any selected file. Give each edit one owner.
