---
name: semilla-intent
description: Write, check, and review Semilla tree intent files for changes in Rust, JavaScript, TypeScript, or Python. Use when recording a Semilla step or explaining a diff between two source trees.
---

# Write a Semilla intent

Start with the two versions the reviewer will see. For a live session, the old version is the end of the last stored step, or HEAD for the first step. The new version is the working tree. For a completed change, use the requested base and head. Inspect the diff, new files, and surrounding code in both versions.

Run session commands from the project's Git worktree. Read `semilla intent doc` for the grammar supported by your installed CLI. If you need the tools, see the [setup instructions](../../../README.md#build).

## Turn the diff into statements

Read across files before classifying a deletion. Trace moved APIs, macros, tests and expressions to the new owner. Use a `move` with inner edits or, for unchanged data, `file "a.py" changed { move "text" to "b.py" }`. Also name a new destination with `add file`. Check the review for possible transfers and for large files whose API, defaults or failure cases need explanation. Separate an announcement from its implementation. Verify changed test expectations, side effects and links in the new tree.

Group edits by why they belong together. Give each `step` a sentence a reviewer can check against the code. For a behavior change, name the affected input and outcome. For example, if the capacity check changes from `used > limit` to `used >= limit`, and the branch rejects an item, use this intent.

```text
step "Reject an item when the queue has reached its limit." {
    file "src/lib.rs" {
        in fn can_push {
            replace { used > limit } => { used >= limit }
        }
    }
}
```

Include the corresponding test or documentation change in the step when it appears in the diff. Scope a single-site `replace` by file and item. Use `rewrite` for a repeated transformation. Name new and removed items with `add` and `remove`. Trace surviving code with `rename`, `move`, or `copy`, including edits inside a moved item. A hole carries unchanged code across the edit. Spell out changed tokens, including changed comments. For a data file, describe the effect in the step sentence and use the file form supported by your checker. See the [writer guide and examples](../../../crates/semilla-transform/GUIDE.md), with [the rules for JavaScript, TypeScript, and Python](../../../crates/semilla-transform/GUIDE.md#javascript-typescript-and-python). Semilla does not compile those files, so run their type checker and tests.

## Record a live change

1. Edit one logical change. Create `.semilla/intent/` if needed and write its statements to `.semilla/intent/step.intent`. Check the working tree for unrelated edits before recording.
2. Run `semilla step "Reject an item when the queue has reached its limit."` with a title that matches your change. This checks the mapping and builds the code. On rejection, read the first failure, correct the intent or the build, and rerun the printed command. A rejected step stores nothing.
3. Run `semilla status --wait --verbose` to inspect the compiled judgment under each statement. Repeat with a fresh step intent for the next edit, keeping HEAD fixed between steps. To reopen the last accepted step, `semilla undo` removes its session record and preserves your edits.
4. Set REPORT to a fresh Markdown path outside the target repository. Run `semilla review --full --md "$REPORT"` and read the report against the diff. Omitting the output file opens the review UI. When the task includes committing the change, commit the files captured by the steps and run `semilla tag` on that commit. Use `semilla status HEAD --wait --verbose` to inspect the tagged result.

The [agent guide](../../../docs/agent-guide.md) covers build configurations, final verification, review reports, macro expansion, and the equivalent MCP calls.

## Check an existing diff

Use `spike-transform` to check two source directories without building the target. For Git revisions, export each with `git archive REV | tar -x -C DIR` into its own empty directory. Keep the intent and generated reports outside both trees unless the intent itself is part of the reviewed change. Set OLD, NEW, and INTENT to the corresponding paths.

```sh
spike-transform check --deny-warnings "$OLD" "$NEW" "$INTENT"
spike-transform review --full "$OLD" "$NEW" "$INTENT"
```

Use `semilla intent review --flow "$OLD" "$NEW" "$INTENT"` to check the edited
decisions and exits against the step descriptions. Add `--step N` to isolate
one step by its position, starting at 1. The filter keeps shared line marks.
With `--html review.html`, the offline report contains all steps and opens at
the selected one. In **Control flow graph**, compare **Before** and **After**
to verify the changed paths through each method. Check both source revisions
for behavior beyond the shown paths.

For a new intent, run `spike-transform check-intents "$INTENT"` with a `.intent` path to catch missing steps and unexplained file changes before replay.

To list gaps, run `spike-transform inventory "$OLD" "$NEW" "$INTENT"`. Omit the intent argument for an initial inventory. Exit status 1 with listed entries means there are changes left to map.

On `FALSE`, check the old pattern, its scope, and how many sites match. On `HOLE`, write the changed part explicitly. On `COARSE` or `SIMILAR`, inspect both sites for an edit in place, a rename, a move, or a copy. For a similarity warning, trace the source. If the code is independently new, attach the matching `unlike` clause and its concrete reason to the statement that raised it.

When useful, run `spike-transform refine --trials 40 "$OLD" "$NEW" "$INTENT" "$OUT"` with a fresh output path. Read the candidate and rerun the strict check and review on it. Finish when replay gives `EQUAL`, strict checking exits successfully, and the rendered lines support the explanation. Check each moved fragment's origin and each changed condition, return value, and test expectation. The human-readable sentence is part of the review. See the [transform reference](../../../crates/semilla-transform/README.md) for detailed diagnostics.
