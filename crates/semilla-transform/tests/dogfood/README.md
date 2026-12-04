# The dogfood set

Each pull request of this repository that Semilla reviews is a test of the check. A writer
writes the tree intent file of the change, and the check accepts it. That file, with the two
trees of the pull request, must stay accepted with each later version of Semilla.

## The data

- `list.tsv`: one row for each pull request, with three fields that a tab separates: the
  number, the full id of the merge commit on `main` (the new tree), and the name of the intent
  file. The old tree is the first parent of the merge commit. A line that starts with `#` is a
  comment.
- `NNN.intent`: the accepted intent file of pull request NNN.
- No tree is stored here. The test `tests/dogfood.rs` reads the two trees from the history of
  the repository with `git archive`, and unpacks them with the `tar` program.

## The test

```
cargo test -p semilla-transform --test dogfood
```

For each row, the check must accept the file (each statement true, the result equal to the new
tree, no coarse statement), and each pair that is not kept must name a statement. The test
prints the result line and the time of each check. A failure names the pull request, its
result line, and the first false or coarse answer. The test reports each failing pull request.

- `SEMILLA_DOGFOOD_GIT_DIR`: the git folder. Else the `.git` folder of the workspace root.
- `SEMILLA_DOGFOOD=required`: a missing history (no git folder, or a commit that is not in it)
  is a failure. Else the test prints one skip line for each such pull request and passes. The
  CI sets `required` and checks out the full history.
- `SEMILLA_DOGFOOD_ONLY=NNN`: the test checks only the row of pull request NNN.

## How to add a pull request

1. Merge the pull request to `main`.
2. Write its tree intent file on the two trees of the merge commit (see `../../GUIDE.md`):
   the old tree is the first parent, the new tree is the merge commit.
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
