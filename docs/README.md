# Documentation

## Use Semilla

- [Semilla intent skill](../.agents/skills/semilla-intent/SKILL.md) for agents writing and reviewing a change.

- [Project README](../README.md): build, commands, configurations, review, trust boundary, and tests.
- [Agent guide](agent-guide.md): record steps, check an intent, refine it, and review the result.
- [Tree intent guide](../crates/semilla-transform/GUIDE.md): statements, patterns, scopes,
  holes, composition, and diagnostics. `semilla intent doc` prints this guide.
- [Transform reference](../crates/semilla-transform/README.md): mapping and review rules,
  similarity warnings, and refinement bounds. Its numbered parts preserve implementation history.

## Develop Semilla

- [Development instructions](../CLAUDE.md): tests, version control, and PR requirements.
- [Style](STYLE.md): the sixteen rules and the checks that enforce them.
- [Dogfood set](../crates/semilla-transform/tests/dogfood/README.md): the list format,
  replay commands, PR review, and registration of the final merged trees.
- [Writer brief](../crates/semilla-transform/tests/dogfood/WRITER.md): the intent-writing
  loop and rendered-review checks.
- [Name-list registry](name-lists.md): the lists and reasons checked by `tests/names.rs`.
- [Hand-made logic register](hand-made.md): audit findings, replacement plans, and the
  recorded reach analysis. Its historical counts are not current completion claims.
- [Parked cases](../crates/semilla/tests/parked/README.md): cases excluded from the runner
  until they have a supported tree intent and check.

## Design and experiments

[The design](design.md) opens with the current architecture and reading order. Its dated
sections preserve decisions, earlier interfaces, results, and proposals. Later sections
supersede earlier rules. Use the command and intent guides above for current instructions.

| Experiment | Status of the document |
|---|---|
| [S1: normalization](../spikes/s1/README.md) | The harness runs against the current comparator; the result table records an earlier run, including the removed N4 pass. |
| [S2: Charon](../spikes/s2/README.md) | The pinned experiment and its results; Charon is not a product dependency. |
| [S3: compile cost](../spikes/s3/README.md) | Historical benchmark. Its script uses removed CLI commands. |
| [rust-analyzer front end](../spikes/ra-front/README.md) | A separate crate and pinned experiment, not the product's semantic front end. |
| [Graph view](../spikes/graph-view/README.md) | A review page for a phone with control flow boxes; the product has its own graph pages. |

## Rust API documentation

Crate entry points describe the current library boundaries. Generate their API docs with
`cargo doc --workspace --no-deps --locked`. The driver uses the pinned nightly and compiler
components from `rust-toolchain.toml`.

The UI's [vendor manifest](../crates/semilla-ui/assets/vendor/VERSIONS.txt) records the
bundled JavaScript versions and licenses. Upstream license texts remain with those assets.
