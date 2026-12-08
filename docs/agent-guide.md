# Semilla: the agent guide

Semilla gives the reviewer a semantic diff of your work, so that a human reviews the code fast.
You edit the code with your own tools. For each step, you write the tree intent file: the
transformations that make the old syntax tree into the new one. Semilla checks the file against
the two trees, builds the code, and compares the compiled code. The rest is deterministic.

For a pull request to Semilla itself, write its numbered intent after the implementation.
Read the rendered review, revise the intent, and register it against the merged trees.
Follow the [PR dogfood workflow](../crates/semilla-transform/tests/dogfood/README.md#review-each-pull-request-and-keep-its-final-intent).

## The loop

```sh
# 1. edit the code for one intent
# 2. write .semilla/intent/step.intent: the transformations of the old syntax tree
semilla step "<intent>"              # check and store the step
# 3. repeat for each intent
# 4. at the end
git add -A && git commit -m "<message>"   # `-A` adds each new file of the steps
semilla tag                          # the final check, the result line, the git note
```

- `semilla intent doc` prints the format of the tree intent file: the statements, the holes, and
  the checks. Read it before you write your first file.
- "Before" is the end of the last step (or `HEAD` for the first step). "After" is the working
  tree. Do not commit between steps. If `HEAD` moves, `step` prints a note with the fix.
- A step is stored only when the check of the file gives `EQUAL` and the build check passes. A
  step with no tree intent file is rejected: the output lists each changed node that no
  statement maps. A rejected step stores nothing, and its exit code is 1. The last line of a
  rejection is the command to run again.
- Write only what changes. A statement that pairs an element with equal tokens is `COARSE`: the
  check names the finer form. Give each statement a short reason in its `step "…"` text or in a
  `//` comment.
- `semilla undo` removes the last stored step. The working tree keeps the changes. The output
  gives the exact `git restore` command for the files.
- `semilla status` prints one line for each step and the result line. `semilla status --wait
  --verbose` gives the judgment of each statement by the compiled code: the bodies with equal
  compiled code and the bodies with a compiled difference.
- `--group "TITLE"` puts steps with the same title in one group.
- The step numbers start at 0.

## The output of a step

```text
accepted: step 0 "the change" stored in group G1 "the change"
build check: passes (0.9 s)
  intent file `.semilla/intent/step.intent` (a list of transformations of the old syntax tree):
  result: EQUAL: 2 statements, 0 false; 0 errors of the intent file; 0 files differ
```

- `result:` is the check of the file. `EQUAL` stores the step. A false statement, an error of
  the file, or a file that differs rejects the step; the output names each one.
- `review view:` and `contents:` show your statements with the lines that each one edits. A
  quality note (`quality notes: N`) shows under its statement: it does not change the result.
- The judgment of each statement (`status --wait --verbose`) is by the compiled code: `no code`,
  `N bodies: A with equal compiled code, B with a compiled difference`, and the map check. A
  compiled difference belongs to the statement with a pair in its body.

## The build check

Each step builds the two trees in each checked configuration. This build is also the build
check of the step. A step that does not build is not stored: correct the code, then run the
step again. A target that did not build before the step does not reject the step: the output
says "no new failure found". `semilla cache --clean` removes the build folder of the check.

## Build configurations

By default, a step checks `dev` with the default features. `--release`, `--features a,b`,
`--all-features`, `--no-default-features`, and `--configuration NAME` give other
configurations; `--configuration full` gives the full list. A compare result holds for the
checked configurations only. See `README.md` for the list in the root manifest.

## The reviewer commands

- `semilla expand PLACE` prints the expansion of each macro call at a place, before and after
  the step. `semilla expand --step N` prints the full text of a step. `semilla expand --macros`
  prints each macro call whose expanded code differs.
- `semilla review [COMMIT] --md FILE` writes the report for the reviewer. Write the file outside
  the repository. The report, the HTML report (`--html FILE`), and the UI show each statement with
  the lines that it changes (the review view of `semilla step`), its judgment, and its quality
  notes, in the order of the steps. A new Rust file shows its outline; its lines are folded. With
  a file, the terminal shows only the summary lines and the path; `semilla review` with no file
  prints the full review, and `--print` prints it also with a file. `--full` prints each removed
  line too; `--folded` folds large new code.
- `semilla ui` opens the review UI. `semilla verify` checks the session.

## The MCP server

`semilla mcp` serves the tools `step` (`intent`, `group`, and the build configurations), `undo`,
`tag` (`commit`), `results` (the `status` command), and `verify`. The tool `step` reads the tree
intent file of the working tree. A rejected `step` is a tool error with the cause and the call
to make again.
