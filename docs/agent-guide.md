# Semilla: the agent guide

Semilla gives the reviewer a semantic diff of your work: a fact for each change, with as much information as possible, so that a human reviews the code fast. Each changed line of the diff is in a fact. You edit the code with your own tools. Semilla derives the facts from the syntax tree of the code before and after a change. Each fact gets a category. Semilla gives no verdict for a change: the reviewer reads the facts. Your intent, your facts, and your reasons are more information for the reviewer. Each step has a build check: Semilla runs `cargo check` on the code after the step (see "The build check"). The compiled check is an option (see "The compiled check").

## The two workflows

Choose one workflow for a commit. The two give the same facts for the same change.

1. **Steps while you work** ("The loop" below): after each small change, run `semilla step "<intent>"`. At the end, commit and run `semilla tag`. Small steps with one intent are the easiest to review. Use this workflow when you can.
2. **A tag after the commit** ("A tag after the commit" below): commit as usual, then run `semilla tag <rev>` (one commit) or `semilla tag A..B` (each commit of the first-parent chain). Each commit gets one step. Use this workflow when you did not work in steps, or for commits that are already there.

## The loop

```sh
# 1. edit the code for one intent
semilla step "<intent>"              # check and store the step
#    optional: state your facts with --same, or with the forms of an intent file (see "The facts that you state")
# 2. repeat for each intent
# 3. at the end
git add -A && git commit -m "<message>"   # `-A` adds each new file of the steps
semilla tag                          # the final check, the result line, the git note
```

- "Before" is the end of the last step (or `HEAD` for the first step). "After" is the working tree. In this workflow, do not commit between steps. If `HEAD` moves, `step` prints a note with the fix: `git reset --soft <base>`, then one commit. The first step prints the base of the change set, for example "base `436a109`: no Semilla check (no checked commit before it)". The line is for the reviewer: do nothing for it.
- `semilla step` compares the two syntax trees and prints the final result of the step: each fact, the claims, the notes, and the pair warnings. This part takes less than one second. Then the build check runs. A tree that does not build is rejected with the errors of the compiler. The step numbers start at 0.
- The parts of a step run at the same time (design 96): the build of the new tree starts first, and Semilla loads the syntax trees, prepares the check of the conditions, and handles the record file of each compiled unit while cargo builds. The output comes before the write of the result of the change set; the command ends when that write ends. The output is the same as with parts that run one after another.
- A step writes the tree of your working files one time, at its start (design 99): an edit while the step runs goes into the next step. The time from the end of the build to the output is the core check, the gate of the claim templates (with the second build of the old tree when the step has a template), and the end of the check. The write of the result of the change set after the output is short now: it reads the shared data of the step and makes no copy.
- A body that only moves (a new line above it, in its file) keeps its stored record (design 99): Semilla takes the record from the store and moves its places to the new lines. Text before a body on its first line, or a change of the body or of a callee, gives a new record. So a step after a step builds the records of the changed bodies, not of each body below an edit.
- With an intent file (`--intent FILE`), Semilla compiles the intent file as soon as the two trees are built, while the core check of the step runs (design 99). A step with no intent file and no claim template compiles no intent crate.
- A step is stored only when its result is accepted. A rejected step stores nothing and has the exit code 1. The last line of a rejection is the exact command to run again.
- `semilla undo` removes the last stored step. The working tree keeps the changes. The output gives the exact `git restore` command for the files. Do not use `git checkout .`: it goes back to `HEAD`, not to the last step.
- `semilla tag` prints the result line: `result: accepted · 3 steps · 4 facts · 0 claims`. The line has no score, and a count of zero does not show. After `tag`, the change set is closed. The next `semilla step` starts a new change set at `HEAD`.
- `semilla status` prints one line for each step, each problem that `semilla tag` rejects, and the result line. `--verbose` adds the facts. `semilla status COMMIT` shows a tagged commit. `semilla verify` checks the session and takes no commit.
- `semilla review [COMMIT] --md FILE` writes the report for the reviewer (`--full` adds the change tree, the public API changes, all flow views, and all sources). Write the file outside the repository. The review of a change set with no compiled step starts no build. The review shows the stored result of the build check of each step. It does not run the build check again.
- The options of `semilla step`: `--group "TITLE"` (steps with the same title make one group; Semilla derives the kind of a group from its facts: `rename`, `move`, or `change`), `--same 'KIND FROM TO'` (the facts that you state, see below), `--change 'FILE=TEXT'` (a text on a file that is not Rust code; on Rust code a text is not a statement: the result `removed`), `--claim 'OP ANCHOR key=value …'` (an optional property claim), `--reason 'ANCHOR=TEXT'` (the reason for a fact in the spotlight that is not on Rust code; on Rust code a reason is removed (R130-18): the step keeps no text, the form of the edit confirms the spotlight, and a spotlight of Rust code with no changed line needs no answer), `--tree` (also print the change tree), `--fast` (run the compare of the compiled code in the background). An anchor is an item path (`ledger_core::fees::charge`, `ledger_core::Account.balance`) or a position `FILE:LINE[:COLUMN]`.
- The MCP server (`semilla mcp`) has the same `step`, `fact`, `undo`, and `tag` tools (see also "A tag after the commit"). Each fact in its JSON has the fields `category` and `status` (`derived` or `stated`). The `step` tool has the arguments `same`, `change` (two lists of texts), `compiled`, and `no_check`. The `fact` tool has the arguments `same`, `change`, and `step`. The `step` tool and the `fact` tool also have the argument `tags` (a list of texts, see "The tags of a step"). A step of a replay plan has the same two keys `same` and `change`, and the key `tag`. The `replay_apply` tool has the argument `no_check`.
- The replay (work first, steps later): run `semilla replay begin` (the work becomes the target; the working tree is `HEAD` again), `semilla replay plan` (it writes `.semilla/plan.json`), `semilla replay apply --full` (it runs all steps from the base, with the build check of each step), and `semilla replay end`. A plan step needs an intent, its takes (`FILE`, `FILE:START-END`, `FILE:LINE`, or an item path) or edits, and optional `claims` and `reasons`. `semilla step` does not work inside a replay.

## A tag after the commit

`semilla tag <rev>` tags a commit that has no change set (you did not use `semilla step` for it). Semilla makes one step: the tree before is the tree of the first parent, and the tree after is the tree of the commit. The step has the facts, the spotlights, the build check, and the compiled result that `semilla step` gives for the same two trees.

```sh
git commit -am "skip small items"
semilla tag                          # HEAD; or `semilla tag <rev>`
semilla tag main..HEAD               # each commit after `main` on the first-parent chain, in order
```

```text
result: tagged after the commit · 1 step · 3 facts (1 with a spotlight) · 1 open spotlight
tagged 059bf49… after the commit: one step from the first parent 01cdb83 to the commit "skip small items" · 3 facts (1 with a spotlight) · 1 open spotlight
build check: passes (0.9 s)
  …
  ◆ f3 derived: added `shop::host` (the public API changes: a different crate can now use the item) [added]
      ! spotlight: a new item with an attribute that can change the behavior: `cfg` on `shop::host`; open: no reason given
  …
to give the reason for each open spotlight, run:
  semilla fact --commit 059bf49 --reason 'shop::host=<why>'
```

- The command changes no file of the working tree, not the index, not `HEAD`, not the branch, and not your session. It writes only the git note. A dirty working tree is valid.
- A root commit compares with the empty tree. A merge commit compares with its first parent, and the output says "a merge commit: compared with the first parent".
- **An open item does not stop the tag.** The commit is already there, so the note is always stored. The open items: a spotlight with no reason, a build check that fails (the note keeps the errors of the compiler), a build check that cannot run, a configuration that does not build, and an error of the check. The result line names each one, and the exit code is 1. With no open item, the exit code is 0.
- **Add the reasons later.** Run the commands of the last lines: `semilla fact --commit <rev> --reason 'KEY=TEXT'`. The same command takes `--same`, `--change`, and `--tag`, with the checks of `semilla fact`. A false fact, a tag with no edit, or a reason that belongs to no fact stores nothing; the output then gives the keys of the open spotlights. No build check runs again.
- A configuration that does not build does not stop the others. The output names it with its side and its first error ("it does not build after the step: error[E0425]: …"), and each other configuration gives its compare results.
- **A tool error does not stop a range** (design 68.10). In `semilla tag A..B`, a commit whose tag stops with an error of a tool (a manifest that cargo cannot read) gets a note with the error and no step: "commit 7cd284a: a tool error stops the tag of this commit; the range continues (the note has the error; `semilla tag 7cd284a --again` makes it again): …". The next commits get their tags. The error is an open item: the exit code is 1, also in a later run that keeps the note ("has a note with a tool error").
- A commit that has a note keeps it: "commit 059bf49 has a note of a tag after the commit; the note stays". `--again` makes the note again; your facts, tags, and reasons stay, and a fact that does not hold shows with `✗`.
- A commit with the steps of your session (you used `semilla step`) gets the `tag` of the loop: nothing changes there.
- `semilla status <rev>`, `semilla review <rev>`, and `semilla load <rev>` show the line "tagged after the commit (no steps of the agent)". The result is `not complete` while an item is open.
- The MCP tool `tag` has the arguments `commit` (a revision or a range) and `again`. The tool `fact` has the arguments `commit` and `reasons` (an object from the key to the text).

## The build check

Semilla has one mode (design 83): each step builds the two trees and has their MIR. This build is also the build check of the step. A step that does not build is not stored. No option turns the check off. The check makes no fact and no compare result.

- When the compiled build builds each target of the tree after the step, the result is "build check: passes (the build of the compiled check)". No second build runs.
- When the compiled build of the tree after the step fails, the step is rejected with the errors of the compiler ("the code after the step does not compile in the configuration `dev` …").
- When a target does not build before the step, or with `--fast`, the check runs `cargo check --workspace --all-targets --offline` on the code after the step (with `--fast`, it starts at the start of the step, while Semilla checks the step), with the tool chain that cargo uses for you in the repository: the file `rust-toolchain.toml` or `rust-toolchain` of the tree, else the default of the machine (`RUSTUP_TOOLCHAIN`, the rustup default, or the `cargo` of `PATH`). It uses a build folder in the Semilla cache, not your `target` folder. It never downloads a tool chain.

| Result | The output | What it means |
|---|---|---|
| `passes` | `build check: passes (the build of the compiled check)` or `build check: passes (1.2 s)` | Each target builds. The step is stored. |
| `no new failure found` | `build check: no new failure found (0.9 s)`, then one line `! build check: the target … does not build …` for each limit | A target does not build after the step, but it did not build before the step, or cargo did not check it before the step. The step is stored. Semilla did not check a new error in these targets. `semilla status` and the review show the lines. |
| `fails` | `rejected: step 2 "…" is not stored`, then `✗ build check: fails (0.4 s): after the step, the target `shop-core` (lib) does not build`, then the first errors of the compiler with file and line | A target that builds before the step does not build after it. Nothing is stored. |

- After a `fails` result, the facts of the syntax phase show below the errors. The last line is the way out: "the code after the step does not build: correct the code, then run: semilla step '…'".
- **Correct the code.** A usual cause is a rename or a signature change that misses one use. A step of work in progress that does not build cannot be stored: complete it first.
- **A check that cannot run** is not a result of your code: "not stored: step 2 "…": the build check cannot run on this machine", then "! build check: cannot run: …" with the cause (no tool chain, a dependency that is not in the cargo cache, no space on the disk). Correct the environment (for a dependency: `cargo fetch`).
- **A tool chain that is not on the machine:** "cannot run: the toolchain `1.80.0` (the file `rust-toolchain.toml` of the tree) is not on this machine: … Run `rustup toolchain install 1.80.0`". Semilla does not download it.
- **A target that does not build before the step** does not reject the step. The result is not `passes`: "build check: no new failure found (0.9 s)", then "! build check: the target `shop-core` (test "old") does not build before the step and after it, so Semilla did not check a new error of the step in this target, or in a target that needs it". A target that builds before the step and that the step breaks rejects the step. A new target that does not build rejects the step too.
- **A target that cargo did not check before the step.** Cargo does not check a target behind a failed target. If your step corrects a library, an old error of a test of this library can show for the first time: "! build check: the target `shop` (test "api") does not build after the step, and cargo did not check it before the step (the targets `shop` (lib test), `shop` (lib) did not build then), so Semilla cannot tell if the step makes this error". The step is stored. Read the error with `cargo check --all-targets`: if your step made it, correct it in the next step.
- `semilla tag` prints each line with the mark `!` of the build check (a step with `no new failure found`, and a stored step of an earlier version with `not run`). It does not refuse the change set.
- The build folder of the check can become large. `semilla cache --clean` removes it and tells the size. The next check then builds each dependency again.
- **Changed code that the target of the check does not build** (design 68.12): "! build check: not built: the check did not build the changed code under `#[cfg(not(target_feature = "sse2"))]` at src/lib.rs:11 (changed lines: src/lib.rs:13): the target of the check (`x86_64-unknown-linux-gnu`) makes the condition false". The build check builds for one target. Check such code yourself (a build for that target), or say in your intent that it is not checked. The line rejects nothing.
- The stored result is the result on your machine at the time of the step. A reviewer command does not run the check again.
- **A removed option of the mode is an error** (design 83): the command prints one error line that names the option and the change, and it does nothing else. Remove the option.

## What Semilla derives

Semilla derives each fact, also when you state none. There is one fact for each difference of the syntax tree, and the text of the fact shows the difference. A fact line has the text of the change, then the category. The category says what kind of change the text shows. It does not say if the change has an effect. The category comes from the text of the edit: the same edit always gets the same category.

```text
  ◆ f1 derived: changed expression `self.cmp(rhs)` → `Ord::cmp(self, rhs)` at `semver::impls::<Prerelease as PartialOrd>::partial_cmp/tail/args[0]` [semantics]
  ◆ f1 derived: changed literal `2` → `1` at `semver::identifier::<Identifier as Clone>::clone/S0/else/S3/init` [semantics]
      ! unsafe code: the changed body has an `unsafe` block
  ◆ f1 derived: renamed `semver::eval::matches_caret` → `semver::eval::matches_caret_op` [rename]
  ◆ f1 derived: visibility of `semver::eval::matches_caret`: `private` → `pub(crate)` [visibility]
```

| Category | The change |
|---|---|
| `rename` | a new name of an item, a member, a local, or a parameter, with the forced edits at each use |
| `move` | an item or a file in a different module; an extracted or an inlined variable |
| `visibility` | the visibility of an item or a member |
| `declaration` | a signature, generics, bounds, a type, the set or the order of members, a `derive` list, a qualifier |
| `added`, `removed` | a new or a removed item, member, `impl`, or test |
| `semantics` | a change of the code in a body: a literal, the value of a constant, a statement, an operand, a call, a condition, a branch, a loop, an exit, a `let … else`. The text gives the form ("changed literal", "added early exit") |
| `attribute`, `docs` | an attribute; a doc comment (a doc test change says "doc test" in its text) |
| `import`, `macro` | a `use`, `mod`, or `extern crate` line; a macro definition or a macro call |
| `manifest`, `file`, `build code` | a key of a manifest or of a cargo or rustup configuration; a file that is not Rust code; a change of build code |
| `text` | changed source text with no other fact |

- Equal facts fold into one line: "3 site(s): changed literal `1` → `2`". Facts fold only if their full texts are equal. The same type change in many places is one fact: "type `u32` → `u64` in 5 places: …". A fact that needs a reason does not fold. The fact IDs start at `f1` in each step. Facts with the same text, category, and lines below are one line in the text output: "[import] × 3 (also f3, f5)", then "places: src/one.rs, src/two.rs, src/four.rs".
- Two lines under a fact ask for no reason. "! public API: …": a different crate can use the changed item. "! unsafe code: the changed body has an `unsafe` block": the edit is in a body with `unsafe` code.
- A `mod NAME;` line in the input of a macro call (`cfg_if!`, a macro of the project) names a module file. Its items get their usual facts. The step gets one line for each such module with a fact, and the line asks for no reason: "! spotlight: module of a macro input: `depot::unix` (`src/unix.rs`) has its line `mod unix;` in the input of the macro call `depot::pick!#0` (`src/lib.rs:6`); Semilla does not expand the macro, so it does not know if the build has this module".
- Twins are items of one module with one path (two calls of one macro, `cfg` variants, two `impl` blocks of one type). Each twin has a number in source order in its own tree: `depot::a::table!#0`. Twins pair by one matcher (design 72): the identity first (the `cfg` condition, the header of an `impl` block, the block of a method), then equal tokens, then the most similar text, then the source order for a tie. So a new call gives one fact: "added macro call `table!(Z = 9,)` [added]", with the reason key of its number in the new tree, and two `impl` blocks in a new order give no false fact. A pair with two different numbers has one key, and a note gives the two paths and the key of the pair: "note: twins: `depot::a::table!#1` of the old tree and `depot::a::table!#2` of the new tree are one pair (a pair by similarity (0.86)); the facts name the pair `depot::a::table!#2`". A weak key ("a pair by similarity (…)", "a pair by the source order") tells you that no identity and no equal text made the pair: check that the two texts are one thing. A twin with no pair keeps its own number; if the other tree has a twin of that number, the facts name it by a free number, with a note: "twins: `shop::path_sep#1` of the old tree has no pair (…); the facts name it `shop::path_sep#2`". The name of a macro call with a path has no space: `depot::crate::table!#0`.
- More fact texts: "public API: a different crate can no longer use `shop_core::over` [move]"; "doc test of `shop_core::cart::Cart::sum_below` changed [docs]"; "added macro call `same!(Cart)` (makes: `impl PartialEq for Cart`) [added]"; a field fact lists its forced sites with the exact edit: "1 site(s): add `..` to the pattern (in demo::a)". A local macro with the name of a standard macro: "added macro `matches` (it replaces the standard macro `matches!`; each call in its scope: `demo::f`)". A new `cfg` twin of an item: "added `slab::Slab::capacity#1` (a twin of `slab::Slab::capacity` under `cfg(not(feature = \"std\"))`) with the body: `{ self.entries.capacity() + 0 }`"; the old item keeps its name. A new method of an existing trait impl that overrides a default method is a `semantics` fact of the impl (design 68.5): "`shop::<Dog as Speak>::name` now overrides the default body of `shop::Speak::name`: `fn name(&self) -> u32 { 1 }` → `fn name(&self) -> u32 { 2 }`"; state it with the form that its proposal prints if you changed the behavior on purpose. An impl whose trait path changes between `std::`, `core::`, and `alloc::` is the same impl (design 68.9): one fact of its header. Two `cfg` variants of one item pair by their condition (design 68.2), so a new order of the variants gives no fact. A row of a table of similar statements (`v.push((3, "three"))`) that is removed while a new row is added gives a deleted and an added statement, not a move (design 68.13). A statement that moves in its body is one fact, also into or out of a block or a closure: "moved statement `s += a * 2` from `shop_core::mix/S1` to `shop_core::mix/S1/then/S0` [semantics]". A moved statement is `semantics`: a move changes the order of execution. Each other change of the statement is its own fact. An extracted variable is one fact: "extracted variable `area` = `a * b + 1` (2 uses) at `demo::g/S0`" (also "inlined variable …").
- Renames and moves: do nothing. Semilla derives a rename or a move from the syntax tree, also when the step has other changes. The pair passes when the old item is equal to the new item after the map of the names. The rename or the move is one fact, and the forced edits go under it: "moved `shop_core::over` → `shop_app::over`, with 1 `use` line(s) [move]". A forced edit is a use that names the item on each side, a `use` line that the map explains, or the `mod` line. Each other change is its own fact at the new path, with the full old and new text: "changed operator `ver.minor > minor` → `ver.minor >= minor` at `semver::eval::matches_caret_op/S3/then/S0/then/S0/value` [semantics]"; "changed path `Fault::TooMany` → `Failure::Invalid` at …"; "added `use` line: `use std::fmt;` in `shop_app`". Limit: Semilla does not resolve the names again after the map. A rename that makes a name point to a different item by shadowing is not detected by the syntax tree; the compiler rejects most such cases.
- The map of a rename changes only a reference to the renamed item. A word in a string or in a comment, and a path to a different item with the same name, are not references: a change of such a place is its own fact ("changed literal `\"load\"` → `\"fetch\"` at `depot::net::name/tail` [semantics]"). A member after `.` and a name in a macro input are references by name: the syntax tree does not give their target. They go under the rename fact only if no other declaration of the workspace has the old name or the new name. Then the fact has the line "note: 2 site(s) by name (the syntax tree does not give the type of the receiver or the target of the path)". Do nothing for it. If the name is not free, each such use is its own fact: "changed method_call: `l.load()` → `l.fetch()` at `depot::net::c/tail`". A place that did not follow the rename also has a fact: "`load` still names the old item `load` (the place did not follow the rename to `fetch`; …)", or "`load` now names a different item: …". Read this fact: the step possibly does not compile, or the place now uses a different item.
- The own tokens of a node are the tokens that are in no child. If the own tokens and a child change in one step, the fact has the two changes. A node with no block has one fact with the full old text and the full new text: "changed break: `break 'p 1` → `break 'q 2` … [semantics]". A node with a block keeps the facts of its children and has one more fact with its own tokens: "changed async: `async move {▫}` → `async {▫}` … [semantics]". The mark `▫` is in place of a child (a condition, a block, an argument). It is not a cut: each edit in the child has its own fact. A comma that the grammar permits before a closing delimiter and an empty statement give no fact.
- An identifier in a pattern is a local only if it is a sure binding. A name of a constant, a static, a variant, or a struct with no named fields, and a name that starts with an upper-case letter, is a use of an item: "changed pattern `LOW` → `HIGH` at `yard::work::n2b/S0/arm[0].pat` [semantics]", not "renamed local". The words `ref` and `mut` and the sign `@` make a binding sure. A name from a `use` line in a block of a body resolves through that line, not through the module.
- If Semilla cannot derive a pair, the two items show as removed and added, and a note gives the cause: "… show(s) as removed and added: Semilla does not derive the rename (…)". This is also the result when two name maps pass with the same count of other facts. The note does not reject the step. A swap of two names gives no rename fact: each body edit is its own fact. A pair warning (`! pair: …`) shows a removed and an added item with a similar text. It does not reject the step. If they are two different items, run the printed `semilla pair refuse` command with a reason. Two entities of a different kind with one path are not a pair: "removed `quickcheck::arbitrary::Gen` (a trait)" and "added `quickcheck::arbitrary::Gen` (a struct)". An `impl` block follows the rename of its type: its changed header is one `declaration` fact, and each member edit is its own fact.

## The map of the diff

Each step gives one list of entries (design 90). Each changed node of the syntax diff is in exactly one entry. Semilla aligns the MIR of each changed body, and the alignment gives each node its kind:

| Kind | Meaning |
|---|---|
| `same code` | the text changes and the MIR does not (a renamed local, a new layout, another sugar form) |
| `rename`, `move` | a renamed or a moved item; the pair passes its check (equal MIR, each use follows) |
| `replace` | the node has a changed MIR element (a real edit) |
| `add`, `delete` | each MIR element of the node is new, or removed (a real edit) |
| `type change` | a signature, a field, or a variant changes; the entry lists the bodies whose MIR changes (a real edit) |
| `not mapped` | the alignment has no unique answer for the node; the request has a template |
| `…, syntax only` | the node has no MIR element (docs, a comment, an attribute, a visibility, an item with no body): the matcher gives its pair. A syntax-only node with no partner (an added macro call that makes items, an added `pub use` line, the head of an added container) is `add` or `delete`, and the check says who reaches it ("reached from `shop::total` (the name record)") (design 92) |

```text
  changed lines: 4; derived by Semilla: 4 (2 entries); stated: 0 (form: 0, sentence only: 0; 0 statements); remaining: 0 (0 hunks); changed nodes: 3 in 2 entries, 1 real edits, 0 not mapped
  real edits:
  item `shop::price`:
  ◆ f1 replace (Semilla; R90.2-2, 1 changed MIR element): changed literal `10` → `5` at `shop::price/tail/rhs/rhs` [semantics · code different]
      derived by Semilla: a self-contained edit that keeps the shape of the control flow (graph: same graph (the edit keeps the control flow))
  transformations:
  item `shop::total`:
  ◆ f2 same code (Semilla; R90.2-1, equal MIR; 2 nodes): `shop::total`: renamed local `sum` → `both`, 2 edit(s) [rename · code equal]
      derived by Semilla: same code
```

- The coverage line (design 102): `changed lines: T; derived by Semilla: D (…); stated: S (form: F, sentence only: Q; …); remaining: R (H hunks)`, then the counts of the map: `changed nodes: N in M entries, K real edits, J not mapped`. Each changed line is in exactly one group (see "The intent file and the remaining diff"). A syntax-only entry and an entry with no node of its own are not real edits. With the graph data of the compiled check, the line has a second part (design 98): `; control-flow changes: N in entries (I implicit), K in the section of R92.4-1`. Each graph change (an added, a removed, or a changed point, an added or a removed arrow) is in exactly one entry; the part `E explained by the check of a transformation` comes when a transformation explains some of them.
- The list has the sections `real edits`, `compiled code that changes with no edit`, `not mapped`, `transformations`, and `syntax only`, in this order. A line `item `PATH`:` starts the entries of one item. The section `compiled code that changes with no edit` has each entry with no node and no changed line of its own: the compiled code of a body with no edit at its place, and the line of the public API of a rename or a move (design 92). `semilla review --md` shows the same sections.
- One change gives one entry (design 92): two nodes that own one changed MIR element are one entry ("one change (R92.6-1)"), a changed tuple variant and its constructor are one entry, and a forced edit at a use of a changed declaration is a part of its type change. An entry has one kind: a fact with nodes of two kinds splits ("split by kind (R92.7-1)"), and a removed node and an added node of one fact are one `replace`.
- Each entry line: the number, the kind, the source (`Semilla`, or your fact `aN`), the check (the rule and what holds), the text, the category, and the compare result.
- Each entry has a line below it with its state (design 102): `derived by Semilla: …`, `follows …`, `stated by aN: the form holds (…)`, `stated by aN, not checked (a sentence on a scope); …`, or `remaining: CAUSE`. A remaining entry is in the remaining diff, with a statement that explains it. The step passes.
- Your options are short forms of statements of the intent file, and they give the same entries: `--same 'rename A B'` is `#[rename(before::A, after::B)]`, `--same 'move A B'` is `#[moved(before::A, after::B)]`, `--same 'rewrite FROM => TO'` is `#[rewrite("FROM", "TO")]`, `--same 'extract BODY CALLEE'` is `#[extract(before::BODY, into = after::CALLEE)]`, `--same 'inline BODY CALLEE'` is `#[inlined(after::BODY, from = before::CALLEE)]` (not `inline`: that is an attribute of Rust), and `--change 'A,B=TEXT'` is `#[change(A, B, reason = "TEXT")]` (a text: only for a file that is not Rust code).
- The transformations of designs 94 and 95 have their own kinds. They are not real edits:
  - `extract`: a region of a body becomes a new function (or a method, a generic helper, a closure that the body defines and calls), and the body calls it. Semilla puts the MIR of the callee in at the call and aligns it again with the old body. The nodes at the call and the node of the new callee are one entry. The code that the check does not explain (for example one changed operand) is a real edit of its own: "the code of the extract of `F` that the MIR does not explain: `a * 3` → `a * 4`". An extracted variable (`let x = e; f(x)` from `f(e)`) is an `extract` too. The check also puts in (design 95): a generic callee with the generic arguments of the call ("the generic arguments of the call: `T` = `u32` (R95.3-1)", also a const parameter); the impl method of a trait method call on a concrete type, when rustc resolves the call to it (R95.4-1); a callee with an early `return` (R95.5-1); a callee that writes its parameter, when the caller does not read the argument after the call (R95.5-2); a closure, with each capture mapped to its place (R95.6-1).
  - `inline`: the reverse (a call becomes its code; the old callee or the closure can go or stay).
  - `reorder`: the same parts in another order: statements of one block, the arms of a `match`, the fields or the variants of a type, the items of a module. The check says "the compiled code is the same" or "the parts are independent". A call whose effect summary has no effect is not an effect part ("the effect summary of 2 call(s) has no effect (R95.2-1)"); a call that can panic still can panic. In a body with an other edit, the check reads the region: one reorder entry, and the other edit stays a real edit ("the check reads the region: the other edits of the body are real edits", R95.1-1); a moved part that passes the other edit must be independent of it ("… with a part of an other edit").
  - A transformation whose parts depend on each other has the mark `the order can matter` and its cause after the kind ("two parts that each can panic: `a * 2` and `b * 3`", "a `#[repr]` of the type fixes the layout", "the MIR of 3 body(ies) reads the order of the fields"). It is a real edit.
  - Semilla finds the candidates alone. Two candidates for one region are a tie: no pair, a note, and the template of each `#[extract]`. Your statement decides a tie. A callee that the check cannot put in at its call (`#[track_caller]`, a recursive callee, a call through a trait object or a type parameter of the caller, a closure that leaves the body, a capture by value that the body writes before the call) gives a note with the cause, and the edits stay real edits.
- Semilla pairs a renamed or a moved item from your hints first (`--same 'rename …'`, `#[rename]`, `#[moved]`), then from one map of its matcher. A use that follows a pair (`two(x)` → `dos(x)`, `p.a` → `p.x`) decides the map. A tie (two candidates with an equal score and no such use) gives no pair: the items show as `delete` and `add`, and a note gives the template of each candidate; the source order never decides a pair. The pairs come before the check of the step, and the step runs its check one time with them. A move that changes the `cfg` conditions on its path is a pair with the new gate as an entry inside it (design 104). A pair that does not pass (for example a pair of items of two kinds) shows as a `delete` and an `add`, with a template `#[rename(before::OLD, after::NEW)] fn …() {}`; it does not stop the other pairs.
- Repeated edits (design 97, R97.7-1): the real edits whose old and new MIR are equal after a rename of the locals are one entry, `the same edit at N sites`, with the list of the sites (`◆ f1 replace (Semilla; R97.7-1, the same edit at 2 sites: the old and the new MIR are equal after a rename of the locals: `shop::first` (src/lib.rs:7), `shop::second` (src/lib.rs:11); …)`). The callees, the fields, the constants, and the types are a part of the MIR, so two edits with other callees are two entries.
- Templates of the closure form (R97.8-1): a group of repeated edits, a `not mapped` entry, and a tie of a statement `#[rewrite]` get a line `template: `#[rewrite] fn first_rewrite() { (|c: &before::shop::Cart| c.items.len(), |c: &after::shop::Cart| c.count) }`` below the entry. Each parameter is a value that the code reads and does not write (`self` is `this`), with its MIR type. The gate of R87.1-1 checks each template before the step prints it: a template that does not pass is `no template: CAUSE` (for example `error[E0425]: cannot find function `base` in this scope`: the code calls a function with no path in the intent file). Copy a template into the intent file only if the rewrite is what you did on purpose.
- `semilla expand --step N` lists each node: `nI STATE [RULE]: CHANGE NODE `AT` (PLACE): KIND in fN`.

## The facts that you state

You know the intent of the step. Semilla knows the edits. A fact of yours connects the two: it puts the edits of the step below one line that the reviewer reads first. **Write very simple, high-level facts.** A step usually has 0 to 3 facts.

| You write | When | Semilla checks |
|---|---|---|
| `--change 'FILE[,FILE]=TEXT'` | A file that is not Rust code changes. `TEXT` is one sentence. On Rust code a text is not a statement of the language: the result `removed`, and it states no line (state each edit with its form). | Each file has an edit. |
| `--same 'rename OLD NEW'` | You renamed an item. | Semilla derives the same rename from the syntax tree. Your pair is a candidate: the check is the same. |
| `--same 'move FROM TO'` | You moved an item to a different module. | Semilla derives the same move. Your pair is a candidate. |
| `--same 'rewrite FROM => TO'` | One mechanical rewrite at many places. Each side is a Rust expression. A variable (`$a`, `$b`) is in place of one expression. | Each site: the full difference of the edit is the pattern. Semilla checks the form, not the behavior. |
| `--same 'extract BODY CALLEE'` | A region of the old body `BODY` is the new callee `CALLEE` (or an unchanged function). Write it only for a tie: Semilla finds an extract alone. | The MIR of `CALLEE` put in at its call aligns with the old body. A false statement gives the elements that differ. |
| `--same 'inline BODY CALLEE'` | The new body `BODY` has the code of the old callee `CALLEE`. | The same check with the trees exchanged. |

```sh
semilla step "use the method for the total" \
  --same 'rewrite $a.total => $a.total()'
```

```text
  facts of the agent (Semilla checks each fact against the edit. It does not check the sentence of a `change`. It does not check the behavior after a `rewrite`):
  ✓ a1 same: rewrite `$a.total` => `$a.total()` (the form holds: 2 site(s) have exactly this edit. Semilla does not check that the behavior is the same)
      places: shop::a/tail/lhs, shop::b/tail/lhs
    ◆ f1 stated: 2 site(s): changed expression `c.total` → `c.total()` [semantics]
        in: shop::a, shop::b
```

**What you do not write.** Write no fact for a new item, a removed item, a signature, a bound, an attribute, docs, imports, layout, a manifest, or a test. Semilla shows them alone, in the groups "filled in by Semilla". Do not write the intent again as a fact. Write `extract` or `inline` only for a tie: Semilla finds them alone.

**The rules of a fact.**

- Semilla checks each fact against the edit. It does not check the sentence of a `change`. A `rewrite` fact is a check of the form: "the form holds" does not say that the behavior is the same. `rename` and `move` say "holds": Semilla proves them from the syntax tree.
- `ITEM`, `OLD`, `NEW`, `FROM`, and `TO` are loose paths: `limit`, `cart::limit`, `Cart::total` (a method), `Cart.total` (a field), or `src/cart.rs`. The old path and the new path are valid.
- Each form of the path of a trait impl method is valid: `<shop::money::Price as core::fmt::Display>::fmt` (the form of the compiler), `shop::money::<impl Display for Price>::fmt`, `<Price as Display>::fmt`. Generic arguments are optional (`<Price as Scale>::scale`). White space is not important.
- The path of a type or of a trait can be each path that names the item: `shop::money::Price`, the re-export `shop::Price`, or `crate::Price` as in the `impl` header. Two types with one name are different: give the module to select one.
- If the path names two items, the message gives the candidates with their generic arguments, the best first: copy one. An item that a macro call makes has no path: the message names the macro call and its module.
- Two items with the same path (two `impl` blocks with different `#[cfg]` conditions) are one target: the result says "2 items with this path". Add the mark of Semilla (`scale#0`) to select one.
- An item of a target that is not the library has the target in its path, in the form of cargo: `depot (test "list")::first`, `depot (bin "depot")::helper`, `depot (example "demo")::main`, `depot (bench "speed")::run`. An item of the library has the package name only: `depot::list::first`. Semilla prints this form in each fact. Write it in quotes: `s.new_construct("depot (test \"list\")::first", …)`. A loose path still works if it has one match: `first`, or `list::first` (the crate name of the target names the target). An exact path comes first: `depot::first` is the item of the library if the library has one.
- A member of a block has its own path and its own fact: `depot::Shape::SIDES` (a const of an impl), `depot::<Shape as Named>::Name` (a type of a trait impl), `depot::Named::SIZE` (a member of a trait), `depot::extern C::LEVEL` (a member of an `extern` block).
- A path into a target that Semilla does not parse (`speed::run` for a bench of a package that is not a workspace member) names the file. The result says that the fact covers the full file.
- A stated rename or move is a candidate of the rename rule, also when Semilla does not find the pair alone (many renames in one module, or a rename with a large edit of the body). It needs evidence: one reference that follows the rename, or similar declarations. If you replaced an item with a different item, state its edits with their forms, not `rename`. The check does not get weaker: each edit that is not the rename keeps its own fact, and it is in the remaining diff. The order of the options is not important.
- When a fact is false or has a form error, look for the line "a fact that holds: `--same '…'`" or "The correct form: …". It is a complete option that passes the check. Use it only if it says what you did.
- A name in a pattern matches only that name. For a variable, write `$raw`, not `raw`.
- A `change` fact on an item with no edit, or with only a rename site, a move, or docs, is false. The message shows what Semilla sees in the item.
- A `change` fact on a new or a removed item is not false, but it does nothing: "note: Semilla shows `ITEM` as added: the fact covers no existing code".
- A `rewrite` site with one more edit is not a site. That edit keeps its own fact. A pattern with no site is false: the message shows the nearest edits and the cause.
- A variable is one expression. It is not a type, a pattern, or a method name. For such a change, use `--change`.
- Two forms of one change need two `rewrite` facts: `rewrite $c.total => $c.total()` and `rewrite $c.total => Cart::total($c)`.
- A false fact rejects the step. Nothing is stored. The last line is the command with no false fact.

**What stays.** The list "not stated" and its command are gone (design 102). Each edit that Semilla cannot explain alone is in the remaining diff at the end of the output (see "The intent file and the remaining diff"), with its cause and a statement that explains it. A remaining line is not an error. If an edit is not a part of your intent (a side effect that you did not plan), look at it. Then state it, or correct the code in the next step.

**How to add a fact.** `semilla fact [--step N] --intent FILE --same '…'` adds facts to a stored step (default: the last step). `--reason 'KEY=TEXT'` adds a reason for a spotlight of the stored step, as `semilla step --reason` does (design 68.11; a reason on Rust code is removed: it stores nothing and rejects nothing, R130-18); a new text replaces the old text of the key, and a reason that belongs to no fact stores nothing. No build check runs again, because the code of the step is the same. The output shows each fact with its result and the new count of the gaps. A false fact stores nothing.

If a step has a remaining diff, `semilla status`, `semilla tag`, and the review show one line with the count: "remaining diff: 2 hunk(s), 5 of 12 changed line(s)". A step with a statement of yours and no remaining line shows "remaining diff: 0 hunk(s), 0 of N changed line(s)".

**A changed text with two long sides** shows as one block, a line diff: "changed item: [1] (line diff: `-` old, `+` new)". Each line of the old text and of the new text is in the block.

**A text over the size budget** (design 71.1: 2000 characters or 20 lines of unchanged text) shows each changed part in full, a short context, the sizes, and the command that shows the full text: "changed macro call `table!( … 212, 219, 226, 233, 240 …` → `table!( … 212, 219, 77777, 233, 240 …` (a large text: 52.9 kB → 52.9 kB; 1 changed part; the full text: semilla expand f1 --step 0)". Two texts with lines show each changed line with 2 lines of context; two arrays of one length show each changed element. An added or a deleted text shows in full. Only over 50 kB of changed text, a line gives the first changed parts and the count. A comment with no edit and the name of a macro call in a spotlight show their first lines and the size. Run `semilla expand fN --step S` to read each text of the fact `fN` in full; with no `--step`, the command shows the step of the working tree (also a rejected step).

**The command of a full text** (design 76.1). Each line that cuts a text names one command that prints the full text: `semilla expand fN --step S` for a line of a fact, `semilla expand --step S` for each other line of the step (a cut list line, `control flow: … 3 more`, `expansion: … 37 more`, the remaining diff), and `semilla expand FILE:LINE --step S` for an expansion. The command works in each state after the output: after a stored step, after a rejected step (Semilla keeps the record of the last step that it did not store, until the next `semilla step`), after a step of `--fast`, and after `semilla tag`. In the output of a commit (a tag after the commit, `semilla status REV`, the review of a commit), the command has `--commit SHORT`. `semilla expand --step S` with no place prints the full text of the step: each line with no cut and each list in full. Run the command that the line names; do not use `semilla status --verbose` for a rejected step (it shows only the stored steps). A long line below a fact that many facts have shows one time: "equivalence: … (the same line for f2, f3)" at the first fact, and "equivalence: the same line as f1" at the others.

**A replay plan.** A plan step with a false fact or a refuted claim has the mark `✗` on its plan line, with the cause below it. `semilla replay apply` then has the exit code 1, with and without `--full`.

## The intent file and the remaining diff

Semilla derives each part of the diff that it can explain alone (design 102). You state only the hard parts: control flow with a new shape, code that moves across methods, a tie, and the intent. Semilla then shows the **remaining diff**: the lines of the diff that nothing explains. Stop when it is empty.

The loop:

1. Edit the code. Write the intent file for the hard parts that you know (often nothing at first).
2. Run `semilla step "<intent>" --intent FILE` (or with no intent file).
3. Read the remaining diff at the end of the output. Each hunk has its cause and a statement that explains it.
4. Add a statement to the intent file for each hunk that is a part of your intent. Check the file on the stored step with `semilla remaining --intent FILE` (no build, nothing stored).
5. Stop when the last line is `remaining diff: 0 hunk(s), …`. Store the file with `semilla fact --step N --intent FILE`.

The answers that you can predict (design 107):

- **The exit code.** `semilla remaining --intent FILE` gives 1 when a statement of the file is false; its last line is `false statements: N (FILE:LINE, …); the exit code is 1: …`. With no false statement it gives 0. `semilla fact --step N --intent FILE` stores the file only when no statement is false (else exit 1, and the stored step keeps its earlier file). `semilla step --intent FILE` with a false statement stores no step (exit 1). Do not run `semilla undo` and then `semilla step` to store a file: a false statement then leaves no stored step.
- **The features.** The intent file compiles against a checked configuration of the step, with its features (of the checked configurations, the one with the most features). A path to an item behind `#[cfg(feature = "extra")]` resolves only when the step checks the feature (`semilla step … --features extra`); the stored step keeps it, and `semilla remaining` and `semilla intent check --step N` use it. Else the error of rustc has the note "no checked configuration of the step compiles this item (the feature `extra`); `--features extra` on `semilla step` checks it". `semilla remaining` and `semilla intent check` also take the options of the build configurations: an option replaces the list of the stored step for that check only.
- **The source files of a target.** A `.rs` file that a compiled unit reads (a module of a test target, a module that a macro declares) is a file of that unit: its edit needs no reason, and the note of its entry names the unit by its target (for example "a source file of the test target `suite`"). Only a `.rs` file that no compiled unit reads, or a file that `include!` reads, keeps the spotlight.
- **The numbers.** A statement has one number (`a1`, `a2`, …) by its order in the files, in each part of the output and in each run of the same file. The count line counts each statement of the file and says how many explain no line (`2 statements, 1 explain no line`).
- **The hints.** Each statement that confirms a proposal, and each hint of the remaining diff, is a call of the method form: the form of the edit (`s.rewritten_in` with the old and the new code, `s.added`, `s.removed`, `s.became`, a manifest form), checked by Semilla before it prints it (R130-5), else `s.new_construct` with the words of the entry. A text (`s.changed`) is printed only for a file that is not Rust code. Write the reason in the last argument.
- **The text.** A binding shows the source text of the value (`a + b`, not a MIR place), a string constant shows as its string, a place of the old tree has the `-` sign (`src/lib.rs:-14`), and a judgment "not decided" names the callees of the old code and of the new code apart.

A step with a remaining diff is still accepted. The reviewer then reads the remaining diff as the part that nothing explains.

### The method form (design 105)

Write a new intent file in the method form: plain Rust with no macro. Each function `fn NAME(s: &mut Step)` is a group (its doc comment is its sentence), and each line in it is one call of a method of `Step`. Rustc checks each name, type, and closure; Semilla reads the calls and never runs the file. `semilla intent doc` prints the full documentation of each method (what it means, what Semilla checks, what the output shows, and an example), with no network.

```rust
/// The intent of the step.
pub fn step(s: &mut Step) {
    s.intent("Clamp the input of the total, and pick with `unwrap_or`");
}

/// The total clamps its input first.
fn clamp_first(s: &mut Step) {
    s.rewritten_in(
        after::shop::total,
        |x: u32| before::shop::double(x),
        |x: u32| after::shop::double(after::shop::clamp(x)),
        "A large input gives the total of 200.",
    );
    s.changed("README.md", "The guide names the new limit.");
}
```

`semilla remaining --intent FILE` (on the stored step) and `semilla step --intent FILE` print one block "what it proves" for each statement of each form: the result of its form check (`the form holds`, `stated` (a text on a file that is not Rust code), `removed` (a text on Rust code: no statement of the language, R130-1), `new construct`, `false`, `not checked`), the changed lines that only it explains, its sites with their bindings, the cause of a false statement, and the judgment that Semilla derives (`equal code`, `different: …`, `not decided: …`). A statement never says if the behavior stays the same: Semilla derives it. After a compiler error, the output prints each message of rustc. The attribute form below stays as input, with the same meaning and the same block.

### An example

The old code (`src/lib.rs` of the crate `shop`):

<!-- guide-test: old src/lib.rs -->
```rust
pub fn pick(o: Option<u32>) -> u32 {
    match o {
        Some(v) => v,
        None => 0,
    }
}

pub fn double(x: u32) -> u32 {
    x.wrapping_mul(2)
}

pub fn clamp(x: u32) -> u32 {
    x.min(100)
}

pub fn total(x: u32) -> u32 {
    double(x)
}

pub const LIMIT: u32 = 10;
```

The new code:

<!-- guide-test: new src/lib.rs -->
```rust
pub fn pick(o: Option<u32>) -> u32 {
    o.unwrap_or(0)
}

pub fn double(x: u32) -> u32 {
    x.wrapping_mul(2)
}

pub fn clamp(x: u32) -> u32 {
    x.min(100)
}

pub fn total(x: u32) -> u32 {
    double(clamp(x))
}

pub const LIMIT: u32 = 20;
```

`semilla step "clamp the total"` with no intent file proposes each entry: a changed declaration (the new value of `LIMIT`) and three edits with a new shape of the control flow. Each line of a proposal says what Semilla found and the statement that confirms it. No line is guaranteed, and no line has "no proposal":

<!-- guide-test: output first -->
```text
  changed lines: 9; stated: 0 (form: 0, sentence only: 0; 0 statements); for Semilla: 9; guaranteed by Semilla: 0 (0 entries); proposed by Semilla: 9 (4 statements); no proposal: 0 (0 hunks); changed nodes: 4 in 4 entries, 4 real edits, 0 not mapped; control-flow changes: 11 in entries (0 implicit), 0 in the section of R92.4-1
  item `shop::total`:
  ◆ f4 replace (Semilla; R90.2-2, 2 changed MIR elements): changed expression `x` → `clamp(x)` at `shop::total/tail/args[0]` [semantics · code different]
      proposed by Semilla, not confirmed by the agent: a new shape of the control flow: 1 point(s) come in (graph: +1 call (`clamp`), +2 arrows, −1 arrow); to confirm it: `s.rewritten_in(after::shop::total, |x: u32| x, |x: u32| after::shop::clamp(x), "");`
remaining diff: 0 hunk(s), 0 of 9 changed line(s) with no proposal; 9 proposed by Semilla (4 statements)
```

The intent file (outside the production code, for example `.semilla/intent/step.rs`):

<!-- guide-test: intent .semilla/intent/step.rs -->
```rust
/// The intent of the step.
pub fn step(s: &mut Step) {
    s.intent("Clamp the input of the total, and pick with `unwrap_or`");
}

/// The total clamps its input first, and `pick` uses `unwrap_or`.
fn clamp_first(s: &mut Step) {
    // A pair of code: the old code and the new code as two closures. The form check finds the site.
    s.rewritten_in(
        after::shop::total,
        |x: u32| before::shop::double(x),
        |x: u32| after::shop::double(after::shop::clamp(x)),
        "A large input gives the total of 200.",
    );
    // Each edit is a form: a text is a reason, never a statement of Rust code.
    s.rewritten_in(
        after::shop::pick,
        |o: Option<u32>| match o {
            Some(v) => v,
            None => 0,
        },
        |o: Option<u32>| o.unwrap_or(0),
        "`pick` uses `unwrap_or`.",
    );
}

/// The new value of `LIMIT`: the language has no form for it yet, so the agent proposes one.
fn limit(s: &mut Step) {
    s.new_construct("shop::LIMIT", "the new value of a constant: `10` becomes `20`", "The new limit is 20.");
}
```

`semilla remaining --intent .semilla/intent/step.rs` (on the stored step), or the step with the file:

<!-- guide-test: output second -->
```text
  changed lines: 9; stated: 7 (form: 7, sentence only: 0; 3 statements); no form (a new construct is proposed by the agent): 2; for Semilla: 0; guaranteed by Semilla: 0 (0 entries); proposed by Semilla: 0 (0 statements); no proposal: 0 (0 hunks); changed nodes: 4 in 3 entries, 3 real edits, 0 not mapped; control-flow changes: 11 in entries (0 implicit), 0 in the section of R92.4-1
  a3 new construct on `shop::LIMIT`: no form states its 2 changed lines; Semilla does not check them (R130-4); the construct: the new value of a constant: `10` becomes `20`
remaining diff: 0 hunk(s), 0 of 9 changed line(s) with no proposal; 0 proposed by Semilla (0 statements)
```

### What Semilla guarantees, what it proposes, and what stays

Semilla guarantees only these entries. You write nothing for them, and their lines are in the group "guaranteed by Semilla":

- same code: Semilla compared the compiled code of an item of the two trees, and it is equal;
- syntax only, with a compare: a comment, a doc text, a layout, an attribute, an import, a visibility, when the compiled code is equal or there is no compiled code;
- a line that follows another entry (see "Follows" below).

Each other entry that Semilla derives is a proposal: `proposed by Semilla, not confirmed by the agent: CAUSE; to confirm it: STATEMENT`. Its lines are not explained. These are proposals:

- a rename or a move of an item by similarity, and equal code that follows a pairing of items that Semilla chose (the mark `pair chosen by Semilla: OLD → NEW (by similarity)`);
- an added or a removed item, test, or statement ("Semilla found no partner"; the entry says who reaches it);
- a changed declaration, and an edit inside a body (also a self-contained edit and an edit with a new shape of the control flow);
- a transformation that Semilla finds alone (an extract, an inline, a reorder), and a pair of types that Semilla derives;
- a syntax-only edit with no compare (a changed doc test, code that no checked configuration compiles);
- a spotlight (`! spotlight: CAUSE; it needs a reason`).

**Confirm a proposal.** Copy the printed statement into your intent file, and write its reason in place of `""` (a statement needs a reason: an empty reason is the error S0145). A text confirms only a file that is not Rust code. **Refuse a proposal.** Refuse a pair with `semilla pair refuse OLD NEW --reason '…'`, or state the correct pair. For each other proposal, state what you did: a pair of code, the correct pair, or `s.new_construct` when no form exists. On a stored step, check the file with `semilla remaining --intent FILE`, then store it with `semilla fact --step N --intent FILE`.

Only these parts have "no proposal", each with its cause:

| Cause | The statement that explains it |
|---|---|
| `a tie: 2 candidates for one pair` | The hunk lists each candidate (what pairs with what) and one complete statement for each. Copy one. |
| `not mapped: the alignment gives no unique answer` | The template of the node (`template: …`), or a sentence. |

"Follows" (R102.5-1): an edit that is only the consequence of another entry is a part of that entry, and it is not a real edit. A call whose only change is the counterpart of a changed signature (an added, a removed, or a moved argument) is a part of the entry of the signature ("4 line(s) follow it: …"). A `use` line that changes only because other entries add or remove the uses of its names follows them. A call that also changes another argument is a real edit of its own.

Each statement that the remaining diff prints passes the check of the intent files. Use it only if it says what you did, and write your sentence in place of `…`.

### The statements

A statement is a small Rust item of the intent file. Rustc compiles it against the two versions: `before::shop` is the crate `shop` of the old tree, and `after::shop` is the crate of the new tree. Semilla adds `use semilla_intent::prelude::*;`. A private item is open to the intent file.

1. **A pair of code** (`#[rewrite]`, design 97): the old code and the new code as two closures. A parameter is a hole for a value. A closure reads only its parameters, and it can call an item of its version. The scope is optional (`#[rewrite(after::shop::total)]`; no scope: each changed body). A site is a place where the MIR of the old closure fits the old body, and the MIR of the new closure fits the new body at the aligned place, with one binding of the holes. A statement with no site is false, with the nearest candidates. A closure can have branches, statements, and type holes (design 101, below); a site whose form holds is explained, and its entry has the case table ("see the case table").
2. **A pair of items** (`#[rename(before::A, after::B)] fn f() {}`, `#[moved(before::A, after::B)] fn f() {}`): only for a tie, or where Semilla does not find the pair. A pair can have other differences (design 104): a new name with a new place (write `#[moved]` with the new path), a new `cfg` gate on the path, a changed signature, edits of the body. Each other difference is an entry of its own inside the pair.
3. **A map of code across functions** (`#[extract(before::BODY, into = after::CALLEE)] fn f() {}`, `#[inlined(after::BODY, from = before::CALLEE)] fn f() {}`): Semilla finds an extract and an inline of one callee alone. Each side can be a list (design 104): `#[extract(before::A, into = [after::B, after::C])]` (a split), `#[inlined(after::A, from = [before::B, before::C])]` (a merge). Write each path with its version prefix.

**A pair of items with other differences** (design 104). The pair holds when the two items are one pair and nothing refuses it (the kinds of the items differ, or an item is in another pair). The check of the entry gives the state of the pair:

- `equal code`: the compare read each body of the pair, and each one is equal under the name map. This is a guarantee of the compiled code.
- `a pair with N other entries (f3, f7)`: each other difference is an entry of its own, with its own kind, check, and lines. A real edit inside the pair is in the remaining diff when Semilla cannot explain it.
- `not compared`: a body of the pair is on one side of the compare only; the pair gives no guarantee of the compiled code. Semilla derives no such pair alone (it gives a note with the template).
- `a new gate`: the `cfg` conditions on the path change (the item is not in the same builds); the line names the entries of the attribute edits that make the gate.

Semilla derives a pair alone when it is the only candidate of its two items: a rename, a move, a rename plus a move of a function, a constant, or a static, and an impl block with an equal header in another module (with each of its methods). Two candidates are a tie: each item stays in the remaining diff with one statement for each candidate. A real example (an index map crate): `RefMut::move_index` becomes `IndexMapCore::move_index_inner`: `#[moved(before::indexmap::map::core::RefMut::move_index, after::indexmap::map::core::IndexMapCore::move_index_inner)] fn mv() {}`.

**A map of code across functions** (design 104). The statement names a set of old bodies and a set of new bodies (each path of the two lists, on each side where it is). On each side, a member that only members of the set call goes in at each of its calls (the callee that goes in of design 94 and 95); each other member is a root, and the two texts of each root align. Name the callers too when the old function goes. The forms:

- a split: `#[extract(before::shop::total, into = [after::shop::part_a, after::shop::part_b])]`;
- a merge: `#[inlined(after::shop::total, from = [before::shop::part_a, before::shop::part_b])]`;
- a check that moves from a private callee to its callers: `#[extract(before::shop::step, into = [after::shop::one, after::shop::two, after::shop::three])]`;
- a block that moves from one method to another method: `#[extract(before::shop::Shop::load, into = after::shop::Shop::save)]` (the two bodies are on the two sides).

The entry of the statement: "the map of code of the old `shop::step` into the new `shop::one`, `shop::two`, `shop::three` (R104.6-1): 6 element place(s) are moved code (equal under the maps); the check put in 6 call(s): …; 3 element place(s) differ: real edits inside the map (R104.4-2); the real edits inside the map: f2". A real edit inside the map keeps its own entry, and it stays in the remaining diff: "a real edit inside the map of code (R104.4-2): after the check, this code differs in `shop::three`". Semilla finds a simple move alone (design 104.7): a removed statement of one body that is equal to an added statement of another body under one map of the locals is one `extract` entry when it is the only map that fits; else the hunks stay with the statement of each map as the hint.

What the form check guarantees: "moved code" is an element whose compiled code is equal on the two sides under the maps of the alignment (the locals, the blocks, and the callees put in). What it does not guarantee: the values at the new place (the inputs of moved code can come from other code), the behavior of a real edit inside the map, and a member with `#[track_caller]`, recursion, or another limit of design 94.5: then the statement is false with the cause "not checked", never "moved code".
4. **A text on a file that is not Rust code** (`s.changed("README.md", "…")`, `#[change("README.md", reason = "…")] fn f() {}`, `--change 'README.md=TEXT'`): Semilla never checks the text. It states each changed line of that file that nothing else explains. On Rust code a text is not a statement of the language (R130-1): its result is `removed`, it states no line, and it rejects no step; state each edit with its form, or with `s.new_construct`.
5. **An added or a removed item** (`#[new(ITEM)] fn f() {}`, `#[removed(ITEM)] fn f() {}`): the statement maps the item and its members (for a type: its fields and its impl blocks). A statement that maps nothing gets a note with the cause.
6. **The intent of the step** (`intent!("…")`): shown to the reviewer, not checked.

**A pair of code with branches and type holes** (design 101). A statement is a conversion: "this old code became this new code". A closure can have a `match`, an `if`, statements, and `let` lines. A generic parameter of the function is a hole for a type: it binds to one type at each site, the same type on the two sides, and two sites can have two types. A real example (a change of a hash table crate: 8 sites in 3 functions of this form):

```rust
#[rewrite]
fn ok_or_unreachable<T, E>() {
    (
        |r: Result<T, E>| match r {
            Ok(v) => v,
            Err(_) => unsafe { core::hint::unreachable_unchecked() },
        },
        |r: Result<T, E>| unsafe { r.unwrap_unchecked() },
    )
}
```

- The fit reads the compiled code: a site with or without an inner `unsafe` block, with the value in a new `let` or in place, and with a block around it fits the same pair. Each branch of the old closure must fit a branch of the body on the same value, each block one place, each `return` one point of the body, and the site has one entry. An arm with one more edit is no site. A call through a bound (`T: Clone`, `x.clone()`) fits the call of the bound type.
- The entry of the statement gives the form result and the case table:

```text
◆ f28 replace (a1; R97.3-1, the form of `fn ok_or_unreachable` holds at 3 site(s): …; 2 case(s): 1 undefined on the two sides, 1 equal code (form); …)
    case 1 (`r` is `Err`): undefined on the two sides (the two paths end in `unreachable`)
    case 2 (`r` is `Ok`): equal code (both returns `((r as Ok).Ok.0: T)`)
    graph: +3 calls, −3 branches, −3 panics, +6 arrows, −9 arrows; see the case table
```

- A case is one path of a closure (one arm of a `match`, one side of an `if`). Semilla puts the small callees in first (`r.unwrap_unchecked()` has the cases of its `match`), and pairs the old and the new cases by their decisions on the holes. The labels: `equal code` (the result, the effects, the drops, and the end are equal), `changed` (the line says what differs), `undefined on the two sides` (the two paths end in `unreachable`), `accepts more` (the old path panics or is `unreachable`, the new path returns), `accepts less` (the reverse), `new`, and `removed`.
- What the check guarantees: the sites fit the pair, and a case with `equal code` has the same compiled code under the binding. What it does not guarantee: each other label is a fact of the form for the reviewer, not a proof, and the check proves no behavior of a site. A loop gives no case table.
- The text form accepts `=>` inside the pattern: `--same 'rewrite match $a { Some(v) => v, None => 0 } => $a.unwrap_or(0)'`.
- A template of Semilla for a group in a generic body has a type hole for each generic parameter (`fn first_rewrite<T>()`); a template that needs a bound is `no template: CAUSE`.

**A pair of types** (design 103). When a type gets a new shape (a tuple becomes a struct, a field gets a new name, a field moves into a nested struct, a variant gets a field), write one conversion function: `#[relation]` with no path, one parameter (the old value), and a result (the new value). Rustc compiles it against the two versions. A generic parameter is a hole for a type. A real example (a parser crate: the bit stream `(I, usize)` becomes the type `Bits<I>` at about 75 changed lines):

```rust
#[relation]
fn bits<I>(old: (I, usize)) -> after::winnow::binary::bits::Bits<I> {
    after::winnow::binary::bits::Bits(old.0, old.1)
}
```

- Semilla reads the field table from the compiled code: one line for each field of the two types. `maps` (the new field is one old field), `new` (a constant or a value that reads no part of the old value, for example `Default::default()`), `computed` (more code, or more than one old field), `dropped` (the conversion does not read the old field). The result must be a struct or variant expression (`after::T { … }`, `after::T(…)`, one for each arm of a `match` on the old value); a call of a constructor function gives no table, and the statement is false.
- Each element of a changed body whose only change is the map follows the pair: the type name, a field access, a constructor, a pattern that takes the value apart, a reference to the value, and a type in a signature or in a local. Semilla reads the new compiled code in the old names and compares it with the old compiled code. A caller with no edit that passes the value is a body with equal code under the map. A bound or a `where` clause follows when its text changes only by the map and the compiled signature follows.
- One entry for the pair: its declaration, the nodes that follow, the field table, and the bodies:

```text
◆ f1 type change (a1; R103.4-1, the pair of types `fn bits` holds: `(u32, usize)` → `bits::Bits`; 2 field line(s): 2 maps; 6 node(s) follow in 4 body(ies); equal code under the map: 4 body(ies) (a guarantee for each body: the table has only "maps" lines); 0 use(s) that do more (statement 1); 9 nodes)
    field 1 (`bits::Bits.0`): maps `(u32, usize).0`
    field 2 (`bits::Bits.1`): maps `(u32, usize).1`
    follows (R103.3-1): 6 node(s) in 4 body(ies): `bits::advance`, `bits::offset`, `bits::run`, `bits::start`
    equal code under the map (a guarantee for each body: the table has only "maps" lines): `bits::advance`, …
```

- A use of a `new`, `computed`, or `dropped` field, and an element that follows and does one more thing, keep their own entries; the entry of the pair names them: `uses that do more (R103.3-2): f4 (one more change), f5 (uses field 3)`.
- What the check guarantees: with only `maps` lines, "equal code under the map" is a guarantee for each body that it lists (its compiled code is the old code under the map). With another line, the result is a fact of the form ("form: the table has lines that are not "maps""): the reviewer reads the table and the uses. The check proves no method of a type whose data changes (that is a claim of design 82), and it does not pair the bodies of a trait impl of the old type with the impl of the new type: they stay "delete" and "add".
- With no statement, Semilla derives the pair alone when exactly one map fits: a tuple that becomes a tuple struct of the same field types. Two fields of one type are a tie: a note with one template for each candidate (copy one). A field with a new name and the same type is a rename of the step (no statement).
- The fact line is `✓ a1 same: relation `fn bits` (the pair of types, FILE) (holds: …)`, and its short form is `--same 'relation fn bits in FILE'`. The claim form `#[relation(before::T, after::T)] fn r(a: &before::T, b: &after::T) -> bool` (below) stays for the proofs; `#[relation]` with no path and one parameter is the pair of types (S0115 for another form).

**The changes of the pair of code** (design 103):

- A path of a statement names the item that rustc resolves: a re-export (`after::shop::Core` for `shop::inner::Core`), a `use` alias of the intent file, and a path with or without arguments are one item. Two items with the same last name in two modules stay two items.
- A scope (`#[rewrite(after::shop::View::size)]`) names the body that rustc resolves, also when its record name has a lifetime parameter (`shop::View::<'a>::size`).
- The binding of a temporary shows the source text that makes its value, not a MIR local (`_10`).
- A drop of the one field of a value in a known variant is the drop of the value (`r` and `(r as Ok).0` when `r` is `Ok`), so such a case can be `equal code`.
- The case table has one more line: `the types at the sites (R103.7-3): `shop::first` (`T` = `u32`, …); …`.

Each option of a command is a short form of a statement and has the same check: `--same 'rename A B'` is `#[rename(before::A, after::B)]`, `--same 'move A B'` is `#[moved(before::A, after::B)]`, `--same 'rewrite FROM => TO'` is `#[rewrite("FROM", "TO")]`, `--same 'extract BODY CALLEE'` is `#[extract(before::BODY, into = after::CALLEE)]`, `--same 'inline BODY CALLEE'` is `#[inlined(after::BODY, from = before::CALLEE)]`, and `--change 'A,B=TEXT'` is `#[change(A, B, reason = "TEXT")]` (a text: only for a file that is not Rust code).

**The paths.** Rustc resolves each path of a scope, also through a re-export: `shop::Cart::total` (a method), `<shop::Money as core::fmt::Display>::fmt` (a method of a trait impl: the method of that trait). `semilla intent check FILE`, `semilla step`, and `semilla fact` resolve a path in the same way. A path with no definition is the error S0112 with the nearest names.

### The states and the counts

Each entry has one source (`Semilla`, or a statement `aN`, `iN`) and one state, on the line below the entry:

- `guaranteed by Semilla: …`: Semilla compared the compiled code of an item of the two trees and it is equal under the maps of your statements, or the edit is syntax only with a compare (a comment, a doc text, a layout, an attribute, an import, a visibility), or the line follows another entry; you need no statement;
- `proposed by Semilla, not confirmed by the agent: …; to confirm it: STATEMENT`: a guess of Semilla (a pair by similarity, with the mark `pair chosen by Semilla`; an added or a removed item: "Semilla found no partner"; an edit inside a body; a spotlight). Its lines are not explained. Copy the statement into your intent file and write its reason, or refuse a pair with `semilla pair refuse`;
- `follows …`: a `use` line that follows the uses of its names;
- `stated by aN: the form holds (…)`: a statement whose check holds (a pair of code, a pair of items, a proved claim);
- `stated by aN, not checked (a sentence on a scope); Semilla alone: CAUSE`, or `…; confirms the proposal of Semilla: CAUSE`;
- `stated by the reason of the agent: Semilla does not check it (…)`: a spotlight with its reason; its lines count as "sentence only";
- `remaining: CAUSE`.

The count line puts each changed line in exactly one group (design 106): `changed lines: T; stated: S (form: F, sentence only: Q; N statements); for Semilla: R; guaranteed by Semilla: G (…); proposed by Semilla: P (K statements); no proposal: U (H hunks)`, then the counts of the map of the diff (`changed nodes: …`). T = S + R and R = G + P + U. `semilla step` and `semilla fact` end with the line `remaining diff: H hunk(s), U of T changed line(s) with no proposal; P proposed by Semilla (K statements)`. The loop: confirm or refuse each proposal (K statements), and add a statement for each hunk of the remaining diff (U lines).

**A spotlight** is a proposal with its cause: it never rejects a step. Its reason confirms it: `s.reason_for("KEY", "WHY");` in the intent file, or `--reason 'KEY=WHY'` (on a stored step: `semilla fact --step N --reason 'KEY=WHY'`). The key is the key that the line of the spotlight prints; with four or more open spotlights of one kind, one key `kind:KIND` covers each of them. Semilla does not check a reason: the reviewer reads it.

**What a scope covers** (`s.changed`, the same rule for each form): a function covers its body; a type covers its declaration and each impl block of the type in its crate, also in another module; a trait covers its declaration and its default methods; a module covers its items and its file; an impl block (a string) and a field (a closure) are scopes of their own.

**The order of a step** (design 106). Semilla reads your statements first and checks them. Each statement that holds owns its places: Semilla derives no entry, no pair, and no field map of its own there. Then Semilla works only on the rest of the diff, under the maps of your statements. The count line gives the rest: `for Semilla: R` (the changed lines that no statement explains). Some effects:

- A stated pair of items wins over the pair that Semilla prefers. The other item is an added or a removed item.
- A stated `#[relation]` owns the fields and the variants of its two types: Semilla pairs no field of them by name. Each use follows your field table, or it is a use that does more.
- A false statement covers no place. Each entry of its items that Semilla derives says so: `the statement aN that names it is false: its places are a part of the rest`.
- One place has one statement. When two `#[rewrite]` statements fit one site, the statement with the narrower scope owns it, then the statement with the larger region. The other statement lists the site as "belongs to another statement". Two statements with the same scope and the same region at one site are an error of the two.

**A view type that goes away** (design 106, part 2). When the old code has a helper type that holds references to the fields of a second type, and its methods move to the second type, no function makes the new value from the old value. Give the conversion in the other direction, from a reference to the new value to the old value, and state the moves:

```rust
#[relation]
fn view<'a>(new: &'a mut after::shop::Core) -> before::shop::View<'a> {
    before::shop::View { items: &mut new.items, count: &mut new.count }
}

#[moved(before::shop::View::push_item, after::shop::Core::push_item)]
fn push_moved() {}
```

In the method form: `fn view<'a>(s: &mut Step) { s.reshaped(|new: &'a mut after::shop::Core| before::shop::View { items: &mut new.items, count: &mut new.count }, "…"); s.became(before::shop::View::push_item, after::shop::Core::push_item, "…"); }` (the lifetime is a generic parameter of the group).

Each field line says "maps, through a borrow". A moved method whose only difference is the access through the reference is "equal code under the maps": Semilla checks each pair of items, each pair of code, and each pair of types under all the maps of your statements together. When rustc refuses a field type because it names a type of the crate (`before::…::Bucket` against `after::…::Bucket`), write `same_item(&mut new.entries)`: Semilla accepts it when the two types have one path and the step does not change their declarations.

**`semilla remaining [--step N] [--intent FILE] [--full] [--json]`** prints the remaining diff of a stored step: by file and by item, as a normal diff with three lines of context. An explained line of the new tree is a line of context; an explained line of the old tree does not show (the explained edits are in place, so the old side of a header counts the lines of the old tree after them). Each hunk has its cause, the nearest statement with the cause of its miss, and the statements that explain it (`to explain it: …`). `--intent FILE` checks a new intent file on the stored step: no build, nothing stored. `--full` adds the one list: each entry with its source and its state. `--json` and the MCP tool `remaining` (arguments `step`, `intent`) give the same data. The review (`semilla review --md`) shows the remaining diff of each step as its last part.

**An error of the intent file.** A false statement, an error of rustc, or an error of Semilla (`S0101` to `S0121`) rejects the step. When the intent file is the only cause, the last line names it: `correct the intent file `.semilla/intent/step.rs` (…), then run: semilla step '…' --intent '.semilla/intent/step.rs'`. `semilla intent check FILE` gives each error with its place; `semilla intent explain CODE` gives the long text of a code.

**Generated code.** The bodies that one macro call makes are in the scope of that call: an added or a changed call is the cause of their compiled code. A body of generated code with no known cause gets a spotlight; one reason with the key `kind:indirect-change` covers each such spotlight of the step.

### The tree intent file (design 137)

A second form of the intent file is a list of transformations of the old syntax tree. Put it
in `.semilla/intent/step.intent`. `semilla intent doc --tree` prints its guide.

```
step "Saturate on overflow." {
    rewrite { $e.unwrap() } => { $e.unwrap_or(u32::MAX) }
    move { pub fn label … } to file "src/util.rs"
}
```

- When the file is there, `semilla step "<intent>"` reads it with no option. The old tree is
  the end of the last step (or `HEAD`). The new tree is the working tree.
- Semilla applies the statements to the old tree and compares the result with the new tree.
  The step is accepted only when the check gives `EQUAL` and the build check passes:
  - each statement is true,
  - each changed line has a statement (else a file `DIFFERS`),
  - no statement pairs code that does not change (else `COARSE`, with a finer form).
- The output has the result line, the measure, each `FALSE`, `COARSE`, and `DIFFERS` answer
  in full, and the review view. Exit 0: stored. Exit 1: not stored. Exit 2: an error of
  the file (a syntax error), and nothing is stored.
- A step with this file has no typed statement, no `s.new_construct`, and no proposal of
  Semilla. Do not give `--same`, `--change`, `--claim`, `--reason`, or `--tag` with it.
- `step.rs` and `step.intent` together are an error: a step has one form of the intent file.
- Not connected yet: the compiled level (the compare of the compiled code, the map of pass
  A) does not read this file. The MCP tools and the local UI have no view of it.

## Optional: claims of behavior (the proof layer)

A claim states behavior: outputs, effects, and panics as a function of the inputs. Semilla checks a claim with the solver. A claim is optional: the loop above needs none. A proved claim explains the lines of its item (the state `stated by iN: the form holds (the claim is proved: …)`); a claim that is not proved explains the lines of its anchors with the state "stated, not checked".

- `before::shop` is the crate `shop` of the old tree, and `after::shop` is the crate `shop` of the new tree: real Rust paths. Rustc checks each name, type, generic, lifetime, re-export, `std`/`core` path, trait method, and coercion.
- Private items are open: a claim can call a private function or method and read a private field of each version (only the compile of the intent crate opens them; the code compiles as normal).
- `before::T` and `after::T` are two types. An old function takes old values, a new function takes new values. Rust has no `==` between the two: write `same(&old, &new)` (each part equal).
- Each file has the prelude (the attributes and the prelude functions): Semilla adds `use semilla_intent::prelude::*;`. You can write the line yourself; it changes nothing. A message of rustc gives the line and the column of your file.
- A help template of a function with a parameter of a type of the workspace (also `self`) has two parameters for it, one of each version, and the guard `!(same(&x_before, &x_after)) || …`.

```rust
use semilla_intent::prelude::*;

// An empty body: the equivalence check of the step for the item.
#[same(shop::report)]
fn report() {}

// A changed signature: the relation of the two versions, for each `x`.
#[same(shop::parse)]
fn parse(x: u32) -> bool {
    after::shop::parse(x, false) == before::shop::parse(x)
}

// An intended change with its condition. `if` and `match` split the cases.
#[change(shop::half)]
fn half_rounds_down(x: i32) -> bool {
    x >= 0 || x % 2 == 0 || after::shop::half(x) == before::shop::half(x) - 1
}

// A sure difference: no parameter, so one input.
#[different(shop::half)]
fn half_of_minus_one() -> bool {
    before::shop::half(-1) != after::shop::half(-1)
}

// Two versions of a type: one parameter of each, and a private field of each.
#[same(shop::cart_len)]
fn cart_len(b: &before::shop::Cart, a: &after::shop::Cart) -> bool {
    b.len != a.len || before::shop::cart_len(b) == after::shop::cart_len(a)
}

// A method in a scope is a qualified path; so is a method of a trait impl.
#[same(<shop::Counter>::get, <shop::Money as core::fmt::Display>::fmt)]
fn methods() {}

// An old and a new value: `same` compares them part by part.
#[same(shop::pair)]
fn pair(x: u32) -> bool {
    same(&before::shop::pair(x), &after::shop::pair(x))
}

// Options: `cfg` (only the matching configurations), `reason` (shown), and
// `except = [panic_message]` (a panic with another message is the same panic).
#[same(shop::mode, cfg = "debug_assertions")]
fn mode_in_dev() -> bool {
    after::shop::mode() == before::shop::mode()
}

// A function with no attribute is a relation that the claims can call.
fn same_len(b: &before::shop::Cart, a: &after::shop::Cart) -> bool {
    b.len == a.len
}
```

**The scope** of an attribute is a list of paths that the resolver of rustc resolves (a path with no definition is the error S0112 at the path, with the nearest names): an item (`shop::parse`, the two versions for `same`, `change`, `different`), an item of a re-export (`shop::len`), a method (`shop::Bag::new`, also `<shop::Bag>::new`), a trait method (`<shop::S as core::fmt::Debug>::fmt`), a path with a version (`after::shop::f`), or a text with the record name of a body. A scope can have more than one item (design 80, part C):

- a list: `#[same(shop::parse, shop::format)]` gives one claim for each item (`i3`, `i4`);
- `impl shop::Cart`: each method of the inherent impls of the type (not the methods of a trait impl);
- `impl core::fmt::Display for *`: each method of each impl of the trait in the two trees; `impl core::fmt::Display for shop::Cart`: the methods of that impl only;
- `shop::fmt::*`: each `pub` function of the module and each `pub` method of a type that the module defines (a re-export and a private item are not in the scope);
- `callers(shop::parse)`: each body that calls the item (a closure gives the item that has it).

A claim on such a scope is one line with the count of its items, and one line for each item (at most 64 items):

```
  ? i3 `#[same(impl shop::Cart)] fn cart_methods()` (.semilla/intent/pr.rs:8): claimed: 5 item(s) of the scope `impl shop::Cart`: 4 proved, 0 false, 1 claimed
      `shop::Cart::new`: proved: related inputs give related outcomes, by SMT (the relations of the intent file)
      `shop::Cart::len`: proved: related inputs give related outcomes, by SMT (the relations of the intent file)
      `shop::Cart::is_empty`: proved: related inputs give related outcomes, by SMT (the relations of the intent file)
      `shop::Cart::push`: proved: related inputs give related outcomes, by SMT (the relations of the intent file)
      `shop::Cart::first`: claimed: …
```

The result of the claim is the worst result of its items (an error, then `false`, then `claimed`). Each proved item explains its bodies, also when another item of the scope is only claimed. A false item rejects the step.
**A relation of a type that changes** (design 80, part A). When a field changes its type, or a type gets a new field (for example a cached value), the old `self` and the new `self` are two types, and each method is "not decided (the parameters change)". Write how an old value and a new value correspond:

```rust
// The old cart: `struct Cart { items: Vec<u32> }`. The new cart caches the length:
// `struct Cart { items: Vec<u32>, len: usize }` (a private field).
#[relation(before::shop::Cart, after::shop::Cart)]
fn cart(b: &before::shop::Cart, a: &after::shop::Cart) -> bool {
    same(&b.items, &a.items) && a.len == b.items.len()
}

// Each method of the type: related inputs give related outcomes.
#[same(impl shop::Cart)]
fn cart_methods() {}

// A property claim: the parameters of the two types are each pair that the relation holds for.
#[same(shop::Cart::len)]
fn len(b: before::shop::Cart, a: after::shop::Cart) -> bool {
    before::shop::Cart::len(&b) == after::shop::Cart::len(&a)
}
```

- A relation is a function with two parameters, `&before::T` and `&after::T` (or the two values), that returns `bool`. It can read the private fields of the two values, call another relation, and use `same(&x, &y)` for parts whose type is the same in the two versions. A relation has the model of a claim body: `v.len()`, `v.is_empty()`, and `a == b` (or `!=`) of two `Vec`s of integers, `bool`, or `char` are exact (for example `a.lines == b.lines && a.n == b.lines.len()`).
- Semilla finds the relation of two values by their two types (the compiler types: the fields, their names and types), never by the name of the function. A relation is used only where the two types differ.
- `same(&old, &new)` of two values whose types differ is their relation; for an `Option`, a `Result`, a tuple, or a struct or an enum of one definition, each part by this rule.
- An empty `#[same]` claim on an item whose parameters or result change: for each pair of related inputs, the two versions give the same exit and the same kind of panic, the same effects, equal results of one type, and related results of two types. A `&mut` parameter of a type that changes (also `&mut self`) is a place of each version: the places after the call must be related too (design 82). The count of the parameters must stay the same (else write a property claim).
- **A relation decides each item whose signature has the type** (design 82, R82.1-3): an empty `#[same]` claim on an item with a parameter, a `&mut` place, or a result of a type that a relation fits is the check of related inputs and outcomes, never a proof by equal MIR. Example: the new `push` forgets to update a cached field, so its MIR is equal to the old MIR; with the relation, its claim is `false` (the places after the call do not correspond), not `proved: equivalent by equal MIR`. Equal MIR stays a proof for an item with no type of a relation.
- **A proof with a relation is conditional on the bodies that write the type** (design 82, R82.1-5). Semilla takes from the compiler each body of the two versions that makes or changes a value of the type (a struct expression, a write of a field, a `&mut` of a field), also a body that no claim names, and checks that each keeps the relation. All keep it: the claim stays `proved` ("… 3 checked"). One breaks it: the claim is `false` with the input of that body ("the relation `doc` does not hold after `shop::Doc::push`: …"). A body of one version only, or one that the check does not prove: `claimed: proved if the relation `doc` holds; not checked: `shop::Doc::extra` (…)`; such a claim explains no body. Claim the behavior of each such body, or fix it.
- In a property claim, the k-th parameter of the old type and the k-th parameter of the new type are related.
- A false result of a method gives a suggested `#[test]` of its counterexample (design 75), as each false claim does; Semilla does not run it.
- **A relation is a hint, never an assumption.** Its line is `hint` (it is not a claim), and it explains no body alone. Each use is checked: a wrong relation gives `false` with an input (for example a relation that does not say `a.len == b.items.len()`), never `proved`. A relation that holds for no pair gives `claimed: vacuous: …`. A check that is true for any result of one version (for example with a relation that is always `true`) gives `claimed: the check is true for any result of …`.

**`&mut` in claims** (design 82). A claim can make a value, pass it as `&mut` to a call of a version, and read it after the call. The value is a place: each call writes it, the next call sees the last write, and a read after the calls sees the value after them. The order of the writes is a part of the result. A `&mut` parameter of the claim is a place too (its value at the start is an input).

```rust
// A setter: make the value, call the setter of each version, and read the values after it.
#[same(shop::Counter::set)]
fn set_then_get(x: u32) -> bool {
    let mut b = before::shop::Counter::new();
    before::shop::Counter::set(&mut b, x);
    let mut a = after::shop::Counter::new();
    after::shop::Counter::set(&mut a, x);
    before::shop::Counter::get(&b) == after::shop::Counter::get(&a)
}

// A type that changes (a relation, design 80): the old value and the new value of `self`, one
// call of each version, and the values after the calls.
#[same(shop::Cart::push)]
fn push(mut b: before::shop::Cart, mut a: after::shop::Cart, x: u32) -> bool {
    before::shop::Cart::push(&mut b, x);
    after::shop::Cart::push(&mut a, x);
    same(&b, &a)
}

// A writer is a place like each other `&mut`: what the call writes is its value after the call.
#[same(shop::emit_bytes)]
fn emit(x: u8) -> bool {
    let mut s: Vec<u8> = Vec::new();
    before::shop::emit_bytes(&mut s, x);
    let mut t: Vec<u8> = Vec::new();
    after::shop::emit_bytes(&mut t, x);
    s == t
}

// The effects of two calls: the effects on the world in their order, and the values that each
// closure writes through its `&mut` captures (related values where the types differ).
#[same(shop::Counter::bump)]
fn bump_effects(x: u32) -> bool {
    let mut b = before::shop::Counter::new();
    let mut a = after::shop::Counter::new();
    same_effects(|| before::shop::Counter::bump(&mut b, x), || after::shop::Counter::bump(&mut a, x))
}
```

- `effects(|| e)` is the ordered effects of one call; `same(&effects(|| a), &effects(|| b))` is the same check as `same_effects(|| a, || b)`. `same_effects` does not compare the results or the panics; `same_outcome` compares the results, the panics, and the effects (a write through a `&mut` capture is an effect, so it is never lost).
- A writer of a type that the check models (`Vec<u8>`, a type of your crate) is exact. A writer of a type that the check does not model (`String`, `fmt::Formatter`, `impl fmt::Write` with such a type) gives `claimed` with the cause "a write through `&mut` has no meaning in the model: `…::push_str` writes a place of the type `String`"; the std spec library (batch 13f) closes these.
- A false claim with `&mut` gets a suggested test (design 75) that makes the values, makes the calls of the old version in their order (a result or a place of an earlier call is a variable of the test), and asserts the old outcome after each call: the result and the value behind each `&mut` that the model fixes. Semilla does not run it.
- A claim that reads a value only before the call never sees the write of the call: it is `claimed: the claim is true for any result of …`, never `proved`.
- The help template of an item with `&mut self` or a `&mut` parameter has one value of each version (`mut this_before: before::shop::Doc, mut this_after: after::shop::Doc`), calls each version with `&mut` of its own value, and compares the results and the values after the calls.

**Congruence** (design 80, part B). When the two versions call one function (the same definition, after the rename map) with equal arguments, the results are equal, also when the check has no model of the function or of its types (a type of the standard library, for example `std::cmp::Reverse(x)`). A call with an effect keeps its place in the order of the effects: another order gets no congruence.

**The results** (one line for each claim in the section "intent" of the step):

- `proved`: Semilla checked the claim for each input in each checked configuration. This is a proof. A claim on `ITEM` is a proof only if it calls `before::ITEM` and `after::ITEM` (in its body or in a relation that it calls); a body that is true alone (`x == x`), or that reads one version only, gives `claimed: the claim does not call …`. The truth must also depend on each version (design 74.2): Semilla checks the claim again with a free result for each call of one version; if it is still proved, the result is `claimed: the claim is true for any result of `before::shop::half`: …`. Examples: `x == x || before::f(x) == after::f(x)`, a relation that ignores one of its arguments, and a claim that only says `returns(|| before::f(x)) && returns(|| after::f(x))`. Relate the two versions in the claim.
- `false`: an input where the claim is false, with the value of each call. Semilla verified the input on the two versions. The step is rejected. The line names a suggested test of the counterexample (design 75): "(suggested test `semilla_test_half_…`)"; the part `suggested tests:` of the step gives its text. Semilla does not run it.
- `claimed`: Semilla cannot check the claim; the line has the cause (a loop, a float, a part outside the model, a budget). The reviewer sees it as your claim, not as a proof.
- `error`: a reference error or a type error, with the candidates. The step is rejected. An error comes only from a fact: a name that the version does not have, or a type that Rust does not accept. A coercion of Rust that the check does not model (`&&Vec<u32>` to `&[u32]`) gives `claimed`, not an error; `&Vec<T>` and `&[T; N]` to `&[T]` are in the model.
- `shown`: the text of `intent!`.
- `stated, not checked`: a sentence on a scope (`#[change(SCOPE, reason = "…")]` with no body).
- `hint`: a hint for the pairing (`#[rename]`, `#[moved]`, `#[rewrite]`): its check holds. A hint is not a claim: it explains no body. A false hint rejects the step, as a false `--same` does. A `#[relation]` is a hint too: the claims use it, and their results show if it is right.
- `pending`: with `--fast`, the background check gives the result. A step whose compiled check ran never shows `pending`.

**The semantic changes and the coverage** (design 77). Each step with an intent file has a section "semantic changes": the `intent!` texts, each proved `change` and `different` claim (what changes), each proved `same` claim (what stays the same), each false claim with its input, and the coverage of the changed bodies:

```
  semantic changes (the claims that Semilla proves or refutes; a proved claim explains each changed body that its proof uses):
    intent: "Add a strict mode to `parse`"
    ✓ changes: i4 `#[change(shop::half)] fn half(x: i32)` (explains `shop::half`)
    ✓ stays the same: i3 `#[same(shop::parse)] fn parse(x: u32)` (explains `shop::parse`)
    changed bodies: 1 equal MIR, 2 explained by claims, 1 MIR changes with no claim
      MIR changes with no claim: `shop::basket_n` (src/lib.rs:12): an added body: `#[new(shop::basket_n)] fn basket_n_new(b: &after::shop::Basket) -> bool { let new = after::shop::basket_n(b); true }`
```

- Each changed, added, or removed body has one state: `explained by claim iN` (a proved claim depends on the body: Semilla checks the claim again with a free result for the body, and the claim then fails), `equal MIR` (the two versions have an equal MIR text and no callee changes: no claim needed), `MIR changes with no claim` (with a claim template, see "The equal-MIR check"), `with a claim that is checked later` (a `#[new]` or a `#[removed]` claim names the item: the body has a claim, and the check of its kind comes in a later version of Semilla), or `not explained by its claims` (a claim names the item, and no proved claim depends on the body).
- A claimed, false, vacuous, or stale claim explains nothing, and a hint explains nothing.
- A proved claim explains the lines of its item: they are not in the remaining diff.
- A step with a body that is not explained passes. Make the count small: claim the behavior of each changed body.
- `✗ the result of Semilla and claim iN disagree: a defect of Semilla`: a proved claim that states a change (`change`, `different`) on a body that Semilla proves equivalent, or a proved `same` claim (with no `except` and no `change` claim on the body) on a body that Semilla finds different. Neither result explains the body then; the run of the real code (design 74) shows where the difference of Semilla is real. Report it.
- The JSON (`coverage`, `explains` of a claim), `semilla status --verbose`, and the MCP tool `results` give the same data.

**The budgets.** Each budget counts solver steps, not seconds: the same trees and the same intent files give the same results on each machine and at each load. `claimed: the budget of the step` (a claim) and `not checked (the budget of the step)` (a body) are the same in each run. Only the safety time limit is a time stop, with its own cause: `the safety time limit`.

**The rules of a body.** A call of a version runs the body of that version. A call sees the writes of the earlier calls through a `&mut` place of the claim (design 82); the effects on the world of one call are not inputs of another call. A panic of a call outside `panics(|| …)`, `panics_with(|| …, "…")`, `returns(|| …)`, and `same_outcome(|| …, || …)` makes the claim false. An operation of the claim has the checks of a debug build (an overflow panics). `==` compares the values of integers, `bool`, `char`, tuples, sequences, and `Option` and `Result` of these; on a type of the workspace it calls `PartialEq::eq` of that version. A path can be loose (`shop::Cart::len` for `shop::Cart::<T>::len`); a trait method has its record name as a text: `#[same("<shop::Cart as core::fmt::Debug>::fmt")]`.

**The help.** In a step with an intent file, a body whose equivalence check cannot compare the two versions because the parameters or the return type change gets a note with the two signatures (or, if their texts are equal, the type that changes, with its changed fields: "the type of `self` changes: `shop::Pt`: `x: u32` → `x: u64`") and two templates: one `#[same]` claim if the behavior does not change, and one `#[change]` claim if it changes. Each template is a complete claim that `semilla intent check` accepts: the parameters of the old version and the new parameters, a type of the crate with its path (`before::shop::Cart`), and no lifetime. With another return type the body names the two results (`let old = …; let new = …; true`): write their relation in place of `true`. A parameter type that a claim cannot name (a generic parameter, `Self`, `impl …`, `dyn …`, a `&mut` inside a type, a parameter that is `&mut` in one version only) gives "no template" with the type and the cause. A `&mut self` or a `&mut T` parameter gives one value of each version that the call takes as `&mut` (design 82).

**A panic message.** The literal text of a panic message is a part of the outcome: `assert!(x < 10, "too big")` → `assert!(x < 10, "x is too big")` is a difference ("panics (`std::rt::panic_fmt` with the message "too big")"). Use `except = [panic_message]` if only the kind of the panic matters. `panics_with(|| …, "TEXT")` compares the text of a literal message.

**The results of a property claim** (the claim MIR, design 78):

- `proved`: Semilla checked the MIR of the claim function for each input in each checked configuration: no input makes it return `false`, panic, or abort. A claim on `ITEM` is a proof only if it calls `before::ITEM` and `after::ITEM`, and only if it is not true for any result of one version.
- `false`: an exact input where the claim returns `false` or panics. The step is rejected. The line names the suggested test of the calls of the claim (design 82, part C), or "no suggested test: …" with the cause.
- `claimed`: Semilla cannot check the claim; the line has the cause (a loop, a float, a part outside the model, a budget, a kind of a later batch). `panics(|| …)`, `returns(|| …)`, `panics_with(|| …, "…")`, `same_outcome(|| …, || …)`, `effects(|| …)`, and `same_effects(|| …, || …)` run their closures; `panics_with` is never exact on a path that panics (the model has no text of a message).
- `error`: an error of rustc or of Semilla (`semilla intent check` gives it with its place). The step is rejected. Rustc checks the whole file: a claim with no error of its own shows the place of the first error.
- `shown`: the text of `intent!`.


## The tags of a step

A tag is a name for a part of a step. Use tags to put the facts of a large step in groups that a reviewer can read one at a time. You give the part by the hunks of the line diff of the step.

```
semilla step "add the retry option" \
  --tag 'src/net.rs:40-88,src/cfg.rs:12=retry option' \
  --tag 'src/net.rs:-120-131=old loop removed'
```

**A tag is not a fact.** A tag makes no claim, and Semilla checks no behavior for it. A tag does not replace a fact: each fact of Semilla and each gap stay in the output, and the result of the step is the same. State the intent with `--same` and `--change` as before.

**How to write a position.**

| You write | The lines |
|---|---|
| `FILE` | The full file, the old tree and the new tree. |
| `FILE:LINE`, `FILE:START-END` | Lines of the new tree (the working tree of the step). |
| `FILE:-LINE`, `FILE:-START-END` | Lines of the old tree. A deleted text has only such lines. |
| `FILE:+START,COUNT`, `FILE:-START,COUNT` | One side of a hunk header, as `git diff` prints it. |

**The command that gives the hunks.** The changed lines of a step are the lines of one `git diff` command. The step output prints it with the two trees of the step (the line `hunks:`):

```
git diff -U0 --inter-hunk-context=0 --diff-algorithm=myers --indent-heuristic --no-renames --no-ext-diff --no-textconv --no-relative --text --no-color OLD_TREE NEW_TREE
```

Run the step first. Then run the printed command in the repository: the two trees are objects of the repository. Add the tags to the stored step with `semilla fact --tag` (see below). Each position of a fact, each line of the cover check, and each hunk of a tag is a line of this command. Do not use a plain `git diff`: your configuration can give different hunks. If the output says "git gave no line diff of this step", `semilla status --verbose` prints the hunk headers that Semilla uses.

Read the positions from the hunk headers of the command. The header `@@ -120,12 +40,49 @@` of `src/net.rs` gives two places:

- `src/net.rs:+40,49` (or `src/net.rs:40-88`): the 49 lines of the new tree.
- `src/net.rs:-120,12` (or `src/net.rs:-120-131`): the 12 lines of the old tree.

**How a place selects a hunk.** The unit of a tag is the hunk.

- A place that has the full new side of a hunk, or the full old side, selects the two sides of that hunk. One of the two places above is sufficient for the hunk `@@ -120,12 +40,49 @@`.
- A place `FILE` selects each hunk of the file.
- A side with the count 0 has no line (`@@ -23,0 +29,2 @@` has only new lines). Use the side that has lines (`src/net.rs:+29,2`). The form with the count 0 is also valid (`src/net.rs:-23,0`): it names its hunk.
- A place that has only a part of a side selects only the changed lines in its range. It does not select the other side: a range of the new tree then has no deleted text.
- The simple way for a full step: one place for each hunk header of the command. Then the tag has each fact that has a position.

**The rule.** A tag has each fact whose lines are all selected lines of the tag.

- A fact with lines in the tag and lines out of it shows with the tag and the mark "in part", with the lines that are not in the tag: "in part: f6 has lines that are not in the tag: src/net.rs:3-4". The head line of the tag counts these facts apart ("0 fact(s); 1 fact(s) in part; 2 changed line(s)"). Add the hunk of these lines to the tag if the fact belongs to it.
- A fact with no position (an `indirect` fact, a fact of the public API with no edit of its own) is in no tag and not in the group "not in a tag". These facts show in their own line: "facts with no position (a tag selects changed lines; these facts have none): …".
- `semilla status --verbose` prints the position of each fact (the line `lines:`). The state line of an entry and each hunk of the remaining diff name the lines (design 102).

**The errors.**

- A text that is not `PLACE[,PLACE]=NAME`, or a line number after the last line of the file: exit code 2. No step is stored.
- A place with no edit in its lines: the step is not stored (exit code 1). The message names the nearest positions with an edit: "the step has no edit in `src/net.rs:1-3`; the nearest positions with an edit: src/net.rs:11". Correct the position and run the step again.

**The output with tags.** The facts show in the groups of the tags, in your order. The head line of a tag has the count of its facts by category and the count of the changed lines that its places select. The group "not in a tag" shows only if a fact with a position is in no tag. A fact of two tags shows in the first tag that has the full fact.

```
  tag `method calls` (crates/shop-core/src/facts.rs:11-17): 2 fact(s): 2 semantics; 6 changed line(s)
  ◆ f1 derived: 2 site(s): changed expression `c.total` → `c.total()` [semantics]
  …
  not in a tag: 2 fact(s): 2 semantics; 4 changed line(s)
```

A gap line names its tag (`tag: NAME`, or "not in a tag"). A step with no tag has the same output as before: it has no tag line.

**How to add a tag later.** `semilla fact --tag 'PLACE=NAME'` adds a tag to a stored step. No build check runs again.

**The width of a `change` fact.** The result line of a `change` fact tells what it covers: "covers 2 fact(s) in 1 item(s) with 6 changed line(s)". A fact that covers many facts in many items tells the reviewer little. Write one narrow fact for each change of the behavior.

## The cover check

Each changed line of the diff of a step is in the position of a fact of Semilla. The step output has one line for this check:

```
  cover: each of the 18 changed line(s) is in a fact
```

- A changed line with no change of the code gets a fact too: a `layout` fact (equal tokens: white space, line breaks, the same items in a new order), a line-ending fact, or a comment fact (category `docs`).
- A line with the mark `!` is a defect of Semilla, and not an error of yours: "! changed lines with no fact: src/a.rs:12-14". The step is stored. Read these lines in the diff, because no fact of Semilla describes them.

## The comments of a changed item

Semilla shows the comments of each item that your step changes: its docs, its leading comment, and the comments of the nodes on the path to the edit (a statement, a loop, a field). The lines are below the fact line:

```
  ◆ f1 derived: changed literal `10` → `5` at `shop::price/tail/rhs/rhs` [semantics]
      docs of `shop::price`, no edit in this step (src/lib.rs:1): `/// Gives the price with a tax of 10 percent.`
      note: Semilla does not check that a comment agrees with the code. A comment with no edit can be out of date.
  comments: 1 comment(s) of the changed items have no edit in this step
```

- **"no edit in this step"**: the text of the comment is equal before and after your step. Read the comment. If it is not true for the new code, correct it in the next step. If it is still true, do nothing.
- **"changed in this step: see f2"** (also "added", "removed"): your step has an edit in the comment. The fact `f2` shows it. The line does not show the text a second time.
- **"moved in this step: see f1, f3"**: the text of the comment is equal, and your step put it at a different place of the item. The facts show the removed line and the added line.
- **"comment that was above the removed code at old line N"**: your step removed the code below the comment, and the comment stays. Check that it is still at a correct place.
- A long comment is a block: the head line ends with `:`, and each line of the comment follows with the mark `| `. The text has no cut.
- A comment shows one time, with the first fact of its item in the output.
- The line `comments: N comment(s) …` gives the count of the lines with the mark "no edit in this step". The step output, `status`, `tag`, and the review show it. No line shows for the count 0.
- **A comment with no edit is never a reject.** It needs no fact, no reason, and no option. It is not in the remaining diff (a comment edit is syntax only).
- Semilla does not check that a comment agrees with the code. It compares only the text of the comment in the two trees.
- A new item, a removed item, and a step with only a docs edit give no such line.

## The optional claims

A claim says a property that the diff does not show. If it is false, the step is rejected. A property claim (each claim of the table) reads the compiled code of the step. Each example below runs in the tests (`crates/semilla/tests/e2e.rs`).

| Claim | Example | Result |
|---|---|---|
| `tested-by` | `--claim 'tested-by shop_core::cart::sum_wide test=wide'` | `verified (mir)`: the test calls the function on each path to its normal return. `verified (partial)`: the call is under a condition, in a loop, or after a possible exit. The scope line gives the cause |
| `no-panic` | `--claim 'no-panic shop_core::cart::share'` on `total / n` | `refuted: implicit panic sites: division by zero …` |
| `no-unsafe`, `no-io` | `--claim 'no-io shop_core::cart::sum_wide'` | `verified (mir)` |
| `calls-only` | `--claim 'calls-only shop_core::cart::save calls=["std::fs"]'` | `verified (mir)`: each call to another crate is under a path in `calls`. Calls to `core` and `alloc` are always allowed |

- The claim `rewrite-pattern` is gone: state the pattern as a fact of the step, `--same 'rewrite FROM => TO'`. A stored session with the claim still reads.
- The claims `rename` and `move-item` are gone. The command says: "the claim `move-item` is gone: Semilla derives each rename and each move …". `semilla ops` lists the claims. The anchor of a method of a trait impl is `<Type as Trait>::method`: `--claim 'no-unsafe shop_core::cart::<Weight as core::convert::From<Kilos>>::from'`. If a name matches no item, the message lists the nearest names.
- An entry of `calls` matches full path segments: `std::fs` matches `std::fs::write`. If entries are missing, the claim is refuted, and the `run again:` line has the complete list. Use it only if the function must make these calls.
- Semilla does not run tests, and it does not check what a test asserts. It does not follow a call through a trait object or a function pointer. Do not change an honest test to get `verified`. A property claim examines the local code that can run from the function. The result gives the scope: "examined: 3 local bodies (1 through trait impls, 0 drop bodies); not examined: …". Something "not examined" gives `verified (partial)`. A refuted `no-panic` claim gives the route to a site in a different item: "the route to `semver::parse::<Comparator as FromStr>::from_str`: `semver::eval::matches_req` → a generic function of a different crate → each trait impl of `semver::Comparator` → `semver::parse::<Comparator as FromStr>::from_str`".

## The equal-MIR check

Semilla starts the solver only for a claim of your intent file (design 84). Each changed body with no claim gets only the equal-MIR check: the MIR of the two versions is equal after the rename map of the step, no callee can change (a callee that the step changes, or a body that calls one, also through more calls), and each constant that the body names has the same values. The line of the body in the step section ends with "equivalent (proved by equal MIR)" or "MIR changes" ("MIR changes (the same MIR text; a changed callee: `shop::mid`)" when only a callee changes). The check needs no solver and has no budget.

A step with no claim never says "not decided", "different" with an input, or "suggested test" for a body: these are results of the solver, and only a claim gets them. Each body with "MIR changes" and no claim has one line in the section of the changed bodies, with a claim template:

```
  changed bodies: 1 equal MIR, 0 explained by claims, 2 MIR changes with no claim
    MIR changes with no claim: `shop::half` (src/lib.rs:6): the full compare: `#[same(shop::half)] fn half_same() {}`; a difference: `#[change(shop::half)] fn half_change(x: u32) -> bool { … }` or `#[different(shop::half)] fn half_different() -> bool { … }`
    MIR changes with no claim: `shop::grow` (src/lib.rs:9): the claim template of the node n5 of the AST map (semilla expand --step 0)
    equal MIR: `shop::quiet` (src/lib.rs:5)
```

- **To ask for the full compare of an item**, put the empty claim in your intent file: `#[same(shop::half)] fn half_same() {}`. Semilla then runs the full equivalence check of the item with the solver (the tries, the models, the inlining of the changed callees): the claim is `proved` ("equivalent by SMT"), `false` (an input, the two outcomes, and a suggested test), or `claimed` (the cause).
- **To state a difference**, write the body of the `#[change]` or the `#[different]` form in place of `…` (see "The intent file").
- An item whose signature changes gets the property form of the claim in place of the empty claim. An added or a removed body gets `#[new]` or `#[removed]`. A line that names a node of the AST map ("the claim template of the node n5") has its template in the full text of the step (`semilla expand --step N`): one template for the item.
- **Each printed template passes `semilla intent check`** (design 87): before the step prints a template, Semilla checks it with the check of `semilla intent check`, with `true` in place of `…`. Each template of a step has its own function name (`fmt_same`, `fmt_same_2`), so you can copy each template of a step into one intent file.
- **`no template: CAUSE`.** A template that the check rejects is not printed: the line has `no template:` and the first error of the check (`no template: error[E0425]: cannot find type `HashMap` in this scope`). A line can keep one form and lose another (the full compare, but no `#[change]` form). A body that no path of the intent language can name (a body that the compiler makes, an item in a test target, an impl on a type with no path) has `no template:` with the cause. Write the claim by hand, or claim the items that it changes.
- The names of a template come from the compiler data of the two trees (the name record): a method of an impl of a trait or of a derive has the qualified path `<shop::Cart as core::clone::Clone>::clone`; a method of a generic impl has the path of the type with no arguments (`shop::Table::get`); a type of another crate has its written path, or else its definition path (`core::cmp::Ordering`).
- A scope path with generic arguments or an empty part (`shop::Table::<V>::get`) is the error `S0113` of Semilla, with the path to write. An internal error of the compiler is the error `S0121` at the place of the claim, with no text of the panic.
- The fact of a body with two edits or more gets the result of each edit alone (a variant tree with only that edit): "equivalent alone (proved by equal MIR)" or "MIR changes alone".
- The results of the solver in the rest of this guide (a proof by SMT, `different`, `not decided`, a suggested test, a loop, a closure) are the results of a claim on the item.

## The compiled check

Each step builds the two trees and compares the compiled code (MIR): Semilla has one mode (design 83). It needs the nightly tool chain of the driver of Semilla and each dependency in the cargo cache. A fact has a compare result after the category: `[semantics · code different]`. The result line of `tag` counts them: `result: accepted · 3 steps · 4 facts: 2 code different, 2 code equal · 0 claims`. `semilla status --verbose` adds the counts of the MIR map. The compare result is an observation. It is not a verdict. It holds for the checked configurations only: `dev` and `release`, each with the default features, no default features, and all features.

| Compare result | Meaning |
|---|---|
| `code equal` | The edit owns no MIR element that differs, and each element that differs in its bodies has an owner (an other edit). Else each body in the scope of the fact has the same compiled code, in each checked configuration. |
| `code different` | The edit owns a MIR element that differs, or a body has different compiled code and an element of it has no owner, or a body is new or gone. "affected bodies: …" lists the bodies. |
| `no compare` | Semilla made no compare. A note gives the cause: "note: no compare: no checked configuration compiles `shop_app::license::limit`", "note: no compare: Semilla does not compare the code of a dependency" (a new version in `Cargo.lock`). |
| `no code` | The fact has no compiled code: a doc comment, a manifest key, a file that no body reads. |
| `pending`, `not checked` | The compiled check did not run yet (only with `--fast`). The command did not check the step (a reviewer command with `--no-build-code`). |

- "The same compiled code" means: the MIR is equal after the map of the renamed and moved names. Nothing more. A swap of two operands, a removed local, and a fold of a constant condition give `code different`. The category `indirect` exists only with this check: the compiled code changes at a place with no edit. Semilla proves a rename or a move with the MIR in this mode; the rules of the forced edits are the same.
- Each MIR element that differs has an owner: the edit at its place, else the edit of a changed definition that the element names (a constant, a type, a field, a signature, an alias, an `impl`, a `use` line), else the edit of a changed local of the same body that the element depends on (`let x: u32` → `let x: u16` owns each element that reads `x`; a temporary follows the element that reads it). A line names the symbols: "through: `shop_core::LIMIT` (2 bodies)". A changed type of a `let` is "changed pattern `x: u32` → `x: u16` … [semantics · code different]", not a rename. A line "branches: the compiled code of this edit changes its branches (0 → 1 branch point(s), 0 → 2 targets)" asks for no reason. The elements with no owner of a body give one fact: "the compiled code of `shop_core::bonus` changes with no edit at its place: `BONUS` [indirect · code different]", with the lines in a note. In a body with no edit, it needs a reason; more than 3 such bodies of a crate give one fact for the crate (the reason key is the crate name). A forced edit with equal code goes under its fact: "bodies with a changed call site and equal compiled code: …". If a body has more edits, its line says so: "affected bodies: semver::eval::matches_caret (with 4 other edits of this body)".
- A mismatch mark shows when a fact of the category `rename`, `move`, `visibility`, `import`, `docs`, or `attribute` has `code different`: "! the compiled code changes: <shop_core::Account as std::fmt::Debug>::fmt". The mark asks for no reason. A derived `Debug` body shows the new name of a type or a field: then the fact is `[rename · code different]` with the mark. This is correct: do nothing. The line "! public API: the compare does not cover the code of a different crate" replaces the short form.
- A note under a fact (`note: …`) gives a limit of its compare result, or the count of the by-name sites of a rename. A note asks for no reason, and you do nothing for it. Example of a condition that Semilla did not check: "note: this body uses `cfg!(unix)`, which Semilla did not check (`shop_core::percent`)". Example of configurations that do not agree: "note: the compiled code is equal in `dev`; different in `release`" (the compare result is `code different`).
- **The build configurations (design 85).** By default a step checks one configuration: `dev` with the default features. The options give other ones: `--release`, `--features a,b`, `--all-features`, `--no-default-features` (one configuration, as for `cargo build`), `--configuration NAME` (it can repeat; copy NAME from an output line, for example `--configuration 'release, all features'`), and `--configuration full` (the two profiles, each with the default features, no default features, all features, and each set of `feature-sets`). The MCP tools `step`, `tag`, `replay_apply`, `results`, and `verify` take the same data as arguments (`release`, `features`, `all_features`, `no_default_features`, `configurations`). The setting `configurations = ["dev", "release"]` of `[workspace.metadata.semilla]` (or `[package.metadata.semilla]`) gives the default list of the repository; an option replaces it. The step keeps its list: `verify`, `review`, `status`, and `tag` check it with the same list. A reviewer command with an option checks with the list of the option, and says so: "! the configurations of the option (`release`) replace the list of each step for this check". A wrong name or a feature that no tree has is one error line (exit code 2) with the names that exist.
- With a list that is not the full list, the step output has the line "checked configurations (target `…`): `dev`". Code that no checked configuration compiles keeps its spotlight, and the line names what checks it: "(`#[cfg(feature = "std")]` at src/lib.rs:3; `--features std` checks it)", "`--release` checks it" for `debug_assertions`, "not on this target" for a condition of the target, or "no option of Semilla switches the condition". One note of the step gives the options: "note: to check the changed code that no checked configuration compiles, add `--features std` to the command (or `--configuration full`)". The line of the conditions that Semilla did not check names the option of the other state: "`feature = "std"` (`--no-default-features` checks the other state)". If no configuration of the list builds before the step, the error names each one with its cause and gives the other names.
- An equal compare that uses two build conditions or more needs each joint state. With the full list, Semilla adds the missing configuration and checks the step again (with a shorter list it adds none, and the note says "To check it: `--features fast`"): "Semilla added the configurations `dev, features fast`, `release, features fast` for a joint state". The limit is 4 added feature selections. If a state is still missing, a note names it and gives the `feature-sets` entry for `[workspace.metadata.semilla]`. A step that breaks one configuration is rejected: the message names the configuration and shows the compiler error.
- For a large project, `semilla step --fast` runs only the syntax phase and runs the compiled check in the background. Then a fact with code has the compare result `pending`. The check runs at once when the step has a claim, or a possible rename or move. `semilla status --wait` waits for it.
- The control flow graph of each body (design 60) and the control-flow map (design 98). The points of the two graphs of a body pair through the MIR alignment of the map of the diff: a point pairs with the point whose MIR elements the alignment pairs with its elements, else it is an added or a removed point. Each graph change goes to exactly one entry: the entry of the node that owns its MIR element (the projection of design 90). A change that the source has no node for (a check, the panic of a check, a point of a macro of another crate, a point whose elements have no owner) has the mark `implicit` and goes to the entry of the smallest changed node that holds its place, else to the entry of its body. A body with no edit has its changes in the section `compiled code that changes with no edit` (its entry there, or a line `body `NAME` (PLACE): graph: … (no entry: no changed node, R98.4-1)`). Each entry of a body with graph data has one line `graph: …` with the words of design 60: "graph: +1 branch (`qty == 0`), +1 bounds check (implicit), +3 arrows, −1 arrow", "graph: same structure: 1 changed condition (`v > 3` → `v >= 3`)", "graph: same graph (the edit keeps the control flow)", "graph: no graph change of its own". Then at most three lines `control flow: …` with the changes and their places, then `control flow: … N more (semilla expand --step S)`. Examples: "control flow: + branch `qty == 0` (src/lib.rs:12): true → return, false → call `price`" (a new branch with its arrows), "control flow: ~ branch `v > 3` → `v >= 3` (src/lib.rs:-13, src/lib.rs:14)" (a changed condition). An entry of a transformation (same code, rename, move, extract, inline, reorder) has no graph change after its check: "graph: no change after the check: the check of the extract explains 12 graph change(s)"; a change at the code that the check does not explain goes to that real edit (R94.1-2). A renamed local in a condition changes the text of the branch and not its MIR: the changed branch is a graph change, and the equal MIR explains it ("graph: no change after the check: the equal MIR at `n0` explains 1 graph change(s)"). The full text (`semilla expand --step S`) lists each graph change with its entry: `g3 + check `bounds: v[i]` (src/lib.rs:4) in `shop::pick`: in f1, implicit`. A body pair with no element table (two checked configurations with two texts) pairs only its entries, and its step line says "no element alignment: the body pair has no element table (R98.1-2)". More lines: "control flow: ~ call `<Food as Tax>::rate` → `<Fuel as Tax>::rate` (src/lib.rs:-9, src/lib.rs:9)" (a changed call target: the callee that the compiled code calls, also for a new receiver type), "control flow: + panic `assert!(x < 9)` (src/lib.rs:4)" (the panic of a macro is one point), "control flow: + graph of `shop::two`: 4 points, 4 arrows (semilla expand --step 0)" (a new body). A fact line shows the short form of a callee (no module part); `semilla status --verbose` shows the full path. A closure has its source text after its name: `shop::total::{closure#1} |x| x.cost() (src/lib.rs:7)`. Design 100 (the rest of the alignment): two equal calls in a new order pair with their own calls, also across code that stays: "control flow: ~ moved call `Vec::<u32>::push` (src/lib.rs:-2, src/lib.rs:3)" and "graph: 2 moved calls, +3 arrows, −3 arrows" (a moved point counts as one graph change). A call pairs with a call of another callee (a changed call target) only in the same place: the same `let`, or the only call between two parts that stay; else it is a removed call and an added call. A call that moves into a closure or out of it has the mark in the graph part of the entry: "graph: +1 call moved in (`helper`), +2 arrows, −1 arrow". A drop of a value with drop glue is a point `drop`: "control flow: + drop `names: std::vec::Vec<std::string::String>` (src/lib.rs:4): → return"; a new or a removed drop goes to the entry of the `let` that declares the value. A change of a body with no edit whose code comes from a macro whose definition the step changes goes to the entry of the changed definition. The step line of a body whose changes a transformation entry explains names that entry and lists only the other changes: "depot::total (src/lib.rs:1): graph changes: explained by f1 (20 graph changes); MIR changes". These lines replace the line `branches: …`. The step section `control flow: N bodies` has one line for each body with an edit or a changed graph: `graph changes: +1 branch, +3 arrows, −1 arrow`, `same structure: 1 changed condition`, `same graph (the edit keeps the control flow)`, `graph added`, `graph removed`, `graph not shown: coroutine` (only for a coroutine body that the driver cannot read before the coroutine transform), and `; no edit in the body` for a body whose graph changes with no edit at its place (a changed macro, constant, or callee). `semilla status --verbose` shows each changed point and each changed arrow. The lines ask for no reason, and you do nothing for them. Read a `graph changes` line of a step that you think keeps the behavior: it tells a changed branch, call, or exit.
- The equivalence of the two versions of each body (design 61). A fact in a body with an edit or a changed graph gets the line `equivalence: …` after its `control flow:` lines: with no claim "equivalence: equivalent (proved by equal MIR)" or "equivalence: MIR changes" (design 84); with an empty `#[same]` claim on the item, the claim line has the result of the full compare, for example "equivalence: equivalent (proved by SMT after inlining `shop::ship`)", "equivalence: equivalent (proved by equal MIR)", "equivalence: different: for w = 20: before returns 5, after returns 15", "equivalence: different in dev: for x = 4294967295: before returns 0, after panics (overflow add); equivalent in release (proved by SMT …)", or "equivalence: not decided: a loop" (the cause). "Equivalent" is a proof for the checked configurations: each input gives the same return value or panic (with the same literal panic message), the same calls in the same order, and the same values behind each `&mut` parameter. "Different" always has a real input and the two outcomes. Each configuration has the settings of its code generation: in `release`, an overflow check of an inlined helper of the standard library (`i32::abs`) is not there, as in the real build, so `if x < 0 { -x } else { x }` → `x.abs()` is equivalent in each configuration. In a body with more than one edit, each fact gets its own result first: "equivalence: equivalent alone (proved by equal MIR); the body: different: …" (the sites of one rename go together), or "not decided alone (the body has 2 edits; …)". The step section adds the result at the end of each body line: "shop::quote (src/lib.rs:1): same structure: 1 changed condition; different (for n = 1, p = 100: before returns 100, after returns 95)". A changed instance of a generic body has a line under the fact that names its type ("control flow: instance charge::<shop::Fuel>: call `<T as shop::Tax>::rate` resolves to `<shop::Fuel as shop::Tax>::rate` (before: the instance charge::<shop::Food>)"), and a changed set of the types that the code converts to `dyn Trait` has a line in the step section. A check or a branch whose operands are all constants is not a point of the graph (`60 * 1000` has no overflow check). `semilla status --verbose` shows the method, the inlined callees, the solver queries, and the time of each check. The check of a step has a time budget (10 s to 60 s, with the builds of the variants). A check that the budget stops says "equivalence: not checked (the budget of the step)", and the step section has one line: "the equivalence check stopped after 12 s: 41 bodies not checked; semilla expand --step 0". A proof by equal MIR needs no solver, so the budget never stops it (design 66.10). The builds of the single edits ("alone") run next to the body checks from the start of the budget, in the order of the configurations: each fact gets its first configuration before a fact gets its second (design 66.11). "not checked alone (the budget of the step)" means that no time was left for the build of that variant. The lines ask for no reason. Read a `different` line of a step that you think keeps the behavior: the input shows the case.
- A sure difference gets a suggested test (design 75). Semilla does not build or run your code: the model gives the input and the outcome of each version, and the line names a test: "different (for x = 4: before returns Some(4), after returns None; suggested test `semilla_test_pick_772ae6`)". The part `suggested tests:` at the end of the step section gives each test: the file and the module where it goes (the module of the function, so it can call a private function and build a value with private fields), the command (`cargo test -p depot semilla_test_pick_772ae6`, with `--release` or the features of the configuration), and the text: a `#[test]` that calls the function with the input and asserts the old outcome (`assert_eq!`, a `matches!` pattern with `_` for each part that the model does not fix, or `#[should_panic(expected = "…")]`). The test passes on the old code and fails on the new code. Add it if you want a test of the change; if the change is a fix, write the test of the new outcome. "no suggested test: CAUSE" means that no assertion can show the difference, for example "the two versions panic, and the model does not give two messages that a test can tell apart". "returns a value" is a value that the model does not fix (the result of a call): the test does not assert it.
- The value of a `const`, a `static`, or an associated constant is a body (design 61.15). An edit of the value is an edit of each of its bodies, also of a const block in it: each gets its line in the step section and its `equivalence:` line ("equivalence: different: for each input: before returns 7, after returns 6").
- "Equivalent" is a statement about the program (design 61.10). A body with the same compiled code and a changed callee is not "equivalent (proved by equal MIR)": the check inlines each changed callee. `status --verbose` shows the body-local result: "body-local: same body code; changed callee: shop::tier".
- The callers of a changed body (design 61.10; design 84: only inside the proof of a claim, and the step has no lines of the walk). Before design 84, a fact whose body changes got the line "reaches: 3 public functions: shop::cost, shop::quote, shop::bill (semilla expand --step 0)", and the step section `control flow:` had the part "reached bodies: N": "shop::cost (src/lib.rs:9): different through shop::tier: for k = 1, n = 1: before returns 4, after returns 5", "shop::base (src/lib.rs:21): equivalent (proved after inlining shop::tier)", "shop::bill (src/lib.rs:17): reached through shop::quote, not decided (…)". Bodies with an equal result fold into one line. The walk stops at depth 4, at 64 checked bodies, or after 20 s (less if the budget of the step is smaller), and says so: "the walk stopped at depth 4: 2 more caller(s) not checked". `status --verbose` gives the chain of each body. If a caller is different and you did not expect it, check the caller.
- A loop (design 61.11). Two loops that pair can be "equivalent (proved by SMT, by induction over the loop)". A difference that a bounded run finds has the mark "(a bounded run of at most 4 loop iterations)". Else: "not decided: the loop bodies differ for a state that Semilla cannot show is reachable; …".
- A cause of "not decided" names the part and its place: "not decided (a closure value: |x| *x > 9 (src/lib.rs:-2))" (a line `-N` is in the old tree). "not decided: the order of the calls changes: shop::log_a, shop::log_b": the same calls run in a different order, and at least one of them has an effect (design 64): a write through a `&mut` argument of the other call's place, an effect on the world (a `static` that can change, a `Cell` or another type with interior mutability, a raw pointer, input and output, a `dyn` call, a callee with no MIR), or a stop (a panic or a loop). A call with no effect is a value: you can move it, and the result stays "equivalent". Two calls that write two different `&mut` places can change their order. Two `push` calls on one `Vec` of integers in another order give "different: for v = &[]: before returns () with `*v` = [1, 2], after returns () with `*v` = [2, 1]".
- A body whose text does not change but that reads a constant with a changed value has a line in the step section (design 64.5): "shop::price (src/lib.rs:4): same graph; reads a changed constant: `shop::RATE` (7 → 6); different (for n = 1: before returns 7, after returns 6)". Check each such line: the change of the constant reaches it. A static with no interior mutability (a lookup table) is such a constant too (design 68.6), and the reader is an affected body of the value fact. Two arrays show their changed elements: "reads a changed constant: `shop::TABLE` ([2] 3 → 9 (1 of 8 elements differ))", and a different result of two arrays: "different (for each input: before and after return arrays that differ at [2] 3 → 9 (1 of 8 elements differ))".
- The bodies of one item are one unit (design 71.2): the item, its closures, its constant blocks, and its `async` blocks.
- A coroutine body (an `async fn`, an `async` block, an `async` closure) has the graph of its source, before the coroutine transform of the compiler (design 76.2). Each `.await` is one point `await` with the text of the expression: "control flow: + await `get(v).await` (src/lib.rs:7): done → return" (an added `.await`), "graph changes: +1 await, +1 call, +3 arrows, −1 arrow". The equivalence check of such a body says "not decided: a coroutine body": read the graph lines. A point that moves from one body of the item to another is a move, not a new point: "shop::pick (src/lib.rs:1): graph changes: −1 call, +3 arrows, −2 arrows; moved in from `shop::pick::{closure#0}`: 1 check, 1 panic", and below the fact "control flow: moved check `bounds: v[i]` (src/lib.rs:2) from `shop::pick::{closure#0}`: …". The line of the item names a worse result of a nested body: "…; not decided (…); with its nested bodies: different in `shop::F::{closure#0}`". "not decided: Semilla has no form of this body (…)": Semilla could not read the body; the build result does not change.
- Closures (design 66.2). A closure is a value: its captures and its body. A call of a closure runs its body, also in a small helper of the standard library (`Option::map`, `unwrap_or_else`), so `o.map(|x| x + k)` → `match o { … }` is "equivalent". A closure that a call does not inline is equal to the other version only if Semilla proves the two closure bodies equivalent: "equivalent (proved by SMT and equivalent closure bodies `shop::f::{closure#0}`)". A closure that captures by `&mut` writes its place, so two calls in another order are not equivalent; a closure that captures a `Cell` is an effect. A closure behind `dyn Fn` is an unknown callee. "not decided: a raw pointer" after an `iter()` of a slice: the iterator of a slice is not in the model yet.
- A generic or associated constant (design 66.3) has one value in the two versions only if its definition and each item of its value do not change. Else: "not decided (a constant that the compiler does not evaluate here changes: `shop::Grid::<T>::ROWS::<T>` (changed: `shop::unit`))", and a body that reads it has the line "reads a changed constant: `shop::Grid::<T>::ROWS` (definition #7bc0… → definition #38eb…)". Check that the change of the definition is what you want for each reader. A part of the definition that Semilla cannot compute (more than 48 items, a chain of trait constants deeper than 4, a local item with no MIR) is never equal to the other version (design 66.10). Semilla does not know if such a constant changes (design 66.11): "not decided (a constant that the check cannot compare: `shop::Big::<T>::FAR::<T>` (the limit of the digest))", and the step line says "reads a constant that the check cannot compare: `shop::Big::<T>::FAR` (the limit of the digest)". The line shows in each step that checks the body, also with no change of the constant. Read the body and the definition. "reads a changed constant" means two known values that differ.
- The first try inlines the small helpers of the standard library (design 66.4): the method text of a proof can name them ("proved by SMT after inlining `core::num::<impl u32>::wrapping_add`"). A cause "(only the changed callees and the small helpers of the standard library inlined)" means that the difference depends on a call that Semilla does not inline.
- Expanded code is code (design 63). The check compares the expansion of each macro call before and after the step with the same compare as the code that you write: a changed expansion gives the normal facts, with the call and its place. The line goes under the fact that causes it (a changed macro definition, also through a different macro that calls it; an edit in the input of the call; for a derive, an edit of the type): "expansion: `fee!(v)` at `shop::price/tail` (src/lib.rs:4): expansion changed: changed literal `10` → `12` at `expansion/lhs/rhs` [semantics]", "expansion: derived `PartialEq` of `shop::Point`: expansion changed: added operand `&& self.z == other.z` at `shop::<Point as ::core::cmp::PartialEq>::eq/tail` [semantics]". Equal changes of one macro fold: "expansion: 4 calls of `bump`: expansion changed: changed literal `1` → `5` at `expansion/rhs` [semantics]: `shop::a/tail`, `shop::b/tail`, `shop::c/tail`, and 1 more (semilla expand --step 0)". A line goes under one fact only: the first fact that causes it; the line names the other causes: "… (also the change of f2, f3)". A changed file that the code of the call reads (`include_bytes!`, `include_str!`) is a cause: "the code of the call reads `data/a.txt`, which the step changes". A call whose definitions and input are equal, and whose expansion changes only in values that the compiler or a proc macro makes at the call, says so and names the source (design 65): "only the context of the call changes: the line of the call", "… the module path of the call (`module_path!()`)", "… the environment variable `CARGO_PKG_DESCRIPTION` (`env!("CARGO_PKG_DESCRIPTION")`); changed code `a shop` → `a small shop`", "… the file `notes.txt` (`include_str!("../notes.txt")`); changed code `nine` → `ten`", "… the line of the call (`depot::here!(1)`)" (a proc macro that reads its span), "… a value that the macro makes at the call (`#[test]`)". A source of data (a file, a variable, the module path, the output of a proc macro) adds the changed text. Such a line goes only under an indirect fact of its body, under the fact of the read file, or only in the step section. A changed proc macro of your workspace owns its calls: "from `proc macro depot::here` (depot/src/lib.rs:4)". A call that a macro with no expansion of its own makes names the call in your file: "`make!{@inner …}` from `sum!(1, 2)` at `depot::total/tail` (src/lib.rs:12)". A changed definition whose calls all keep their expansion gets the proof line "expansion: each of the 2 calls that use `add!` has an equal expansion" (for example a renamed metavariable). The step section `expansions: 3 changed, 1 added, 12 equal` lists each call; `semilla status --verbose` has each one with its facts and its cause. A body line of the step section with "no edit in the body" at a changed expansion names it: "…; the expansion of `fee!(v)` changes (semilla expand src/lib.rs:4)". The lines ask for no reason. Each macro call has an expansion record, also a macro of the standard library (`format!`, `println!`, `assert!`, `vec!`, `#[test]`): a changed, an added, or a removed expansion shows, and an equal one is only a count in the section. An expansion that the printer of the compiler cannot print (design 66.11, for example a tree deeper than 1000 levels) is not known, and it is never equal to the other version: "`depot::deep!()` at `shop::total/tail/lhs` (src/lib.rs:6): expansion not known: not known: the printer of the compiler cannot print a tree deeper than the limit of the driver". The line shows in each step, also with no change of the call: read the macro and its input.
- The facts take each name, visibility, `cfg` state, `unsafe` state, impl identity, and trait relation from the name record of the compiler that the same build writes (design 70). A step with no record says so in one line: "names from the text: CAUSE". Then the facts use the text rules of the earlier batches: for example, the field of a private type can get "the public API can change", and an impl whose trait path changes from `std::` to `core::` is a removed and an added impl.
- A member order change of a type with a derive or an attribute macro needs a reason (design 65.3). With the expansion records, it needs none when each derive and each attribute macro of the type makes the same code in the two versions (design 65.9); the fact has the note "the member order needs no reason: each macro of the type (`Marker`) makes the same code in the two versions". A type with `#[repr]` or `cfg_attr`, an enum whose implicit discriminant values change, and a changed expansion keep the spotlight. A new order of the derives (`#[derive(Debug, Clone)]` → `#[derive(Clone, Debug)]`) needs no reason. An attribute macro that moves across a derive needs one: "an attribute macro moves across a derive (`#[depot::tag]`, `#[derive(Debug)]`): the macro gets the item before the derive or after it, so the input of the derive can change".
- A macro of a dependency (design 65.10): its changed expansion goes under the fact of the package in `Cargo.lock` when the version, the source, or the checksum of the package changes ("from the package `depot` (1.0.1 → 1.0.2 in `Cargo.lock`)"), and the equal calls of each of its macros are one count line under that fact: "expansion: 12 expansions of `derive depot::Rows` stay the same". With the same entry in `Cargo.lock`, an edit in the input of the call owns the line as for each other macro.
- The owner of a derived line (design 73): each line that Semilla derives from the compiler data (a changed expansion, a reader of a changed constant or static, an affected body, an indirect change) goes under the facts of the changed inputs that reach it: the item at the place of a changed macro definition (or the fact of its file, also a file of a path dependency that is not a member), the input of the call, a file that its code reads (also with `include!`), the entry in `Cargo.lock`. A line with no such fact says why: "no changed definition, no changed input of the call, and no changed file that its code reads" only when Semilla has the hash of each input; else "the cause is not known: Semilla does not see …" with the inputs that it did not see (a macro in a file that the build makes, a file outside the tree, the input of a call with no place). Give the cause as the reason of the spotlight, if the step has one.
- A body that reads a static with interior mutability (an atomic) whose initial value changes has the line "reads a static whose initial value changes: `shop::COUNT` (A → B) (the check reads the static from the world)" and it is an affected body of the value fact (design 73.2). An indirect change in a body with an edit, when the step changes no other input of the body, names the place of the edit: "the cause: the edit of this body at src/lib.rs:6".
- A changed expansion with a text over 50 kB gets no facts of the expanded code. Its line gives each changed line with its line number, the sizes, and the command that prints the full text (design 71.1): "the text is too large for the fact rules (over 50 kB): `219, 226, 233,` → `219, 77777, 233,` (line 425) (a large text: 883 → 883 lines, 67.0 kB → 67.0 kB; 1 changed part; the full text: semilla expand src/lib.rs:7)". Run that command to read the full diff. A call that only moves (the line of `#[test]` after an edit above the test, also with an edit in the body of the test) has no line under a fact: the step section has one line for the calls of the macro ("2 calls: expansion changed: `attribute macro test` (crate core): only the context of the call changes: …").
- A macro call in an `impl` block lists the methods that it makes: "added macro call `field_get!(total, sum)` (makes: `pub fn Cart::total`)".
- A text that a name list of the language decides says so, and it names the rule of the compiled mode (design 65.4): "added macro `matches` (it replaces the standard macro `matches!`; each call in its scope: `demo::f`; a name list of the language decided it (the macros of the standard prelude); the compiled mode reads the definition of each call from its expansion record (R65.2-1))". The spotlight of a new `impl Drop`, `Deref`, or `DerefMut` names the list too.
- `semilla expand PLACE` prints the expansion of each macro call at a place, before and after the step, with a line diff. `PLACE` is `FILE:LINE` (`FILE:-LINE` for the old tree), an item path, or a macro name with `!` (each call of the macro, also each call of a macro whose expansion calls it). The default step is the working tree against `HEAD`; `--step N` takes a step of the session (a stored step, or the last step that Semilla did not store), and `--commit REV` a step of the note of a commit. With no `PLACE`, the command prints the full text of the step (design 76.1). `--before` or `--after` prints one side, and `--full` prints each line (the default cut is 200 lines). The command reads the compiled records; it builds them only if the cache has no record of the two trees. Example:

  ```text
  $ semilla expand 'base!'
  `fee!(v)` at `shop::price/tail` (src/lib.rs:4): expansion changed
    definition: `macro_rules! fee` (src/lib.rs:2); uses: `base!` (src/lib.rs:1)
    --- before
    +++ after
    - (v + 10) * 2
    + (v + 12) * 2
  ```

  `semilla review --md FILE` has the section "Macro expansions": a part for each changed expansion with the call (a link), the definition, the facts, and the diff of the expanded code (equal changes fold; a long diff has a cut that points to `semilla expand`).
- The check builds the code in a sandbox with no network. If a dependency is not in the cargo cache, run `cargo fetch`. A changed manifest needs a new `Cargo.lock` in the same step: if the command says "`Cargo.lock` does not agree with the manifests", run `cargo update --workspace --offline`.

## When a reason is necessary

A fact in the spotlight is a proposal: the step is accepted, and the line `! spotlight: CAUSE; it needs a reason: --reason 'ANCHOR=…'` names the key. Give the reason with `--reason 'ANCHOR=TEXT'`, with `semilla fact --step N --reason 'ANCHOR=TEXT'` on a stored step, or with `s.reason_for("ANCHOR", "TEXT");` in the intent file. The reviewer reads the reason; Semilla does not check it. A compare result never asks for a reason. A spotlight of Rust code takes no reason (R130-18): its line has no `--reason` advice, the form of the edit that its proposal prints confirms it, and a reason with its key is removed (the step keeps no text). For each other fact, the anchor is the one that the spotlight line prints: `--reason 'Cargo.toml:profile.dev.overflow-checks=the benchmark needs it'`, or `--reason 'ci.sh:=the CI runs it'`. A reason with no text is not accepted. The spotlights (a reason applies only to the ones that are not on Rust code):

- an attribute outside the allow list (`doc`, `allow`, `warn`, `deny`, `forbid`, `expect`, `must_use`, `inline`, `cold`, `deprecated`, `derive`, `rustfmt::`, `clippy::`, `diagnostic::`). So `ignore`, `should_panic`, `cfg`, `path`, `repr`, `no_mangle`, and each proc-macro attribute need a reason. A new item also allows `#[test]` and `#[cfg(test)]`;
- a manifest key outside the allow list (`package.version`, the descriptive `package` keys, a version change of a registry dependency), and each key of a cargo or rustup configuration;
- a file outside the allow list (`*.md`, `*.txt`, `LICENSE*`, `COPYING*`, `NOTICE*`, `CHANGELOG*`, `AUTHORS*`, images), a file mode, a symbolic link, a submodule; a Rust file that Semilla cannot parse ("Semilla cannot parse this file: …"; the other files get their usual facts);
- a build script (the form of its edit, or `s.new_construct`: a build script is Rust code); a file that the code reads at build time (`include_str!`, `include_bytes!`, `include!`); a build input or a changed `macro_rules!` definition that changes bodies with no edit of their text: `--reason 'k::tests::t!=<why>'`;
- inactive code: "inactive code: no checked configuration compiles the changed code (…), so Semilla did not compare the edit". The fact has `no compare`. A file that no checked configuration compiles has one spotlight, and its key is the file: `--reason 'crates/shop-core/src/win.rs=<why>'`. Each edit of the file keeps its fact: "changed literal `1` → `0` at `socket2::sys#1::set_nonblocking/S0/init/then/tail` [semantics · no compare]";
- a changed literal with a new character outside ASCII (`"µs"` → `"μs"`); an `unsafe` or `extern` qualifier; an order change in a type with `#[repr]`, a derive (any name: `Debug` prints the fields in order), or an attribute macro; a file of a kind that no tool reads (`.txt`, `.md`) when the code reads it at build time ("a file that the code reads at build time (in `src/lib.rs`)"); a package key that the code reads with `env!("CARGO_PKG_…")` ("a package key that the code reads at build time (`CARGO_PKG_DESCRIPTION`)"); a removed argument with a side effect;
- a hand-written trait impl that replaces a derive; a new or removed `Drop`, `Deref`, or `DerefMut` impl; a rename of a type with a derive other than `Debug` (the anchor is the old name);
- an indirect change with no known cause, or code that Semilla does not see (generated code).

## A large step

- A step of the size of a pull request (500 to 800 changed lines) is a usual step. The text output puts the facts in this order: a build code change; each body edit (with `code different` first); each declaration, added item, and removed item; each other code fact; the manifest facts; the docs facts, the file facts, and each other fact with no code. A fact keeps its number: `f6` can come before `f1`.
- One reason can cover each open spotlight of one kind in the step: `--reason 'kind:KIND=TEXT'`. For a kind with 4 open spotlights or more, the line of each proposal of the kind prints the kind reason: ``to confirm it: `s.reason_for("kind:inactive-code", "");` ``. Each covered spotlight says so: "reason (key `kind:inactive-code`; one reason covers 26 spotlights of the kind inactive-code)". The reason of an exact key goes first. The kinds: `cfg-attribute`, `new-attribute`, `changed-attribute`, `inactive-code`, `indirect-change`, `changed-macro`, `build-input`, `build-setting`, `manifest-key`, `package-setting`, `new-dependency`, `dependency-features`, `dependency-setting`, `other-file`. A changed file of build code needs its own reason.
- A spotlight line that is equal for a run of facts shows one time, after the last fact: "spotlight of f1 to f4: …". No list line has more than 500 characters: a cut names the command of the full text, "`semilla expand f3 --step 0` shows the full line" (a line of a fact) or "`semilla expand --step 0` shows the full line" (each other line). A cut keeps each result word and its configurations: it hides items of a list of code names first (the inlined callees of a proof). A fact line is never cut. A text that many facts have shows one time, at its first fact: "(the same text for f10 to f39)" or "(the same list for f10 to f39)". Each other fact says "the same text as f10" or "the same list as f10". The diff of a manifest file shows one time, after the last manifest fact of the file. A "build input" spotlight shows five causes, then "and 25 more (`semilla expand --step 0` shows each cause)". A fact shows its full text. A text of more than 80 characters, or with more than one line, goes in a block below the fact line: the line has the reference `[1]`, and the block starts with `[1]`.
- A feature that only one tree has gives no compare for its configurations, and the step does not fail: "! configurations `dev, features serde1`, `release, features serde1` are not checked: only the code before the step has the feature `serde1`. The code after the step has no such configuration: no compare". Changed build code makes a cache entry of 500 MB or more for each tree. After each step, Semilla removes the entries that no stored step uses, and it keeps the 4 newest of them. `semilla cache --clean` removes each such entry: "removed 4 entries of the build code cache that no stored step uses: 4 kB freed".
- The time to expect, from ten real crates with 300 to 1700 changed lines of Rust code: the first run takes 0.5 to 23 s with an empty cache; the `cargo check` of the two trees uses most of the time. After an accepted step, `semilla review --md` takes less than 1 second.

## The results and the actions

| Result | Action |
|---|---|
| `accepted` | Nothing. The result is final. |
| `rejected … needs a reason` | Run the printed command with the `--reason`. |
| `rejected …`, then `✗ build check: fails …` | The code after the step does not build. Correct the code and run the step again. |
| `not stored … the build check cannot run on this machine` | Correct the environment (the cause is in the message), then run the printed command. |
| `build check: no new failure found …`, then `! build check: the target …` | The step is stored. A target does not build, and Semilla did not check a new error in it. Read the line. If your step made the error, correct it in the next step. |
| `build check: not run …`, `! build check of step N: …` | Nothing. The reviewer reads the line. |
| `✗ fact a2 of the agent is false: …` | The tag does not agree with the edit that Semilla sees. Read the lines "Semilla sees: …" below the fact. Correct the fact, or run the printed command (it has no false fact). Do not change the code to make a fact true. |
| `remaining diff: H hunk(s), L of T changed line(s)` | The step is stored. Read each hunk of `semilla remaining --step N`. Add the statement of each hunk that is a part of your intent to the intent file, check it with `semilla remaining --intent FILE`, then store it with `semilla fact --step N --intent FILE`. |
| `refuted` | The claim is false. Run the printed command (without the claim), or fix the code. |
| `malformed` | The anchor or an argument is wrong. The message names it. A `tested-by` test must have `#[test]` and no `#[ignore]`. |
| `the claim … is gone` | Run the command again without the claim. |
| `note: …` or `! the compiled code changes: …` | Nothing. The reviewer reads the line. |
| `control flow: …` | Nothing. The reviewer reads the line. If you expect no change of the control flow, check the body that the line names. |
| `graph: …` | Nothing. The line gives the graph changes of the entry (design 98). If a real edit says `graph: +1 branch …` and you expect the same control flow, check the code of the entry. A change with the mark `implicit` comes from the compiled code (a check, a macro of another crate). |
| `… (a pair by similarity (0.86))`, `… a pair by the source order` | Nothing. Semilla paired an old thing and a new thing (a moved statement, two twins, two macro calls, two closures) with no identity and no equal text (design 72). If the two are not one thing, state the change with `--change`. |
| `moved match arm …`, `added match arm …`, `removed match arm …` | An arm of a `match` moves, comes, or goes. Arms pair by their pattern and guard, so each changed part of an arm keeps its own fact ("changed literal `10` → `11` at `…/S0/arm[0].body`"; the place is the place before the step). The order of the arms is a part of the meaning: state a move with `--change`, or with `--same` if no value matches two of the moved arms. |
| `expansion: …` | Nothing. The reviewer reads the line. If you expect no change of the code that a macro makes, run `semilla expand PLACE` for the call. A line "the text is too large for the fact rules (over 50 kB): …" has no facts of the expanded code: run the `semilla expand` command of the line. |
| `… the cause is not known: Semilla does not see …` | Nothing in the code. The line names each input that Semilla did not see (design 73.3). If you know the cause (a build script that writes the macro, a file outside the tree), give it as the reason of the spotlight of the step. |
| `(a large text: …; the full text: semilla expand fN --step S)` | Nothing. The line shows the changed part. Run the command of the line to read the full text. |
| `names from the text: …` | Nothing. The step has no name record of the compiler, so some facts can have an extra API note or a removed and an added impl. Run the step with the build check to get the record. |
| `docs of …, no edit in this step …`, `comments: N comment(s) …` | The step is stored. Read each such comment. Correct a comment that is not true for the new code in the next step. |
| `error: … no change since the last step` | Edit the code first. |
| `! build code changed in step N: …` | Give the reason. Each result `code equal` and each verified claim from step N on has the mark `(with the build code of step N)`. If possible, put the build code change in its own step. |
| `! the build ran with no sandbox: …` | A limit of the build sandbox is missing on this machine. The result stays. Do nothing for it. |
| `tag` rejects | "result: rejected" is the first line, then each reason with its step, then the exact commands of the fix. Run them in order. Examples: `commit … has no step`, `the commit HEAD does not have the changes of the last step` (run `git add -A`, `git commit --amend --no-edit`, `semilla tag`), `an edit after the last step has no step`. |
| `the note does not agree with the step refs` | Someone changed the git note or the step refs after `tag`. Do the change set again. |
