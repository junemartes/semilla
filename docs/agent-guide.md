# Semilla: the agent guide

Semilla gives the reviewer a semantic diff of your work, so that a human reviews the code fast.
You edit the code with your own tools. For each step, you write the tree intent file: the
transformations that make the old syntax tree into the new one. Semilla checks the file against
the two trees, builds the code, and compares the compiled code. The rest is deterministic.
The files of the other languages get the check of the trees only: no build and no judgment (rules for
[JavaScript, TypeScript, and Python](../crates/semilla-transform/GUIDE.md#javascript-typescript-and-python)
and for [Go, Java, C, and C++](../crates/semilla-transform/GUIDE.md#go-java-c-and-c)).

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
- A step is stored only when the check of the file gives `EQUAL`, the build check passes, and the
  [type check](#the-type-check) finds no new error. A step with no tree intent file is rejected: the output lists each changed node that no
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

## The type check

For a step that changes a file of TypeScript, Python, or Go, Semilla runs the compiler or the type
checker of the language on the tree after the step:

| Language | Program | Needs |
|---|---|---|
| TypeScript, JavaScript | `tsc --build` | a `tsconfig.json` or a `jsconfig.json` |
| Python | `ty check` | nothing |
| Go | `go list -test -export`, which compiles the packages and their tests | a `go.mod` |

```text
accepted: step 0 "the change" stored in group G1 "the change"
type check with tsc 7.1.2: passes (0.3 s)
```

- **A step that makes an error is not stored.** The output shows the errors. An error that the tree
  has before the step does not reject the step.
- **A `!` line says what the check does not know.** Examples are a changed file that is in no project,
  an import with no package, and an error that can have a cause outside the step. Read these lines,
  and run the checks of the project for these files.
- **The program is the one of your project.** Semilla takes `node_modules/typescript` or the `ty` of
  the virtual environment first, then the setting, then the program in the search path. See
  [Get the names and the types](#get-the-names-and-the-types) for the installation. For TypeScript
  before version 7, Semilla needs Node.js: `SEMILLA_NODE` names a different `node`.
- **The packages are the ones on your machine**: `node_modules`, the virtual environment (`.venv`,
  `venv`, or `VIRTUAL_ENV`), and your folder of Go modules. Install them before the first step.
  Semilla downloads nothing for this check.
- **A missing program does not reject the step.** The output says `not run` with the cause.
- For Python with no settings of `ty` in the project, only sure errors reject a step: a syntax error, an
  unknown name, and an import of a missing file of the project. The other errors are in a `!` line.

The programs run in the sandbox with no network. They read a copy of the tree, so a file that git does
not know is missing there. The first check of a large Go project compiles all its packages.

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

The server reads the `list.tsv` of this repository and each `list*.tsv` of the upstream set on
startup. The upstream checkout uses
`crates/semilla-transform/tests/upstream/repositories` by default. Repeat
`--repos DIRECTORY` to use other directories of bare repositories. The original intent
remains readable when a commit is missing. Restart after adding catalog entries or
rebuilding Semilla.

To share with devices on your tailnet, use
`python3 scripts/intent-browser.py --bind "$(tailscale ip -4)"` and open the same port
on that address. Devices with access to this port can read the pinned sources and
intents. The server has no separate login.

### Get the names and the types

The names and the types of the graph page come from the language server of each language. Install
the servers for the languages of your project:

| Language | Program | Install | Setting |
|---|---|---|---|
| Rust | `rust-analyzer` | `rustup component add rust-analyzer` | `SEMILLA_RUST_ANALYZER` |
| JavaScript, TypeScript | `tsc`, version 7 or later | `npm install --global typescript` | `SEMILLA_TSC` |
| Python | `ty` | `uv tool install ty` | `SEMILLA_TY` |
| Go | `gopls`, and `go` | `go install golang.org/x/tools/gopls@latest` | `SEMILLA_GOPLS`, `SEMILLA_GO` |
| Java | `jdtls`, the Eclipse JDT language server, and a JDK that can run it | Extract a [milestone](https://download.eclipse.org/jdtls/milestones/), and set `SEMILLA_JDTLS` to its folder | `SEMILLA_JDTLS`, `SEMILLA_JAVA` |
| C, C++ | `clangd`, version 16 or later | The package `clangd` of the system, or a [release](https://github.com/clangd/clangd/releases) | `SEMILLA_CLANGD` |

The programs `tsc`, `ty`, and `go` also do [the type check](#the-type-check) of each step.

Semilla finds a server in the search path. A setting names a different program. For the library,
give the absolute path of rust-analyzer:

```sh
export SEMILLA_RUST_ANALYZER="$(rustup which rust-analyzer)"
python3 scripts/intent-browser.py
```

Semilla starts a server only when the step changes a file of its languages. For a Rust project, it
always starts rust-analyzer. When a server is missing, the page tells you, and the files of the
other languages keep their names.

The servers of the languages other than Rust read the sources of the two trees, each
`package.json` or `go.mod`, and the library of the language. They do not read your `node_modules`,
your virtual environment, or your folder of Go modules.

For JavaScript and TypeScript, Semilla gets the packages of the project with `npm`, which comes with
Node.js. It uses the lock file of npm, pnpm, or yarn, and it runs no script of the project or of a
package. The programs run in the sandbox, and their TCP connections go only to port 443. The first run downloads the
packages, and the next runs use the downloads. `SEMILLA_NPM` names a different npm. With
`--no-build-code`, and on a machine with no full sandbox, Semilla gets no packages.

For Go, Semilla gets the modules with `go mod download`, under the same conditions. It uses your
settings `GOPROXY`, `GOPRIVATE`, `GONOPROXY`, `GONOSUMDB`, and `GOSUMDB`, and it gets a module only
from a proxy. A module that has only a repository, such as most private modules, is missing. For a
module that `GOPRIVATE` or `GONOPROXY` names, `go` asks the server in the path of the module.

For Python, Semilla gets the packages with `uv` (`SEMILLA_UV` names a different one), under the same
conditions. The names come from each `pyproject.toml` and each `requirements*.txt`, and the versions from
`uv.lock`, `poetry.lock`, or `pdm.lock`. `uv` needs a Python on the computer in `/usr/bin` or `/bin`. Semilla
gets only a package that is ready (a wheel): the build of a different one runs its code. The menu names
each package that is not ready. A package that only a `setup.py` names, and a package that is not in the
public registry, are missing.

Semilla gets no packages for Java, and for C and C++. A type from a package that is missing shows as
`any`, as `Unknown`, or as `invalid type`, or it has only its import. The menu of the page says so. A
Go file that a build tag leaves out has only the names that it defines.

For Java, the library is the one of the JDK that runs the server: the JDK of `SEMILLA_JAVA`, of
`JAVA_HOME`, or of the search path. The server is slower than the other ones: 100,000 words need about four
minutes on 12 cores. Semilla asks about no more words than that for one tree. It starts with the
changed files and with the files that use their names. The menu says how many files are left.

For C and C++, the libraries are the headers in `/usr/include` and `/usr/local/include`. Install the
development packages of the libraries that the project uses. Semilla runs no build tool. The folders
of the headers come from the `#include` lines, and no macro of the build has a value. Code in a branch
that the preprocessor leaves out has only the names that it defines.

To give the macros and the folders of your build, write a `compile_commands.json` before the review
(`cmake -DCMAKE_EXPORT_COMPILE_COMMANDS=ON`, `meson`, or `bear -- make`). `semilla review` and
`semilla ui` read the newest one at the top of the repository or in a folder there, such as `build`.
The file must not be in the change set. `semilla intent review` does not read it. A header that the
build writes into a folder of the sources stays unknown, so build in a separate folder. The server compiles three files at the same time: 130 files of C++ need about one
minute.

### Read the graph page

Each review of the library opens the graph page. `semilla review` and `semilla ui` open the same
page for a recorded change. To write the page as one file that works with no server, use
`semilla review --graph FILE` or `semilla intent review --graph FILE OLD NEW INTENT`.

- The map shows each changed item and the items near it. Drag to move, and pinch to zoom. An item has the
  name of its package, from the nearest `Cargo.toml`, `package.json`, `pyproject.toml`, or `go.mod` with a
  name. An item in no package has the name of its first folder.
- Tap an item to open its card. **Flow** shows the decisions, the loops, and the exits with less
  text. **Code** shows the exact text. **File** shows the full file.
- Use the arrows of the card to go to the next change or to the previous change.
- The boxes of the control flow are for each language. In a `switch`, a case with no `break` says that
  it runs on into the next case. A Rust function shows signs in place of some words. The code of a
  different language keeps its words.
- A call such as `map` or `forEach` has the label "each" when it runs its function for each item. This is for
  Rust, JavaScript, TypeScript, and Java.
- **Flow** hides the type of a variable when a tap on its name shows it, in Rust, TypeScript, and Python.
- The names and the types are for Rust, JavaScript, TypeScript, Python, Go, Java, C, and C++.
- Tap a name to see its type, its signature, and its documentation. Tap it again to open its
  definition. The arrow at the top goes back.
- The lower bar shows what a change does: the text of its substep, and then the text of its step. The menu
  lists the steps and their substeps.
- A statement that writes one name in the place of a different one has a note: if all its places mean
  one item, or which places mean a different item with the same name.
- The page opens before the servers are ready. Names and types come later, and your place stays.
- `--no-analyzer` makes the page without names and types.

Each server runs in the sandbox of a check build. If the machine has no full sandbox, or with
`--no-build-code`, rust-analyzer runs no build script and no procedural macro. The menu of the page says so.

### Read the statement report

**Statements** in the menu of the graph page opens the report by statement. In the review of a
recorded change, this link has the name **Report**.

- **Filter diff** shows one intent step. The report hides the edits of the other steps.
- **View** selects **Source diff** or **Flow notes**. The notes list the decisions and the exits
  that a statement changes.
- Green marks additions, and red marks removals. A statement with edits at several places has one
  card for each place. **Previous** and **Next** go between the cards.
- **Before** and **After** select the revision of the lines around an edit. **More context** shows
  more lines of the function.
- The report of a recorded change also has the judgments, the groups with their steps, the change
  tree, and the search. Select a function to see its source, its callers, its callees, and each function
  that can reach it (**Impact**).

### Test the library UI

After building the reviewer, run the browser tests from the repository root.
They serve two temporary Git revisions on a loopback port. Chromium and WebKit
open the real report and read its places and its notes at phone and desktop widths. The tests do not need a Tailscale connection or upstream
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
  notes, in the order of the steps. A new source file shows its outline and each new line. With
  a file, the terminal shows only the summary lines and the path; `semilla review` with no file
  prints the full review, and `--print` prints it also with a file. `--full` prints each removed
  line too; `--folded` folds large new code.
- In **Review by statement**, use **Filter diff** to select a recorded step and an
  intent step within it. In **View**, choose **Flow notes** to see the decisions and the exits
  that each statement changes. The graph page shows the control flow of each function in full.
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
