# The dogfood set

Each pull request of this repository that Semilla reviews is a test of the check. A writer
writes the tree intent file of the change, and the check accepts it. That file, with the two
trees of the pull request, must stay accepted with each later version of Semilla.

## The list format

A set of real pull requests is a list: a TSV file. A line that starts with `#` is a comment,
and an empty line is no row. Each row is one pull request, with four fields that a tab
separates:

| Field    | Value |
|----------|-------|
| `id`     | The name of the row: a word with no space and no tab. |
| `source` | `history COMMIT`: the new tree is that commit of the git history, and the old tree is its first parent. `trees DIR`: a folder with `old/` and `new/`, relative to the folder of the list. |
| `intent` | The accepted intent file, relative to the folder of the list. |
| `split`  | `open`: the writer of a file can read its check output. `validation`: a row that measures the check; its output is masked. |

The row number is the place of the row in the list, from 1, with no count of the comment
lines.

This folder holds the list of this repository:

- `list.tsv`: one row for each pull request of this repository. The id is the number of the
  pull request, the source is `history` with the full id of the merge commit on `main`, and
  the split is `open`.
- `NNN.intent`: the accepted intent file of pull request NNN.
- No tree is stored here. The runner reads the two trees from the history of the repository
  with `git archive`, and unpacks them with the `tar` program.

A list of real pull requests of other crates has the same format, with `trees` rows. Such a
list and its files stay outside the repository.

## The runner

One function of the library runs a list: `SetList::run`. Each row gets the same checks, and
one result line in one fixed format:

```
ID WORD statements=N false=N coarse=N mixed=N named=Y origins=Y nodes=Y lines=Y view-statements=Y map-full=Y map=kept:N,removed:N,added:N,moved:N,under:N,context:N,middle:N,none:N view=HEX seconds=S
```

- `WORD`: `EQUAL`, `COARSE`, `MIXED`, or `NOT-EQUAL` (the word of the result line of
  `check`); `PANIC` when the check panics; `ERROR` when the row cannot be read (no tree, no
  intent file, no commit in a required history); `SKIPPED` for a missing history that is not
  required. A line with `PANIC`, `ERROR`, or `SKIPPED` has only the time after the word.
- `statements`, `false`, `coarse`, `mixed`: the counts of the result line of `check`.
- Each property is `yes` or `no`, and `no` when the check does not accept the file:
  `named` (each pair that is not kept names a statement), `origins` (the three origin
  properties), `nodes` (the image map is one to one), `lines` (the view prints each changed
  line exactly one time), `view-statements` (each statement that changes a line prints a line
  or a `see` line), `map-full` (the full map has no token with no answer and no mixed hole).
- `map=`: the totals of the `map:` line of `check`.
- `view=`: a digest of the review texts of the three folds (`review`, `review --full`,
  `review --folded`): two binaries with the same digest print the same review. `-` when the
  result is not the new tree. `off` when the run asks for no digest: on a large row the three
  texts cost about as much as the check.
- `seconds=`: the time of the row, from the load of the trees to the last property. The time
  to unpack a tree from the history does not count.

A row passes when the check accepts the file, `named` is `yes`, and `origins` is `yes`. The
other properties are a measure.

The line of a `validation` row is masked: the id is `row-N` (N is the row number), and the
line has no code, text, name, or file name. The reason of a failure prints only for an `open`
row.

## The test

```
cargo test -p semilla-transform --test dogfood
```

The test runs `list.tsv` with the runner and prints the result line of each row, with
`view=off`. Each row
must pass. A failure names the pull request and its reason: the result line of `check` and
the first false or coarse answer, a pair with no statement, or the origin property that fails.

- `SEMILLA_DOGFOOD_GIT_DIR`: the git folder. Else the `.git` folder of the workspace root.
- `SEMILLA_DOGFOOD=required`: a missing history (no git folder, or a commit that is not in it)
  is a failure. Else the row gets the word `SKIPPED`, and the test passes. The CI sets
  `required` and checks out the full history.
- `SEMILLA_DOGFOOD_ONLY=ID`: the test checks only the row with that id.

## The command `set`

```
spike-transform set LIST [--only ID] [--split open|validation] [--git-dir DIR] [--view yes|no] [--out FILE]
```

The command runs the rows of LIST with the same runner, prints each result line, and writes
the lines to FILE with `--out`. The reason of a failure of an `open` row goes to the standard
error. The exit code is 0 only when each row passes. A missing history is always a failure.
The git folder is `--git-dir`, else `SEMILLA_DOGFOOD_GIT_DIR`, else `.git`. `--view no` writes
`view=off` in place of the digest of the review texts.

## The compare

```
spike-transform compare BASE NEW
```

The command compares two result files of `set`, for example of the binary of `main` and of
a new binary. It prints one line for each change of a row, and a summary line:

- the rows that the base accepts (`EQUAL`) and the new binary does not, and the reverse;
- each property that changes from `yes` to `no`;
- each change of the word or of the counts of the answers;
- each change of the digest of the review text (not when one side is `off`);
- each row that is slower: more than two times the base time and more than 3 seconds.

The exit code is 0 only when no row loses its accept and no property gets worse. The lines
of a masked row stay masked.

## The writer

`WRITER.md` is the brief for the writer of the intent file of a row of any set.

## How to add a pull request

1. Merge the pull request to `main`.
2. Write its tree intent file on the two trees of the merge commit (see `../../GUIDE.md`, and
   `WRITER.md` for a writer agent): the old tree is the first parent, the new tree is the
   merge commit.
3. Run `scripts/dogfood-add.sh NUMBER COMMIT FILE`. The script checks that COMMIT is on
   `main`, copies FILE to `NUMBER.intent` here, adds the row to `list.tsv`, and runs the test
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
