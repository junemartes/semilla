# Semilla: the agent guide

Semilla gives the reviewer a semantic diff of your work, so that a human reviews the code fast.
You edit the code with your own tools. For each step, you write the tree intent file: the
transformations that make the old syntax tree into the new one. Semilla checks the file against
the two trees, builds the code, and compares the compiled code. The rest is deterministic.
JavaScript, TypeScript, and Python files get the check of the trees only: no build and no judgment
([rules](../crates/semilla-transform/GUIDE.md#javascript-typescript-and-python)).

For a pull request to Semilla itself, write its numbered intent after the implementation.
Read the rendered review, revise the intent, and register it against the merged trees.
Follow the [PR dogfood workflow](../crates/semilla-transform/tests/dogfood/README.md#review-each-pull-request-and-keep-its-final-intent).

Give each step an observable effect. State when it happens, what changes, and relevant failure cases. Keep an announcement separate from the implementation. For a refactor, follow removed code to its new owner and name what stays the same. Check the quality notes for possible moves and for edits hidden by whole files. The [writer guide](../crates/semilla-transform/GUIDE.md) shows how to record the exact transfers.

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
- Write only what changes. An equal definition removed by one statement and added by another
  is `COARSE`: state its move. Equal text written on both sides of a replacement is explicit
  context; it is not itself a `COARSE` error. A hole must stand for code that stays;
  `HOLE:` refuses a hole over a change. Give each statement a short reason in its `step "…"` text or in a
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
- Similarity warnings name code that may have moved or been copied. State that relation, or
  confirm the warning with `unlike THING: "reason"` at its statement. Open warnings do not
  reject a normal step; the standalone checker can require none with `check --deny-warnings`.
- The judgment of each statement (`status --wait --verbose`) is by the compiled code: `no code`,
  `N bodies: A with equal compiled code, B with a compiled difference`, and the map check. A
  compiled difference belongs to the statement with a pair in its body. Each graph change
  prints once, under its first owner; `(with [S])` names other owners. Changes outside the
  changed lines and changes under no printed statement are shown separately.

## Check and refine an intent before the build

Build `spike-transform` with `cargo build --locked -p semilla-transform --bin spike-transform`.
Give it directories containing the old and new trees and the intent file:

```sh
spike-transform check OLD_DIR NEW_DIR step.intent
spike-transform review OLD_DIR NEW_DIR step.intent
spike-transform refine --trials 40 OLD_DIR NEW_DIR step.intent refined.intent
spike-transform check --deny-warnings OLD_DIR NEW_DIR refined.intent
```

To inspect control flow, run `semilla intent review --flow OLD_DIR NEW_DIR step.intent`.
Use `--step 2` to see the second intent step. The checker still replays the whole file.
Add `--html review.html` to write an offline report with all steps and start at that
selection. Choose a new output path outside the two source trees.

`check` is deterministic. It can prove a finer form for a `COARSE` answer, but it does not
try the hole converter or the better forms of quality notes and similarity warnings.
`refine` tries finer forms, holes for kept code, shared rewrites, and moves that close similarity warnings.
It writes only forms that its check proves. The bound counts applies of the intent file
across the whole run, not seconds; a check already started can finish past the bound.
The final line reports forms written and candidates not tried. Run it again to continue,
and read the resulting intent and review before using it for a step.

The [writer guide](../crates/semilla-transform/GUIDE.md) gives the forms and their limits.
These commands check the mapping only. `semilla step` also builds and compares the code.

## The build check

Each step builds the two trees in each checked configuration. This build is also the build
check of the step. A step that does not build is not stored: correct the code, then run the
step again. A target that did not build before the step does not reject the step: the output
says "no new failure found". `semilla cache --clean` removes the build folder of the check.

## Browse the intent library

From a checkout with the Semilla history and the [upstream repositories](../crates/semilla-transform/tests/upstream/README.md),
build the reviewer and start the read-only server with Python 3.11 or newer.

```sh
cargo build --release --locked -p semilla --bin semilla
python3 scripts/intent-browser.py
```

Open [the library](http://127.0.0.1:7381/) and search by PR, repository, title or commit.
Each review has its own URL. **Intent file** opens the exact input. The first visit
extracts the two pinned trees into a temporary directory and runs the reviewer.
The server keeps up to 512 MiB of each kind of result. It runs at most two reviews
at once, and it gets the names of one review at a time.

The server reads both `list.tsv` files on startup. The upstream checkout uses
`crates/semilla-transform/tests/upstream/repositories` by default. Repeat
`--repos DIRECTORY` to use other directories of bare repositories. The original intent
remains readable when a commit is missing. Restart after adding catalog entries or
rebuilding Semilla.

To share with devices on your tailnet, use
`python3 scripts/intent-browser.py --bind "$(tailscale ip -4)"` and open the same port
on that address. Devices with access to this port can read the pinned sources and
intents. The server has no separate login.

To look up the definition, the type and the uses of a name, install the language
server of each language that you review and start the library with its absolute path.
A language with no variable has no symbols. This feature needs Python 3.11 or later.

| Language | Server | Variable |
|---|---|---|
| Rust | rust-analyzer | `SEMILLA_RUST_ANALYZER` |
| JavaScript, TypeScript | the compiler `tsc`, version 7 or later | `SEMILLA_TSC` |
| Python | [`ty`](https://docs.astral.sh/ty/), tested with 1.5.0 | `SEMILLA_TY` |

```sh
rustup component add rust-analyzer
export SEMILLA_RUST_ANALYZER="$(rustup which rust-analyzer)"
npm install --global typescript@7
export SEMILLA_TSC="$(command -v tsc)"
uv tool install ty
export SEMILLA_TY="$(command -v ty)"
python3 scripts/intent-browser.py
```

The first symbol lookup loads the sources of one language of the selected Git revision
into a temporary directory. The library runs one server at a time and removes the
snapshot after five idle minutes or when you change the revision or the language. The
browser caches recent lookups. Offline reports still provide source and call links.

The library writes the project description of each server. A server reads the sources and
each `package.json`, and no other configuration of the reviewed code. No server installs a
package or runs the code:

- **Rust**: the local crates, from the manifests.
- **JavaScript, TypeScript**: the path aliases of each `tsconfig.json` or `jsconfig.json`
  in their own folder, and the packages of the repository from each `package.json`. The
  output of a build is not in Git, so the import of a package leads to its `src` folder.
- **Python**: the import roots, from the folders with an `__init__.py` and from each `src`
  folder. When two roots have a package with one name, such as `tests`, a lookup in one of
  them does not read the others.

External dependencies, the standard library, generated code, conditional compilation and
procedural macros can leave results incomplete. In a file with `module.exports`, the
definitions are complete, but TypeScript can miss the uses in other files. When an import
has no target in the revision, TypeScript gives the import itself as the definition.

### Read the graph page

Each review of the library opens the graph page. `semilla review` and `semilla ui` open the same
page for a recorded change. To write the page as one file that works with no server, use
`semilla review --graph FILE` or `semilla intent review --graph FILE OLD NEW INTENT`.

- The map shows each changed item and the items near it. Drag to move, and pinch to zoom.
- Tap an item to open its card. **Flow** shows the decisions, the loops, and the exits with less
  text. **Code** shows the exact text. **File** shows the full file.
- Use the arrows of the card to go to the next change or to the previous change.
- Tap a name to see its type, its signature, and its documentation. Tap it again to open its
  definition. The arrow at the top goes back.
- The page opens before rust-analyzer is ready. Names and types come later, and your place stays.
- `--no-analyzer` makes the page without names and types. `SEMILLA_RUST_ANALYZER` names a
  different program.

rust-analyzer runs in the sandbox of a check build. If the machine has no full sandbox, or with
`--no-build-code`, it runs no build script and no procedural macro. The menu of the page says so.

### Navigate the statement report

**Statements** in the menu of the graph page opens the report by statement. In the review of a
recorded change, this link has the name **Report**.

- The graph opens by step and statement. Filter a step to focus on its edits
  across files. Open a method to draw it. Close it to hide the flow.
- Choose **Graph this step** for one step or **Step graph** for all steps in
  the filter. Each branch connects a statement to its files, methods and edited
  source lines. Toggle **Changed lines** for an overview. Select a node to jump
  to the corresponding source or control flow. **Whole diff** opens the review
  below the graph, including files without Rust bodies. Methods shared by
  statements appear once per step in that review.
- Choose **Full project** to browse the recorded revision. Search reaches
  declarations inside collapsed folders. Expand a branch with **+** or choose
  **Expand all**. Selecting a method builds its control flow on demand. The
  browser reuses the result on subsequent visits.
- In a method, the call chain follows the receivers in the Rust expression.
  Select a callback to open its own entry, branches and exit in the enclosing
  statement. The graph shows source relationships. It cannot determine when
  an iterator is consumed or how often a closure runs.
- The method preview preserves indentation around checked edits. Green marks
  additions and red marks removals. Select a node to see both full labels.
  A statement edit can preserve all the decisions and exits of the method.
- The method heading shows the enclosing function and its file. In **Flow**,
  select a node to trace its incoming and outgoing branches. Open **Source** for
  surrounding lines and follow a call. **Links** lists possible callers and
  callees by syntax. Use **Back** to retrace your path.
- In the library with a [language server](#browse-the-intent-library), open **Symbols**
  and select an identifier to see its type. Follow a definition, the definition of its
  type or a reference to its source. Select **Before** or **After** to query the
  corresponding revision.
- Choose **Explore structure** to find Rust declarations by name, kind, file
  or change. Follow the links between methods, implementations, traits and types.
  These links use source paths and imports. A name match or ambiguity gives a
  **Possible** link. Macro expansion and compiler type resolution are outside this view.
- Use **Source diff** and **Back to graph** to keep your current zoom. Drag to pan,
  pinch or use Ctrl and the scroll wheel to zoom, and choose **Full screen** to use
  the whole window. **Next change** centers the next edit. On a focused canvas,
  `+` and `-` change the zoom and `0` fits the graph.
- In the library, **Syntax tree & source** loads just the selected Rust file.
  Open a branch to see its children, select a token to read its source, or use
  the path above the tree to return to a parent. Switch between **Before** and
  **After** for changed items. The command `semilla intent syntax < src/lib.rs`
  prints the same preorder list with parent indices and UTF-8 byte ranges.

### Test the library UI

After building the reviewer, run the browser tests from the repository root.
They serve two temporary Git revisions on a loopback port. Chromium and WebKit
open the real report, follow source links and resize open graphs between phone
and desktop widths. The tests do not need a Tailscale connection or upstream
repositories.

```sh
python3 -m venv .semilla/intent-ui
. .semilla/intent-ui/bin/activate
python -m pip install -r scripts/requirements-ui.txt
python -m playwright install --with-deps --only-shell chromium webkit
python -B scripts/test-intent-browser.py
python -B scripts/test-intent-ui.py
```

Set `SEMILLA_BIN=target/debug/semilla` to test a debug build.
The Playwright install command can request administrator access on Linux to
install system libraries. Omit `--with-deps` if they are already installed.

## Build configurations

By default, a step checks `dev` with the default features. `--release`, `--features a,b`,
`--all-features`, `--no-default-features`, and `--configuration NAME` give other
configurations; `--configuration full` gives the full list. A compare result holds for the
checked configurations only. Options on `status`, `verify`, and `review` override the stored
list for that check. See [the README](../README.md#build-configurations-and-feature-sets)
for the list in the root manifest.

## The reviewer commands

- `semilla expand PLACE` prints the expansion of each macro call at a place, before and after
  the step. `semilla expand --step N` prints the full text of a step. `semilla expand --macros`
  prints each macro call whose expanded code differs.
- `semilla review [COMMIT] --md FILE` writes the report for the reviewer. Write the file outside
  the repository. The report, the HTML report (`--html FILE`), and the UI show each statement with
  the lines that it changes (the review view of `semilla step`), its judgment, and its quality
  notes, in the order of the steps. A new Rust file shows its outline and each new line. With
  a file, the terminal shows only the summary lines and the path; `semilla review` with no file
  prints the full review, and `--print` prints it also with a file. `--full` prints each removed
  line too; `--folded` folds large new code.
- In **Review by statement**, use **Filter diff** to select a recorded step and an
  intent step within it. In **View**, choose **Control flow graph**. Expand
  a statement to see its methods across all affected files. Choose **File**
  under **Group by** to browse folders and search all methods, including
  unchanged code. **Zoom to** focuses a statement or block. **Changes**
  overlays both revisions. A branch that only gains or loses straight-line
  statements has one arrow, with removals in red and additions in green.
  Nested boxes show which statements contain other statements. **Before**
  and **After** show the nesting and paths in each revision. Select a node
  for its enclosing statements and source lines, or use **Flow notes** for
  the signed paths.
- `semilla ui` opens the review UI. `semilla verify` checks the session.

For machine-readable session results, use `semilla verify --json`. `semilla verify --final`
also checks the final group rules. `verify` takes no commit; use `status COMMIT` for a commit.
`semilla expand FILE:-LINE` selects an old line; `--commit COMMIT --step N` selects a stored
step of a tagged commit. `--before` and `--after` select one expansion side.

## The MCP server

`semilla mcp` serves the tools `step` (`intent`, `group`, and the build configurations), `undo`,
`tag` (`commit`), `results` (the `status` command), and `verify`. The tool `step` reads the tree
intent file of the working tree. A rejected `step` is a tool error with the cause and the call
to make again.
