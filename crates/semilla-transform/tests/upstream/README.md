# Upstream pull requests

This corpus contains 3,507 merged pull requests from 486 open-source repositories. Each row links to the original PR, pins the two Git commits, and names the intent that explains the complete diff. [list.tsv](list.tsv) has 1,022 PRs of Rust projects and their tools. Of these, 810 change at least one Rust file. The other 212 include Python implementations and tests, packaging, build settings, fixtures, and documentation. The other 2,121 PRs change code in one of [seven other languages](#pull-requests-in-seven-other-languages), with one table for each language. Semilla's own pull requests are registered in the [dogfood set](../dogfood/README.md).

## Run the corpus

From a checkout, use the following commands. The first validates the catalog and its intent paths without downloading anything. The replay command fetches missing commits into ignored bare repositories, unpacks each pair, and runs the same strict checker used for the dogfood set. It requires Git and tar. Semilla reads the source trees directly.

```sh
python3 scripts/upstream-cases.py --check-list
cargo build --release --locked -p semilla-transform --bin spike-transform
python3 scripts/upstream-cases.py --check-list --bin target/release/spike-transform
python3 scripts/upstream-cases.py --jobs 4
```

For one language, pass its table, for example `--list list-go.tsv`. For one PR, pass its manifest ID. Use `--offline` to require both commits in the local cache. Add `--verify-source` to compare each pinned diff against GitHub's original PR patch using an authenticated GitHub CLI. A replay passes only when the result is EQUAL, there are zero open warnings, and all seven review properties pass. The report includes a digest of the rendered reviews.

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
target/release/spike-transform review --folded "$case_cache/tree-v2/$old" "$case_cache/tree-v2/$new" "$case_dir/$intent"
```

## Admit a case

1. Read the upstream description and original diff. Identify the behavior, supporting edits, tests, and any changes omitted by the description.
2. Select two commits whose diff matches the full upstream PR. A rebase merge can leave the last commit with a first-parent diff that covers only part of the PR. Check the stable patch ID and the exact added and removed lines before admitting a pair.
3. Write the numbered intent under `OWNER--PROJECT/` and register it in the table of its language, or in [list.tsv](list.tsv) for a Rust project. Include a separate step for independently meaningful behavior. Prefer a named move, wrap, or shared rewrite when it preserves a relationship visible in the two trees.
4. Give each statement an explanatory step. Specify both sides of a literal edit, anchor insertions and repeated text in the old file, and name TOML keys when appropriate. Use a single shared substitution when all selected paths need it. Keep independent changes in separate steps and record renames separately. CI parses the intents and rejects whole-file content copies.
5. Replay with `--only ID --verify-source`, read the rendered review against both revisions, and revise it. Record the author's rationale only when the diff supports it.

All rows use the open split for tuning. Selection favors bounded changes that could be verified against both revisions. Scores on this corpus measure coverage of those cases. A separate sample would be needed to estimate performance on unseen PRs. A pass establishes replay and mapping coverage. Judging whether an explanation preserves the right relationships still takes editorial review.

## Pull requests in seven other languages

Each language has about 360 PRs. They go from a change of one line to diffs of 1,000 lines. In the table, a size is the number of added and deleted lines.

| Language | PRs | Projects | Under 10 | 10–49 | 50–99 | 100–249 | 250–499 | 500–1,000 | Median | Largest |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| [TypeScript](list-typescript.tsv) | 362 | 57 | 30 | 80 | 63 | 67 | 63 | 59 | 111 | 989 |
| [JavaScript](list-javascript.tsv) | 358 | 58 | 29 | 92 | 56 | 61 | 68 | 52 | 103.5 | 997 |
| [Python](list-python.tsv) | 355 | 54 | 26 | 79 | 62 | 61 | 71 | 56 | 113 | 965 |
| [Go](list-go.tsv) | 357 | 54 | 31 | 79 | 67 | 57 | 67 | 56 | 103 | 996 |
| [Java](list-java.tsv) | 357 | 50 | 27 | 87 | 59 | 72 | 60 | 52 | 105 | 995 |
| [C](list-c.tsv) | 348 | 47 | 31 | 85 | 60 | 74 | 55 | 43 | 95 | 1,000 |
| [C++](list-cpp.tsv) | 348 | 57 | 34 | 83 | 62 | 67 | 59 | 43 | 91.5 | 999 |

Of these PRs, 2,009 change more than one file. The largest contributor of a language supplies 13 PRs. [language-sizes.tsv](language-sizes.tsv) records the sizes of each PR.

**Selection.** The PRs come from projects with a permissive license. At least 60 % of the changed lines are code of the language, and at most 20 files change. PRs of bots, version bumps, reverts, and changes to generated or vendored code are left out. Within these rules the choice was random, with a fixed share for each size and at most 13 PRs for each project.

**Writing.** Claude models wrote the intents. A writer read the PR, its diff, and both trees, and revised the intent until the strict replay and all seven review properties passed. A second reader then compared the sentences of each intent with both revisions. It corrected 772 of 2,121 intents: a claim that the code does not support, or an effect that the intent did not name. After that, a stricter reader checked 1,313 claims in a random sample of 40 intents. It found 14 that were wrong or incomplete, in 11 of the intents, and corrected them. So expect that about 1 % of the claims in the other intents are not exact. No person has read every intent.

**Large PRs.** A second batch added 364 PRs with 250 to 1,000 changed lines, so that about a third of each table is a large PR. A reviewer of such a PR needs the main effect first, so the first steps of these intents give it, and each part of a long step has a substep with its own text. The second reader first wrote down the facts that a reviewer must learn from the PR. Then it checked each claim against both revisions, and it checked that the intent gives these facts. It corrected 309 of the 364 intents. After that, a reader with a stronger model checked 2,996 claims in a random sample of 56 of these intents. It found 33 claims that were wrong, not supported, not clear, or incomplete, in 20 of the intents, and corrected them. 15 of the 33 were wrong or not supported. So expect that about 1 % of the claims in the other large intents are not exact.

**What the numbers do not show.** The writers tried 2,554 PRs. 56 of them have no intent that passes, and 13 have an intent that quotes the email address of a person. These PRs are not in the tables. Many defects of the tool that the writers found were fixed before the last replay, so the tables do not show how the tool does on unseen PRs.

These cases show effects that the PR text does not name.

- **TypeScript.** The text of a change to TypeScript promises no functional change. But the Slovak distances in weeks used the word for months, and now they use the word for weeks. [Intent](date-fns--date-fns/2859.intent) · [PR](https://github.com/date-fns/date-fns/pull/2859)
- **JavaScript.** A support test in jQuery can run again when the page was not visible. Each new run adds a second `<col>` to the same table. [Intent](jquery--jquery/5634.intent) · [PR](https://github.com/jquery/jquery/pull/5634)
- **Python.** A new Bandit check reads syntax nodes that exist only in Python 2. On Python 3, it raises an error for many calls, and Bandit logs the error and reports no issue. [Intent](PyCQA--bandit/295.intent) · [PR](https://github.com/PyCQA/bandit/pull/295)
- **Go.** `Open` in Badger creates a missing directory. So `badger backup` with a mistyped `--dir` can write an empty backup and not fail. [Intent](dgraph-io--badger/313.intent) · [PR](https://github.com/dgraph-io/badger/pull/313)
- **Java.** A Vert.x class loader gives a `jar:` URI to `SimpleJavaFileObject`, which rejects a URI with no path. So a class in a JAR makes the compilation fail. [Intent](eclipse-vertx--vert.x/275.intent) · [PR](https://github.com/eclipse-vertx/vert.x/pull/275)
- **C.** Brotli adds a second version of its dictionary search. Only one of the hash functions uses it, and only when the build sets `BROTLI_MAX_SIMD_QUALITY`. [Intent](google--brotli/1548.intent) · [PR](https://github.com/google/brotli/pull/1548)
- **C++.** The comment of a new SQLiteCpp function gives `[0, getColumnCount())` as the valid number of columns. The code accepts 1 to `getColumnCount()`. [Intent](SRombauts--SQLiteCpp/114.intent) · [PR](https://github.com/SRombauts/SQLiteCpp/pull/114)

## Cases to read when changing the language

- **Preserving branches.** Console adds Windows Tab handling around existing Backspace and Escape branches. A single wrap preserves those branches. A longer sequence of substitutions also passed strict replay and assigned a misleading history to the retained code. This pair provides a test for ranking explanations by how much unchanged structure they preserve. [Intent](console-rs--console/182.intent) · [PR](https://github.com/console-rs/console/pull/182)
- **Separating independent effects.** Embedded HAL adds always-ready slice implementations. It also switches from `last()` to `next_back()` on a lazy iterator that writes a byte as a side effect. In a nonempty string, only the last byte is now attempted. Two steps let a reviewer see that consequence alongside the advertised feature. [Intent](rust-embedded--embedded-hal/659.intent) · [PR](https://github.com/rust-embedded/embedded-hal/pull/659)
- **Naming manifest changes.** Wasm-pack enables the SOCKS feature on ureq and opts into environment proxies at its HTTP call sites. The TOML selector identifies the dependency's feature array even inside an inline table. Quote's minimum Rust version uses the same operation on a scalar. [Wasm-pack intent](wasm-bindgen--wasm-pack/1438.intent) · [Quote intent](dtolnay--quote/310.intent)
- **Following a renamed declaration.** In libm, a plain rename changes both the exponent constant and its uses. The documentation statement names the old constant. The checker uses the rename that actually touched that declaration to find the new docs, including when the documentation statement appears first. [Intent](rust-lang--libm/487.intent) · [PR](https://github.com/rust-lang/libm/pull/487)
- **Review flags for moves.** Moving a conditional compilation attribute from a function to its callers changes the function's availability. The review flags the change in which code the attribute controls. Moving an entire gated item with its attribute preserves that relationship. [Intent](dtolnay--proc-macro2/233.intent) · [PR](https://github.com/dtolnay/proc-macro2/pull/233)

## Review of the 500-case expansion

The 500 added PRs come from 111 repositories. The largest contributor supplies 35 PRs (7%). Of the 500, 355 modify multiple files and 323 touch Rust source, including documentation in Rust files. The batch includes library APIs, CLI behavior, tests, CI, packaging, and documentation. It also retains small cases that exercise specific checker rules.

| Changed lines | PRs |
| ---: | ---: |
| Under 50 | 100 |
| 50–99 | 133 |
| 100–249 | 137 |
| 250–499 | 88 |
| 500–749 | 31 |
| 750–1,000 | 11 |
| Over 1,000 | 0 |

The median is 113 changed lines and the largest diff is 967. In total, 400 PRs (80%) fall between 50 and 1,000 lines inclusive. Of these, 339 touch multiple files. Excluding common dependency lockfiles still leaves 392 in range. The [per-PR size report](expansion-sizes.tsv) records additions, deletions and file counts. It sums additions and deletions from `git diff -M --numstat` between the registered commits. An edited line counts as one deletion and one addition. Rename detection is enabled, and binary entries contribute no lines. The lockfile column counts files named Cargo.lock, package-lock.json, pnpm-lock.yaml, yarn.lock, poetry.lock, uv.lock, or Pipfile.lock.

Each original intent was reviewed against both revisions. Each pinned diff matched its GitHub PR patch. The full corpus now uses exact text edits and named keys for existing data files. The checker verifies byte coverage and line placement. Reviewers check that each sentence explains the observed behavior, including failure paths.

- [Rust by Example](rust-lang--rust-by-example/1934.intent) shares the English introduction across three catalogs and changes translated examples only in Japanese and Chinese.
- [CXX](dtolnay--cxx/1663.intent) updates all three generator manifests with one rule and handles the third-party manifest separately.
- [Hashbrown](rust-lang--hashbrown/643.intent) names the package version and nightly feature while anchoring a separate comment in the same manifest.
- [ndarray](rust-ndarray--ndarray/1368.intent) records the workflow rename, the event conditions and the final check. Changing the event without changing the intent fails replay.

Examples from the editorial review follow.

- An embedded I/O change adds a cursor over memory and separately raises the workspace's minimum Rust version. The two steps let a reviewer assess the API and toolchain effects individually. [Embedded HAL intent](rust-embedded--embedded-hal/717.intent)
- A moving-average example adds a test for a three-sample window, but the constructor rejects every positive window. The intent records the panic in both the example and its test. [Moving-average intent](rust-rosetta--rust-rosetta/584.intent)
- Pluggy improves the display of hook arguments and formatting errors. Git marks its unchanged archival metadata for commit-hash substitution. This case checks that the review reads the literal tracked bytes. [Pluggy intent](pytest-dev--pluggy/729.intent)
- The power-of-two implementation returns true for zero, and its test expects that result. The intent records the upstream behavior. A description based on the algorithm's name would miss it. [Power-of-two intent](TheAlgorithms--Rust/970.intent)
- The pangram and lipogram APIs answer different questions. Their implementations and exports each have a step, so a reviewer can follow either API independently. [Pangram and lipogram intent](TheAlgorithms--Rust/660.intent)
- Three upstream examples exposed checker defects. Adding a documented status-code entry needs the right neighbor inside a macro. An I²C contract changes in a second documentation block after an inner attribute. Updating pest's README changes one Git entry even though several paths link to it. [HTTP status intent](hyperium--http/725.intent) · [I²C contract intent](rust-embedded--embedded-hal/557.intent) · [Linked README intent](pest-parser--pest/1100.intent)
