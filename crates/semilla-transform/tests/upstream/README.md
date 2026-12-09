# Upstream pull requests

This corpus contains 1,022 merged pull requests from 77 open-source repositories. Each row links to the original PR, pins the two Git commits, and names the intent that explains the complete diff. Of these PRs, 871 change at least one Rust file. The other 151 cover packaging, build settings, fixtures, and documentation. Semilla's own pull requests are registered in the [dogfood set](../dogfood/README.md).

## Run the corpus

From a checkout, use the following commands. The first validates the catalog and its intent paths without downloading anything. The replay command fetches missing commits into ignored bare repositories, unpacks each pair, and runs the same strict checker used for the dogfood set. It requires Git and tar. Semilla reads the source trees directly.

```sh
python3 scripts/upstream-cases.py --check-list
cargo build --release --locked -p semilla-transform --bin spike-transform
python3 scripts/upstream-cases.py --jobs 4
```

For one PR, pass its manifest ID. Use `--offline` to require both commits in the local cache. Add `--verify-source` to compare each pinned diff against GitHub's original PR patch using an authenticated GitHub CLI. A replay passes only when the result is EQUAL, there are zero open warnings, and all six review properties pass. The report includes a digest of the rendered reviews.

```sh
python3 scripts/upstream-cases.py --only console-rs--console-182 --verify-source
python3 scripts/upstream-cases.py --offline --only console-rs--console-182
```

This Bash example reads a folded review using both commit IDs and the intent path from one manifest row.

```sh
case_dir=crates/semilla-transform/tests/upstream
case_id=console-rs--console-182
case_cache=$(mktemp -d)
read -r old new intent < <(awk -v id="$case_id" '$1 == id {print $3, $4, $5}' "$case_dir/list.tsv")
target/release/spike-transform set "$case_dir/list.tsv" --only "$case_id" --cache "$case_cache" --deny-warnings
target/release/spike-transform review --folded "$case_cache/$old" "$case_cache/$new" "$case_dir/$intent"
```

## Admit a case

1. Read the upstream description and original diff. Identify the behavior, supporting edits, tests, and any changes omitted by the description.
2. Select two commits whose diff matches the full upstream PR. A rebase merge can leave the last commit with a first-parent diff that covers only part of the PR. Check the stable patch ID and the exact added and removed lines before admitting a pair.
3. Write the numbered intent under `OWNER--PROJECT/` and register it in [list.tsv](list.tsv). Include a separate step for independently meaningful behavior. Prefer a named move, wrap, or shared rewrite when it preserves a relationship visible in the two trees.
4. Replay with `--only ID --verify-source`, read the rendered review against both revisions, and revise it. Record the author's rationale only when the diff supports it.

All rows use the open split for tuning. Selection favors bounded changes that could be verified against both revisions. Scores on this corpus measure coverage of those cases. A separate sample would be needed to estimate performance on unseen PRs. A pass establishes replay and mapping coverage. Judging whether an explanation preserves the right relationships still takes editorial review.

## Cases to read when changing the language

- **Preserving branches.** Console adds Windows Tab handling around existing Backspace and Escape branches. A single wrap preserves those branches. A longer sequence of substitutions also passed strict replay and assigned a misleading history to the retained code. This pair provides a test for ranking explanations by how much unchanged structure they preserve. [Intent](console-rs--console/182.intent) · [PR](https://github.com/console-rs/console/pull/182)
- **Separating independent effects.** Embedded HAL adds always-ready slice implementations. It also switches from `last()` to `next_back()` on a lazy iterator that writes a byte as a side effect. In a nonempty string, only the last byte is now attempted. Two steps let a reviewer see that consequence alongside the advertised feature. [Intent](rust-embedded--embedded-hal/659.intent) · [PR](https://github.com/rust-embedded/embedded-hal/pull/659)
- **Naming manifest changes.** Wasm-pack enables the SOCKS feature on ureq and opts into environment proxies at its HTTP call sites. The TOML selector identifies the dependency's feature array even inside an inline table. Quote's minimum Rust version uses the same operation on a scalar. [Wasm-pack intent](wasm-bindgen--wasm-pack/1438.intent) · [Quote intent](dtolnay--quote/310.intent)
- **Following a renamed declaration.** In libm, a plain rename changes both the exponent constant and its uses. The documentation statement names the old constant. The checker uses the rename that actually touched that declaration to find the new docs, including when the documentation statement appears first. [Intent](rust-lang--libm/487.intent) · [PR](https://github.com/rust-lang/libm/pull/487)
- **Review flags for moves.** Moving a conditional compilation attribute from a function to its callers changes the function's availability. The review flags the change in which code the attribute controls. Moving an entire gated item with its attribute preserves that relationship. [Intent](dtolnay--proc-macro2/233.intent) · [PR](https://github.com/dtolnay/proc-macro2/pull/233)

## Review of the 500-case expansion

The expansion adds 500 open-split PRs from 73 repositories. Of the 500, 384 touch Rust files and 116 change other files. The Rust count includes documentation in Rust source. Each pinned diff was compared with the original GitHub patch, including its added and removed lines. All 500 intents replayed to the target tree. All six review properties passed for every PR. Across 893 statements, the checker reported zero false, coarse, or refused statements and zero similarity warnings. Reading the rendered changes against the two revisions also checks what each step claims about behavior.

- The power-of-two implementation returns true for zero, and its test expects that result. The intent records the upstream behavior. A description based on the algorithm's name would miss it. [Power-of-two intent](TheAlgorithms--Rust/970.intent)
- The pangram and lipogram APIs answer different questions. Their implementations and exports each have a step, so a reviewer can follow either API independently. [Pangram and lipogram intent](TheAlgorithms--Rust/660.intent)
- Three upstream examples exposed checker defects. Adding a documented status-code entry needs the right neighbor inside a macro. An I²C contract changes in a second documentation block after an inner attribute. Updating pest's README changes one Git entry even though several paths link to it. [HTTP status intent](hyperium--http/725.intent) · [I²C contract intent](rust-embedded--embedded-hal/557.intent) · [Linked README intent](pest-parser--pest/1100.intent)
