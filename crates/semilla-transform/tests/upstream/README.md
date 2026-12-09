# Upstream pull requests

This corpus contains 522 merged pull requests from 62 open-source repositories. Each row links to the original PR, pins the two Git commits, and names the intent that explains the complete diff. Of these PRs, 487 change at least one Rust file. The other 35 exercise changes to packaging, build settings, fixtures, and documentation. The [Semilla dogfood set](../dogfood/README.md) contains a further 93 PRs.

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
