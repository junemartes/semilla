# Semilla

Semilla derives the facts of each step of a code change and checks them against the
compiled code. The Rust workspace is under `crates/`, the spikes are under `spikes/`.
See `README.md` for the build, `docs/design.md` for the design, and
`docs/agent-guide.md` for the agent workflow of the tool.

## Style

Every change follows `docs/STYLE.md`. Read it before you write code. The sixteen rules
there are the review bar for this repository.

Before you open a pull request, or push a branch that a pull request will use:

1. Run `just style` (or `scripts/style-check.sh`). Every mechanical check must pass.
2. Run `just test`. The SMT tests need Z3: run `just z3` once.
3. Read the diff against the judgment rules in `docs/STYLE.md`: self-contained comments,
   no mutex where a channel or ownership works, no `dyn`, no defensive checks, methods
   instead of standalone functions, no nested loops, no duplicated shape.
4. Say in the pull request which rules the change touched and how.

The CI runs the tests and the same style checks on each pull request and on each push to
`main`. The `test` job, the four `cases` jobs, `style`, and `style-new` must be green before
a merge. The `style` job checks the full tree. The `style-new` job also rejects new findings.

## Pull request intents

Write the numbered intent from the completed diff and commit it on the PR. Read the rendered
review against both revisions. Revise until strict replay and all seven review properties pass;
recheck each update. After merge, register the actual merged trees and the final reviewed
intent. Follow the [PR review and registration steps](crates/semilla-transform/tests/dogfood/README.md#review-each-pull-request-and-keep-its-final-intent).

## Version control

This repository uses jj. There is no branch protection on `main`, so CI does not block
a merge. Wait for green `test`, `cases`, `style`, and `style-new` jobs before
you merge. Commits are immutable after push; use a new commit to fix a pushed change.
