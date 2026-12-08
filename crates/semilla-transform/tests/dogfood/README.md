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
Such a list and its files stay outside the repository.

## The trees are a cache

No tree is data of a set. The runner makes the tree of a commit from the repository of the
row with `git archive`, and unpacks it with the `tar` program, into a cache folder: the folder
`HASH` holds the tree of the commit HASH. The runner writes a tree under a temporary name and
then renames it, so a tree in the cache is complete or absent. The cache folder is a
temporary folder that the run removes, or a folder that the run names (`--cache DIR` of the
command `set`): such a folder stays, and a later run uses each tree that it has. A tree of
the cache can be removed at each time; the next run makes it again.

A tree has only the files of the commit. A file that a build writes and that the commit does
not have (for example an ignored `Cargo.lock`) is not in the tree, so an intent file has no
statement about it.

## The runner

One function of the library runs a list: `SetList::run`. Each row gets the same checks, and
one result line in one fixed format. The command `set` writes a header line before the rows:
`# list rows=N`, with N the count of the rows of the list (also with `--only` or `--split`).

```
ID WORD statements=N false=N coarse=N refused=N warnings=open:N,confirmed:N,runs:N named=Y origins=Y nodes=Y lines=Y view-statements=Y map-full=Y map=kept:N,removed:N,added:N,moved:N,over:N,context:N,middle:N,none:N view=HEX seconds=S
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
  or a `see` line), `map-full` (the full map has no token with no answer and no mixed hole).
- `map=`: the totals of the `map:` line of `check`.
- `view=`: a digest of the review texts of the three folds (`review`, `review --full`,
  `review --folded`): two binaries with the same digest print the same review. The digest is
  FNV-1a with 64 bits over the bytes of each text, with the byte 0xFF after each text. Its
  definition is fixed, so it stays the same across Rust releases and machines. `-` when the
  result is not the new tree. `off` when the run asks for no digest: on a large row the three
  texts cost about as much as the check.
- `seconds=`: the time of the row, from the load of the trees to the last property. The time
  to make a tree in the cache does not count.

A row passes only when the check accepts the file, and `named`, `origins`, and `map-full` are
`yes`. Each of the three is required. The other properties (`nodes`, `lines`,
`view-statements`) are a measure. Each required property that is not `yes` gives a reason.

The line of a `validation` row is masked: the id is `row-N` (N is the row number), and the
line has no code, text, name, or file name. The reason of a failure prints only for an `open`
row.

A panic of a row does not stop the run, and the command and the test print no panic message:
the row gets the word `PANIC` and fails. The reason of an `open` row has the message of the
panic. A row over the time limit gets the word `TIMEOUT` and fails. The work of a row has no
point where it can stop, and a thread cannot be stopped from outside. So the runner waits for
the late answer, gives the row the word `TIMEOUT`, and then starts the next row.

## The test

```
cargo test -p semilla-transform --test dogfood
```

The test runs `list.tsv` with the runner and prints the result line of each row, with
`view=off`. Each row
must pass. A failure names the pull request and its reason: the result line of `check` and
the first false or coarse answer, a pair with no statement, the origin property that fails,
or the `map:` line of a map that is not full. The time limit of a row in the test is 900
seconds: the CI runs the test in a debug build, about six times slower than a release build.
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

1. Open a draft PR to obtain its number. Read the completed diff against the branch point.
   Write `NNN.intent` in this folder and commit it on the PR. Include its own addition:
   `add file "crates/semilla-transform/tests/dogfood/NNN.intent"`.
2. Build the reviewer with
   `cargo build --release --locked -p semilla-transform --bin spike-transform`.
   Export the base and head commits into two empty directories with `git archive` and `tar`.
   Run `spike-transform check --deny-warnings OLD_DIR NEW_DIR NNN.intent`, then
   `spike-transform review --full OLD_DIR NEW_DIR NNN.intent > REVIEW.txt`.
3. Read the rendered review against both revisions and the diff. Each sentence must explain
   its changes. Check the origin of moved or copied code and the condition, return value,
   and test expectation of each behavior change. Revise the intent and rerun after each
   edit. Commit the final intent and repeat against that committed head.
4. Check all six review properties with a temporary one-row set. Put a copy of the intent
   beside its list. The fields are `NNN`, `.`, the full base hash, the full head hash,
   `NNN.intent`, and `open`, separated by tabs. Run:

   ```sh
   spike-transform set LIST --deny-warnings --git-dir "$(git rev-parse --path-format=absolute --git-common-dir)" --out RESULTS
   ```

   Require `EQUAL`, zero open warnings, and `yes` for `named`, `origins`, `nodes`, `lines`,
   `view-statements`, and `map-full`. The runner's exit code alone is insufficient: this
   version requires only three of those properties for its exit status (see "The runner").
   If an accurate intent exposes a checker defect, keep the example, fix the engine with a
   regression test, and replay the PR and the existing dogfood set.
5. After merge, repeat the review and strict set check on the actual merge commit and its
   first parent. Register those exact hashes with the final intent. For an engine change,
   compare the old and new set results with `spike-transform compare BASE NEW` and inspect
   unexpected changes in the affected reviews.

## How to add a pull request

When the numbered intent is already committed, append its row to `list.tsv` with the full
merge and first-parent hashes, repo `.`, the existing `NNN.intent`, and split `open`.
Check that the id is absent before adding it. Run the row's test with
`SEMILLA_DOGFOOD=required SEMILLA_DOGFOOD_ONLY=NNN cargo test --locked -p semilla-transform --test dogfood`.
Use `SEMILLA_DOGFOOD_GIT_DIR` in a linked worktree as described below. Commit the list update
with the next change. Recheck all six properties and strict warnings as above; the unit test
of this version allows warnings and requires only three properties.

The helper script is for a merge whose numbered intent is not already in this folder. It
refuses an existing `NNN.intent`, so do not use it to register the intent committed on a PR:

1. Merge the pull request to `main`.
2. Write its tree intent file on the two trees of the merge commit (see `../../GUIDE.md`, and
   `WRITER.md` for a writer agent): the old tree is the first parent, the new tree is the
   merge commit.
3. Run `scripts/dogfood-add.sh NUMBER COMMIT FILE`. The script checks that COMMIT is on
   `main`, copies FILE to `NUMBER.intent` here, adds the row to `list.tsv` (the old commit is
   the first parent of COMMIT, written out), and runs the test
   for that row. It refuses an output outside the repository, a number that is in the list,
   and a number that is not a decimal number.
4. Commit the two files.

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

- A file that is not Rust code has one form of statement: `file "P" changed`, `add file "P"`,
  or `remove file "P"`. A writer by hand has no other choice.
- The script stops for a file that is not a case file, so it never writes a statement about
  Rust code.
- The sentence of a step of changed cases is "N case(s) of the group G get a tree intent file".
  The script checks it: each changed case has `.semilla/intent/step.intent` in its new text
  and not in its old text. A step of removed cases only counts them.

The grammar has no form for many files of one folder, other than `folder "A" => "B"` for a
move. So each file has its own statement.
