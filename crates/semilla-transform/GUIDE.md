# Guide for a writer of a transformation file
You explain a change from an old tree to a new tree: for each node that changed, you say what happened to it. An added or a removed node is only named. You need only the git diff.

```
spike-transform inventory OLD_DIR NEW_DIR [FILE]   # what is not mapped yet
spike-transform check     OLD_DIR NEW_DIR FILE     # exit 0 only when the mapping is complete and true
spike-transform result|pairs|notes OLD_DIR NEW_DIR FILE  # the result text; the pairs and the measure; the quality notes (also after `check`): what a reviewer does not see
spike-transform review    OLD_DIR NEW_DIR FILE     # each statement with its `//` comments and each line it changes (--full: each removed line too; --folded: large new code folds); a new source file: its outline, then each line
```

## Review control flow by intent step

```sh
semilla intent review --flow OLD_DIR NEW_DIR FILE
semilla intent review --flow --step 2 OLD_DIR NEW_DIR FILE
semilla intent review --html review.html --flow OLD_DIR NEW_DIR FILE
```

The first command shows the changed decisions and exits for each statement, in Rust,
JavaScript, TypeScript, and Python.
Read each path from the enclosing function to the changed expression. A minus sign
marks the old source and a plus sign marks the new source. Check the code below it.
The paths describe syntax. They cannot establish reachability or expand macros.

The second command filters the diff after the whole intent passes replay. Count
steps from 1 in file order. A group of statements outside a step counts as one
untitled step. The numbers in brackets still identify the original statements.
A line shared with another step keeps its marks. Both commands also work with
`spike-transform review`. Use `--step` and `--flow` together or separately.

The last command writes a new offline HTML file with all steps. **Filter diff** selects
one step, and `--step N` sets the filter at the start. **Source diff** shows the lines of
each statement. A statement with edits at several places has one card for each place:
**Previous** and **Next** go between the cards, **Before** and **After** select the
revision of the lines around the edit, and **More context** shows more of them. Edits of
different statements that are near each other in one function share one card. **Flow notes**
adds the signed paths of the first command. `--flow` opens the report with these notes.

To read the control flow of a function in full, write the graph page:

```sh
semilla intent review --graph graph.html OLD_DIR NEW_DIR FILE
```

The two files contain source text of both trees. Take this into account when you share them.

## Check the mapping

Build the binary from the workspace root with
`cargo build --locked -p semilla-transform --bin spike-transform`. It is in `target/debug/`.
The commands above check the mapping without compiling the target project. `semilla step`
uses this library and also builds and compares the compiled code.

```sh
spike-transform check-intents FILE.intent
spike-transform check --deny-warnings OLD_DIR NEW_DIR FILE
spike-transform refine --trials 40 OLD_DIR NEW_DIR FILE OUT
```

Run `check-intents` on a proposed `.intent` file or a list of registered intents. It requires statements under explained steps and checked changes to existing files. Run the tree check too. Only the tree check can verify the edits against both revisions.

`check` can prove a finer form for a `COARSE` answer. It does not try the hole converter or
the better forms of quality notes and similarity warnings. `refine` tries finer forms,
holes for kept code, shared rewrites, and moves that close warnings. It writes the forms that the check proves to
OUT, or to FILE when OUT is omitted. Its default bound is 40 applies of the intent file over
the whole run, not 40 seconds or 40 rounds. A started check finishes even at the bound.
The final line counts forms written and candidates not tried. Run it again to continue,
then read the intent and its review. A rejected candidate can be tried again on a later run.

## Explain each effect

Write a step for each independently reviewable effect. State the affected input, the condition and the observed result. Include relevant defaults, limits, failure cases and side effects. Name the APIs and tests introduced by a large file. For a refactor, say what stays the same and where the code goes. Describe a release note as an announcement and put implementation claims with the statements that implement them.

Trace deletions across files, including inside newly added files. Use a `move` with inner edits for a relocated definition or expression. Use a copy when the original remains. Check the rendered review against both trees, including unexpected behavior, test assertions and link targets. A passing replay checks the transformations. A reviewer still needs to verify the prose.

The text of a step gives the reason and the result of the full step. When a step has more than three statements, put a substep (`step "…" { … }` in the step) around each part, and say exactly what this part does. A substep can hold many statements when its text describes all of them. A step with one part can have one substep: the step gives the effect, and the substep says how the code does it. A third text around the same statements gets a note. The review page shows this text at each change of the part.

## Write only what changes

The statements state exactly the diff, and no code that did not change:
- The written text that differs on the two sides is the change: `replace { g(1) } => { g(2) }`.
- A hole (`…`, `$x`, `$..x`, `$keepN`) is code that stays: `replace { if c { $..b } } => { if !c { $..b } }`. A hole over code that goes or comes is refused with `HOLE:`; `convert` (or `refine`) writes its converted form when the tool has one (`convert --seconds N` bounds the trials).
- A `…` of OLD over code that goes is a `HOLE:`: for `g(1)` to `g()`, `replace { g(…) } => { g() }` is refused; write `replace { g(1) } => { g() }`.
- The k-th `…` of OLD pairs with the k-th `…` of NEW; a named hole that NEW does not use is a change: `replace { g($a, $b) } => { g($a) }` is a `HOLE:` over the code of `$b`.
- A `…` of NEW is read from the new tree, with the docs and comments above the site, and takes no inner edit; a named run does: `replace { if c { $..b } } => { if !c { $..b } } add { z(); } after { a(); }`.
- Comment lines and doc lines under a hole follow the same rule: `replace { x(); … g(1); } => { x(); … g(2); }` is a `HOLE:` when a comment between them changes; write it with its code: `replace { // One.⏎ g(1); } => { // Two.⏎ g(2); }` (⏎ is a line break).
- An empty side names a whole thing, as `remove` does: `rewrite { g(…); } => { }` removes each site whole.
- Written text that is equal on the two sides is explicit context, also between two changes: `replace { a(); b(1); c(); } => { a(); b(2); c(); }`. Code that stays but goes to a new place inside the change is a named hole: `replace { let p = $j; } => { let p = match g { … None => ($j, None) }; }`; `refine` writes that form when the check accepts it.
- A whole new or removed thing is named whole; a `…` in it abbreviates that thing: `add fn f`, `remove { let x = …; }`.
- A thing that changes in place is a `replace` (or a `rename`), not a removal and an addition: a removed and an added thing in one place that are more than 50 % similar are refused with `SIMILAR:`.
- An equal definition that one statement removes and a different one adds is a `move` (`COARSE` names it).
- A new or removed whole item or file that is more than 50 % similar to a thing at a different place gets `warning: similar:` (also code that one statement removes and a different one writes again). A warning does not refuse the file; answer it: state the `move`, `copy`, `replace`, or `rename`, or confirm at the statement that the thing is new, name the compared thing, and give the reason:
  `add fn parse_v2 unlike fn parse: "a new format; parse stays for the old one"` (also `unlike file "P"`, `unlike { first tokens }`).
  A confirmation with no warning of its statement is refused (`UNLIKE:`); an empty reason is an error. `check --deny-warnings` refuses each open warning.
  Put the confirmation at the statement under which the warning prints: the one that writes the code again or adds the thing, not the remover (unless the warning names the removed thing).
  `refine` writes the `move` of a warning when the check accepts it (a node, a new `let`, code into an `add` with `$moved`).
  The clause ends its statement, after the anchor and after the inner block: `add { … } after { … } { move { … } to $a } unlike { … }: "…"`; before the anchor it is an error.
  Copy the name of a run from the warning: `unlike { assert ! ( v [ 0 … ] ) }: "…"`; a clause whose brackets do not pair is an error at its line, and the statement is checked with no confirmation.
- `check` prints the `map:` line of a file whose result equals the new tree; an accepted file has `0 holes over a change`.

## The statements

```
step "Why the change is made." {                 // a step holds statements for any files
    add fn nth_back    add fn x after { fn a … }  // a new item by kind and name: one such item in the scope
    add impl { Display for Gauge }               // an impl by its header
    add { c: … }                                 // a new field, variant, arm, statement, parameter, attribute
    add field c   add variant A                  // the same, by name
    add { macro_rules! a … b!(z); }              // a run of new nodes: the first tokens of A to the end of B
    add { let p = take(&$a); } { move { base.join(&n) } to $a }   // old code into new code: the move fills the hole `$a` of NEW
    add { pub fn a … pub fn d }                  // a run of items: the last one by its first tokens (also `remove`)
    add { : Index<usize> } after { pub trait S }   add comment "// Why." before { fn f … }   // a bound: write its `:` or `+`; a new comment above a node
    remove fn old_name   remove variant A   remove field f in struct S   remove { b: u8 }   remove { let s = …; } keep comment   // a removed node with its docs, attributes, `,`; `keep comment`: the plain comment above it stays
    replace fn parse                             // the item is new code: read it in the new tree
    replace { OLD } => { NEW }                   // OLD fits exactly one site
    replace { take($x) } => { both($x, $fallback) } { file "src/a.rs" { in fn old { move { default() } to $fallback } } }
    rewrite { $a.unwrap() } => { $a? }           // each site where OLD fits
    rewrite { g(1) } => { g(2) } except in fn c, in let t  // each site, but not in these scopes; one edit at many sites is one `rewrite` (the note `one shape` prints it)
    rewrite { h(); } => { }                      // an empty NEW removes each site (an element with its `,`)
    rewrite { fn $f:ident($..p) } => { fn ${f}_impl($..p) }   // a new name made from a hole
    move { OLD } to after { ANCHOR } { inner statements }
    move { pub struct Gauge<T> … } to file "src/b.rs" { inner }   // at the place of its code in the new tree
    move fn g to impl { B } in file "src/b.rs"   wrap { a(); } => { if c { … } }   // a target with scopes; into new code (`move { S } to fn f`: into the block that a wrap or an `add` writes)
    copy fn new to new_with_hasher { inner statements }       // the old item stays; `to x in impl { B } { inner }`: the inner statements change the copy
    copy fn lines in mod tests in file "src/a.rs" to lines in file "src/b.rs"   // keep the source and trace the new helper back to it
    copy { "a" => f(1) } { replace { "a" } => { "b" } }   copy { let a = …; a.go(); } to before { z(); } { … }   // no name: whole elements; after OLD or at the anchor
    move { let s = 0; for … } => { sum(v) } to fn sum in impl { S } after { fn a … } { inner }  // extract (also `in file "P"`)
    inline fn sum in file "src/a.rs" into { sum(v) } { inner }   // the body of old fn sum at the call
    inline let a                                 // `let a = E; f(a);` becomes `f(E);` (one use)
    move { E } => { a } to let a before { S } { inner }  // the reverse: each site of E becomes `a`; the `let` goes before S (default: where the new tree has it, as an `add`, with the plain comment above it); one site: `move { s($a) } => { s(a) } to let a`
    rename old_name => new_name   rename fn x => y   rename field f => g   rename local v => w   // each name token; with a kind (also `variant`): the places that can name it (`fn`: no `v.x` with no call)
    text "20 bits" => "26 bits"     // a part of each comment, doc, string literal; "\n" is a line end; "a.\n" => "b.\n" fits a line end
                                    // each string of the file is a Rust string: `\"` is a `"`, `\\` is a `\`; an answer prints it so
    doc fn level   doc variant A   doc field f   doc file "P"   // the doc lines (`//!` of a file) as in the new tree
    comment "part of the old text" => "// the new text"       // a whole comment; "" removes it
    move comment "part" to before { fn b … } { text "a" => "b" }   // the one plain comment or run of `///` lines that holds it (`in fn x { … }` chooses); inner `text`/`comment` change it (`comment "// x" => "/// x"`: it becomes a doc)
    file "src/a.rs", "src/b.rs" { … }   in fn get { … }   in fn f in impl { D for G } { … }   in macro m { … }   in file "P" { … }   // these files only; a scope
    in let known { … }   in let mut x { … }   in let { (a, b) } { … }   in stmt { v.push(…) } { … }   in arm { Carry::None } { … }   // one `let` by its pattern, one statement by its first tokens, one arm
    in use a::b { add { C } after { B } }   in use { a::{B, C} } { remove { C } }   // a `use` item by its path; `use a::B;` gets braces; the braces follow the leaves of the result
}
add file "src/new.rs"      remove file "src/old.rs"      file "src/a.rs" => "src/b.rs" { … }
file "src/a.rs" => mod a { … }   mod a => file "src/a.rs" { … }   // a module file becomes `mod a { … }`, and back
file "old.md" => "guide.md"   folder "a" => "b"
file "jobs.yml" changed {
    replace "beta" => "stable" after "toolchain: "
    insert "  - run: cargo test\n" before "  - run: cargo doc\n"
    delete "  - run: cargo fetch\n"
}
file "Cargo.toml" changed "edition = \"2018\"" => "edition = \"2021\""
file "Cargo.toml" changed key "dependencies.ureq.features"
file "run.sh" mode   // the mode changes: the executable bit, a file that becomes a link, a new link target
```

For a literal file change, give the old and new text in an existing UTF-8 data file. For a rename, name the destination path and match the original text. Give a unique replacement directly, or put related edits inside `changed { … }`. Use `replace "old" => "new"`, `delete "old"` and `insert "new"`. Coordinates are invalid.

Inside `file "a.py" changed { … }`, use `move "TABLE = [1, 2]\n" to "b.py"` for a block that leaves one file and appears unchanged in another. It must be unique at both ends. The move inserts the block in an existing destination. For a new destination also write `add file "b.py"`. Explain any new or rewritten parts separately. A statement on the bytes of a Python, JavaScript, or TypeScript file reads no syntax of it: prefer statements on its code.

For an insertion, append `before "right"`, `after "left"`, `at start` or `at end`. The insertion touches the anchor directly. For a replacement or deletion the same forms can distinguish repeated text. The anchor and old text together must occur once, or the old text must touch the specified file boundary. Anchors use the old file and can overlap other edits. Preserve the exact whitespace and line endings in the operands.

For a change to one existing TOML value, write `changed key "package.edition"`. A dotted TOML key can select a value inside an inline table, such as `dependencies.ureq.features`. The checker reads the two values and substitutes only their source spans. State changes to other values, comments, or whitespace separately. Use `file "Cargo.toml" added key "package.edition"` or `removed key` when a value appears or disappears. A key addition or removal includes the assignment and its separator.

Apply one literal substitution across data files with `files under "tests/cases" ending ".case" changed "old" => "new"`. The directory is relative to the tree root and includes subdirectories. At least one old path must match. Every selected file must contain the old text exactly once. A selector follows files through renames.

Use separate steps for independent effects, including a local edit to a file that a shared rule selects. Edits at different places can appear in any order. Insertions at the same place follow declaration order. The edits must explain every changed byte without overlap. See [data file examples](README.md#changes-inside-utf-8-data-files).

- A target, and an item of `add`, `remove`, `replace`, `doc`, `inline`, `copy`, `move fn`, takes scopes
  after its name: `fn s in impl { D for K } in file "src/b.rs"` (a target scope names the new tree; `add fn c in impl { B }`: the old impl).
- A scope and a `doc` name an old item by its old name and old head (`in old fn new` says it when a statement
  adds a new `fn new`); its new side is the item of its `rename fn new => x` (an impl: `impl B` after `rename struct A => B`).
  `in file "P"` keeps the item at the top level of P when P has twins of the name.
- With no `file`, a statement applies in each Rust file of the new tree (in a change with no Rust file: see [the other languages](#javascript-typescript-and-python)). `replace`, `remove`,
  `move`, `copy` fit one site; `rewrite`, `add`, `rename`, `text`, `comment` fit each site.
- Nest `file` outside `in`. Explain each change to existing data with a TOML key or exact text edit. Use `mode` for permissions and symlink targets.
  A statement ends at its last part: an `in A in B … {` on a later line than its target starts an entry.

## The place of an added node

- An `add` pattern is text of the NEW tree. An anchor (`after { … }`, `before { … }`) is a
  pattern on the OLD tree that fits one site. The node goes with a moved anchor. The result
  must show it next to what the anchor became (also when it changes), else it is false.
- With no anchor, the node goes where the new tree has it: after the old partner of its
  neighbor (the item of the same name, or the one equal node in the parent item), and the
  result must have it between its neighbors of the new tree.
- A visibility is named by its item or field: `add { pub } before { mod a; }`, `add { pub } before { f: u8 }`, `in mod a { remove { pub } }`. A variant that gets fields is `replace { V } => { V(u8) }`. A changed or twin neighbor does not fix the place of an `add` (also in code that a move fills): give `after { OLD }` (of equal new nodes, the one next to the anchor). With no anchor, `add { _ }` is false when its list has more such nodes than new ones. A run
  that moves into a fn takes a changed neighbor by index. A new neighbor needs a true statement.
- `add fn level` is false when the old tree has `fn level` and no statement renames, moves, or removes it.
- A site inside an item that a statement adds whole is no site of an `add`. In a new file that
  moves fill, an `add` takes its place from the new tree; `in` and an anchor name a moved node by its new place.
- A trait fn that the old tree declares with `;` takes a body: `add { { … } }` in its scope, or
  `move { BODY } to fn a in trait I` (the same head, or the one decl of the name; it can move).
- A move whose code the new tree has in code that a different statement writes (an `add` from
  the new tree, a `wrap` NEW) fills it there. An `add` into an empty body takes its one gap.

## Patterns

- Code inside `{ }` is tokens of the language of the file; in Rust, spaces and line breaks do not count.
- Holes as in `macro_rules!`: `$x` fits one syntax node; `$x:expr`, `$x:ty`, `$x:pat`,
  `$x:stmt` (with its `;`), `$x:item`, `$x:path`, `$x:block`, `$x:literal`, `$x:lifetime`,
  `$x:ident`, `$x:tt` ask for a kind; `$..xs` fits a run of token trees inside one group;
  `${x}` is `$x` and can be part of a name on a NEW side.
- `…` (or `$..`) is a run that binds nothing (inside a string it is text). A run takes whole token trees inside the
  brackets where it starts; it can run into later items or statements. A pattern that starts
  or ends with `…` fits only whole nodes or whole list elements. A site is a node that fits: a fit that holds a different fit is no site, unless that fit lies in a named hole of it (then both are sites, also from one token: `f($a)` fits `f(f(1))` two times, `$a + $b` fits `x + y + z` two times). A site in a part that NEW drops has a note.
- A site that starts after the attributes and docs of an item grows to the whole item; write
  its visibility (`pub(crate) fn a …`). A fit as an element and a fit as a node of one kind are two sites. A hole
  that occurs two times binds equal text: `g($x, $x)` fits `g(c, c)`, not `g(a, b)`.
- A call `run($a)` fits no head `fn run(a: A)`. A pattern that ends with `;` fits only whole statements or items. An end `…` is not empty; an end
  `$..x` takes up to a list element end. A token fits a whole token only (not the `&` of `&&`); a path, a whole path only (`F::g` fits no `m::F::g`: the answer names such sites; write `$p::g`). `a && …` fits the whole `&&` chain.
- In a macro input, a hole `$x` binds a node of the parse of its element (`$d` fits `&e()`); the runs between `,` are the elements (`vec![S { a: 1, b: 2 }]`: the fields); the alternatives of `A | B` are elements with `|`. Semilla reads a macro input as Rust code: the answer names the sites there apart; leave one out with `except in let x`. An end `,` of a list never counts, except in a macro input and in a tuple of one element. `$$` is one `$` token of the code (`m!($$x)`); a `$` inside a literal or a comment is text as it is (`s("$x")`, not `$$`). In `add`, `$name` is also text, but `$..` is a run; the forms of the tool write each `$` token as `$$`.

## Comments, docs, and attributes

- The attributes, the doc comments, and the plain comments directly above a node belong to
  it (`add { Busy }` takes them; an added node under a plain comment that stays (its node stays, `keep comment`, a `replace` of it) takes that comment and writes only its new lines after it, and the old `///` run when its new doc starts with it and no `doc` names the old node); so do a comment at the end of its line and its `,`. `remove`, `move`, `add`, and an anchor
  take them; no other statement writes them. A plain comment above the first attribute is not its part.
- An attribute is a node of its own (`add { #[must_use] }`, `remove { #[inline] }`), a part of the element after it (no `,`); added before a second attribute, it goes under the comment of it when the new tree has it so.
- `replace` and `rewrite` keep the docs and comments above their site, up to the first comment
  of OLD. A `replace` whose NEW is read from the new tree (`…`) takes the new comments; its holes
  stay old code. A comment above a `wrap` site stays above the new node unless OLD or the new tree has it inside;
  an anchor on wrapped code names the place outside the new block (new code inside it goes in the NEW of the `wrap`).
- A plain comment counts by its text and by its place. A line after "\n" of a `text` (FROM and TO) with its marker is the comment line as written (`"\n//! - y"`: its spaces count); with no marker, it is the text after the marker and the spaces of the old line. A run of `//` lines is one comment; a `//` inside `{ }` runs to the line end: put the `}` of `{ /// doc` on the next line.

## JavaScript, TypeScript, and Python

Semilla reads the syntax of `.js`, `.mjs`, `.cjs`, `.jsx`, `.ts`, `.mts`, `.cts`, `.tsx`, `.py`, and `.pyi`
files. The statements, the holes, the scopes, the answers of `check`, and the review are the ones of
Rust, and the code inside `{ }` is code of the file:

```text
step "Read the limit from the options." {
    file "web/queue.ts" {
        in interface Options { add { limit?: number } }
        in fn push in class Queue {
            replace { this.items.length > 10 } => { this.items.length > limit }
            add { const limit = this.options.limit ?? 10 } before { if (…) { … } }
        }
        in use "./log" { add { warn } after { info } }
        add const EMPTY
    }
}
```

```text
step "Close the file when the read fails." {
    file "app/read.py" {
        in fn read {
            wrap { data = handle.read() } => {
                try:
                    …
                finally:
                    handle.close()
            }
        }
        in use os { add { sep } after { path } }
        remove field mode in class Reader
        doc class Reader
    }
}
```

- **Files.** Put the statements of a file in `file "P" { … }`. A statement in no `file` entry reads one
  language: Rust when a Rust file changes, else the language with the most changed files. JavaScript and
  TypeScript count as one language. A `rename` or a `rewrite` there applies to each file of the
  language, a committed bundle too.
- **Names.** `fn` is a function, a method, or a constructor. `class`, `interface`, `namespace`, `enum`, and
  `type` are the words of the language. `const` is a name at the top level of a file, also with `let` or
  an arrow function as its value, and `NAME = …` in Python. `exports.run = function () { … }` at the top level
  is `const run`, and `rename field run => go` renames it and its uses. `field` is a property or an attribute of a class.
  A property of an object with a function as its value is a `fn` (`in fn append { … }`), and a name in brackets stays as
  it is (`in fn [Symbol.iterator] { … }`).
- **Local scopes.** `in let x { … }` is a local variable of each kind, `in arm { 1 } { … }` is a `case` or an
  `except`, and `in use a.b { … }` or `in use "./a" { … }` is an import by its module.
- **The new variable** of `move { E } => { a } to let a` gets `const` or `let` as in the new tree.
- **The end of a statement.** A `;` that JavaScript can leave out does not count, and `{ a() }` fits `a();`.
  Between two statements in `{ }`, write a line break or a `;`. A line break alone is no change, except
  in the text of a template, of a string, and of JSX.
- **Python.** The indent is code. Inside `{ }`, write a block as in a file: each deeper line is in the block of
  the line above it, and the first line sets the left edge. A short form on one line is fine for a pattern:
  `{ if x: … }`. A change from 2 spaces to 4 spaces is no change.
- **Comments and docs.** `doc` states the `/** … */` above an item, or the docstring of a class, of a function, or
  of a file. `comment` and `text` take `//`, `/* … */`, and `#`. A line break of a `text` is the end of a comment
  line and the start of the next one, also in a docstring.
  An empty line parts a comment from the code below it. `add fn f` does not write such a comment: write
  `add { /** … */ function f() { … } }`, or `add file` for a new file. `remove fn f` and `move fn f` take a `/** … */`
  above `f` with them, also over an empty line.
- **`$`.** In JavaScript, `$` can be in a name. In a pattern, write each `$` of a name two times: `$$item` is the
  name `$item`, and `$$$$item` is `$$item`. `rename $item => $entry` takes the names as they are.
- **What is not checked.** The check of the intent file does not compile these files. There is no judgment of
  a statement and no proof, and a name is a text: two names with one spelling are not proved to be one symbol.
  The graph page has a note under a `rename` with the items that its places mean. Each output says `not compiled: N files`. `semilla step` runs the type checker of TypeScript, of Python, and of
  Go, and it does not store a step that makes an error. Run the tests of the project.
- **Code that the grammar does not read.** `check` still compares its tokens, and there the line breaks count.

## Go, Java, C, and C++

Semilla reads the syntax of `.go`, `.java`, `.c`, `.h`, `.cc`, `.cpp`, `.cxx`, `.hh`, `.hpp`, `.hxx`, `.ipp`, `.inl`,
`.tcc`, and `.tpp` files. The rules of the part above are the same here: files, the end of a statement, comments, what
is not checked, and code that the grammar does not read.

```text
step "Stop the read at the limit." {
    file "store/read.go" {
        add { "errors" } before { "fmt" }
        in struct Reader { add { limit int } }
        in fn Read {
            wrap { r.fill() } => { if r.limit > 0 { … } }
            replace { return nil } => { return errors.New("the limit is too low") }
        }
        doc fn Read
    }
}
```

```text
step "Keep the last error." {
    file "src/Queue.java" {
        in class Queue {
            add { private Error last; } after { int size; }
            in fn push { replace { throw e; } => { last = e; } }
            add fn last
        }
    }
}
```

```text
step "Read the size from the header." {
    file "src/size.c" {
        add { #include "header.h" } after { #include <stdio.h> }
        add macro MAX_SIZE
        in fn size { replace { 16 } => { header_size(h) } }
        in fn check {
            wrap { log_size(h); } => {
                #ifdef DEBUG
                …
                #endif
            }
        }
    }
}
```

- **Names.** `fn` is a function, a method, or a constructor. `class`, `interface`, `struct`, `union`, `enum`, and
  `namespace` are the words of the language, and a record of Java is a `class`. `type` is a `typedef`, a `using a = …`,
  or a type of Go with no members. `const` is a constant of Go, `var` is a variable of a file, `field` is a member
  with a value, and `macro` is a `#define`.
- **One name, more than one item.** Overloads, a prototype and its body, and the specializations of a template have
  one name. `fn f` means the one with a body in each statement: a prototype in a class or in a header is a node to
  write as a pattern (`add { void f(); }`). For the others, write a pattern
  (`replace { int f(char c) { … } } => { … }`) or a scope that holds one of them.
- **One name in two types.** A function that stands outside its type takes the type before its name: `in fn A::f { … }`
  and `in fn A::~A { … }` in C++, and `in fn A.f { … }` for `func (a *A) f()` in Go. `n::A::f` is the full path of `A::f`.
- **Go.** Each statement has an end, also after a `}`. A method is an item of the file and not of its type:
  `in fn Read { … }`, or `in fn Reader.Read { … }` when a different type has a `Read` too. A group `const ( … )` or `import ( … )` is a list, so `add { "errors" }` puts an import into it.
- **Directives of C.** Between two items of a file or two members of a class, each line of the preprocessor is an item of
  its own: `add { #ifdef A }`, and an `add { #endif }` for its end. More than one `#endif` can be equal, so give each one a
  place with `before` or `after`. In a function, an `#if` with its `#endif` is one statement with a block, so `wrap` puts
  code into it.
- **Macros of C.** No preprocessor runs. A macro that the grammar cannot read (`API_EXPORT`, `GUARDED_BY(m)`) is a part
  of the declaration on its line, or a statement when it is alone on its line. When a macro opens a block or hides
  one, `check` names the place that does not fit; then write a larger pattern around it.
- **Code with an open brace.** When each branch of an `#if` opens the same block, the code of the function has more
  `{` than `}`, and it cannot stand in the `{ }` of an intent file. Write smaller patterns inside the function.

## Composition

- An edit inside a hole of a different statement applies to the text of that hole. A moved
  node is a hole, so inner statements change it (an inner `add` finds its place in the new
  node). A copy is made from the old item: only its own inner statements change it, so state an
  edit of the old item (`add { #[inline] }`) inside the `copy` too. Inside a move or a copy,
  `doc fn X` names the node by its old or new name; a head `replace` must write the new name.
- An edit in code that a different statement removes or replaces, outside its holes, goes with
  that code (a note says so); if each site is such code, the statement is false ("no effect"); code that a `remove` takes away is no site of a different statement.
- In an extract, the head of the new item comes from the new tree and its body is the moved
  run; inner statements change it. In a scope that `add` makes (`add impl`), the run fills it. A
  new `impl T` that holds only the new item is made by the extract, also beside other `impl T`. A split function: `rename fn a => b` + `in fn a { move { REST } => { self.c(x) } to fn c in impl { S } { inner } }`; a body into new code: `remove fn f` + `add { … $b … } { move { { BODY } } to $b }`.
- A move whose code stays is false. `add file "P"` adds each part of P that no other statement puts there: `add file "P"` + `move { fn a … } to file "P" { inner }`; `remove file "P"` takes the rest after `file "P" { move … }`. Order never counts. A new file that a statement names (`in file "P"`, a target `… in file "P"`, `doc file "P"`) starts empty. A file in a moved folder keeps its own statements: name it by its old path or its new path. A new statement in the function that an extract makes: `add { S }` inside the extract (in an impl that `add impl` makes: `add { S } after { OLD }`).

## How to read `check`
- `statement 6 … add: FALSE: the node of new line 40 is at a wrong place: …`; "no effect at": a site is gone. "fits N sites": add tokens or narrow the scope. "DIFFERS": the result is not the new tree.
  "the run is split at new line N": a new node lies inside the moved run there; move each part.

## Conditions and shared bindings

A `where` clause selects sites by the token text of a named hole in OLD. It follows NEW,
comes before `except` and inner statements, and works on `replace` and `rewrite`:

```text
rewrite { super::$name } => { $name } where $name in { Names, Made }
replace { $receiver.go(1) } => { $receiver.go(2) } where $receiver == { self.cache }
rewrite { $receiver.go(1) } => { $receiver.go(2) } where $receiver != { self.cache }
rewrite { $receiver.go(1) } => { $receiver.go(2) } where $receiver not in { a, b }
```

Join conditions with `and`. For equality or inequality, the right operand can also be another named hole from the same old site, as in `where $left == $right` or `where $left != $right`. Both names keep their own source ranges. A braced value is literal Rust tokens, with no hole. Equality and
inequality take one value in braces. Membership takes comma-separated values; a comma
inside brackets belongs to its value (`where $range in { (a, b), (b, c) }`). Spaces and
plain comments do not count in a value. A condition on a run `$..args` names it as `$args`.
Every condition must name a hole in OLD. An empty set and a pattern with no selected site
are errors. A `replace` still needs exactly one selected site. A `rewrite` still changes
every selected site in its scope. The rest of the diff still needs statements.

A condition does not turn a hole into changed code. For example,
`rewrite { $name() } => { checked() } where $name in { read, write }` hides a removal in
`$name` and is refused. Write the changed names explicitly in separate statements.

A `bind` block shares the values of named holes from exactly one old-tree site:

```text
bind { let chosen = $key; } {
    rewrite { cache.get($key) } => { cache.lookup($key) }
    rewrite { cache.put($key, $value) } => { cache.insert($key, $value) }
}
```

Each `$key` in an enclosed search must match the captured token text. Each local match
keeps its own source range: a binding does not copy the code from the capture site.
Other holes, such as `$value`, remain local to each statement. A shared hole on NEW must
also have a local binding on OLD, as before. Bindings do not substitute item names,
file paths, comments, or strings in the intent.

The capture pattern can have a `where` clause. It must have a named hole and exactly one
site, even when two sites have the same values. A bind does not narrow the search scope,
make an edit, or cover any change. Its body must not be empty. Nested bindings can add
names but cannot redeclare an outer name. The names stop at the end of their block.
Statement order does not change their values: each capture reads the old tree.

These are syntax bindings. Equal names do not prove equal symbol resolution. There are
no control-flow, type, or mutation conditions. Use a binding when its relationship helps
the reader; keep a literal name when the capture adds no useful information.
