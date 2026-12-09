# Pull requests

When you open a PR, write its numbered intent from the completed diff and commit it on
the PR. Read the rendered review against both revisions. Revise the intent until it
explains each change, strict replay passes, and all seven review properties pass. Recheck
after each update. If a valid intent exposes a checker bug, keep the example, fix the
engine, and replay the existing dogfood set.

Follow the [PR review and registration steps](crates/semilla-transform/tests/dogfood/README.md#review-each-pull-request-and-keep-its-final-intent)
to add the final merged change and its reviewed intent to the set. The repository's
[development instructions](CLAUDE.md) cover testing and version control.
