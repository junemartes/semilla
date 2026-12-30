# semilla

Semilla gives a **semantic diff** of a change in Rust, JavaScript, TypeScript, Python, Go, Java, C, or C++, with as much information as possible and as complete as possible, so that a human reviews the code fast. Each statement of the tree intent file of a step says what happened to a changed node: a rename, a move, a replaced expression, a new field. **Each changed line of the diff is in a statement** (the cover rule), and the compiled code gives the judgment of each statement. A reviewer reads the facts in a local UI or a report, with flow graphs and a change tree, instead of a line diff.

- The agent gives the mapping of the old syntax tree to the new one as a tree intent file (`.semilla/intent/step.intent`). Semilla checks the file against the two trees. The rest is deterministic.
- A proof (`code equal`, `same graph`, `equivalent`, `expansion equal`) is always true: the reviewer relies on it.
- Code of a crate (a build script, a proc macro) runs in a sandbox: such code is not trusted for the safety of the machine.
- The agent works in steps: `semilla step` for each step, then `semilla tag` after the commit.

The [documentation index](docs/README.md) lists the guides, references, and experiments.
The design is in [`docs/design.md`](docs/design.md) (the goal is in section 1). The full check is for Rust. For each other language, Semilla compares the syntax trees, and for TypeScript, Python, and Go it runs the type checker too (see [Languages](#languages)). Semilla is local: it does not push and does not use a remote service. One part uses the network: for the types of a JavaScript, TypeScript, or Go project, the graph page gets its packages from the registry (see [Get the names and the types](docs/agent-guide.md#get-the-names-and-the-types)).

## Languages

| | Rust | JavaScript, TypeScript, Python, Go, Java, C, and C++ |
|---|---|---|
| The tree intent file: each statement, hole, and scope; `check`, `refine`, `convert` | yes | yes |
| The cover rule: each changed line is in a statement | yes | yes |
| The review: statements, moves, copies, similar code, notes, new-file outlines | yes | yes |
| Control flow: the signed paths of a statement (`--flow`) | yes | yes |
| The review: a flag for a check that is off, and for a condition of the build | `unsafe`, `cfg` | `any` and `@ts-ignore`, `Any` and `# type: ignore`, `unsafe` of Go, `@SuppressWarnings`, two casts of C++, `#if` |
| The graph page: each changed line | yes | yes |
| The graph page: the names, the types, and the definitions | yes | yes |
| The graph page: if the places of a rename mean one item | yes | yes |
| The graph page: the name of the package of each file | `Cargo.toml` | `package.json`, `pyproject.toml`, and `go.mod` |
| The graph page: the packages of the project | yes | JavaScript, TypeScript, Python, and Go |
| The graph page: the boxes of the control flow | yes | yes |
| `step`, `status`, `tag`, `verify`, `review`, `ui`, the MCP tools | yes | yes |
| The check that a step makes no compiler error | yes: the build check | TypeScript, JavaScript in a project with a `tsconfig.json` or a `jsconfig.json`, Python, and Go: [the type check](docs/agent-guide.md#the-type-check) |
| The compiled code: the judgment of each statement | yes | no |
| `expand` and `index` | yes | no |

A repository needs no `Cargo.toml`: then the build check says `no compiled code`. In a repository with
Rust and a different language, each Rust statement keeps its judgment, and the output counts the files
that are not compiled. The [writer guide](crates/semilla-transform/GUIDE.md#javascript-typescript-and-python)
has the rules of each language, with a section for
[Go, Java, C, and C++](crates/semilla-transform/GUIDE.md#go-java-c-and-c).

## Build

```sh
cargo build --workspace --locked # the workspace uses the pinned nightly in rust-toolchain.toml
```

The build needs libclang (for example the package `libclang-dev`): the crate `libmdbx` makes the bindings of the C library of its database with `bindgen` (design 88).

The binaries are in `target/debug/`:

- `semilla`: the command line, the MCP server, and the review UI.
- `semilla-mir-driver`: the rustc driver that gives the MIR normal forms. `semilla` finds it next to its own binary, or through `SEMILLA_MIR_DRIVER`.
- `spike-transform`: the tree intent checker and review tools. It checks two directories without
  a build. See the [writer guide](crates/semilla-transform/GUIDE.md).
- `semilla-sandbox`: the launcher of each build. It applies the sandbox to itself and then starts `cargo` (design 108). `semilla` finds it next to its own binary.

### A program with no compiled level

The compiled level is the part of a check that needs the compiled code of a tree: the builds with the driver, their records, and the judgment of each statement from them. Only Rust has it. The program asks it through one trait (`semilla_level::Level`, design 160), and the feature `compiled` of the program selects the implementation. The feature is on by default.

```sh
cargo build -p semilla --locked --no-default-features # no compiled level
```

This program builds no tree with the driver. A step still gets the check of its tree intent file, its line diff, its build check, and its type checks, and the review UI still has its navigation. The Rust code of a step gets no judgment, and the result says so. The program gives no line for code that a target hides, it does not check the names of the features in a list of build configurations, and `semilla expand` is an error. The four crates of the compiled level (`semilla-mir`, `semilla-normal`, `semilla-verify`, `semilla-compiled`) are not a part of the binary. `scripts/level-boundary.py`, a check of the style script, makes sure that no other crate depends on one of them; only the tests `cases` and `trait_table` of the program do.

## The workflow

The agent works in small steps. After each small change, it writes the tree intent file and runs
one command with the intent (design 137, 144):

```sh
# ... edit the code: return 0 for an empty cart ...
# ... write .semilla/intent/step.intent: the transformations of the old syntax tree ...
semilla step "return 0 for an empty cart"
# at the end
git add -A && git commit -m "fix the cart total"   # `-A` adds each new file of the steps
semilla tag                               # the final check, the result line, and the git note
```

- The tree intent file `.semilla/intent/step.intent` is a list of transformations of the old
  syntax tree. `semilla intent doc` prints its guide. Semilla checks that the file maps the old
  tree to the new tree. The rest is deterministic.
- `semilla intent review --flow OLD NEW FILE` shows the decisions and exits
  changed by each intent statement. Add `--step 2` to focus on the second step or
  `--html review.html` to write the report by statement as an offline file. OLD and NEW are
  source directories.
- `semilla intent review OLD NEW FILE --graph graph.html` writes the graph page: a map of the
  changed items, the control flow of each function, and each changed line. The names and the
  types come from the language server of each language. See [Read the graph page](docs/agent-guide.md#read-the-graph-page).
  The [intent library](docs/agent-guide.md#browse-the-intent-library) opens a separate
  review for each registered pull request.
- The step is stored only when the check of the file gives `EQUAL`, the build check passes, and the
  step makes no type error in TypeScript, Python, or Go. A step with no tree intent file is rejected with the list of the changed nodes. A rejected step
  stores nothing; the last line is the command to run again.
- `semilla status --wait --verbose` gives the judgment of each statement by the compiled code:
  the bodies with equal compiled code and the bodies with a compiled difference.
- `--group "TITLE"` puts steps with the same title in one group. A step with no group is its own
  group.
- `semilla undo` removes the last stored step. `semilla status` prints one line for each step and
  the result line; `--verbose` adds the judgment of each statement, and `--wait` waits for phase
  2. `semilla status <commit>` waits for phase 2 by default (at most 600 seconds, or `--wait
  SECONDS`); `--no-wait` prints the present state. It never prints a result from a git note or
  from a file of the repository folder. It uses a phase 2 result only from the cache folder of
  the user (see "What Semilla trusts"), and it computes the result if the cache has none.
  `semilla tag` stores its result there, so `semilla status <commit>` right after `tag` prints
  the result at once.
- The step numbers start at 0: the first step of a change set is step 0.
- The first step and the reports show the base of the change set. If commits before the change
  set have no Semilla check, a line names them (design 25.2).
- After `semilla tag`, the change set is closed: the next `semilla step` starts a new change set
  at `HEAD`. If `HEAD` is not the tagged commit, `semilla status` says if `HEAD` has a Semilla
  check.
- Do not commit between steps: the change set of the steps belongs to one commit.
- `semilla cache --clean` removes each entry of the build code cache that no stored step uses.

The exit codes:

| Exit code | Meaning |
|---|---|
| 0 | The result is accepted. For `status` with no commit, also: phase 2 runs in the background. |
| 1 | The result is rejected or not complete (`step`, `verify`, `status`, `review --md`, `review --html`, `load`). For `status <commit>`, also: this machine has no full result (for example with `--no-wait`). `review` writes its report file in each case. |
| 2 | An error: the command gives no result (for example a wrong argument). Also a `tag` that stores nothing: the final check rejects the change set, or the commit does not agree with the steps. |

The first argument of `semilla step` is always the intent: `step` has no subcommand.

Agents: read [`docs/agent-guide.md`](docs/agent-guide.md) first.

### MCP

`semilla mcp` serves the same tools over MCP (stdio). For Claude Code:

```sh
claude mcp add semilla -- /path/to/semilla/target/debug/semilla mcp
```

The tools are `step` (`intent`, `group`, and the build configurations), `undo`, `tag` (`commit`),
`results` (the `status` command), and `verify`. A rejected `step` is a tool error with the cause
and the call to make again.

### Build configurations and feature sets

By default, a step checks one build configuration: `dev` with the default features (design 85). The options of a command give other configurations:

- `--release`, `--features a,b`, `--all-features`, `--no-default-features`: one configuration, as for `cargo build`.
- `--configuration NAME` (it can repeat): a configuration by the name that each output prints (`dev`, `release, all features`, `dev, features a,b`).
- `--configuration full`: the full list of design 8.12: the profiles `dev` and `release`, each with the default features, no default features, all features, and each set of `feature-sets`.

A stored step keeps its list. Later checks use it unless build-configuration options
override the list for that check; the stored list stays unchanged. The root manifest can give the default list of the repository, and the feature sets of the full list:

```toml
[workspace.metadata.semilla]   # or [package.metadata.semilla]
configurations = ["dev", "release, all features"]
feature-sets = [["serde"], ["std", "unicode"]]
```

Code that no checked configuration compiles keeps its line, and the line names the option that checks it: "no checked configuration compiles the changed code (`#[cfg(feature = "std")]` at src/lib.rs:3; `--features std` checks it)". A condition of the target says "not on this target".

A fact is `code equal` only if each of its bodies is equal in each checked configuration. Semilla checks one target: the target of this machine. Each reviewer output shows the list near the base line, and it says one time: "Each compare result holds for the checked configurations."

```
checked configurations (target `x86_64-unknown-linux-gnu`): `dev`, `release`, `dev, all features`, `release, all features`
! configurations `dev, no default features`, `release, no default features` are not checked: it does not build before the step: error[E0599]: …
! `cfg` conditions that Semilla did not check: `docsrs`, `feature = "alloc"`, `feature = "std"`
```

If a configuration does not build with each target before the step, Semilla checks its libraries and binaries only, and the header says so: "`dev, no default features` (libraries and binaries only: the other targets do not build)". If this smaller build fails also, the configuration is not checked, and the output names it. A step that breaks a configuration is rejected as a compile error. An equal compare that uses two conditions or more needs each joint state in the list. If a state is missing and Semilla cannot add it, the note of the fact gives the fix:

```
not checked together: `feature = "fast"` on with `feature = "slow"` off. Add `feature-sets = [["fast"]]` to `[workspace.metadata.semilla]`
```

## The review

```sh
semilla status HEAD                    # phase 1 again, and phase 2 from the user cache (it starts the check if necessary, and waits for it)
semilla status HEAD --no-wait          # the same, but it does not wait: a fact with no result shows as `pending`
semilla --fresh status HEAD            # read no cache: compute each record again (a full build)
semilla status HEAD --verbose          # the same, with each fact of each step
semilla review HEAD                    # the review of each statement on the terminal, then the review UI on http://127.0.0.1:7878: the graph page, with the report at `/report/`
semilla review HEAD --graph graph.html # the graph page as one file that works offline, also on a phone
semilla review HEAD --md review.md     # a short Markdown report: the result, each statement with its lines, its judgment, and its quality notes, the groups with their facts; the terminal shows only the summary lines and the path (`--print` also prints the review of each statement)
semilla review HEAD --md review.md --full   # also each removed line, the change tree, the public API changes, and all sources
semilla review HEAD --md review.md --folded # the short form of the review of each statement: large new code, long doc texts, and tables fold
semilla review HEAD --html review.html # a self-contained HTML report (works offline), with the same review of each statement
semilla load HEAD && semilla ui        # load the commit, then open its review UI
```

The UI shows first each statement of each step with a tree intent file, with the lines of the review view of the library under it (each field of a line comes from the data of the library), the outline of a new Rust file followed by its lines, its judgment, and its quality notes; then the change set by group and subgroup, the change tree, and search. The details of a function show its callers, its callees, and each function that can reach it. The graph page shows the control flow and the map of the change. The change tree is one diff from the base to the head of the change set; a node shows the steps that changed it. The review state is in the cache folder of the user (`review.json`), and it follows the claims, not the lines.

## What Semilla trusts

The agent controls each file of the repository folder: the working tree, the git objects, the refs, the notes, `.git/config`, `.git/info`, `.git/hooks`, and `.semilla/`. The agent does not control the machine outside the repository folder. Code of the change set runs during the check (a build script, a proc macro). It must not change the result.

A result for a reviewer has a commit: it is each output of `review <commit>`, `status <commit>`, `load <commit>`, and `ui`. The outputs of `verify` and of `status` with no commit are results for the agent: they show the session of this folder. `verify` accepts a session only if it agrees with git. `verify` takes no commit: for the result of a commit, use `semilla status HEAD`. The rule (invariant I5, design 27): no result for a reviewer depends on the content of a file of the repository folder that is not a git object. One limit stays: build code can test if a path exists (see the limits of the sandbox below).

**Build code.** Build code is a build script, a proc macro crate, a host package, or a cargo or rustup configuration file. It runs during the check and can change each result. Semilla tests if the change set changes the build code (design 28). The rule is "run and mark":

- **Each command runs the changed build code in the sandbox**, in step order, in a separate folder set. This is the default for the agent and for the reviewer. No option and no approval is necessary.
- **The build code change comes first.** The step that changes build code shows that change in its own section before its other facts, with the spotlight and the diff. Each reviewer output starts with the line `! build code changed in step N (…)`. Read that change before the other facts.
- **The mark.** Each result `code equal` from step N on has the mark `(with the build code of step N)`, and the counts say how many results have it: `2 code equal (1 with the build code of step 1)`. The result line has ` · build code changed from step N`. Invariant I6: no output shows a result `code equal` that used changed build code without the mark.
- **The careful option.** With `--no-build-code` (on `status`, `review`, `ui`, `verify`), the command does not run changed build code. The steps from step N on are `not checked`, the result is `not complete`, and the exit code is 1. The old option `--trust-build-code` is gone: the command prints one line and runs the build code.
- **The base line.** The base of a change set can have build code that a commit shortly before it changed. Each check ran that code, and no mark shows it. So the header names the commit and the files: ``! the base has build code that a recent commit changed: `abc1234` (crates/core/build.rs). …``. Semilla examines the 20 commits before the change set, and the output says so when the history is longer. The line is information only.
- **The limit.** The sandbox is the protection (see below). The sandbox does not make a compare result independent of the build code. A build script can change each result from its step on, and the mark says so.
- **With no full sandbox.** A reviewer command runs changed build code only if the sandbox has its three limits. If a limit is missing (an old kernel, a different operating system, `SEMILLA_NO_SANDBOX`), the reviewer command does not run changed build code: one line says why, and the result is that of `--no-build-code`. The option `--build-code-no-sandbox` runs it anyway. A variable does not have this effect, because the agent can control the environment. An agent command continues to run and prints the line "the build ran with no sandbox: …".

- **Git objects are data.** Each check reads the files of a git tree as raw blobs. No git command runs a hook or a program that the repository configuration names, with one exception: `semilla step` makes the tree of a step with `git add`, and `git add` runs a `clean` filter of the repository, the same as the `git commit` of the agent. So the tree of a step is the tree that the commit gets. No reviewer command (`status <commit>`, `review <commit>`, `load <commit>`) runs a filter. A git note and a step ref are claims: Semilla computes each fact and each compare result again.
- **The text of the agent is data.** Intent prose, paths, identifiers, literals, and source
  code can contain control characters. One-line output escapes line breaks and hidden controls;
  code blocks preserve their line breaks and tabs and escape the other controls. The tree review
  also escapes bidirectional controls. This prevents those characters from injecting terminal
  commands or changing the direction of displayed text. Ordinary non-ASCII text can remain
  visible. Semilla checks the transformations against the trees; the reviewer checks the
  meaning of step titles, comments, and reasons. A quoted reason is not a proved assertion.

- **The tools are outside the repository folder.** These are `git`, `cargo`, the pinned toolchain, and the MIR driver. If a tool is in the repository folder, the result has a warning line.
- **The cache is outside the repository folder.** The MIR records, the stored results, and the review state are in `$SEMILLA_CACHE_DIR`, or `$XDG_CACHE_HOME/semilla`, or `~/.cache/semilla`. If Semilla cannot write the folder, it works with no cache and prints one note.
- **`--fresh` reads no cache.** It computes each record again in a temporary folder. Use it when the agent could write outside the repository folder.
- **Each check build runs in a sandbox** with three limits (design 27.6, 27.12, 27.13). Each process of the build has them: `cargo`, the compiler, each build script, and each proc macro.
  - **The write limit** (Landlock, Linux 6.2 or later). The build writes only its target folder and its records folder in the cache.
  - **The read limit** (Landlock). The build reads only its build folder (the files of the tree), its target folder and records folder, the toolchain, the registry and the git folders of the cargo home, the cargo configuration files outside the tree, the MIR driver, and the system folders of the compiler and the linker. It does not read the repository folder, `.git`, the home folder, the credentials file of cargo, a different cache folder, `/tmp`, `/sys`, or `/proc`. If the code names a file with an absolute path, the error says that the file is outside the build folder.
  - **The network limit** (a seccomp filter, `x86_64` and `aarch64`). The build makes no socket: no TCP, no UDP, no raw socket, no netlink, no UNIX socket of the user. Only the installation of the packages for the graph page connects to port 443, and it runs no code of the change set (design 155.2). Cargo runs with `--offline`. If a dependency is not in the cargo cache, the error tells you to run `cargo fetch`.
- **A build has a fixed environment** (design 27.11). No variable of the Semilla command goes to the build. `PATH` is the toolchain folder and the system folders, so a folder of the repository gives no program to the build. No check uses a known value of `env!`, `option_env!`, `file!`, `line!`, `column!`, `module_path!`, `include_str!`, or `include_bytes!` (design 27.14).
- **A folder that a build can write serves one build code state** (design 28.8 to 28.10). Two builds share a target folder only if they run the same build code. The records cache gets only the record file of each unit of the build; the output names each other file. No process of a build continues after the build.
- **If a limit is missing**, each result has a line that names each missing limit: "the build ran with no sandbox: the write limit, the read limit, and the network limit are missing (…). A build script or a proc macro of this change set can change the result". A record of such a build is never read by a command with the full sandbox.
- **The limits of the sandbox that stay.** Build code can write the record of its own build unit: such code is build code of the base, or its results have the mark. A build can test if a path of the machine exists, and it can read the size and the times of that path: Landlock has no rule for this. A build cannot read the content of such a file, and it cannot list a folder. So build code can give a different result when an untracked file exists. The code that does this test is build code: the base line or the mark names it, and the reviewer reads it. A build can send a signal to a process of the user. A build can measure time, so a covert channel through time stays. A build reads each file of the cargo registry and of the toolchain; Semilla trusts their content. An old folder set stays on the disk: Semilla removes none.
- **Limits.** Semilla trusts the kernel, the toolchain, the cargo home folder, and the cache folder. For a `derive` in a `cfg_attr`, Semilla trusts that a name of its allow list of built-in derives is the built-in derive, if the workspace does not define a derive macro with that name and no import of the module gives the name a different meaning (a `use`, a glob `use` of a crate outside the workspace, a `#[macro_use] extern crate`). A test reads the members of each known trait and the output of each such `derive` from the compiler. Third-party derives, including `Serialize` and `Deserialize`, are not trusted by name. A base commit of the branch is a trusted base, so its build code is not checked (design 28). Semilla does not check that a git object agrees with its hash (`git fsck` does). The session file `.semilla/session.json` is a claim of the agent: `tag` and `status <commit>` check each step again. A compare result holds for the checked configurations, and the outputs name them. It does not hold for a different target, for a feature set that is not in the list, or for a `cfg` condition that the outputs list as not checked: the notes for these conditions are a best-effort layer and are not complete (design 35.5). Semilla trusts that each type of the standard library is equal in each build of one toolchain and one target. The named platform aliases (`c_long`) are not trusted. A type of a different crate outside the workspace is not trusted: a changed body that uses such a type gets a note (design 35.5).

## What the verifier checks

For each step, the verifier:

1. Checks the tree intent file against the two syntax trees: each statement must be true, and
   the statements must map each changed node. The result is `EQUAL`, or the step is rejected
   with each false statement, each error of the file, and each changed node that no statement
   maps (design 137, 144).
2. Runs the build check: the two trees build in each checked configuration (design 83). For
   TypeScript, Python, and Go, it runs `tsc`, `ty`, and `go` on the tree after the step, and it
   rejects a step that makes an error (design 158).
3. Pairs the bodies of the two trees by the pairs of the file, and compares the compiled code
   (MIR) of each pair in each checked configuration (design 140, 141).
4. Gives each statement its judgment by the compiled code: the bodies with equal compiled code
   and the bodies with a compiled difference. A compiled difference belongs to the statement
   with a pair in its body. A difference with no such statement is indirect, with its cause in
   the source, or with no cause in the source (design 141, 142).
5. Runs the map check: each compiled difference has a statement or a cause (design 106.23).
6. Compares the expanded code of each macro call of the two trees (design 118, 119):
   `semilla expand --macros` prints each call whose expanded code differs.
7. Compares the compiled code in each checked configuration (design 35.4 and 35.5). A result
   holds only for the checked configurations, and each output names them. A changed body that
   uses a condition that is not covered (`cfg!`, a `cfg` attribute, `option_env!`) gets a note.
   An equal compare that uses more than one covered condition needs each joint state of the
   conditions: Semilla adds a configuration with that state (at most 4 for one step). Code that
   no checked configuration compiles has no compare, and the output names the option that
   checks it.

`semilla index` writes the index of the working tree to `.semilla/index.json`: the workspace graph, the items, and the MIR content hash of each body.

For the change set, it also checks the group rules, and it checks that the git note agrees with the step refs. The result is accepted or rejected, with the counts of the statements. It has no score.

## Inspiration

Semilla takes ideas from these projects (design 17):

- **sem** (Ataraxy Labs): a Git companion on tree-sitter that diffs functions, classes, and methods as entities in 32 languages or more. It pairs the entities by ID, then by a structural hash, then by token overlap ("probable rename"). Its commands `impact`, `check`, and `certify` give the dependents of a change, the checks of the project on the affected code, and a static review report. It has Claude Code hooks and a GitHub Action, and the tools weave (an entity-level merge driver) and inspect (semantic code review).
- **Research:** RefactoringMiner (a refactoring-aware AST diff), ARCTIC (intent and drift of AI diffs), and studies that show that engineers want refactorings and behavior changes apart.
- **Tools:** SemanticDiff, GitClear, semantic-review.
- **Rust analysis:** Charon, Flowistry. **Equivalence:** equality saturation (`egg`), SymDiff, Alive2. **Version control:** Jujutsu, Pijul, Unison.

Semilla adds the cover rule (each changed line is in a statement), proofs from the compiled code (MIR), and a crate flow explorer.

## Crates

| Crate | Purpose |
|---|---|
| `semilla-core` | The data model: anchors, steps, groups, reports, view types |
| `semilla-syntax` | The lossless parse (`ra_ap_syntax`), the entity tree from the source, anchors, source positions, the workspace graph |
| `semilla-mir` | The rustc driver: canonical MIR at each level, N3 inlining, loop-free body terms |
| `semilla-normal` | Runs the driver on a workspace, and compares bodies (N0 to N3) |
| `semilla-host` | The sandbox of each program that Semilla starts, and the toolchain and the environment of a build command |
| `semilla-repo` | The repository of a session: the git commands, the cache folder of the repository, and the database of the store. Also the list of the build configurations of a step, the test of the changed build code, the cargo metadata of a tree, the timing lines, and the number conversions of the output |
| `semilla-report` | The parts of the result of a check that need no compiled code: the line diff of a step, the organization checks, the text of a report, the net map, and the plain types that the trait of `semilla-level` names (`Options`, `Sides`, `TargetHidden`) |
| `semilla-transform` | The tree intent file: its parse, its check against the two syntax trees, and its guide |
| `semilla-view` | Review inputs, checked statements, syntax and project data shared by live and offline views |
| `semilla-tools` | The compilers and the type checkers of the languages other than Rust: how to find them, their settings, and the type check of a step |
| `semilla-graph` | The data of the graph page: the facts of the language servers, the control flow of each function, and the map of the change |
| `semilla-verify` | The verifier (the trusted core) |
| `semilla-compiled` | The compiled level of a check in the program: the oracle of the records of the driver, the record store, the live records of a running build, and the step results that the store keeps. It implements the trait of `semilla-level` |
| `semilla-level` | The boundary of the compiled level: the trait that the program asks, the plain data of its questions and answers, and `NoLevel`, the implementation of a program with no compiled level |
| `semilla-ui` | The graph page and the report in the browser, their server, and their offline files |
| `semilla` | The command line and the MCP server |

For intent reviews, `semilla-transform` owns the language, replay and syntax
correspondences. It derives control flow and edit ranges from the checked trees.
`semilla-view` loads the inputs, uses that verdict to build the review, and exposes
one serializable `IntentView` for both report formats. The CLI enables its
`extract` feature. The frontend consumes the model with default features disabled
so it can render stored reports without the checker. The frontend also lays out
graphs and materializes unchanged bodies on demand.

`spikes/s1` is the normalization spike: before/after cases and negative controls for the normal forms.

## Tests

```sh
just test                         # cargo test --workspace --locked
cargo test -p semilla --locked --no-default-features # the tests of a program with no compiled level
```

The end-to-end tests in `crates/semilla/tests/e2e.rs` run the real binary on temporary git
repositories. The case runner in `crates/semilla/tests/cases.rs` runs cases with tree intent
files; [parked cases](crates/semilla/tests/parked/README.md) are not run. The transform unit
tests check the intent language, token origins, and review properties. The
[dogfood set](crates/semilla-transform/tests/dogfood/README.md) replays reviewed pull requests
against their recorded commits. It needs the git history; in a linked worktree, set
`SEMILLA_DOGFOOD_GIT_DIR` to the absolute git common directory:

```sh
export SEMILLA_DOGFOOD_GIT_DIR="$(git rev-parse --path-format=absolute --git-common-dir)"
SEMILLA_DOGFOOD=required cargo test -p semilla-transform --test dogfood --locked
```

Some tests of `crates/semilla-graph` start the real rust-analyzer. They do nothing when the tool
chain does not have it. With `SEMILLA_RUST_ANALYZER_TESTS=required`, a missing program fails them:

```sh
rustup component add rust-analyzer
SEMILLA_RUST_ANALYZER_TESTS=required cargo test -p semilla-graph --locked
```

Other tests start the language servers of TypeScript, Python, Go, Java, and C++, the programs that
get packages (npm, `uv`, and `go`), and the programs of the type check. The setting `SEMILLA_LANGUAGE_SERVER_TESTS=required` does the same for them. The
[agent guide](docs/agent-guide.md#get-the-names-and-the-types) tells how to install the servers.

CI runs the workspace tests and four shards of the case set. See [CLAUDE.md](CLAUDE.md)
for the required test and style checks before a pull request.

## License

MIT. See [`LICENSE`](LICENSE).
