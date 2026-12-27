# Spike: an intent file as transformations of the old syntax tree

The question: can an intent file be a list of transformations of the old syntax tree, with
the one check "the transformations, applied to the old tree, give the new tree"?

The agent gives the mapping of the two trees. All the rest is deterministic. The intent file
is a certificate: the tool needs no search, no compile, and no name record. See `GUIDE.md`
for the writer. The [upstream PR corpus](tests/upstream/README.md) contains worked examples and replay instructions.

## Current use

`semilla-transform` is the library used by `semilla step`. The standalone binary retains
its name `spike-transform`; it checks the mapping without compiling the target code.
Build it from the workspace root with:

```sh
cargo build --locked -p semilla-transform --bin spike-transform
```

Start with [GUIDE.md](GUIDE.md) for writing an intent and
[tests/dogfood/README.md](tests/dogfood/README.md) for replaying real changes.
The numbered parts below preserve the implementation history. Later parts supersede earlier
limits. The current rules for [holes](#a-hole-is-context),
[similarity warnings](#the-warnings-of-the-similarity), and
[bounded refinement](#the-bound-of-a-refine-run) apply together.

## The grammar

This outline shows the core forms. The additions below and the writer guide complete it.

```
file    := entry*
entry   := "step" STRING "{" entry* "}"
         | "bind" CODE conditions? "{" entry* "}"
         | "file" STRING ("," STRING)* "{" entry* "}"
         | "file" STRING "=>" STRING ("{" entry* "}" | "changed")?      (a statement)
         | "folder" STRING "=>" STRING                                 (a statement)
         | "in" TARGET ("in" (TARGET | "file" STRING))* "{" entry* "}"
         | stmt ";"?
TARGET  := KIND NAME | "impl" "{" HEADER "}"      KIND := fn struct enum union trait mod const static type macro class interface namespace
SCOPED  := TARGET ("in" (TARGET | "file" STRING))*   (an `in TARGET {` on a later line than the name of `remove`, `replace`, `doc`, a copy, or an extract starts an entry)
stmt    := "add" TARGET | "add" CODE place? inner? | "add" "comment" STRING place | "add" "file" STRING ("{" entry* "}")?
         | "remove" SCOPED | "remove" CODE | "remove" "file" STRING
         | "file" STRING "changed" (STRING "=>" STRING | "key" STRING | "{" edit+ "}")?
         | "replace" SCOPED | "replace" CODE "=>" CODE conditions? inner? | "rewrite" CODE "=>" CODE conditions? except? inner?
         | "move" CODE "to" ("file" STRING)? place inner? | "copy" SCOPED "to" NAME ("in" TARGET)* inner?
         | "move" (CODE | SCOPED) "to" SCOPED inner? | "move" CODE "to" "$" NAME inner? | "move" CODE "=>" CODE "to" SCOPED place? inner?
         | "inline" SCOPED "into" CODE inner? | "inline" "let" NAME | "doc" SCOPED | "wrap" CODE "=>" CODE inner?
         | "rename" NAME "=>" NAME | "comment" STRING "=>" STRING | "text" STRING "=>" STRING
edit    := ("replace" STRING "=>" STRING | "delete" STRING) anchor? | "insert" STRING anchor | "move" STRING "to" STRING
anchor  := ("before" | "after") STRING | "at" ("start" | "end")

conditions := "where" condition ("and" condition)*
condition := "$" NAME (("==" | "!=") CODE | ("in" | "not in") "{" VALUE ("," VALUE)* "}")
except  := "except" "in" TARGET ("," "in" TARGET)*
place   := "after" CODE | "before" CODE | "at" "start" | "at" "end"
inner   := "{" entry* "}"
CODE    := "{" tokens of the language of the file, with balanced brackets; `…` is the run `$..` "}"
```

The grammar also accepts these forms:

- `add SCOPED place?`, `remove field NAME`, `remove variant NAME`, and the corresponding
  `doc` and kind-qualified `rename` forms. `rename local OLD => NEW` names local bindings.
- `remove CODE keep comment` keeps the plain comment above the removed code.
- `copy CODE ("to" place)? inner?` copies whole list elements in one file. Named copies can
  have target scopes, including `in file "PATH"`.
- `move comment STRING to place inner?` moves a comment or a run of doc lines.
- `file "PATH" mode` states a file-mode or symlink change. `doc file "PATH"` states inner docs.
- `file "PATH" => mod NAME inner?` and `mod NAME => file "PATH" inner?` move between a
  module file and an inline module.
- `in let NAME`, `in let { PATTERN }`, `in stmt CODE`, `in arm CODE`, and `in use PATH`
  (also `in use CODE`) select scopes below an item. `in file "PATH"` selects a file.
- `unlike THING: "reason"` ends a statement, after its anchor and inner edits. `THING` is
  an item target, `file "PATH"`, or `CODE`. It confirms a matching similarity warning.

The file is lexed by the Rust lexer of `ra_ap_syntax`. An error in the file is an entry of its
own with its line. A `//` comment inside `CODE` runs to the line end; when it takes a `}`, the
error names the comment line.

A `replace` can receive moved code in a named hole of its new side. For example,
`replace { take($x) } => { both($x, $y) } { file "src/a.rs" { in fn old { move { default() } to $y } } }`
keeps the original argument and imports the fallback from the old helper. Each moved
hole has one source and one destination. The replacement and its inner moves describe
one site. A named copy into a new impl is placed inside the statement that adds the impl
or its file.

## The file is a mapping

The size of a file follows the decisions of the author, not the changed lines:

- An added node is named: `add fn nth_back`, `add impl { Display for Gauge }`, or `add { c: … }`
  (its first tokens, `…` for the rest). A run of nodes is `add { macro_rules! a … b!(z); }`. The
  text comes from the new tree, and the place is where the new tree has it: after the old
  partner of the nearest element before it, or before the old partner of the nearest element
  after it, or at the start of the scope. A partner is the item of the same kind and name, or the
  one node of the same kind with equal tokens. `add` applies at each site where the pattern fits.
- A removed node is named: `remove fn x`, `remove { b: u8 }`.
- A changed node gives its two sides only as far as they differ: holes keep equal parts
  (`replace { fn f($..p) -> u8 { $..b } } => { fn f($..p) -> u16 { $..b } }`), and `…` on the NEW
  side reads the new text from the new tree. `replace fn parse` says "this item is new code".
- A new file is a statement: `add file "x"` adds its top-level elements that no other
  statement puts there. Moves into the file run first. `add file "x" { add fn a … }`
  adds items one by one, and then each item needs a statement. See
  [the parts of a new file](#the-parts-of-a-new-file) for the limits.
- Checks of the names: `add fn x` is false when the old scope has `fn x`; `remove fn x` is false
  when the new scope has `fn x`; an added node is false when the new scope has no more copies of
  an equal node than the old scope.

## The semantics

1. **Tokens.** A text is a list of tokens: a word, a literal, a lifetime, one character of an
   operator, or a doc comment. Spaces and plain comments are not tokens.
2. **Match.** A pattern is literal tokens and holes. `$x` binds one syntax node or one token tree,
   shortest first, with backtracking; `$x:KIND` asks for a kind; `$..x` binds a run of token trees
   in one group; `…` is a run that binds nothing. A hole that occurs again binds equal tokens. A
   site is one node or a run of whole sibling nodes. A pattern that ends with `;` fits only whole
   list elements; a pattern that starts or ends with `…` fits only a whole node or whole elements.
   A plain comment of a pattern must be a comment of the site.
3. **Scope.** A scope is a set of places (a range of an old file and the same range of the new
   file). The top scope is each Rust file; `file` and `in` narrow it. `in impl { G }` that fits two
   impl blocks is two places. A statement for one site must fit exactly one site over all places.
4. **Trivia.** The attributes, doc comments, and plain comments directly above a node, the comment
   at the end of its line, and the `,` after a list element belong to the node: `remove`, `move`,
   `add`, and an anchor take them. `replace` and `rewrite` keep them, unless OLD holds a comment or
   NEW is read from the new tree. A comment at the edge of a hole stays in the hole.
5. **Edits and composition.** A true statement gives edits of byte ranges of the old text; a part
   of an edit is new text or an old range (a hole) rendered with the edits inside it. An edit inside
   a hole of a different statement applies in that hole; an edit in the range of a different
   statement but outside its holes goes with that range (a note says so); each other overlap, and
   two insertions at one point with no order from the new tree, is a conflict that makes both
   statements false. A statement whose edit holds a parse error of the result is false (when the
   new file parses). These rules use only the old ranges, so the order of statements never counts.

## The check

The engine stays "apply, then compare": the result is the old text with each edit; an added
node's text is read from the new tree. The compare makes it a check of a complete mapping:

- A Rust file is equal when the result parses where the new file parses, the tokens are equal,
  and the plain comment units are equal in text and in place (the token after each). Layout never
  counts. A `,` before a close bracket does not count, except in a macro call and in a `( )` with
  one element. A file that is not Rust is equal when its bytes are equal.
- "Kept" is exactly this compare: each old token outside every site must be at its place in the
  new file, and each new token must come from a kept token, a statement, or an added node.

`check` prints each statement with its sites by file, its notes, or the reason why it is false;
then each file that differs with the first token or comment that differs (a missing comment is
named at its own place). `result` prints the result text. `inventory` lists the units that are not
equal by name, with the scope text to write, and "only plain comments differ" with the comments.

## The proof of a place, moves between files, and copies

- **An added node is at its place only when the tool shows it.** The neighbors of a list
  element are its sibling nodes and doc comments; a neighbor's key is the kind and name of an
  item, else its tokens. After the composition, each node that comes from the new tree (an
  `add`, a `copy`) must have the same neighbor keys in the result as in the new tree; else the
  statement is false and the message names both pairs. The tool looks for the old partner of
  a neighbor in the old twin of the parent item, so equal lines in other bodies do not count.
- **Two statements that add one node of the new tree** are both false, unless one is an inner
  statement of the other. An added named item that the old scope has is false: it changed.
- **A move between files** exports the moved hole from its old file (with the edits of the
  inner statements in it) and imports the text at the place in the target file. All files
  compose in rounds until no statement turns false and the moved texts are stable, so a
  statement that is false in one file gives no edit in any file. The target can be a new
  file of the new tree (it gets an empty old text), and the source can be a removed file.
- **A copy** is an insertion of the old item's text with the new name, as a hole that holds
  only the edits of the copy's own inner statements: an edit of the old item stays there.
  A named item can go to an existing or new file. For example, `copy fn parse in file
  "src/a.rs" to parse in file "src/b.rs"` keeps the source function and records it as
  the origin of the new one.
- **Inner statements of a false statement** are still checked and reported, with a note that
  they are not applied; inner statements that cannot run are "not checked".
- **The attributes of an item** are list elements of the item; the docs above an attribute
  are elements too, not part of it.
- **A trailing `,`** does not count in the fit of a pattern, on either side.
- **A `{` with no `}`** in the intent file stops the parse of its list: no statement after it
  gets a number or a result, and the error says so.

## The pairs, the granularity rule, and the review view

**The token map.** The composition records a trace: each part of a result is old text from a
byte (kept, or carried by a move or a copy), the text of a statement, or text that a statement
imports from a different file. An accepted result has the tokens of the new tree in order, so
each new token and comment unit gets a source, and each old one gets an image or the statement
that removes it.

**`pairs OLD NEW FILE`** prints the units of the list elements (the items of a file, a module,
an impl, a trait; the statements and the tail of a block at each depth; the fields, variants,
arms, parameters, generic parameters, `use` leaves; the attributes and docs of an item). One
line for each unit, indented by depth: `KIND OLD -> NEW by STATEMENTS`, a side is
`FILE:LINES PATH`. The kinds: `kept` (a run of kept siblings is one line `kept xN`, paired in
order), `changed` (`(in parts)` when only its children change), `moved`, `copied`, `added`,
`removed`, `group K to M`. The rules:

1. Under a pair of parents, an old child and a new child are linked when a kept token of the
   old child is in the new child. A set of linked children is one unit: 1 with 1 is a pair, k
   with m is a group. A pair is kept when its tokens and comments are equal and none is made
   or removed; else it is changed, and its children are paired the same way.
2. A child with no link: the old children that statement S removes and the new children that
   S makes, under one pair of parents, are one unit. 1 with 1 of the same kind is a pair whose
   children are paired the same way; k with m is a group; old only is `removed`; new only is
   `added`.
3. A child that a move takes to a different parent, or a copy repeats, is paired with its old
   node (`moved`, `copied`, `and changed` when its tokens change).

The output ends with the measure; `check` prints it too. Each changed token lies in a unit
that is not kept: the measure counts the exceptions (`tokens outside a unit that is not kept`).

**Coarse.** An equal definition that one statement removes and another adds is `COARSE`
(exit 1): state the move. The checker can prove a finer form for that answer. Equal text
written on both sides of a replacement is explicit context and is accepted. A hole must
hold code that stays; a hole over changed code is `HOLE:`. A whole thing removed and added
at the same place, or replaced whole by name, is `SIMILAR:` when its similarity exceeds
50 %. See [the causes of `COARSE`](#the-causes-of-coarse) and
[the similarity measures](#the-measures) for the current rules.

The earlier rule rejected equal elements inside a replacement. The numbered parts below
record that rule's development; the current hole rule supersedes it.

**`semilla intent review --flow --html review.html OLD NEW FILE`** opens the
offline report in graph mode when you load it in a browser. Each function and method
has a complete source graph per revision, with separate graphs for changed
closures and async blocks. `Verdict::method_graphs` uses the replayed token
images to match nodes, including across file moves. If a move replaces
the signature and splits the item, the two body braces carried by the
same move can still identify the function. It also matches unique
operations inside the same replacement. A renamed or rewritten node retains
both labels. Each edge stores its branch label for each revision where it
exists. The graph models explicit source paths. Macro bodies, calls, implicit
unwinding and runtime reachability are outside its scope.

The interactive review groups methods by intent step and statement. A
statement that touches several files appears once. The statement number
belongs to a recorded revision. `ProjectFlow::statement_files` records paths
from replay even when the displayed source has no lines for a statement.
**Group by** also offers a file browser. `Verdict::review_graphs` returns the
checked graphs and the source syntax of untouched methods in
edited files. `Files::index_project` adds file status across both trees and
the Rust bodies in equal files, including files the checker skipped.
The index contains source syntax in evaluation contexts such as functions,
closures and async blocks. The browser resolves control flow for an unchanged
body on first expansion. It caches the result by method object and the layout
by graph and revision view. Reloading the review releases both caches.

Each label can also record its enclosing statement on that revision.
`enclosing.parent` indexes the common node array. `enclosing.part` identifies
the branch, loop body, match arm, guard, condition or value. Follow these
links to recover the nesting depth. The UI draws a box around each parent
and its contents. Edges can cross boxes, for example when a `break` jumps
out of a loop. The combined view uses the new parent when a node survives
and the old parent when the node disappears. It draws one route for matching
outcomes that rejoin after a linear sequence of added or removed statements.
This leaves the stored edges and the two revision views intact.

**`review --flow [--step N] OLD NEW FILE`** adds the old and new Rust control paths
under the statements that edit them. You can also use `--step N` on its own. The
filter selects a one-based step in the complete checked review, including groups
of untitled statements. The view retains the statement numbers and shared line
marks. The library exposes these options through `Verdict::review_selected`.

`Verdict::control_flow` reads the syntax trees and the token owners from replay.
A carried keyword, match arm arrow or `?` can connect the sides across files.
The view tracks conditions, loops, match arms and guards, `let … else`,
short-circuit operators, `return`, `break`, `continue` and `?`. It also shows an
exit that gains or loses an enclosing guard or closure. A path gives lexical
context in that revision. It cannot prove a runtime effect, follow calls or
inspect macro expansions. The normal review still shows the source edits for
other languages and for code outside these constructs.

**`review OLD NEW FILE`** prints the view that a reviewer reads. The intent file is the
mapping; the view is made from it, one rule for each part (see the headers of `review.rs`,
`viewtext.rs`, `viewplan.rs`, `viewunit.rs`, `viewfold.rs`, `viewmove.rs`, `viewtable.rs`,
`viewflags.rs`):

- **The head:** the count of files, of statements by kind, and of lines that are new,
  removed, changed (`-` and `+`), moved, and copied; then the list of flags.
- **The contents:** the file is the table of contents. Each step with its sentence and, under
  it, one line for each statement: its number, its text on one line (cut at 80 characters),
  and the counts of its own lines (new / removed / changed / moved / copied), or `see [N]`
  when a different statement prints each of its lines (part 37). The number leads to the statement below.
- **The frame is the intent file:** the steps, the `file` and `in` scopes as nested headers,
  and the statements in the order of the file, each with its full text (long lines wrap, no
  line is cut), its `//` comments, and its inner statements below it. A `//` line indented
  more than its statement, after a line with an end comment, goes on with that end comment:
  it belongs to the statement above. No side of a statement is cut. An anchor of more than 60 characters shows one
  time; a later statement with the same anchor says `after the same anchor as [N]`.
- **The own edits of a statement:** a unit is a record of the pairs that is not kept and not
  a pair whose change is only in its children. A changed pair belongs to the statements that
  write or remove its own tokens; a moved or a copied node also to the statement that carries
  it. Under a statement: each unit of it that no other unit of it holds, as `-` and `+` lines
  with the file and the line numbers, with at most 2 kept lines around a changed line. Each
  changed line prints under its statement (part 37); a later statement of a line that prints
  under an earlier one says `see [a]: FILE:LINES`.
- **Moved and copied code:** `moved FILE:LINES PATH -> FILE:LINES PATH`, then only the lines
  that change on the way. A moved node of 1 to 3 lines with no change shows its lines. The
  moves of one statement with the same old and new item show one header. An added node that
  is also the new side of a move (a moved item with a new doc line) is no unit of its own.
- **A new parent:** the nearest loop, closure, or function around old code in the new tree.
  When a statement makes its head, each line of the old code with `return`, `break`,
  `continue`, or `?` shows (in a folded run of old code inside new code, and in a moved node
  with no change): such a line changes its meaning with its parent.
- **New and removed code:** each new line prints (part 37). Removed code: a doc text of more
  than 8 lines shows its first paragraph (at most 8 lines) and `… N more removed doc lines`. The
  other removed lines show in full up to 40 lines (a function of 40 lines fits one screen). Old code inside new
  code (a wrap, an extract, a move with a NEW side) is one line `… N lines, moved from
  FILE:A-B …`. The limit holds for each item by itself. Above the limit: the attributes
  and the head of the node; each item directly inside it by the same rule (in full when it
  fits the limit); with no item inside, its first 10 lines; and each line with `unsafe`,
  `return`, `?`, `panic`, `unwrap`, `expect`, `cfg`, or `cfg_attr`; `… N more lines` for
  each gap. A run of nodes of one statement shows
  one header. A `remove` whose code shows under no unit of it shows each node that it
  removes by the same rules.
- **Tables of literals:** a bracket group (an array or a macro input) of at least 16 elements,
  each one literal, on at least 2 lines between its open and its close line, is one line: in
  new or removed code its count and its first 3 elements; in a changed pair the two counts,
  the count of the elements that differ (by an alignment of equal elements), and the first 3
  of them.
- **Many places:** each place of a statement prints its changed lines; a place whose changed
  lines are equal token for token to those of an earlier place says so in one note (part 37).
- **Data files** show the changed lines under each statement that owns them.
- **Flags, only complete facts of the two syntax trees,** one line for each at its statement:
  a `cfg` attribute that changes, or that is added to or removed from an item that stays; more
  `unsafe` tokens on the new side of the units of a statement than on the old side. The view
  gives no flag for the public API and for tests: a flag that misses a break is worse than no
  flag, and the syntax cannot give these facts completely (a removed `impl X for [T]`, a
  narrowed bound, a removed supertrait, the visibility of a type, two tests merged into one).
  These facts come from the compiled level.

## What the prototype builds and what it does not

This section records the initial prototype. Its limits and the results in the following
parts are historical. The current forms are in [GUIDE.md](GUIDE.md); in particular, named
copies can cross files, bounds can be added with their separator, and macro input elements
participate in the mapping. The hole and similarity rules later in this reference replace
the original equal-element granularity rule.

Built: the grammar above, steps above files, named and leading-token forms, the placement
from the new tree with the proof of the place, moves in a file and between files, copies,
name holes `${x}`, text edits in comments and docs, attributes as nodes, `except`, statements
for files that are not Rust (named, not parsed), the trivia rules, composition with holes and
inner statements, the parse rule for true statements, the compare rules, the token map,
`pairs`, the granularity rule, `review`, and the unit tests.

The relations between two places:

- A new file that moves fill: the file has an empty old text; an `add` there takes its place
  from the new tree among the moved nodes, and the place check runs after the texts of the
  moves settle. `add file "P"` with no body adds the rest of P (see "The parts of a new file").
- A place that a statement makes: a `move` to a different file makes its node in the new
  file. A `file` entry that names only new files runs after each other entry; its places are
  the moved nodes (the old range of each node and its new range), then the whole new files.
  So `in`, an `add` with no anchor, and an anchor name a moved node by its new place, and an
  anchor fits the moved text. A site or an item of the new tree counts once.
- A move into an item: `move fn g to trait B`, `move { CODE } to impl { B for X } in mod m`.
  The target is the one item of the path in the new tree. When a statement adds the target
  (`add trait B`), the add leaves the range of the moved node open and the move fills it
  (the moved node is exported and imported there); with no such add the move is false. An
  old target takes the moved node at the place of the new tree.
- A wrap `wrap { OLD } => { if c { … } }`: the old code goes unchanged to the `…` of NEW, as
  a hole, so inner statements change it. In the pairs, an old element whose tokens are a whole
  element deeper inside a new element is kept there, and the new element is added.
- The sites of a pattern are its smallest fits (part 5f; the unit border of part 5e is gone).
  A run takes whole token trees and stays inside the brackets where it starts; it can leave
  its item or statement. A fit that holds a different fit is no site, unless that fit lies
  inside one hole of it (then it is code of the hole). Of two sites that overlap, the left
  one stays, unless the right one lies inside one hole of the left one: a site in the code of
  a hole is a site too (`g($x)` on `g(g(1))` has two sites; see part 43).
- The search keeps one fit for each start: the first fit where each run and hole takes as
  little as it can. It needs no search over the lengths of all runs: a longer fit from the
  same start holds the shorter one, so it can never be a site. Each start is one search with
  the marks of the matcher, so the steps still grow linearly with the scope (the step test).
- An `add` of a run of items can name its last item by its first tokens: `add { pub fn a …
  pub fn d }` fits the four items (the site grows to the end of the last element).
- The first doc or attribute of a node is a part of that node: a plain comment above it
  belongs to the whole node, so `remove { #[cfg(x)] }` keeps the comment. An added attribute
  goes to the same side of a plain comment as in the new tree.
- An old item that gets a new name and a new item that takes the old name: `add fn level`
  carries a claim on the old name token; it is true only when an edit of a different
  statement writes new text over that token (`rename`, `replace`; not `remove`, not `move`).
- An extract `move { RUN } => { CALL } to fn NAME { inner }` and an inline `inline fn NAME
  into { SITE } { inner }`: the run is a hole, the head of the new item is text of the new
  tree. The pairs go down into an added item that holds old tokens, so each moved statement
  pairs with its new statement.
- `doc KIND NAME`: the doc lines of the item become those of its new twin; the tool pairs the
  lines by equal text in order, so the form is never coarse. The check shows it as the finer
  form when each element of a coarse unit with no equal partner is a doc line, and a `move`
  when each such element has an equal element at a different place (a swap). Else it says
  "no finer form found". On the corpus: 7 of 9 shown forms pass (4 before); the two left
  have equal elements in different lists (a generic and a parameter; a closure parameter and
  its new body statements).
- The depth rule is not built: the granularity rule looks at one list level. A rule over each
  depth needs the alignment at each depth of each changed pair (the pairs already go down by
  `relink`) and a finer form with a hole at each depth; this part does not show such a form.
- A statement whose every edit lies in code that a different statement removes or replaces is
  false. The neighbors of an added node compare by tokens. A site of an `add` inside a new
  item is no site; with an anchor, the site is in the new twin of the anchor's item.

### Changes inside UTF-8 data files

Give each independent effect a step. For a TOML value, select the key with `file "Cargo.toml" changed key "package.edition"`. A literal replacement selects one unique occurrence in the old file. A bulk replacement selects one such occurrence in **each** matching old file. A separate edit can change another part of the same file.

```text
step "Switch all examples to the new command." {
    files under "examples" ending ".txt" changed "old-command" => "new-command"
}
step "Give the slow example a longer timeout." {
    file "examples/slow.txt" changed "timeout=5" => "timeout=30"
}
```

An anchor identifies a place in the old file. The checker verifies the exact text that the edit writes. A change to the event name on the same line will fail if the intent specifies a different event.

```text
step "Run native tests only for merge groups." {
    file "ci.yml" changed {
        insert "    if: ${{ github.event_name == 'merge_group' }}\n" after "  tests:\n"
    }
}
step "Use stable Rust for the compiler check and remove the separate download step." {
    file "ci.yml" changed {
        replace "beta" => "stable" after "toolchain: "
        delete "    - run: cargo fetch\n"
    }
}
```

A replacement or deletion must select one occurrence of the old text, including any adjacent anchor. Use `before "text"` or `after "text"` to state that context without claiming it as part of the edit. Use `at start` or `at end` for a file boundary. An insertion always needs a place. Insertions at the same place follow declaration order.

Use a literal move for unchanged text transferred between UTF-8 data files. For example, split a table out of a module and add a header in the new file.

```text
step "Move the format table into its own module so the importer can reuse it." {
    file "reader.py" changed {
        move "FORMATS = ['csv', 'json']\n" to "formats.py"
    }
    add file "formats.py"
}
```

The exact block must occur once in the old source and once in the new destination. It must leave the source and be new to the destination. Use the final paths after any renames. For an existing destination the move supplies the insertion. For a new destination, `add file` accounts for the complete file, including its new code. Incoming moves cannot overlap. Review shows the source and destination lines alongside the signed edits. Rust moves use syntax and token origins.

The checker collects the edits for each file and checks that all bytes between edits stay equal. The review marks the parts of a shared line under their respective statements. A permission change owns no text. For a rename, record the path change separately and name the destination in the individual content statements. A bulk selector matches the original paths and follows the moves.

The upstream and PR review scripts run `check-intents`. It requires a nonempty intent, an explanation for each step, and at least one statement per step. It rejects bare `file "path" changed` and `file "old" => "new" changed`. Existing mappings remain readable. Ordinary reviews flag unchecked UTF-8 changes. Line coordinates cannot specify edits.

Review notes identify possible transfers between files by looking for unique three-line blocks of at least 48 bytes after trimming, with at least two nonblank lines. This compares literal operands and added or removed data files. Confirm the origin against both revisions. The notes also call attention to one-sentence steps that add or remove at least 100 lines in whole files and to release-note steps that may describe a change as implemented.

Quality notes flag repeated literal substitutions when one selector covers exactly those paths in the same step. They also flag a single TOML value that could use a named key and literal statements with at least 100 lines across their operands. A named key reads its value from the target. Keep an exact replacement when the value itself is a requirement. Read each step against the rendered lines to check its behavior and split independent changes.

Not built:

- A copy of a new item (`copy` reads an old item).
- A rule "the more specific statement wins": `except` names the scopes instead, so the order
  of the statements still has no effect.
- `rename` is by text in its scope, not by name resolution.
- The order of a moved node among insertions at one point comes from its twin in the new tree
  (by name or equal tokens), else from `at start` / `at end`; a moved node that changes and has
  no twin, at one point with an `add`, is a conflict.
- An `add` of a bound gets no `+`: it is false (its result does not parse); write a `rewrite`.
- The pairs stop at the list elements: a change inside an expression, a macro call input, or
  a `macro_rules!` arm is a change of the element that holds it (`own tokens`).
- A finer form is shown for the runs of one list, for doc lines, and for a swap; a head change
  of a replaced item, or equal elements in different lists or depths, need the author.
- A run of methods of an impl as one `move`/`remove`, a split of an impl between files, an
  impl named by its header for `copy`/`move`, a rewrite that
  applies inside each copy, and the forms of section C other than `doc` are not built.

## Part 5b

- The sites of an `add`: a site is dropped only inside an item that a statement makes whole
  (`add fn x`, `add { fn x … }`, a copy target, an extract target); an item that a different
  statement renames or gives a new header keeps its sites (a regression of part 5).
- The cost of a check: each try of a finer form is a full apply; a check tries at most 4
  forms, and it reuses the outcome of its first apply. Test: the count of applies is the
  same for 2 and for 12 coarse statements.
- A moved item whose key an inner statement changes takes its place among insertions from
  the new item of its kind with the most equal tokens, so the order of the statements has
  no effect. A property in the test harness applies each test intent file also with each
  list reversed and new statement numbers, and compares the results.
- An insertion at the edge of a node that moves to a different file stays in the old file.

## Part 5c

The definitions that make "true" and "accepted" right:

- **A copy.** A hole of old text holds an edit only when both edits belong to the same copy (or
  to no copy). So an inner statement of a copy changes the copy, and a statement outside it
  changes the old item. An inner edit with no home in the copied text (it holds the name token)
  is false. A copy carries its node also inside the same parent, and the token that a copy
  repeats is no image of the old token: `pairs` pairs each copied child with its old child, and
  the children that an inner statement changes form its unit, with the granularity rule.
- **A site with no effect.** A site where each edit of a statement goes away with code that a
  different statement removes or replaces leaves the list of sites; a note names it. A
  statement with no site that has an effect is false.
- **The remover of a token** is the smallest edit that overlaps it outside its holes, so a text
  edit inside a doc comment removes that doc comment. An edit inside a comment adds no line end.
- **A unit of one statement** never crosses a linked (kept) child: under a pair of parents, the
  children of one statement between the same two kept children form one unit. An old child in
  a moved node is in the run of the point of the move.
- **The same code at a different place.** Under one pair of parents, an old child and a new
  child with equal tokens are kept (each kind of element). Across parents, only an element
  that stands by itself is the same code at a different place: an item, or a run of whole
  statements with `MOVED_RUN_TOKENS` (10) tokens or more. A part of a head (a parameter, a
  generic, a bound, an attribute, a `use` leaf) and an expression inside a statement never
  are. Such a pair makes the unit of the add coarse only when a form can say the move: the
  new parent is no new node (a move into an item that a different statement adds has no
  form yet). The known files and the tests have no equal run of statements across parents;
  10 tokens leaves out `i += 1;` (4), `let n = 0;` (5), and `return Ok(());` (7).
- **The place of an added attribute.** The docs and the attributes of a node (an item, a
  variant, a field, a statement) are its list. The old node is the scope itself, its twin, or
  the node at the same index of the old partner of its parent. The attribute goes after the
  partner of the element before it, or before the partner of the element after it.
- **The matcher** keeps the pairs (element, token) that fail: from one start, and from each
  start when the rest of the pattern fit no tokens. A run that fails from a token fails from
  each later end in its group. The steps grow linearly with the scope.
- **A result that does not parse** makes the smallest edit that holds the error false, and the
  message names each other statement whose edit meets there.
- **The inner statements of a move** have the new node of the move as their new scope (its twin
  by key in the target, else the nearest item of its kind), so an inner `add` finds its place.

Not built: a file, an impl, or a module that a move fills, named by its new place in a
`file`/`in` scope or an anchor (an inner `add` of the move works); the other points of group 2.

## Part 5f

- **The sites of a pattern are its smallest fits** (see "What the prototype builds"): the unit
  border of part 5e is gone, so `add { macro_rules! a … b!(z); }`, `{ let g = … }` to the end
  of a block, and a `…` from a doc line over an attribute fit again. A run of items can name
  its last item by its first tokens in `add` and `remove` (`Accept::Head`).
- **An empty doc line is like layout:** an equal `///`, `//!`, or `//` with no text is never a
  kept pair of a unit, so alone it never makes a unit coarse and it is no "keep" line.
- **Finer forms:** a unit of items that go to a new parent gets a `move` for each item, in
  place of each remover statement (`accepts_edits` checks several edits). A run of statements
  that goes into a new block is coarse (a group counts on each side of the search for the same
  code at a different place) with a `wrap` as its finer form; the body of a removed function
  at its call is coarse with an `inline`. A `doc ITEM` form shows only when the check accepts it.
- `add KIND NAME after { … }` / `before { … }`; `except in fn a, fn b` (the second `in` may be
  left out). The cover tests (`tests_cover.rs`) take each form of the guide over two or more units.

## Results

- Part 2: the two training files 130 -> 36 and 547 -> 54 lines, both EQUAL. Part 3: both stay
  EQUAL unchanged; no new form makes them smaller (no copied, renamed-by-template, or comment
  edit there).
- Minimal pairs of the round-2 findings: 13 pairs, 11 wrong before part 3, 0 after (a unit test
  for each).
- Grammar corpus, 87 of 505 pairs: 87 complete (the 3 manifest and data file cases now with
  `file … changed`).
- Property 1, over 348 runs: no true statement gives a result that does not parse.
- Property 2, over the 93 corpus pairs with an added run of one node: an `add` of its first
  tokens is true in 58 runs, and each true `add` puts the node between its new neighbors (the
  3 script flags are neighbors that other edits of the pair change). Part 2: 49 true, of
  which 7 attribute adds doubled the whole item.
- Part 4: both training files stay EQUAL with no coarse statement (36 and 54 lines). The
  grammar corpus, 87 files: 78 EQUAL, 9 COARSE (8 with a unique alignment; 4 of the 9 finer
  forms are accepted as shown). No changed token lies outside a unit that is not kept.
- An inlined function is a `move` of its body statements with inner statements and a
  `remove fn` (tested on a small pair).

## What the form cannot say, or says badly

1. **A rename is by text, not by resolution** (as before).
2. **No relation of values** and **no compiled form of a rewrite** (as before): a statement says
   which tokens became which; the compiled code judges behavior.
3. **Macro text in OLD** needs `$$` for each `$`.
4. **Spacing of operators** is lost: `- -x` and `--x` give the same tokens.
5. **A doc change** is a `text` edit of a part of it, or a `replace` of the doc token.
6. **A trailing comma** in a list does not count; in a macro call it does, because a matcher can
   see it.
7. **The meaning of `…`** is "any tokens": a `replace` whose NEW reads the new tree says less than
   one with holes. The writer chooses; the guide shows both.

## Against typed Rust code

Better:

- No compile, no imports, no `before::` paths: a pattern is tokens. Both training files were
  written from the diff alone; 8 of 9 and 23 of 24 statements were true at the first write.
- One check for each statement (it fits the old tree, it touches no other statement) and one check
  for the file (the result is the new tree). The answer to a false statement names the place and
  the first token that differs; one false statement never changes a different one.
- Composition is nesting, and the order of the statements does not count.
- Each kind of syntax edit has a form, layout and comments included.

Worse, or lost:

- A name is not resolved: `in fn get` is a syntax name, and two cfg twins or two impl blocks
  need a further `in`. Typed code named the item that the compiler resolved.
- No form for a relation of the old and the new values (point 2), and no compiled form of a rewrite
  for a proof of equal behavior (point 2). For Semilla this matters little: its judgment of behavior
  comes from the compiled code of the real bodies, and the map of pass A needs only "which old node
  became which new node", which this form gives in full.
- `…` and named adds make a file small, but a statement with `…` says less than one with holes.

## The cost to move Semilla to it

- Pass A reads the map from the statements in place of the lowered intent code: a site of a true
  statement is a pair (old node, new node) with a kind from its verb (`replace`, `move`, `rename`,
  `add`, `remove`). The node-run rule gives whole nodes, so the pairs fit the syntax map of pass A.
- The intent compile, the prelude crate, and the name record for intent names go out of pass A. The
  checked forms (`s.body_changed`, `s.added`) become the verbs of this format.
- Work: a crate for the format and the apply (this spike, about 2,500 lines with tests), the export
  of the sites as pairs into pass A, a new MCP tool, and a new guide. The judgment of pass B (MIR,
  causes) does not change.

## Part 5g

- **No panic for a coarse unit over two files:** the text of a side has one part for each
  file (`a.rs:3 …; b.rs:8 …`). The mutant property also runs `review`.
- **A true statement has its effect in the result.** An insert of a statement with a place
  carries a claim: the element on the stated side of the node in the result (past the nodes
  that other insertions put in the same gap) has the key of the anchor (`after`/`before`, and
  the old partner of the neighbor of an `add` with no anchor), or the nearest item around the
  node is the target (`move … to KIND NAME`). The check runs with the place check of the
  composition. An anchor that a different statement changes, `at start`, and `at end` give
  no claim.
- **An anchor that moves takes the node along:** the insertion goes to the edge of the moved
  hole on the side of the anchor, except to a different file when the new tree has the node
  in the old file of the anchor (then the claim makes it false).
- **A move whose code stays where it is** (its insert is next to its delete) is false.
- "Before X" is the start of the space gap before X, so it is the same byte as "after the
  node before X", and the new tree orders the two insertions (methods that go into a trait
  as default bodies in place of removed declarations).
- **A move into an item that a copy makes** goes into the copy at the place of the new tree.
- **A move takes the comment at the end of its line**, and the comment ends one comment unit.
- **A move into a new file that moves fill** names its anchor in the new file.

## Part 5h

- **The image of an anchor** in the result is the node that the old anchor became through the
  edits, moves, and renames of the other statements, not a node with an equal key. The tool
  finds it by the trace: the result bytes whose source is old text of the anchor, and the
  result text of each edit of a different statement that writes over a part of the anchor.
  Spaces and the text of the placed node itself do not count. A claim `after`/`before` is met
  when the nearest element on the stated side holds a byte of the image. An anchor with no
  image (removed, or replaced whole) gives no claim; an anchor that a different statement
  moves to a different file makes the claim false when the node stays.
- **The cover of the claims:** a table test over each statement kind with a place (`add` of a
  node, `add fn`, `add` of an attribute, `move`), each thing that a different statement does to
  the anchor (none, `add`, `replace`, `rename`, `rewrite`, a move in its file, a move to a
  different file, `remove`), and each side, for an anchor that is an item and one that is a
  statement: 106 cells.
- **A comment that a move carries and a statement writes again:** the file line names the
  statement of each copy of the comment.

## Part 5i

- **A target and an item with twins take scopes after the name**, with the same words as a
  site: `move fn f to impl { S } in file "src/b.rs"`, `move { RUN } => { CALL } to fn s in impl
  { D for K }`, `remove fn x in impl { C }`, `inline fn x in file "src/a.rs" into { … }`. The
  scopes of a target are items of the NEW tree (also new ones); the scopes of an old item are
  items of the old tree. `in file "P"` keeps the item at the top level of P when P has twins of
  the name (a free fn and a method). An `in TARGET {` after `remove`, `replace`, `doc`, a copy
  name, or an extract target starts an `in` entry; it is no scope of the statement.
- **An extract takes a place** (`after { OLD }` / `before { OLD }`), and an extract into a fn of
  a scope that `add` makes (`add impl { D for K }`) is a slot of that add: the run fills the
  body of the new fn.
- **A run of nodes has a twin in the new tree**: from the twin of its first element to the twin
  of its last element, in one list with the same count of elements. So a run moves into a
  function or a trait, and the inner statements of a run move see the run in the new tree. A
  run keeps the order of its statement (`at end`): an order by its twin changed a real file.
- **A name is free after its item moves:** `add fn s`, `copy … to s`, an extract into `fn s`,
  and `remove fn s` do not count an old `fn s` when a statement moves an item of that name.
- **A body for a declaration:** `add { { … } }` in the scope of a fn that the old tree declares
  with `;` puts the body in place of the `;`.
- **A copy is made from the old item.** When a file differs at a copy, the file line names each
  statement outside the copy that changes the old item at that place: state it inside the copy.

## Part 5j

- **A named hole states its code.** The tokens that a hole binds on the OLD side and writes on
  the NEW side are a stated pair. They are kept when the hole stays under the same parent. They
  are moved by the statement of the hole when NEW puts the hole at a different depth: inside a
  new `if`, block, or closure, or outside its old block. Tokens that the statement writes again
  around a hole (`let g = $e;`) may be new. Such a pair never makes the statement coarse, and
  `pairs` shows it element by element: `moved … by S`. An equal element that is written out on
  the two sides, with no hole, stays a reason for COARSE. A `wrap` gives the same pairs as the
  same edit by holes (it was `kept` before).
- **Code that leaves a block** is one statement for each pattern with a hole:
  `rewrite { { let g = $e; $..b } } => { let g = $e; $..b }`, and `rewrite { d.w(|s| { $..b }); }
  => { $..b }` for a closure. The old block is `removed` by S; each statement in it is `moved`
  by S. No `unwrap` form is necessary.
- **The top node of a move** is the moved node in `pairs` (not "added … by 0"), also when it
  leaves a node that stays.
- **The COARSE answer.** Each coarse unit has one message under its statement, and the count in
  the result line is the count of messages; a unit with no known statement is never coarse. An
  old element that the new tree keeps is no partner of the same code at a different place, and
  of equal partners the tool takes the one that the same statement removes, then the one in an
  item of the same name. The COARSE lines of the true statements show also when a file differs
  or a statement is false (the pairs of the equal files; no form is tried there). A finer form
  shows only when the check accepts it in place of the statement; else the message names the
  kind of statement: a `move` to a named target or an extract (the code is in a different
  item), a `wrap` (it goes into new code), a hole (it leaves its block), `doc`, or a statement
  for each run; with the scope words when the name has twins.
- **A move out of code that a different statement removes** takes its code first: its export
  is never "no effect".
- `move … to KIND NAME after { … }` is an error that says what to write.

## Part 5k

- **A `,` at the end of a list** never counts in the compare: before a close bracket (also `>`)
  or as the last part of a `where` clause. It counts in a token tree and in a tuple of one
  element (an expression, a type, or a pattern). Before, each `( )` with one comma counted (a
  parameter list, the arguments of a call), and a `where` clause counted. A pattern skips such a
  `,` of the tree before each token.
- **The order in one gap:** the order of an insertion is `2t + 1` for a node whose first token
  has index `t` in the new tree, and `2t` for a new comment before that token. An `add comment`
  with an anchor takes the comment unit of equal text next to the new twin of the anchor, on
  the side of the anchor. Two text edits with one order write the same text: a conflict.
- **A move into a fn of a different file** finds its node in the target after the edits of its
  inner statements: the tool renders the moved code with those edits and looks for the one node
  (or run of nodes) with these tokens.
- **A move with no stated place** (`move { … } to file "P" { inner }`) takes the place of its code
  in the new tree: its twin by key, the nearest item, or the code after its inner statements
  gives the point (as for an `add`) and the order among the other insertions there. A move
  with `after`, `before`, `at start`, or `at end` keeps its place. The nearest item of a moved
  item whose key changes: see part 5l.
- **An extract to a different file:** `move { RUN } => { CALL } to fn NAME in file "P" { inner }`
  exports the run and imports it into the new fn of P. `in file "P"` after a target is always a
  scope; an `in KIND NAME {` on the line of the name is a scope, and the `{` opens the inner
  statements (on a later line it starts an `in` entry).
- **A wrap of the whole moved code:** an edit never goes into a hole of its own inner statement
  with the same range, and edits whose homes form a ring conflict (their code would be lost).
- **A `…` at the end of a pattern** after other elements binds one token tree or more.
- **Pairs under a new parent:** a new node that starts with text of a statement is added, also
  under a node that a statement adds; its children pair one by one (a run that moves into a fn
  of a new impl). A new child that a hole carries is paired once.
- Not reproduced on small pairs: `at start` that acts as `at end` (each form tested keeps its
  place), the comment of an extract head written two times.

## Part 5l

- **The speed of the compare:** `Source::end_commas` finds each `,` at the end of a list in one
  walk of the tree at parse time, and `FileDiff::trailing_comma` is a lookup in that set. Part
  5k asked the tree for each `,` (`token_at_offset` reads each child of the parent), so a table
  of N rows cost N² (a closed file of 25 statements: 0.2 s to 31.7 s). Test: the count of the
  elements that the walk reads grows linearly with the text.
- **The nearest item of a moved item** with no twin by key (a method whose name an other impl
  has too) is the item of its kind with the most tokens in common, and of those the one with the
  fewest tokens that only one side has. Part 5k took the fewest tokens that only one side has
  alone: a small new method won over the moved method that its inner statements make larger,
  and the move and the `add` of that method changed the same tokens.
- **The same code at a different place** (an element of a removed unit and an element of an
  added unit with equal tokens under parents that do not pair) needs three things now: 10 tokens
  or more for each pair, also for an item (a `use` line or a `mod m;` occurs by chance); a
  one-to-one partner (the old element has equal tokens with no other new element, and the new
  element with no other old element); and a new element that holds no old token (a new element
  that a move, an extract, or a copy carries has its partner, so an equal removed element is
  removed code: "N copies became one").
- **Messages:** the hint "say it with a `move` … to fn X" says that a new target needs the
  statement `add fn X` too; `add comment "…"` with no place gives one error (the recovery does
  not start a new statement at `comment`).

## Part 5n

- **Whole tokens:** a token of the tree knows if it is joined to the next character of one
  operator (`&&`, `->`, `::`, `..=`). A pattern token, a site, and a hole fit only whole tokens:
  `rewrite { &m.data } => { m }` does not fit in `a && m.data.len()`. In a macro input the tree
  keeps each character as a token, so adjacent operator characters with no space join there.
  `>>` that ends two generic lists is two tokens of the tree (also in a macro input), so
  `Vec<u8>` fits in `Vec<Vec<u8>>`.
- **An end run:** a named run at the end of a pattern, outside a macro input, ends only at the
  end of a list element (before `,`, `;`, a close bracket, the next element, or the end):
  `replace { if x { $..b } $..c } => { $..b }` takes the `else`.
- **A run that moves into a fn** (`move { RUN } to fn x`) takes the old partner of a neighbor
  with no twin by its index, when the new list (with no moved run) and the old list have as
  many elements. An `add` keeps the old rule: a changed neighbor does not fix its place.
- **A rename with a kind:** `rename fn x => y`, `rename mod x => y`. The tool has no name
  resolution; it reads the place of each token (`renames.rs`): a definition, a segment before
  `::`, a token after `.` (a method: only when the scope defines `fn x` in an impl or a
  trait), a token before `!`, the end of a `use` tree, or a plain place. A plain rename of a
  name that the scope has as a value and as a module or a type path renames the two and gets a
  note with the two places and the form with a kind (an error broke one closed file that
  renames the two).
- **Where a statement ends:** at its last part. An `in KIND NAME {` or `in file "P" {` on a
  later line than the target name starts an entry; `in file "P" { … }` is the entry `file "P"
  { … }`. A table test: 28 statement kinds × 3 next lines (31 of 84 cells failed before).
- **An attribute added before an anchor attribute** that follows a different attribute goes
  under the plain comment of the anchor when the new tree has the same comment above the added
  attribute (and not above the anchor too), and does not copy it. A wider form (each node, each
  anchor) broke two closed files, and the form with no rule for a second attribute broke one.
- **A declaration with a changed head** takes a moved body when it is the one declaration of
  the name with `;` (an inner `replace { u8 } => { u16 }` of its move changes the head).
- Not built: the scopes of a renamed item (`old`/`new`), a move into code that an `add` adds
  (form 4), point 8, group 3. Not reproduced: the `add` before the first item with two equal
  places in the message, the move after the tail expression.

## Part 7

- **A move into new code:** a move into an old item first makes a slot: the node of the moved
  code in the new tree. When a different statement writes the new node around the slot (an
  `add` whose text comes from the new tree, or the NEW of a `wrap`), the slot is cut out of
  that text and the move fills it (`fill_slots`, as for `add trait B` with `move fn g to trait
  B`). With no such statement, the move keeps its place among the old neighbors, or its old
  message. This holds for statements, a closure body, the elements of an array or a call, and
  a condition in the NEW of a `wrap`, at each depth. The NEW of a `wrap` takes the text of the
  new tree before its `…` only when a move fills a slot there; the comments above the wrapped
  code stay with the old code. A move out of code that a different statement removes still
  exports its code. A round of the compose whose live import is not known yet does not judge
  the parse (the next round has it). `pairs` gives the moved statement as `moved`, statement
  with statement.
- **An `add` into an empty list:** an added node with no neighbor in the new list, or in a list
  whose old partner is empty, goes after the open bracket of the old partner of the list
  (`fn new() {}` takes `let m = …;`). More added nodes there take the order of the new tree.
- **The scopes of a renamed item:** a scope and a `doc` name an item of the old tree by its old
  name. Its new side is the item of the name that a `rename` with the kind gives it (`rename fn
  new => with_seed`), not a new item that takes the old name. `in old fn new` and `doc old fn
  new` say this explicitly. `in new fn new` is an error: the text of an added item comes from
  the new tree, so no statement in it changes it. A scope or an item by its new name gets the
  hint "name the old item by its old name". Only a rename with a kind counts: a plain rename can
  be the rename of a local name, and with plain renames one closed file lost its `remove fn`
  (the new side of the removed fn became an other item).
  The brief asks for an error when a name means two items and has no word; the tool does not
  give it, because the old meaning is the only one that has old code, and the error broke the
  accepted form `in fn level { rename … }` with `add fn level` (part 5, A2).
- **A moved item and its docs:** the site of a moved item holds the docs above it, so an inner
  `doc` and `text` find them; a scope inside a move or a copy can name the moved item itself,
  by its old or its new name.
- **Doc forms:** `doc variant A`, `doc field f` (with scopes: `doc field f in struct S`), and
  `doc file "P"` (the `//!` lines at the top of a crate or module root file) pair their doc
  lines as `doc fn x` does. A `text` with a line break fits a run of comment lines with one
  marker on adjacent lines: the break stands for the end of a line and the marker and spaces of
  the next line; in TO it becomes that old text. `move comment "PART" to before { … }` takes the
  one plain comment that holds PART, whole, to the anchor. A doc line moves with `move { /// … }`;
  `comment "PART" => "/// …"` makes a plain comment a doc.
- Not built: an expression into a new `let` (the inverse of `inline let`) and a copy of an
  expression or a run of statements; a scope by the `cfg` text of twin items; point 8 of the
  part 5n brief.

## Part 9

- **Each pair names its statement.** In an accepted file, each pair that is not kept names
  the statements of its own edit. A pair with none names each statement that writes,
  removes, or carries a token or a plain comment of it, else each statement whose edit meets
  its old side (a `replace` that swaps two holes). An added element also names each statement
  that carries code into it (the extract whose run fills the body of a new fn). A property of
  the test harness checks it on each accepted case.
- **A moved node whose first token an inner statement writes** is the new side of its old
  node: the old node is the smallest one that holds each old token of the new node, and the
  new node is the smallest one that holds each image of the old node. So a moved and changed
  statement is one pair "moved and changed by M, S", never "removed" plus "added by S". New
  code around old code holds the image in a child, so it stays added.
- **A pair that differs only by a `,` at the end of a list is kept**, as in the compare.
- **A `…` is a run only as a token of its own:** inside a string literal or a comment of a
  pattern it is text.
- **An `add` inside the range that a different `add` leaves open for a move** (the body that
  an extract fills in a new impl) adds no node of that `add`: `add { S } after { OLD }` there is
  true. The same `add` with no anchor, or as an inner statement of the extract, is checked at
  its place too: an added node inside a text that a statement exports keeps its range, and
  the file that imports the text checks the neighbors of the node there.
- **A run pattern starts at its first element:** a site over a run of list elements that
  begins after the attributes and docs of its first element starts at that element.
- **`text` needs no comment prefix:** a line break in TO starts a new comment line of the same
  kind, with the indent and the marker of the line where the text is (also when FROM is one
  line). A marker of the same kind that TO writes after a line break is the marker of that
  line, so a line never gets two markers.
- **The files that a check reads:** a file that is equal in the two trees is read only when a
  string of the intent file is its path or its text holds each token of one key: the names and
  literals of a pattern on the tree (outside a `file` entry and outside a list of inner
  statements), a name after a kind word (with the kind word before it), or the text of a
  `text` or `comment`. A pattern fits only whole tokens, so a file with a site holds its key.
  `check-all-files` reads each file; a property of the test harness compares the two checks on
  each case. `pairs` and `review` show only the files that the check reads.
- **The place of an added node is a fact of its neighbors, not of their code:** the result
  must have the neighbors of the new tree on each side of the node. A neighbor of the result
  and a neighbor of the new tree with different keys are one element whose code differs (a
  different statement changes it, or a false statement does not) when the result list does
  not hold the key of the new tree and the new list does not hold the key of the result. So
  an `add` with no place is false alone ("the place of the added node is not found"), and a
  true `add` of the same body keeps its node. The edge of a list is in each list.
- **The sites of a pattern of each kind:** a statement for one site tries a whole list
  element first, then a node (and a run that names its last element by its first tokens).
  The first kind that fits gives the form of the site. A fit of a later kind that does not
  overlap a fit of the first kind is one more site when the outermost node with its tokens has
  the syntax kind of such a fit: an expression that is the tail of one block and the value of a
  `let` in a different block is two sites ("fits 2 sites", with each line). A use-list element
  `A` and a path `A` in a type are different kinds of node.
- **A pattern starts at the first token of a node after its attributes and docs.** A
  visibility, `unsafe`, or `async` is a token of the head: a pattern of a whole node writes it.
  When all elements fit but the site is not a whole node, the message names the head tokens
  that the pattern leaves out (`the node starts with `pub(crate)``).
- **An equal element in code that goes to a different item** (a `move`, an extract): the old
  item and the new item are one item when the new item holds an old token of the old item, so
  the hint is the one for code that did not change, not an `add` of the target. The first finer
  form to try is then the statement with a hole for each equal element (`$keep1` on the two
  sides, at the first occurrence of its text when the text occurs as many times on each side);
  the tool shows it only when the check accepts it. Doc lines are a `doc` statement.

## Part 11

- **A file that moves is a statement:** `file "A" => "B"` has a number, like each statement. It
  is true when the old tree has A and the new tree has B. A Rust file takes inner statements in
  `{ … }`; they apply in the file and name its items by their old names. A file that is not Rust
  takes no statement; `file "A" => "B" changed` gives it the bytes of B. The DIFFERS answer for a
  file that the new tree does not have proposes this form, and the check reads it.
- **A folder that moves:** `folder "A" => "B"` gives each old file under A the same path under B,
  Rust or not. A file that `remove file` names, or that a `file "A/x" => …` statement moves, is
  not part of it. It is true when the old tree has a file under A that it moves and each such file
  has its partner in the new tree; else the answer names the first file with no partner. A file in
  the folder keeps its own statements (`file "P" { … }`, `file "P" changed`): P is its old path or
  its new path. A path names the old file of that path first.
- **A unit is kept only at its place.** In a file that a file move or a folder move moves, a unit
  whose tokens and comments are equal is `moved with its file by N` (kind `moved`, the field
  `with_file` of `Pair`), with the statement N of the move; a unit that changes keeps its own
  statements. So each body of a moved file lies in a pair with a statement. `pairs` prints a run
  of such units under the same two parents as one line `moved with its file xK … by N`. The
  measure gives their count on a line of its own (`K units move only with their file`), not in
  `moved`. The review view shows no lines for them: the statement of the move is its own line.
- **A new file that a statement names starts empty:** a `file "P"` entry, `in file "P"` after a
  target (`move … to fn p in file "P"`, an extract, a copy), and `doc file "P"` give a new Rust file
  P of the new tree an empty old text, as `move … to file "P"` does. The statements fill it, and an
  `add` there takes its place from the new tree. `add file "P"` with no body adds the rest of the
  file (see "The parts of a new file").
- **An `in` entry takes the chain of a target:** `in fn f in impl { T } { … }` (also `in file
  "P"`); the scopes narrow from the outermost.
- **The files that a check reads, with stronger keys:** a key of a pattern also holds its runs: the
  tokens between two holes (or a `…`, or a doc comment), with no `,`. A file holds a run when its
  text has the tokens in order with only spaces, comments, and `,` between them. A site of the
  pattern holds each run, so a file with a site holds its key. The target of a move or a copy
  (the names after `to`, with their `in` scopes) is an item of the new tree, so it gives no key. A
  Rust file whose result bytes equal the new bytes is equal with no parse, and the map of the pairs
  takes each source that the apply parsed from the same text.
- **Messages:** a target prints as a statement writes it (`add impl { P }`, not `add impl P`), and a
  chain prints in the order of the statement (`fn h in impl { S } in mod m`). An `add` whose node
  lies inside a node that a different statement adds whole names the rule and its own node. A test
  parses each form in backticks of the answers of its cases.

## Part 12

- **A node at a different depth pairs with its true image.** Under a pair of parents, an old
  child links to the new child that holds its images. When an element inside that new child
  holds each image of the old child, the new child is new code around it (a `wrap`, a hole in a
  new block, a move into a new item). The partner of the old child is the outermost such element
  with equal tokens, else the deepest one when it has the same kind and starts with the image of
  the first token of the old child (the head of the node goes with it). The pair is `moved` by the
  statement of the hole, `and changed` when its tokens differ, and its children pair the same way.
  Code that leaves its block is the same rule with the two sides swapped. A head that a statement
  writes again gives no such partner, so the linked child stays the pair.
- **The image map** (`Verdict::node_map`, `Verdict::image`, `Verdict::origin`, the command
  `nodes`): a node is a function, a closure, a constant, a static, an impl, a module, or the body
  of a function, a closure, a constant, or a static. Each old node that no statement removes has
  exactly one image, the node that the statements make from it: a body is the body of the image of
  its owner; a list element with a pair of one old and one new element has the new element; else
  the image is the new node of the same kind at the image of its first token, else the smallest new
  node of the same kind that holds each image of its tokens. A removed element and an element of a
  group have the statements of their unit. A new node that is no image is a copy when a `copy`
  carries its first token (its source is the old node of the same kind there), else it names the
  statements that write or carry its tokens outside the images in it. A node of a file that the
  check does not read is its own image when the two texts are equal. The property
  (`NodeMap::one_to_one`, run on each accepted case of the tests): the image of a node has its
  kind, no two nodes have one image, and a new node names an old node only when it is its image.
- **The statements as data** (`Verdict::statements`): the number, the kind, the step, the scopes
  of the entries around it (`file "P"`, `fn f in impl { S }`) from the outermost, the statement
  whose inner statements hold it (`outer`), and the line.
- **The lines of a pair as data** (`Verdict::pair_lines`): each line of the two sides of a pair as
  kept, changed, added, or removed. The line diff of the view aligns the two sides; in each run of
  lines that are not kept, the removed lines and the added lines pair in order as changed lines.
- **A text in a string literal:** `text "A" => "B"` also changes each `A` in the text of a string
  literal of its scope (the bytes between its first `"` and its last `"`, raw strings too), as it
  does in a comment. A literal is one token: its element is the pair, `changed`, and the lines of
  the pair show only the changed lines of the literal.
- **The forms that exist** (no new rule): an anchor on an item with a visibility writes the
  visibility (`after { pub(crate) fn snap_start … }`); the answer names the token that the pattern
  leaves out. An expression that stays inside a new outer expression is a hole with a kind
  (`replace { $x:expr + &c } => { ($x, c) }`) or a `wrap` (`wrap { a + &b } => { (…, c) }`): the
  tokens of the hole stay old tokens; an expression is no list element, so the pair is its
  statement. Two nested conditions that merge are one `replace` with holes:
  `replace { if $j { if let $p = $e { $..b } $r } } => { if let (true, $p) = ($j, $e) { $..b $r } }`;
  each statement of `B` is `moved` one level up by it, and `return;` (the hole `$r`) is `kept`.
- **A rename and a move out of its scope:** an edit applies to the old text of each site in its
  scope, also inside code that a different statement moves (a moved node is a hole). So
  `in fn f { rename n => m }` also renames `n` in a statement that a `move` takes out of `f`, and
  the result differs when the new tree keeps `n` there. A limit by statement
  (`except in { PATTERN }` on a `rename`) is not built.
- **A moved run that a new node splits:** when the new tree has the first and the last element of
  a moved run in one list with a different element between them, the answer is "the run is split
  at new line N (`…`): each part needs its own `move`".

## Part 13

- **One image for each new node.** The rules of the image map give each old node that is no
  body a claim on a new node: the node at the image of its first token (the head), else the
  new element of the pair of its list element, else the smallest node that holds each image of
  its tokens. An element of a group has no claim. When old nodes claim one new node, the
  stronger rule wins (head, then pair, then hold); of two claims by one rule, the old node at
  the nesting depth of the new node wins (the count of its ancestors of its own kind). Each other
  claimer has no image: the statements that remove its tokens remove it. So when a statement
  removes the inner of two nested closures (`|a, b| { call(a, b).map(|x| Wrap { x }) }` to
  `|a, b| { call(a, b).map(Wrap::new) }`), the outer closure keeps the new closure, and the inner
  one is removed; when a statement removes the outer one (`|a| { |x| x + 1 }` to `|x| x + 1`),
  the inner one keeps it by its head. The same holds for a function in a function and a module
  in a module. A body follows its owner.
- **An inlined function** (`Fate::Inlined { into, statement }`): a function whose body text is a
  hole of an edit outside the function has no image. Its body goes into `into`, the smallest new
  node with a body (a function, a closure, a constant, a static) that holds each image of the
  tokens of its body; `statement` is the statement of that edit. Its body has the same fate.
- **An extracted function** (`Origin::Extracted { from, statement }`): a new node that is no
  image, whose first token a statement writes, and which holds old tokens that the same
  statement moves, comes from `from`, the smallest old node with a body that holds the first
  of those tokens. Its body has the same origin. A function that `add fn` makes and a `move`
  fills is `Added` by the two statements.
- **A copy** (`Origin::Copy { source, statement }`) is unchanged: a new node whose first token a
  `copy` carries comes from the old node of the same kind there.
- The property of the test harness also asks that the node of an inline is a new node and the
  source of an extract is an old node.
- **The separators of a moved or removed element.** A `,` is a separator of a list when it is a
  child of the list node; a match arm ends with its own `,`. The text that a `move` takes is the
  element with its own `,`; the delete takes the separator after it. In a token tree (the input
  of a macro or an attribute), where a `,` at the end counts in the compare, the last element
  with no `,` after it takes the separator before it, so the list keeps no `,` at its end
  (`move { Debug } to before { Clone }` in `derive(Clone, Debug)`, and `remove { Debug }`). At the
  place of the element, a `,` goes before it unless the old token before is a `,`, an open
  bracket, or the end of a match arm whose body is a block; a `,` goes after it unless it ends
  with its own `,` or the next old token is a `,` or a close bracket; at the end of a list with
  an end `,`, a `,` goes after it, so the list keeps its end `,`. A pair of two elements that
  differ only by a last `,` that one side has at the end of its list is kept.
- **One equal statement in a new block is coarse.** A unit of one statement (old elements that
  it removes and new elements that it writes, also under a pair of changed elements) is coarse
  when an old statement, item, or block tail of it and a new one of it have equal tokens: the
  statement pairs more code than what changes. Code that one statement removes and writes
  again is no chance, so this has no size limit; the limit of 10 tokens stays
  for equal code under two statements. So `replace { v.push(1); } => { if w > 0 { v.push(1); } }`
  is coarse with the finer form `wrap { v.push(1); } => { if w > 0 { … } }`, and the reverse
  edit is coarse with the form `rewrite { if w > 0 { $s } } => { $s }`. A statement that changes
  inside the new block is no equal node, so its `replace` is right.

## Part 14

- **A hole in a NEW text with a run `…` keeps its old code.** A NEW text with a run `…` is read
  from the new tree. A hole `$x` of the OLD side in that text stays the old text of its
  binding: the hole states kept code, so its tokens are old tokens, and it is never the equal
  element of a coarse answer. The text of the new tree around the holes is new text. When the
  probe with a run in place of each hole fits a different site of the new tree, the whole text
  is new text.
- **The size of equal code under two statements counts tokens of Rust.** The characters of one
  operator (`::`, `->`, `+=`) are one token. So `use dep::{A, B};` has 9 tokens: when one
  statement removes it and a different statement adds it, it is a note ("small elements …
  under two statements (a note)"), not a coarse answer. A run of whole items of one list counts
  as one piece of code, as a run of whole statements does. Code that one statement removes and
  writes again stays coarse at each size.
- **A comment above a wrapped node.** A plain comment above the code that a `wrap` takes has
  two places: above the new outer node, or inside it above the wrapped code. It goes inside
  when the OLD of the `wrap` names the comment or when the new tree has a plain comment there;
  else it stays above the new outer node (it is a part of the place). The docs and the
  attributes of the node go with the node.
- **A comment at a different place:** when the result and the new tree have a plain comment
  with equal text at different places, the answer names the code after it on each side.
- **The file moves of a step apply together.** The `file "A" => "B"` and `folder` statements
  of an intent file are one set of path changes on the old tree: each old path gives its text,
  then each new path takes it. So a swap of two paths (`file "src/a.rs" => "src/b.rs" { }` with
  `file "src/b.rs" => "src/a.rs" { }`), a cycle of three paths, and two folders that swap work.
- **An attribute is a part of the element after it.** An added run of tokens that is only
  attributes and doc comments takes no separator of its list: in a match arm list
  (`add { #[cfg(all())] }` before `1 => 2`) and in a token tree (`add { #[cfg(windows)] }
  before { B = 2 }` in the input of a macro).
- **The docs and the attributes of a list element belong to it.** A site that is the rest of a
  list element after its docs and attributes (the name of a unit variant `Busy`) grows to the
  whole element. So `add { Busy }` adds the variant with its docs and attributes, and
  `remove { Busy }` removes them with its separator, as `remove { Busy, }` does.
- **A part of a list element is no element.** The payload of a variant (`(char)` of
  `Other(char)`) belongs to the element: `add { (char) }` is false, and the answer names the
  element and the form `replace { OLD } => { Other(char) }`.
- **A visibility is a part of the item head.** `add { pub } before { mod tools; }` puts `pub`
  after the docs and the attributes of the item, before its first token.
- **An insertion at the edge of wrapped code stays outside.** When an edit writes new code
  around old code (a hole with the whole range of its edit: a `wrap`), an insertion at the
  edge of that code stays outside the new node, as at the edge of a moved node, unless it is
  an inner statement of the wrap. So `add comment "// SAFETY …" before { *p = 0; }` with
  `wrap { *p = 0; } => { unsafe { … } }` puts the comment above the `unsafe` block. As an
  inner statement of the `wrap`, the comment goes inside the block.
- Not built: a node added between a comment and the node that the comment is above (the
  comment stays at its place); the rule "the added node goes under the old comment when the
  new tree has the comment above the added node" changes one real file, so it is not in.

## Part 15

- **The review view prints each changed line of the two trees** (the property of the view,
  `viewcover.rs`, run on each accepted case of the tests; the command `lines OLD NEW FILE`, whose
  last line is `view lines: complete (N old, M new)` or `view lines: missing: …`). The pairs that
  vote on a line are the units of the view and the kept pairs. A line is changed by the smallest
  voter whose side holds the whole line; a line that no voter holds whole is changed when a voter
  that holds a part of it changes it. A line whose tokens a statement neither writes nor removes
  (a `,` does not count) is kept at a different place. A plain comment line is kept when a
  voter with two sides that holds it whole keeps it. The view prints each changed old line one
  time with `-` and each changed new line one time with `+`, or counts it one time in a note of
  new or removed code above the limit, in a table of literals, or in a row of "and N more
  places" (the rows now count their lines in the head and the contents).
- **The lines of a pair by the token map.** An old line and a new line with equal texts are kept
  only when each old token of the new line comes from the old line, and each old token of the
  old line that stays has its image on the new line (a copy needs only the first rule). So a
  line of a moved pair is kept, changed, added, or removed by the statements only, never by an
  equal text at a different place in the pair (`Verdict::pair_lines` and the view use this rule).
- **A pair inside new or removed code that moves and whose lines change** (a `wrap` or a move
  into a new block with an inner `replace`, an unwrap) shows its changed lines inside the new or
  removed node: a note with its place on the other side, then its old and new lines. They count
  as changed, not as new. A unit inside such a pair (a removed parameter of a moved function)
  shows with it. When a side of that pair is also a side of a different pair (a part of an old
  statement moves out of it), that pair shows the lines of that side.
- **A changed line shows one time.** A changed line that a unit shows already is left out of a
  later diff (an old line goes, a new line stays as a kept line); a `remove` whose lines show
  under a different statement does not show them again.
- **A plain comment of a pair outside its children** is a part of its own change: the pair is a
  unit of the view (`comment "old" => "// new"` above an item shows its line).
- **A unit lies inside removed code by its old side:** a pair that moves out of a removed node
  (an unwrap) shows inside the removed node.
- **A copy whose head a statement writes again** (`copy fn a to b { replace { fn a() … } => {
  fn b() … } }`): the old node pairs with the equal node inside the new one; the new node is new
  code around it.
- **A run of attributes in a token tree takes no separator** also when it is removed
  (`remove { #[cfg(unix)] }` in the input of a macro).

## Part 16

- **A node under a different chain of parent items moves.** The chain of parent items of an
  element is the list of the items around it (a module, an impl, a trait, a function, each item
  of the grammar), from the outermost. A pair has the same chain when the two lists have the
  same length and each old item has the new item at the same index as its partner. Only such a
  pair is kept. A pair with a different chain (a `wrap` into a new module, an unwrap of a
  module, a move of its parent item) is `moved` by the statement that carries it (the move of
  its first token, else the smallest edit with a hole that holds it), also when each token is
  equal: its definition path changes. So `wrap { impl Tool … } => { mod ops { … } }` gives
  `moved … fn a by 1` for each method, not `kept`. Code that a `wrap` takes into a new block of
  one function is at a different depth, so it is `moved` (part 12), but the nodes inside it keep
  their chain (the function) and stay `kept`.
- **The view of such a unit.** Inside a moved pair with changed lines, the view prints one note
  `… kept inside: N moved with it (LABELS), M lines …` and counts the lines as moved. A run of
  old code inside new or removed code that a moved pair holds says `moved from` (`moved to`),
  and its lines count as moved.
- **One line of a diff.** For each line, the smallest unit whose side holds it whole decides it.
  An old line and a new line are one line of a diff only when one unit holds both, when each
  token of the two lines is written or removed by a statement (equal texts do not make them
  one line) or when a unit is removed, added, or a group. So a `};` of a removed statement and
  a `};` of an added statement inside a moved function print as `-` and `+`.
- **A token that moves with its parent is kept for the links.** Under a pair of parents that a
  move carries, an old child and a new child are linked by the tokens that the same move
  carries, also when a statement writes the head of the child again (`replace { let t = $x; }
  => { $x; }` in a function that moves to a different impl is a changed pair, not a removed and
  an added statement).
- **An anchor names a place of the old tree.** When an insertion has an anchor that holds the
  whole old code that a different statement wraps, the insertion stays outside the new block
  (`add { let d = dir + 1; } before { out.push(dir); }` with `wrap { out.push(dir); } => { if
  d > 1 { … } }`). New code inside the new block is a part of the NEW text of the `wrap`
  (`wrap { out.push(dir); } => { if c { … let d = dir + 1; } }`). An anchor inside a moved node
  still goes with the node.
- **The command `lines`** names, for the first missing line, the kinds of the pairs that vote on
  it (the smallest pair that holds it whole first) and how many times the view prints it.

## Part 17

- **A rename with a kind leaves a local binding.** A local binding is the name of a `let`
  pattern, a parameter of a function or a closure, or a pattern of a match arm, an `if let`, a
  `while let`, or a `for` loop. Its scope is the rest of its block after the `let`, the body of
  its function or closure, its arm, its branch, or its loop body; an item in that scope (a
  nested `fn`, `const`, `impl`, `mod`) does not see it. In its scope, a path of one segment in an
  expression, a shorthand field (`S { x }`), or a plain token of a macro input with its name
  names the binding (`renames.rs`, `NameUse::Local`). `rename KIND x => y` renames only the
  tokens that can name an item of the kind, so it leaves the binding and its uses: for `fn`
  (also a method, by `self.x()`), `const`, and `static`, the value namespace, where a binding
  can shadow the item; for `struct`, `enum`, `union`, `trait`, `type`, and `mod`, a type
  position or a path head is never a local. A field and a variant have no kind of `rename`: a
  plain rename is by text, also of a local. So `rename fn places => all_places` leaves `|places|
  places + 1`, and `rename fn ops => ops_by` leaves `let ops = self.ops_by(); ops.iter()`.
- **A token that two statements write.** An edit inside the range of an edit of a different
  statement goes with that code ("no effect at"). When a hole of a third statement has the same
  range as that edit (`rewrite { $r.map(|n| $b) } => …` with `replace { numbers.into_iter() }
  => …` and `rename numbers => coded`), the edit of the range lies in the hole, so it is the
  inner of the two: the rename goes with the replaced code, not into the hole.
- **The separator of a match arm with a block body.** Rust needs no `,` after an arm whose
  body is a block (`_ => { … }`), so the compare does not count it, as an end `,` of a list
  (`Source::end_commas`). An added or a moved arm with a block body takes no `,` after it. A
  `replace` or a `rewrite` whose site ends an arm with a block body and no `,`, before a next
  arm, writes a `,` after its NEW text (unless the NEW text ends with one): a body that becomes
  an expression needs it, and after a block it does not count.
- **The fields of a struct expression are parts of one element.** A struct expression is an
  expression, and an expression is no list element (part 12): the unit of a `rewrite { places:
  Vec::new(), elements: None } => { places: Vec::new(), names: Vec::new(), elements: None }` is
  its statement, and it is not coarse. The equal fields of a struct definition stay equal
  elements of a coarse unit. Fields of a struct expression as elements made one real file and
  one open file coarse for shorthand fields (`hash, key`), so they are not elements.
- **A hole of a NEW text with a run `…` and an inner statement.** The NEW text is read from
  the new tree at the site where its text with the old code of each hole fits. When it fits no
  site (an inner statement changes the code of a hole), the site is the one where the probe
  with a run for each hole fits. The hole stays old code, and the inner statement changes it.
- **The speed of a check.** A parse depends only on its text, so the source of a large text
  (32 KiB or more) is kept for the check (`Source::parse`): the check parses one large file in
  each round of the composition, in the compare, and in the map. A real change of 257
  statements with a file of 860 KiB: 1,775 parses took 4.5 s of 9.3 s; with the memo they take
  1.8 s.
- Not reproduced: two `add` statements of a field at one gap in two steps (the forms of the
  finding are accepted, a test keeps them).

## Part 18

- **Each pair that is not kept names a statement.** A unit whose new tokens no statement
  makes or carries (old code that a statement puts into new code of its own: the `…` of the NEW
  of a `wrap`, a `$x` of a `replace`) takes the statement that writes the nearest parent element
  of its new side (`Pairs::enclosing_stmt`). So `wrap { g(x) } => { if t { h(g(x)) } else { … } }`
  gives `added … expr g(x) by 1` for the `…`. The old expression is no list element, so the new
  element has no old partner: its tokens are the images of the old tokens.
- **A new node under the comment of an old node.** A plain comment above a node belongs to that
  node on its own side. When the comment above an added node in the new tree is the comment
  above the old node at its place, and that old node stays (it has a twin in the new tree), the
  comment becomes the comment of the added node: the `add` says it, the comment stays where it
  is, and the node goes under it (`place.rs`, `under_kept_comment`). A removed owner takes its
  comment with it, so `remove fn a` with `add fn b` under an equal comment stays two comments.
- **A visibility is a part of the head of its item.** Its item names it: `add { pub } before {
  mod tools; }`, `in mod tools { add { pub } }`, `in mod tools { remove { pub } }`, `in mod
  tools { replace { pub } => { pub(crate) } }`. It goes after the docs and the attributes of
  the item. A visibility of the new tree that the old twin of its item has with equal tokens is
  no site of an `add`, and the count of equal nodes does not apply to it.
- **A variant that gets fields** is a changed element: `replace { Other } => { Other(char) }`.
  `add { (char) }` is false, and its answer writes the old element (the element with no added
  node) when the element has 8 tokens or fewer.
- **An anchor names a list element first.** The site of an anchor is a whole list element, else
  a node: in `fn size(n: usize) -> usize { n }`, `before { n }` and `before { $e:expr }` name the
  tail `n`. When an `add` pattern fits more than one new node, the anchor names the one whose
  neighbor on the side of the anchor has the key of the anchor. With no anchor, a new node with
  equal tokens and equal neighbor keys to an old element is that kept element, not a site: a
  second equal `let src = a.trim();` can be added alone.
- **A text with an end line end.** When FROM and TO both end with `"\n"`, the text fits only at
  the end of a line, and the edit stops before the line end: `text "first line.\n" => "first
  line, new.\n"` changes one doc line, also the last line of a run.
- **The rest of a struct expression or pattern** (`..Places::default()`, `..`) ends its list:
  an added rest takes no `,` after it.
- **A `use` item is a declaration of its scope.** An equal `use` item under a different parent
  (the imports of a new file) is a new declaration, never the same code at a different place:
  `remove { use … }` in one file with `add file "P"` that holds an equal `use` is not coarse.
  The other items and statements keep the rule of part 5l.
- **Decided, no change:** the elements of a tuple expression and the arguments of a call are
  parts of an expression (part 12), so `replace { return Some((a, 1, g(j))); } => { … 0 … }` is
  not coarse. Checked: these as list elements made 26 of the 60 real files and 2 of 7 open files
  coarse, each one at a call or a tuple that a writer states in one statement.
- **A file that differs has no coarse check.** The coarse rule reads the token map of a result
  that equals the new file, so for a file that differs the check prints `file "P": the coarse
  check of this file did not run: it needs a result that equals the new file`.
- Not reproduced on `main`: `remove { B }` of a unit variant with docs and an attribute is
  accepted (a test keeps it). In the input of a macro the docs and the attributes of an element
  are not a part of the element, so the same `remove` gives a result that differs (not built).
- **An extra line of the command `lines`.** `extra old|new P:N` names a line that the view
  prints with `-` or `+` and that is no changed line: a kept line that the view prints as
  changed. It does not count in `complete`, which needs only each changed line one time. Whether
  each such line is a defect of the view is not decided in this part.

## Part 19

- **Old code inside new code is the old node.** A new element whose tokens are all old tokens
  of one old syntax node, in order, that no statement carries (the `…` of the NEW of a `wrap`,
  a hole `$x`), is that old node at a new place (`held.rs`). When the old node is no list
  element (an expression inside a `let`, an argument of a call), the pair still has an old
  side: the old node is an element of the old side for that pair. The pair is `moved` by the
  statement of the smallest edit whose hole holds the old node; its tokens are equal. So
  `wrap { g(x, |v| v + 1) } => { if t { h(g(x, |v| v + 1)) } else { … } }` in a `let` gives
  `moved … stmt let y = g(x … > expr g(x, |v … -> … > expr g(x, |v … by 1`, and the written
  copy inside `h(…)` is `added`. The image map gives the old closure the closure at `…`.
- **The statement of a unit whose tokens no statement makes or carries** is the statement of
  the smallest edit whose hole holds its first old token; else each statement that writes a
  token of the nearest parent element with a written token (`Pairs::enclosing_stmt`). The
  order of the statements never counts.
- **A module file that becomes an inline module, and the reverse** (`modfile.rs`). The file of
  a declaration `mod NAME;` in file F is `D/NAME.rs` or `D/NAME/mod.rs`: D is the folder of F
  for `lib.rs`, `main.rs`, and `mod.rs`, else that folder with the stem of F, and each inline
  module around the declaration adds its name. `file "P" => mod NAME { inner }`: the
  declaration whose file is P becomes `mod NAME { TEXT }`, TEXT is the text of P with the edits
  of the inner statements, and P goes away. `mod NAME => file "P" { inner }`: the inline
  module whose file would be P becomes `mod NAME;`, and the new file P is its text. The code
  moves with the statement, so each node is a `moved` pair with its image, and an inner
  statement changes it (the old scope is the file or the block, the new scope the block or
  the file). The view prints `mod a;` and the braces as the changed lines and each node as a
  moved unit (`viewcarry.rs`): in a changed pair, the lines of a moved unit whose other side
  is outside the other side of the pair print with that unit.
- **A comment that a statement removes is not the comment of an added node.** The rule of part
  18 (an added node under the comment of an old node that stays takes that comment) does not
  apply when a `comment "FROM" => ""` removes that comment: the added node then takes its own
  comment from the new tree. So `add { use std::fmt; }` with `comment "The names." => ""` is
  true and the result is equal, as `add { use std::fmt; }` alone is.
- **Not built: the docs and the attributes of an element in the input of a macro.** In a token
  tree, `remove { B }` of a variant with a doc and an attribute still leaves them. Two forms
  were checked and both made one real file false (an `add` at a wrong place): the attributes
  and docs before each token in a token tree as the lead of the token, and the same only in the
  range of a `remove` or a `move`.
- **One rule for the three edits of a visibility.** A visibility of the old tree whose item has
  a new twin with an equal visibility is no site of a `remove` or a `replace`, as an equal
  visibility of the new tree is no site of an `add` (part 18). So `remove { pub }` with no scope
  names the one visibility that goes away. When each site stays, the answer names the sites.

## Part 20

- **No text of the trees or of the intent file starts an output line or hides text**
  (`shown.rs`). A path, a name, a piece of code in a one-line label, and the sentence of a step
  print each control character as its escape, in the form of a string of the intent file (`\n`,
  `\t`, `\u{1b}`). A block of code that prints as lines keeps its line breaks and its tabs, with
  the prefix of the view on each line; each other control character prints as its escape. A
  character that changes the direction of the text counts as a control character. The rules
  apply at two places: a path has one canonical form, its escaped form, in the loader of the
  trees and in each path of the intent file (so `add file "docs/a\nb.md"` names the file whose
  name holds a line break); and each output text (`check`, `pairs`, `review`, the frame,
  `lines`, `inventory`) escapes the control characters of a block when it leaves the library.
  A step sentence and the FROM text of `text` and `comment` in a message print as one line.
- **The docs and the attributes of an element in the input of a macro belong to it.** In a
  token tree, a site that does not start with an attribute or a doc comment, and after which a
  `,`, a `;`, or the end of its group comes, starts at the run of outer attributes and outer
  doc comments directly before it, as a list element of the syntax tree does (part 14). So
  `remove { B }`, `move { B } to …`, and `add { B } before { C }` take the docs and the
  attributes of `B` in a macro input, as they do outside one. An anchor on an element with
  docs names the element with its docs. Not built: an added attribute between the docs and an
  element in a macro input with no anchor (also false outside a macro: name the element with
  `replace`).
- **An error of the intent file blames no other statement.** An error leaves out the statement
  at its line, so the result is not complete: a result that does not parse makes no other
  statement false then, and the check says `the result is not complete: …`.
- **The scope of an inner statement holds the plain comments above its site.** The plain
  comments directly above a node belong to it, so a `move { s(); } to fn x { comment "Note."
  => "" }` finds the comment above `s();`. A moved or a copied node whose comment unit a
  statement removes or makes is `changed`, and the view prints that line.
- **Old code held in new code that is no element is not removed.** An old element whose tokens
  all have images, in order, in one new syntax node that no statement carries (a hole `$m`
  that keeps a name of a `use` group in a path) is that node at a new place: the pair is
  `moved` by the statement of the hole, as part 19 does with the two sides swapped. So
  `rewrite { use std::collections::{$m, BTreeSet}; } => { use std::collections::$m; }` gives
  `moved … use-leaf BTreeMap -> … BTreeMap by 1`, and a `replace` the same.
- **The mode of a file** (`modes.rs`). A file is a plain file, an executable file, or a link
  with its target. The loader reads the executable bit and the target of each symbolic link.
  The target path belongs to the link mode, so changing a linked file changes only its own entry. The result
  tree has the mode of each old file; `file "P" mode` gives P the mode of the new tree and is
  false when the mode does not change; `add file` takes a new file with its mode; `remove file`
  and a file move take the mode with the file. A file whose mode differs in the result and in
  the new tree differs: `file "P" DIFFERS: the mode differs: …: name it with `file "P" mode``.
  The dogfood set writes its trees with `git archive` and `tar`, which keep the modes: each
  row stays accepted, so no row has a mode difference with no statement.

## Part 21

- **The same code at a new place: one definition for each kind of statement** (`carried.rs`).
  An old element that a unit removes and a new element that a unit writes, with equal tokens,
  under two parents that do not pair (a run of whole items or of whole statements; no `use`
  item), is:
  - COARSE when one statement removes and writes it, and it occurs once in what that statement
    removes and once in what it writes, at each size (as before);
  - COARSE when two statements remove and write it and it is a definition: an item with a name
    (a function, also a declaration in a trait, a struct, an enum, a union, a trait, a
    constant, a static, a type alias, a macro definition), an impl, or a module with a block.
    A definition has an identity, so this holds at each size and at each count of equal
    partners: a writer that says `remove` and `add` for an item that moved pairs it lazily;
  - else a note: a statement, an expression, a declaration of a name in its own scope
    (`mod NAME;`, `extern crate`), a macro call. The measure lists each such pair with its two
    places (`possibly moved: old FILE:LINE = new FILE:LINE: `TEXT``), and a writer says `move`
    where the code moved.

  The answer for a statement depends on its own code and its partner, never on a different
  file or on how many equal nodes the change has. The causes of the old answers: a second rule
  paired each removed item with each added item of the same label and equal tokens, with no
  size limit and no partner rule, so `add file "tests/b.rs"` was COARSE 14 times on a real
  change of 34 files, each time for `mod common;` (3 tokens, 14 old partners) of a removed test
  file; and the rule for statements across two statements (10 tokens, one partner on each side,
  counted over the removed and added units) made an `add` COARSE or not when a statement of a
  different file changed. Equal statements (an assert, a call, a write) are common in real
  code, and the check cannot know which one moved: that rule made an honest writer state a
  false move, and the check accepted the false move. Changed tests: a run of statements of a
  removed function and the body of a removed function at a call (`inline`) under two
  statements are notes now (the `move` and the `inline` stay accepted); `fn g();`, `type T =
  u8;`, and `type Pair = …` in two new files are COARSE now (part 5l took them as chance).
- **An expression that moves into a new local** (`letx.rs`): `move { EXPR } => { USE } to let
  NAME` (also `to let mut NAME`), the reverse of `inline let NAME`. Each site of EXPR in the
  scope becomes USE: one statement for each site, so an expression used two times moves into
  one `let` with one statement. The new statement `let NAME = EXPR;` goes before the
  statement of the innermost block that holds each site (above its plain comments), with its
  indent, or at the place of an anchor (`before { STMT }`, `after { STMT }` on the old tree).
  EXPR of the first site is the value of the `let`: a hole of the old text, so the old
  expression pairs as `moved` with its image in the new `let`, and inner statements `{ … }`
  change it. A name that the scope declares already is no error: the new `let` shadows it, as
  in the new tree. The form states a move and does not judge the behavior: an expression with
  a side effect that moves before a different call (`log(); g(next())` becomes `let x =
  next(); log(); g(x)`) is `move { next() } => { x } to let x before { log(); }`; with no
  anchor the `let` goes after `log();`, and the file differs. Not built: a type on the new
  `let` (`let x: T = …`); sites in more than one file are false.
- **An `add` inside an item that a statement adds whole** (`addsite.rs`): when each site of an
  `add` with no anchor lies inside a new item that a different statement states whole (`add
  impl { T }`, `add fn x`), the `add` is false with `the code of this `add` is inside `impl {
  T }`, which a statement adds whole (`add impl { T }`): that statement states it already`.
  Before, the sites were taken all the same, and the answer was "the place of the added node is
  not found". An item that the `add` writes itself (`add { /// New. fn mid … }`) is its own.
- **Not built in this part:** a parse error in a text that a move or an extract imports (a run
  that fills a new impl) still blames the statement whose edit holds the import (`add impl`),
  also when an inner statement of the move writes the error. The import keeps no ranges of the
  edits inside it; a try that gave them to the parse check left the outer statement false too
  and was not kept.

## Part 22

- **New code before a hole ends at the image of the hole.** A NEW text with a run `…` is read
  from the new tree (part 14). Where the text with the old code of each hole fits, that fit
  gives the new range of each hole: the old code of the hole lies between two marks (runs
  that bind no token and record their place, `pattern::MARK`), so a run `…` directly before
  or after a hole takes the new code up to the image of the hole. So `replace { let again =
  |r| { $..undo }; … } => { let cases = …; for c in cases { … $..undo } }` keeps the two old
  statements of the hole after the new code of the loop body. Only when the text with the old
  code fits no site (an inner statement changes the hole) does the probe with a run for each
  hole decide; two runs next to each other there stay ambiguous (not built).
- **A parse error in moved code blames the statement whose text makes it.** The text that a
  move or an extract exports keeps the range and the statement of each edit inside it
  (`Blame`). A parse error inside an imported text is the error of the smallest such edit that
  holds it (an inner `replace` of the move), not of the statement that takes the text in (`add
  impl { T }`). When that statement is false already, the text is from a round before, and the
  next round judges the new text. An error outside each inner edit stays with the edit that
  holds it, as before.
- **An added node under the end comment of the element before.** A plain comment at the end of
  the line of an old element that stays (it has a twin in the new tree), with the text of the
  plain comment above an added node in the new tree, is that comment: the token after it is the
  added node in the result and in the new tree. The `add` takes no copy of it, so the comment is
  in the result one time. When the element before goes away, it takes its comment, and the
  `add` takes its own; when the new tree has the comment two times, the `add` takes its copy.
- **A run at the end of a pattern fits a whole chain of an operator.** A pattern that starts or
  ends with `…` fits only a whole node; an operand of a binary expression with the same
  operator as its own (`a && b` in `a && b && c`) is a part of a chain, not a whole node. So
  `replace { a.contains("x") && … }` fits the whole chain. A pattern with no run names a part
  of a chain as before (`a.contains("x") && b`).
- **The anchor decides the site of an `add`.** Of the new sites of an `add` pattern, the anchor
  names the one whose neighbor on its side has the key of the anchor; the neighbors of a site
  that ends before the `;` of its statement (`let y = …`) are the neighbors of that statement.
- **A hole with the name of the new local** names one site of `move { EXPR } => { USE } to let
  NAME`: `move { self.scoped($to) } => { self.scoped(to) } to let to` moves the code of `$to`
  into the new `let`, and USE takes the place of the whole site, as the code around a hole of a
  `replace` names its site. A move whose old place gets new text (USE) is no move "with no
  effect", also when the `let` goes directly before it.
- **`add KIND NAME` in a scope of several files** adds the one new item of the name in each
  file of the scope that has one (an `add` applies at each site); a file with two such items
  needs a narrower scope. With an anchor, the anchor names the one place.

## Part 23

- **A diff of the view never keeps a changed line** (`viewcover.rs`, `viewunit.rs`). A line is
  changed when the smallest voter that holds it whole changes it. Two lines with equal texts
  are one line of a diff of the view only when neither is changed. Before, the diff of a
  function and the diff of a group inside it aligned equal texts (`"{out}"`, `);`) in two ways,
  so the group changed a line that the function diff kept, and the view printed it 0 times.
  An old line and a new line whose tokens a statement removes and writes each stay lines that
  can align by their texts inside one unit: a rule that never aligns them was tried, and it
  moved the ties of a different real file to a new missing line.
- **A removed node prints only the lines that the view does not show already** (`review.rs`).
  The code of a `remove` that no unit shows (an inner `remove` of a removed function) leaves out
  each line that the function printed: a line prints one time.
- **A plain comment above old code that moves joins that run** (`viewfold.rs`): in a new or a
  removed node, the comment line goes into the note "… N lines, moved to …" with the code under
  it, and is not a removed or an added line.
- **A changed line of the text diff** (`textdiff.rs`). An extra line of the command `lines` is a
  line that the view prints with a sign and that is no line of the text diff of its file: an old
  file with its new path, and an added or a removed file whole. The text diff is one longest
  common run of the lines (equal bytes) when the product of the line counts is at most 4,000,000;
  above it, the equal start and end, and then the parts between the lines that occur one time
  on each side, in the longest chain of their order. A line of a comment, a new indent, and a
  line whose tokens move to a different line are lines of the text diff. The extra lines that
  stay on the dogfood trees are lines that the text diff aligns with an equal text of a
  different node (a `);` of a removed assert and a `);` of a new assert, the `}` of a removed
  function): the view follows the statements there, and that is right.
- **`pairs` and `review` for one part of a change** (`main.rs`, `mapping.rs`). When a Rust file
  differs, the commands print the check, then the pairs or the view of each file whose result
  equals the new file, with a line that names the files left out. The library gives them as
  `part_pairs_text` and `part_review`.
- **`inventory` compares tokens** (`inventory.rs`): a part compares by its tokens with no end `,`
  (the spaces do not count), and a unit with no end `,` of a list. A unit whose parts are equal
  names its first token that differs (a parameter, an attribute, a string), and the plain
  comments only when the tokens are equal.
- **Not built in this part:** the coarse rule inside one statement on a file that differs. It
  can run: a statement and its own image (the text that it writes in the result) are enough, so
  the map of the result file can stand for the new file. It needs a second build of the pairs
  on the result files. A moved and changed statement inside a new node whose old lines a
  different pair holds still prints 0 times in one real file.

## Part 24

- **A list element that a statement takes away goes with one separator** (`ops.rs`). A
  `remove`, and a `rewrite` or a `replace` whose NEW is empty, take a whole list element with
  its `,` (the fields of a struct expression, of a pattern, and of a type; the parameters of a
  function and of a closure; the arguments; a `use` group; the generic parameters; the variants;
  the array elements). The last element of a token tree takes the `,` before it. The `,` before
  the `|` that ends the parameters of a closure is an end `,` of the list (`Source::end_commas`):
  Rust accepts it, and the compare does not count it.
- **The site of a statement with inner statements holds the docs above the attributes of its
  item** (`Eval::site_place`). A whole-item `move { pub fn x … }` starts after the attributes of
  the item; its site grows to the whole item, so an inner `doc` or `text` finds the docs above
  the attributes and changes the moved docs.
- **A chain of scopes on a later line starts an entry** (`Parser::within`). `remove impl { T }`
  or `doc fn x in impl { A }` followed on the next line by `in fn y in impl { B } {` is two
  entries: a chain `in A in B … {` that starts on a later line than the name of a statement and
  ends with `{` is an `in` entry, also with more than one scope. Before, only a chain of one scope
  was an entry, so the statement took `fn y` and `impl { B }` as its own scopes and found no item.
- **Code that a `remove` takes away whole is no site of a different statement** (`eval::Gone`).
  Each statement reads the old tree. The code of a node that a true `remove` takes away is in no
  tree that a different statement makes, so for a statement for one site, and for the one use of
  `inline let`, a site or a use inside it does not count when a site or a use outside it stays.
  A `move`, a `copy`, and an `inline fn` take their code out first: code that a `remove` takes
  away stays their site, and the site of their inner statements. A statement for each site keeps
  its sites there (their edits go with the removed code, as before): a first try that left out
  each such site made three `rewrite` statements of a real file false. A check finds the removed
  code with a first evaluation; it runs a second one, which leaves such sites out, only when a
  statement of the first one is false, so the evaluation of an accepted file does not change.
- **New nodes in one gap go in the order of the new tree** (`letx.rs`). Each node that a
  statement puts at a point of the old text has the place of its node in the new tree as its
  order: an `add`, a moved node with a twin, and now the new `let` of `move { E } => { U } to let
  NAME` (the one `let NAME` of the new side of its place). Insertions at one point go in that
  order, and the result must equal the new tree. Two insertions at one point where one has no
  place in the new tree (a moved run, a moved node with no twin) still conflict: the order of the
  statements in the file never counts (the test of the reversed order holds for each case).
- **The new `let` goes where an `add` goes** (`letx.rs`): under the plain comment above the old
  statement when the new tree keeps that comment above the new `let`, and with the claim of its
  anchor, so `after { S }` follows S when a different statement moves S.
- **A pattern of an expression fits no declaration** (`Source::declaration_head`). A site that
  starts at the name of an item and holds a token of its parameters or of its fields is no site:
  `run($a, $b)` fits the call `run(1, 2)`, not the head `fn run(a: A, b: B)`, and `S { … }` fits
  no `struct S { … }`. A type with generics (`Gauge<T>`) names its declaration and fits it.
  Two real files (one closed file and the dogfood row 229) used `rewrite { run($a, $b, $c, $d) }
  => { run($a, $b, $c) }` to remove a parameter of the head too: the head edit is now a
  statement of its own (`in fn run { remove { d: D } }`), and the two files differ until it is.
- **A shorthand field of a struct expression and a field of a struct pattern are elements**
  (`elems.rs`). Part 17 made the fields of a struct expression parts of one element: as
  elements, a tuple and the fields made 26 of 60 real files coarse. The measure for these two
  kinds only: the fields of a pattern made 1 of 60 real files coarse and 1 of 28 dogfood rows;
  the shorthand fields made 1 of 60 real files and 1 of 7 open files coarse. In each such file
  the coarse statement pairs equal names (`hash, key`; `again, ..`), and a finer form is
  accepted (`remove { again }`), so the mapping is granular only with them as elements. A field
  with a value (`a: f(x)`) stays a part of its expression.

## Part 25

### The origin of a token

An accepted file gives the origin of each token of the new tree as public data
(`origins.rs`, `originprops.rs`), so a caller pairs a macro call, an attribute, or any other
node of the new tree with its old code without a matching of its own. A unit is a token, or a
plain comment unit (a plain comment, or `//` comments on lines that follow each other; a doc
comment is a token). The calls of a [`Verdict`] whose result equals the new tree:

- `token_origin(FILE, BYTE)`: the unit of the new tree that holds the byte, with its
  `TokenOrigin`: `Old { token, carrier, file_move }` (its old unit, how it gets there, and the
  statement that gives its file a new path), `Made(N)` (statement N writes it), or `Free`.
- `token_fate(FILE, BYTE)`: the unit of the old tree that holds the byte, with its `TokenFate`:
  `New { token, carrier, file_move }`, `Removed(N)`, or `Free`.
- `range_origin(FILE, (START, END))`: for a byte range of the new tree (a node that the caller
  knows, for example a macro call with its input), the origin of each unit inside it, the one
  old range (`old`), and the statements (`statements`).
- `origin_properties()`: the three properties below, with the counts.

The definitions, by case:

- **A kept unit**: `Old` with the carrier `Kept`. A unit in a hole of an edit (a `replace`, a
  `rewrite`, a `wrap` with `$x` or `…`) is kept: the statement changes the code around it.
- **A unit that a statement moves, copies, or carries**: `Old` with `Moved(N)` (a `move`, an
  extract, a hole of an edit that takes it to a different place, a text that a statement takes
  to a different file) or `Copied(N)` (a `copy`). A copy adds new units: the old unit also
  keeps its own image, so the fate of an old unit never names a copy.
- **A unit that a statement writes**: `Made(N)`: the text of a `replace`, an `add`, a
  `rename`, a `comment`, a `text`, the NEW text of an extract. It has no old place. A new
  token that joins old text and written text (`${f}_impl`, or a `//` comment that joins a
  written comment) is written; the old unit has the fate `Removed(N)` of that statement.
- **A hole that a statement uses two times**: the first new unit (in the order of the files
  and of the units) is the old unit; each later one is `Made(N)` of the statement whose edit
  holds the old unit in a hole. So each old unit has at most one new unit that is no copy.
- **A unit of a file that a file statement renames** (`file "A" => "B"`, `folder`): `Old`
  with its unit in the old path and `file_move: Some(N)`.
- **A unit of a new file**: `Made(N)` of its `add file`.
- **A unit in the input of a macro call**: as each other unit: the input is tokens.
- **A comment**: a plain comment unit is `Old` when the result keeps its text as one unit,
  else `Made(N)`.
- **A trailing `,`** (an end `,` of a list, which the compare does not count): when the result
  has a trailing `,` before the same counted token, it has the origin of that `,`; else it is
  `Free`. An old `,` that becomes a trailing `,` of the result that the new tree does not have
  is removed by the statement that changes a list element next to it (see "The full map").
- **A file that the check does not read** (its two texts are equal): each unit is `Old` and
  `Kept` at the same bytes.

The range: `old` is the one old range whose tokens are the tokens of the range in the same
order, in one file, with no other counted old token between two of them (comments and a `Free`
`,` do not count). It is `None` when a statement writes a token of the range. `statements` are
the statements that write, move, or copy a unit of the range, and the statements that remove an
old token between the first and the last old token of the range, or move it out of the range. A
statement that only renames the file is not one of them.

The three properties, which the tests check on each case of the crate, the dogfood test on each
row, and the command `origins OLD NEW FILE` on any file (its last line is `origins: tokens N;
old N; made N; one answer: yes|no; two ways agree: yes|no; node images agree: yes|no`, and for a
failure the kind of the first failing unit or node):

1. **One answer**: each unit of each new file that the check reads has an old place or a
   statement (`Made(0)` is no answer).
2. **Two ways agree**: each new unit with an old unit that is no copy is the image of that old
   unit, and the reverse; each old unit with no image has a statement that removes it, or is a
   `,` that is `Free`.
3. **Node images agree**: the image of an old node holds an image of one of its tokens when it
   has one in that file, or a statement writes each token of the image (an extract took the old
   tokens away); a removed node names at least one statement, and each one removes, moves, or
   holds in a hole a unit of it; an inlined function has a token image in the node that it goes
   into; an added node names at least one statement, and each one writes, carries, or holds in a
   hole a token of it; a copy holds a token that its `copy` repeats from its source; an extract
   holds a token that its statement moves out of its source; a body with the origin of its owner
   agrees with its owner.

The properties found three defects of the image map. The rules that now hold:

- **A node is named by its head**: the first token after its attributes and its docs. A doc
  that moves to the next item made the old item the image of the next one.
- **A body whose owner has no image** has as its image the smallest new body that holds each
  image of its tokens, when the owner of that body is no image (a function that becomes a
  closure keeps its body).
- **A removed node with no removed token** names the statements that move its tokens away, else
  the statements whose edits hold its tokens in a hole (code that goes into the input of a macro
  call is no node there). An added node with no written token names the statements whose edits
  hold its old tokens in a hole, and a body with no statement of its own has the origin of its
  owner (the old code of a hole becomes the body of a new closure).

The command `origin OLD NEW FILE PATH:LINE:COLUMN` prints the origin of the new unit and the
fate of the old unit at one place, for a person who reads a pair.

### An extract into a new impl block, and the statements of a new function

- **An extract makes a new outer block that no statement adds** (`Eval::new_outer`). The
  nearest item around the new item of an extract is new when the old file has no item of its
  name, or when it holds no code but the new item and the new file has more items of its name
  than the old file (a new `impl App` that holds only the new function, beside two other
  `impl App` blocks). When no statement adds it, the extract writes it: its head and its tail
  are text of the new tree around the run, at the place that the anchor names or at its place in
  the new tree, and the place check reads the neighbors of the block. Before, the extract put
  only the new function at the anchor, and the place check compared the place of the block with
  the neighbors of the function inside it ("between the edge of the list and the edge of the
  list"). A block that holds an old item too is no new block.
- **`add impl { T }` names the one new block of its name** (`Eval::only_new`). When the new
  scope has more items of the name than the old scope, the new items whose tokens equal no old
  item of the name are the candidates; one candidate is the item. The run of an extract into it
  fills its open body, as for an `impl` whose name is new.
- **A statement that adds code to a function that an extract makes stands inside the extract**
  (`move { RUN } => { CALL } to fn f { add { S } }`), with no anchor or with an anchor in the
  new function. A `move` of a different run to a point in the new function (`to before { X }`)
  now has the place of the moved code in the new tree as its order (its twin, else its node
  after the edits of its inner statements), so the two insertions at one point go in the order
  of the new tree. Before, the moved run had no order, and the two statements conflicted ("put
  one statement inside the other").

## Part 26

### The pair of a moved node whose first token an inner statement writes

- **A move that holds a whole old element in a hole keeps its pair** (`Pairs::moved_whole`).
  The image of an old element is the new element that holds the images of its tokens that stay.
  When an inner statement of the move writes the first token of the element (`move { owner.or(b)
  … } => { origin } to let origin { replace { owner } => { extract } }`), the element still
  pairs with the new node that holds its moved tokens: "moved and changed", not "removed" and
  "added". A node whose first token goes while a move takes only some of its children (the move
  does not hold the whole node) stays removed.
- **The property "node images agree" checks it** (`originprops.rs`): when a move holds a whole
  old element in a hole and a unit removes that element, no token that the move carries out of
  it lands directly in a new element that a unit adds. The tests check it on each case, the
  dogfood test on each row, and the command `origins` on each file.

### The visibility of a field

- **A visibility is a part of the head of its owner** (`visowner.rs`). The owner is the nearest
  node that is a named item, an impl, a record field, or a tuple field (also a field of a
  variant). The twin of an item is the item of its kind and name; the twin of a field is the one
  field in the scope with the same key in an item of the same kind and name. The key of a field
  is the name of its variant (if any) and its own name, or for a tuple field its position in its
  list. So `add { pub(crate) } before { file_moves: T }` names the visibility of that field, and
  an equal visibility of a field whose twin has it is no site of an `add`, a `remove`, or a
  `replace` (part 18 and part 19 gave these rules to items only).
- **The text of an added visibility starts at its first token.** The docs and the comments above
  the owner stay with the owner. Before, a field with a doc got the doc two times.
- **The coarse rule and `replace { f: T } => { pub(crate) f: T }`**: a field is one list
  element; its name and its type are no list elements, so the rule of an equal element inside
  one statement does not apply, and the answer is not COARSE. The finer form is the `add` of the
  visibility, which is now true.

### A comment that moves and changes

- **`remove { OLD } keep comment`**: the plain comments directly above the removed node are no
  part of it. They stay at their place, so they go above the node that follows, and a `text` or
  a `comment` statement changes them there (a changed comment, not a removed and an added one).
  With no plain comment above the node, the statement is false. A plain `remove` takes the
  comments above its node, as before.
- **`move comment "PART" to ANCHOR { inner }`**: the moved comment is a hole of the old text, as
  a moved node. Its inner statements (`text`, `comment`) change it there; the new text of the
  comment is the old text with their edits, and the `add` at the anchor finds that text in the
  new tree. So one statement and its inner statements say a comment that moves and gets a new
  text, also a plain comment that becomes the doc of the next item (`comment "// x" => "/// x"`).
  Before, `move comment` took no inner block, and a `text` on the moved comment had "no effect".
- A comment that moves with wrapped code into a new block takes a `text` statement as before.

### A comment line that stays at its line

- **A line with no token (a plain comment) that is no line of the text diff of its file is
  kept** (`viewcover.rs`, `viewunit.rs`). A changed line is a line of the text diff (part 23).
  So no voter changes such a line, and the view prints no sign on it. A `move comment` that
  puts a comment back at its old line (a statement moves away from under it) keeps it. Before,
  the moved pair counted the comment line as removed, and with a `move comment` that carries
  the comment as a hole, the view did not print it: the line was missing.

## Part 27

### Wrong answers of writers of real changes

- **An `add` with no anchor needs one place where its node is new** (`addsite.rs`,
  `one_place_each`). The sites of the pattern that lie in one list of the new tree with equal
  tokens form a group. The new nodes of the group are the nodes of those tokens in the new scope
  of the owner item, less the nodes of those tokens in its old scope. When a group has more
  sites than new nodes, the statement is false, and the answer says to name the place with
  `after { OLD }` or `before { OLD }`. Old `let (a, b, _) = f();`, new `let (a, b, _, _) = f();`:
  `add { _ }` fits the two `_`, and one is new. Before, the check said "true at lines 6, 6",
  added two nodes, and the file differed with no statement named. An `add` still fits each site
  in different lists (`g(1, 0); g(2, 0);`), and two equal nodes that are both new.
- **The scope of the impl block of a renamed type** (`eval.rs`). A scope names an old item by its
  old name; an impl block is named by its old header. Its new side is the header with the type
  renames of the file (a `rename` of a struct, enum, union, trait, or type alias, or a `rename`
  with no kind) on each name token. So after `rename struct StepDiff => CallMap`, each statement
  in `in impl { StepDiff<'_> }` sees `impl CallMap<'_>` on the new side (`add fn`, `copy`, `doc`).
  `in impl { CallMap<'_> }` is not found, and the answer names the old header. A target scope
  names the new tree; a target scope by an old name gets an answer with the new name.
- **The scopes of the target of a `copy`** end as the scopes of a statement end: a chain `in A
  in B` on the line of the statement belongs to the target, and the block after it is the inner
  block. So `copy fn a in impl { X } to b in impl { Y } { inner }` changes the copy. Before, the
  last scope with its block was an `in` entry of its own, and its statements did not find it.
- **The new `let` of `move { E } => { USE } to let NAME`** is an added node: it takes the plain
  comment that the new tree has above it, as an `add` does. When that comment is the comment of
  the old statement at its place, the `let` goes under it and writes none.
- **A file that differs only in a plain comment** names the statement nearest to the place in the
  result that writes, moves, or copies text ("the nearest statement that writes or carries code
  there: statement N").
- **A doc that moves to a different item:** `move comment "PART" to ANCHOR { inner }` finds the one
  plain comment or the one run of `///` lines (on adjacent lines) that holds PART. A run of doc
  lines is a node of its item, so it moves as `move { /// … }` moves it, and the pairs say
  "moved". Not built: with an inner `text`, the doc token is written by that statement, so the
  pairs say "removed" and "added" (also for `move { /// … } { text … }`).
- **An `add` with no anchor whose result does not parse** gets a second part of its answer: the
  node goes after the old partner of its neighbor in the new tree, and a neighbor that a
  different statement changes has none, so the place can be wrong.
- **A line of the new text of a `text` statement** after `"\n"` is the comment line as written:
  `"\n//!   diff"` gives `//!   diff`. With no marker, the marker of the run and one space go
  first (`"\n  diff"` gives `//!   diff` too).

## Part 28

### Doc lines that stay at their lines under a new item

- **An old doc run that becomes the head of the doc of a new item stays** (`keptdocs.rs`). A doc
  line of the old tree whose token is in the new tree at the place that the statements give is
  a kept or a moved token, never a written one. An `add` of an item whose place is directly
  above an old item that stays takes the doc run of that old item when the new doc of the added
  item starts with that run, no `doc` statement names the old item, and the new tree does not
  have the run above the next item too. The run stays at its lines, the added item goes under
  it, and the `add` writes only the doc lines after it. So old `/// A.` + `fn b() {}`, new
  `/// A.` + `/// C.` + `fn c() {}` + `fn b() {}` is one statement: `add fn c`. A `doc fn b`
  states the doc lines of `b`, so with it the `add` writes each of its doc lines, as before.
- **The pair of such a doc line is "moved" by the `add`** (`pairs.rs`, `targets`). A doc line or
  an attribute at the start of an old element whose token lies in a different new child than
  the head of the element is no link of the element: it is a child of its own there. The
  element and its new twin are one pair ("changed": its doc goes), and the doc line pairs with
  the doc line of the new item, by the statement that writes its new parent.

### The pairs and the origins agree

- **The mechanism of the disagreement:** the pairs give an old element whose code goes into new
  code (a hole of an edit inside a new block, `|p| b` becomes `|p| { b }`) a pair at a different
  depth, "moved" by the statement of the hole (`depth.rs`). The origins took the carry of the
  text only, and a hole inside its own edit has no carry, so they said "kept".
- **A token that a pair "moved" takes to its new element is moved by a statement of that pair**
  (`origins.rs`, `held_tokens`): the statement whose hole holds the old element, else the first
  statement of the pair; the smallest such element decides. This holds for the code that goes
  into new code and for an old doc run that a new item takes.
- **The property "node images agree" checks it** (`originprops.rs`, `moved_pairs_agree`): each
  old token that a pair "moved" takes into its new element (a token with an image of its own)
  is moved or copied by a statement, or goes with its file to a new path. The tests check it on
  each case, the dogfood test on each row, and the command `origins` on each file.

### A doc line that moves and changes, two hits of `move comment`, and a `"` in a text

- **A doc line that a move carries and an inner statement changes is "moved and changed"**
  (`keptdocs.rs`, `Pairs::moved_docs`). The inner `text` writes the doc token again, so the old
  token has no image. When the old doc line lies in a hole of the move, and it is the one doc
  line that the inner statement removes while the new doc line is the one doc line that it
  writes, the two are one pair, by the move and the inner statement. This holds for `move
  comment "PART" to ANCHOR { text … }` and for `move { /// … } to ANCHOR { text … }`. A doc line
  that a `text` changes at its place stays "changed".
- **`move comment` with two or more hits names the file and the line of each hit**, and says
  that a scope (`in fn x { move comment … }`) chooses one: the hits are searched in the scope of
  the statement.
- **A string of the intent file is a Rust string**: `\"` is a `"`, `\\` is a `\`, `\n` is a line
  end. An answer prints the text of a `text`, a `comment`, or a `move comment` in that form
  (`Shown::quoted`), so the writer can paste it back. A `text` changes the raw text of a string
  literal: to match `\"` in the source, write `\\\"`.

## Part 29

### One old element that becomes two or more new elements

- **The rule** (`inside.rs`): in a unit of one statement whose two sides have unequal counts of
  elements, an old element and a new element are one element when the tokens of one of them are
  a whole syntax node inside the other (a node smaller than the element), the two are in lists
  of one kind (a parameter never becomes a statement), and the statement writes those new tokens
  again (a hole or a move that keeps them makes no such pair). The other
  elements of the larger side are new code, or removed code: each needs its own statement. So
  the unit is coarse, as a unit with equal elements is. The pairs keep the order of the two
  sides; each element is in at most one pair.
- **The finer form:** a `wrap { OLD } => { NEW … }` for an old element inside a new element (a
  `replace` for the reverse), an `add { NEW } after { OLD }` (or `before`) for each other new
  element with the old element of the nearest pair as the anchor, and a `remove` for each other
  old element, in the scope of the item of the old run. The check tries the form as each finer
  form; when it does not accept it, the answer names the three kinds of statement.
- **Examples:** `replace { self.a() } => { self.a()?; self.b() }` is coarse (`self.a()` is a node
  of `self.a()?;`), with the finer form `in fn f { wrap { self.a() } => { …?; } add { self.b() }
  after { self.a() } }`. `replace { a() } => { b(); c() }` is not coarse: no old element is a node
  of a new one. Two statements that become two statements are the decision of the writer, as
  before.
- **The limit:** an old statement that changes inside and also gets a new neighbor (`f(a)` to
  `f(b); g()`) has no node in common with its new statement, so the rule does not see it.
- **On real files:** 3 of 60 closed files, 1 of 7 open files, 2 of 42 dogfood rows, and 1 case
  of the case set had such a statement and were accepted before. Each such statement writes an
  old node again (a call in a new `?;` statement or a new `let`, a call that leaves a tuple, a
  `start` that goes into a `return`). In the two dogfood rows a hole now keeps the old node. The
  rule needs lists of one kind: without it, three dogfood rows paired a closure parameter with a
  new statement or arm that holds the same name.
- **Not built in this part:** a leaf of a `use` tree with no braces as an element. The element
  works (`use a::B;` and `use a::{C, B};` share the leaf `B`, and the `replace` of the item is
  coarse), but the finer form `add { C } before { B }` needs an anchor that fits only a `use`
  leaf and braces that the count of leaves makes; with no such form the writer has only a hole.

## Part 30

### A scope for one statement and one arm

- **A local scope** (`intent.rs`, `scope.rs`): after `in`, the kinds `let`, `stmt`, and `arm`
  name a place below an item. `in let NAME` (or `in let { PAT }`) is the `let` statement whose
  pattern is PAT (with or without `mut`); `in stmt { HEAD }` is the statement (a `let` or an
  expression statement) whose tokens start with HEAD (a `…` ends HEAD); `in arm { PAT }` is the
  match arm whose pattern is PAT (a `…` ends PAT). Each statement kind works inside it, as in
  `in fn`. The new side of the k-th old node is the k-th new node of that name in the new side
  of the place. So `in fn f { in let known { remove { : BTreeSet<usize> } } }` removes the type
  of one `let` when a second `let` of the function has the same type, and `in arm { Carry::None }
  { wrap { Kind::Moved } => { { if … { … } … } } }` wraps the body of one arm.


### A finer form keeps the part that stays

- **A proposal never writes code that the old tree has at that place** (`inside.rs`,
  `kept_hole`). For an old element that leaves a node of itself (the new element is that node),
  the finer form keeps the node with the hole `$e`: for `replace { v.normalized() } => {
  v.data.sort(); v }` it proposes `replace { $e.normalized() } => { $e }` (not `=> { v }`) and
  `add { v.data.sort(); } before { v.normalized() }`. For the reverse (a new element around an
  old node) the form stays `wrap`.

### Measured, not built in this part

- **A changed element that writes an equal child again** (group 1 point 2). The rule that was
  tried: in a changed element, the walk pairs the child nodes of an old node and of a new node
  of one kind by equal tokens; between two equal pairs, a gap of one old child and one new child
  of one kind is walked in the same way; a gap where the count of the children that a statement
  S edits differs on the two sides (S adds or removes a child) makes each equal child that S
  writes again COARSE. A child that holds an element is no child of the walk. It finds both
  real cases (`replace { known: BTreeSet<usize> } => { known }`, and `rewrite { Carry::None =>
  $e } => { Carry::None => { … $e } }`) and does not find `replace { a + 1 } => { a + 2 }`.
  The count of closed files that it makes COARSE, by slot alone: the pattern of a `let` 3, of an
  arm 1, a different pattern 1, a type 4, an operand 0, a condition 0, an argument 7, a
  different value 6; all slots 17. With the first six slots: 9 closed files, 1 open file (a
  field type under a new `pub(crate)`), and 10 of 45 dogfood rows (let patterns, or-pattern
  alternatives under a new alternative, tuple-pattern parts, field types under a new `pub`).
  Without the gap condition (each equal child that a statement writes again): 13 closed files
  for the pattern of a `let` alone. The rule is not built: the finer forms of the dogfood rows
  were not written in this part.
- **The part that stays is in a hole** (point 3): the same rule for a node that stays in a hole
  of S while S adds new elements next to it (`rewrite { $x.normalized() } => { $x.data.sort();
  $x }`). The pairs give the old element and the first new element that holds a kept token
  ("changed"), and the other new elements "added" by S; the coarse unit is the changed pair
  with the added elements of S in the same list, when one new element is a node of the old one.
  Not built with point 2.

## Part 31

### A changed element that writes an equal child again

- **The rule** (`slots.rs`): in a pair of one old element and one new element of one kind that
  statement S changes, the walk pairs the child nodes of an old node and of a new node by equal
  tokens and equal kinds (the longest common run). Between two equal pairs, a gap of one old
  child and one new child of one kind is walked in the same way, unless a child holds a
  different element (the pairs of that element say its parts). A gap where the count of the
  children that S edits (S removes an old token or writes a new token of the child) differs on
  the two sides is a part that S adds or removes; a child that the node has as many times on
  the two sides moves inside the node and does not count (`*i < f(i)` to `f(i) > *i`). Then each equal child of that node that S
  writes again (S writes each of its tokens) is COARSE when it is in a slot: the pattern of a
  `let`, the pattern of an arm, a different pattern, a type, an operand (of a binary or a
  prefix expression), or a condition (of an `if` or a `while`). A statement on the part that S
  adds or removes says the edit, and the equal child stays.
- **Not coarse:** `replace { a + 1 } => { a + 2 }` and `replace { let a = 1; } => { let a = 7; }`
  (the gap is one child for one child of one kind); `replace { v: V } => { mut v: V }` (`mut` is
  a token, no child). A child is a node: a token that S adds (`unsafe`, `mut`) is no part.
- **The finer form:** for the first gap, `remove` of the old part, `add` of the new part before
  the next equal child (or after the one before it), a `replace`, or a `wrap` when a hole carries
  the old part into the new part; then a `wrap` of the old node when the new node keeps it whole
  at its start or its end; then a `replace` of the node with a hole `$keepN` for each equal child;
  then the statement with a hole for each equal child. A `,` of a list is no part of an `add` or
  a `remove`: the check writes the separator. Each form is in the scope of its item and of the
  nearest `let`, arm, or statement (`in let { PAT }`, `in arm { PAT }`, `in stmt { HEAD … }`). A
  `rewrite` with sites that have no such unit keeps them with `except in fn X`.
- **The trials:** one trial checks the current form of each statement with a slot unit together
  (one apply of the tries of the check). A statement whose form is false or coarse in the trial, or whose file differs,
  takes its next form. The trials take the 2 tries of a check first (so the cost of a check
  stays at most 3 applies); a unit of a different rule gets the tries that are left. A form that no trial checked shows as "a
  finer form to try (not checked …)".
- **Not in this part:** the slots "argument" (7 closed files) and "a different value" (6 closed
  files). Their finer form is missing: an argument that a call gets or loses next to equal
  arguments needs an `add` or a `remove` in an argument list, which is no list of elements, and a
  value (a field value, a tuple field, a method receiver) has no scope that names its node.
- **On real files:** 9 of 60 closed files, 1 of 7 open files (a field type under a new
  `pub(crate)`), and 11 of 45 dogfood rows. Of the 25 answers on the dogfood rows, 13 show a
  finer form that the check accepts, 10 show a form that no trial checked, and 2 say "no finer
  form".

### A local scope whose name changes

- **The new node of a local scope** (`eval.rs`, `items_of`): when the new place has no node of
  the name of an `in let`, `in stmt`, or `in arm` scope (an inner statement changes the pattern
  of the `let`), the new node is the node of that kind at the same index in the new place, when
  the two places have equal counts of such nodes. So `in fn x { in let { (_, _, pairs, origins) }
  { add { _ } after { pairs } } }` is true where `add { _ } after { pairs }` fits 3 sites of the
  fn, and `replace { (_, _, pairs, origins) } => { (_, _, pairs, _, origins) }` is COARSE by the
  rule above.

### The part that stays is in a hole

- **The rule** (`inside.rs`, `held_insides`): a changed pair of one element with one element,
  with the elements that its statement S writes or removes next to it in the same list, is a
  unit of S. When one old element and one new element of that unit are one element (one is a
  whole node inside the other, in lists of one kind; a hole of S can keep that node), the unit
  is coarse, as a unit of one statement is (part 29), with the same finer form. So `rewrite {
  $x.normalized() } => { $x.data.sort(); $x }` is coarse with the finer form `add { v.data.sort();
  } before { v.normalized() }` and `replace { $e.normalized() } => { $e }`.
- **The limit:** an element that changes inside and gets a new neighbor (`w.unwrap_or(0)` to
  `let _ = …; w.unwrap_or(1)`) has no node in common with its new element, as in part 29.
- **On real files:** 2 more closed files, 1 more dogfood row (250), and more units in rows 200
  and 205 and in 1 open file.


## Part 31b

### A coarse statement has a finer form that the check accepts

- **The definition** (`coarse.rs`, `slots.rs`): a unit of the rules that need a finer form (an
  equal child that a statement writes again, part 31; one element inside the other, part 29 and
  part 31) makes its statement S COARSE only when the check has a finer form of S that it
  accepts in place of S: the file with the form in place of S gives the new tree in the files of
  S, each statement of the form is true, and no statement of the form has a unit of a coarse
  rule. With no such form, the unit is a note, `note: possibly coarse: REASON; no finer form that
  the check accepts`; the result line counts the notes (`, N possibly coarse`), and the file can
  be `EQUAL`. A unit of equal elements (the first rule) makes its statement coarse as before, and
  the other units of that statement are notes.
- **The forms of a statement:** for each unit its forms (for a slot: the form on the gap, a
  `wrap` that keeps the old node, a `replace` of the node with a hole for each equal child; for
  one element inside the other: the statements of the split in the scope of the item, then also
  in the nearest `let`, arm, or statement around the old element), joined over the units of the
  statement; the statement with a hole for each equal child is the second form. A scope that
  holds the statement already is no part of a form. A `rewrite` with sites that have no unit
  keeps them with `except in …`.
- **The trials:** each trial puts the current form of each statement in its place and checks
  the files of these statements, of each statement with a site in them, and their other paths
  (no other file changes their result). A statement that is true and not coarse, in files that
  are equal, keeps its form. A statement whose form is false or coarse, or whose file differs,
  takes its next form when no other statement of the trial shares a file with it; else it is in
  doubt, and of more than one statement in doubt the second half waits for a later trial. A
  statement that kept its form and is false now keeps it, and the statements of its files are in
  doubt. So the count of the trials is bounded by the count of the forms; no budget is shared.
- **The answer** of a COARSE statement prints the accepted form in full, at its first unit.

### The command `refine`

- `spike-transform refine OLD_DIR NEW_DIR FILE [OUT]` (`refine.rs`, `Verdict::refined`) writes
  the intent file with each COARSE statement replaced by its accepted form, at the byte range of
  the statement (the same step and the same scope); each other byte stays (comments, blank lines,
  the order of the steps). A line of a form gets the indent of the line of the statement and one
  indent step of the file for each level of the form. It repeats until no COARSE statement with
  a form is left (at most 8 rounds) and ends with the result line of `check` on the written
  file. A file with a false statement or a file that differs is not written, and the command
  says why.

### On real files

- The open set: 1 file had 2 COARSE units; `refine` writes the file that the check accepts.
- The dogfood set: of 29 answers of the rules of parts 29 and 31 on 12 rows, 24 have a finer
  form that the check accepts (83 %); 11 rows are refined, and 5 notes stay (a closure parameter
  in a tail expression has no scope that names it; a gap whose ends cut a node; a loop that
  becomes a call chain).

## Part 32

### The places of a name for `rename` with a kind

- **The definition** (`renames.rs`): `rename KIND x => y` renames each token `x` whose place in
  the syntax tree can name an item of KIND. A place is read from the node kinds around the
  token:

  | Kind | The places that it renames |
  |---|---|
  | `fn` | the definition (`fn x`, also in an impl or a trait); a call `x(…)` and a path `T::x`, `m::x` as a value; a method call `v.x(…)`, `v.x::<T>(…)` when the scope defines `fn x` in an impl or a trait; a `use` leaf; a shorthand field `S { x }` (it becomes `S { x: y }`) |
  | `struct`, `enum`, `union`, `trait`, `type` | the definition; a path head `x::…`; a type or a path in an expression or a pattern; a `use` leaf |
  | `const`, `static` | the definition; a path as a value; a `use` leaf; a shorthand field (`S { x: y }`) |
  | `mod` | the definition; a path head `x::…`; a `use` leaf |
  | `variant` | the definition in its enum; a path tail `E::x`, `Self::x` in an expression or a pattern; a `use` leaf |
  | `field` | the definition in its struct; a field access `v.x` with no call; the name before `:` of a field of a struct expression or a struct pattern; a shorthand field `S { x }` (it becomes `S { y: x }`) |
  | `local` | a binding (`let`, a parameter, a pattern of an arm, `if let`, `while let`, `for`) and its uses in its scope; a shorthand field binding (it becomes `S { x: y }`) |
  | `macro` | the definition; a token before `!`; a `use` leaf |

  No kind renames a label or a lifetime, and no kind but `field` renames a field access with no
  call. A plain `rename x => y` renames each token `x` as before.
- **Examples:** `rename fn inside => nested` renames `inside(c)` and leaves `c.inside.len()`;
  `rename field at => pos` gives `S { pos: at }` from `S { at }` where `at` is a local;
  `rename local n => k` gives `S { n: k }` from `S { n }`.
- **On real files:** no closed file, open file, or dogfood row changes its result.

### The new side of a moved item with a new name

- **The definition** (`relocate.rs`, `renamed_twin`): the new side of a moved item (the scope of
  its inner statements) is the one item in the target with the name that a `rename` with the
  kind gives it; else its twin by key; else the nearest item of its kind. So an inner `doc fn
  OLD` names the moved item by its old name and writes the docs of the moved item, never of a
  new item at the old place or a new item that takes the old name.

### A node that a hole carries is not written again

- **The definition** (`pairs.rs`, `kept_alike`): an old element and a new element of a unit are
  equal code that the statement writes again only when the statement writes a token of the new
  element. A new element whose tokens a hole or a move carries (from any old place) is not
  written again.
- **The answer:** a `keep:` line gives the old and the new column when a line holds the text of
  the element more than once. On one real file the equal element was the parameter of a
  `.filter(|x| …)` closure that a `…` of NEW writes again (a COARSE that is right), and not the
  `for` pattern that a hole carries on the same line.

### The smallest form

- **The definition** (`slots.rs`, `Finer::rewritten`): the count of the old tokens that a
  statement writes again is, for each `replace`, `rewrite`, and `wrap`, the count of the tokens
  of NEW (not a hole, not `…`) that OLD has too, each old token once; an `add` and a `remove`
  write none. A form is finer only when its count is less than the count of the statement that
  it replaces (with no count for the `rewrite … except` that keeps the other sites); the trials
  take the forms in the order of the count.
- **The gap of a slot** has no pair of children at its ends that the statement does not edit:
  in `let known: T = v;` to `let known = w;`, where a `move` says the value, the gap is `: T`,
  and the form is `in let { known } { remove { : T } }`, not a `replace` of the whole `let`.

## Part 33

### The time of a check

- **The tables of a tree** (`source.rs`): a parsed source keeps the named items of its tree
  (`Source::items`) and the nodes of each token range (`Source::nodes_of`, `Source::node_of`),
  each one built at the first read. Each copy of a source shares them, as they depend only on
  the text. Before, each statement that looked for an item or for the node of a token range
  walked the whole tree again: in a file of 13,000 lines, an `add` took about 30 ms, and the
  walks were half of the time of a check.
- **On real files:** each output of `check` on the dogfood rows is equal byte for byte. The
  largest row (1,293 statements) takes 8 s (28 s before; 12 s before the trials of the finer
  forms), and 13 s with the trials of the rule of equal elements below; the 60 closed files
  take 20 s (23 s).

### A finer form for an answer of the rule of equal elements

- **The definition** (`equalforms.rs`, `slots.rs`): a statement with a unit of equal elements
  (part 21) goes to the trials of part 31b with its forms: for a statement with one unit, the
  statements of the runs between the equal elements (`Finer::forms`), and the statement with a
  hole `$keepN` for each equal element. The forms are in the order of the count of the old
  tokens that they write again, and a form is finer only when that count is less than the
  count of the statement (a statement with no pattern, `replace fn f`, writes its whole node
  again). The answer prints the accepted form, and `refine` writes it. With no accepted form,
  the statement stays COARSE, as before: the answer names each equal element with its old line
  and its new line (`keep:`), and the kind of statement that says the edit.
- **The place of a hole:** an equal element grows to the largest node around it whose tokens
  are equal on the two sides and that is in the old site of the statement (a closure that stays
  whole, not only its parameter); a list (of arguments, of parameters) is no such node. Its
  text occurs k times in the site of the statement on each side (the old range of the edit; the
  new tokens that the statement writes or takes from that range), and the element is one of
  them. When a side of the statement holds the text as many times as the site, the hole takes
  the occurrence of the element; else, when the two sides hold it equally often, the first one.
  So `replace { v.map_or(0, |x| x + 1) } => { v.map(|x| x + 1).unwrap_or(7) }` has the form
  `replace { v.map_or(0, $keep1) } => { v.map($keep1).unwrap_or(7) }`.
- **A file that differs:** the units are in the files whose result equals the new file, so the
  trials run also when a different file differs or a statement is false. A unit of a rule that
  needs a finer form is then COARSE with its accepted form, not a note.
- **The place of the trials:** a trial runs on a part of the trees (the files of the
  statements). The part is the place of the trials when the intent text as it is gives there
  the files of the statements equal to the new files, with the second evaluation (part 25) as
  the check of the whole trees ran it, or else the other way; with no such way, the trials run
  on the whole trees. A statement of a file that the part leaves out is false there: it forced
  the second evaluation, or it moved code out of a file of the part, and no form was accepted.
- **The limit:** an equal element inside a `…` of NEW (a closure parameter that a `fold` gives
  to a new `for` loop, a parameter in a new `filter_map` closure) has no place for a hole, and
  the runs between equal elements cut a node there: such an answer has no form.
- **On real files:** the answers of this rule on the version files of the writers (14 trees):
  4 of 33 with an accepted form before, 17 of 33 after (of the rest, 14 are in one tree whose equal
  elements are inside a `…`).

## Part 34

### The elements of a macro input

- **The definition** (`nodes.rs` `Source::tree_runs`, `place.rs` `tree_partners`,
  `neighbors.rs` `Source::elems_around`): the input of a macro is a token tree, not parsed
  nodes. A struct expression `S { a: x, b: y }` in it is the token `S` and the tree `{ … }`;
  the elements of a token tree are the runs of its children between two `,` children (or a
  bracket of the tree), so the runs of that tree are the fields of the struct expression, as
  the field list of a struct expression outside a macro. A tree with no `,` has one run.
- **The place of an `add` with no anchor:** when the added node is a whole run of a token tree,
  its neighbors are the runs before and after it, and the old partner of a neighbor is the one
  run of the old partner of the tree with equal tokens, else the run at the same index when the
  two trees have as many runs besides the added node. Before, the neighbors were the child
  nodes of the tree (the `()` of a call), so `add { calls: Vec::new() }` inside
  `vec![S { graphs: Vec::new(), … }]` went into a later `f(Vec::new(), …)`, and
  `add { b }` in `format!("{} {}", a, c)` went before the string and was "true".
- **The check of the place:** the neighbors in the result and the keys of an anchor use the
  same runs when the tree has a `,` and the range is whole runs (an end `,` does not count; a
  tree with no `,`, `m! { mod a; mod b; }`, keeps its child nodes); an outer attribute or a
  doc comment at the start of a run is an element of its own, as it is the place of an added
  attribute. A range inside a run (`add { ! } before { lib.accepts(text) }`) keeps the child
  nodes.

### The place of an equal element

- **The definition** (`elems.rs` `Els::place`, `Els::owner`, `pairs.rs` `same_place`): two
  elements of one unit are one element, and an equal pair of them is code that did not change,
  only when they are at the same place of the two sides of the changed pair: for each node
  above the element up to the node of its parent element, the same kind and the same index
  among the children of that kind (the index of the element in its own list does not count),
  or when their owners (the node that holds their list: a closure for its parameters) have
  equal tokens (a closure that stays whole and moves to a different call).
- **The effect:** the parameter of a removed `filter` closure and the parameter of a new
  `find_map` closure are no pair; the parameters of the `find_map` closures of the two chains
  are. A parameter at a new index of its list (`fn u(a: u8)` to `fn u(b: u16, a: u8)`) is still
  kept, and a closure that stays whole keeps its parameters.

### The view lines of a moved and changed node

- **The cause** (`viewfold.rs` `inner_pair`, `held_lines`): a pair inside a new node that moves
  and changes (a `match` that moves into a new function of a new impl) drops the old lines that
  a different pair shows, when an element of its old side is a side of that pair too (the
  changed `let form = match … ;` of the old function). That pair prints only its own lines (the
  first and the last line); the lines of the units inside it that move (the arms) show nowhere
  when the view prints the new file first: their unit is skipped as its old lines are in the
  span of the outer pair.
- **The rule:** such a pair drops only the lines that the sharing pair holds itself: the lines
  of its side, less the lines of the other moved units with a change whose side lies inside it
  (an unchanged unit shows in the note on the units kept inside), and the lines that the view
  printed already. The lines that it prints count as printed, so the moved unit is not
  printed again.
- **The closed file 58** misses 5 old lines by "Moved and changed stmt whole changes": a second
  mechanism (a moved and changed statement whose unit has no line of its own); it stays open.

### `refine` with false statements

- `refine` replaces each coarse statement whose form the check accepts also when a statement is
  false or a file differs: the trials of a form run on the files of its statement (part 33). A
  round that adds a false statement, an error, or a file that differs is not kept, and the file
  is then not written; with no form and a file that is not equal, the file is not written. The
  answers of the last round show as `check` shows them.

## Part 35

### The leaves of a `use` tree

- **The definition** (`elems.rs` `Els::use_leaf`, `Els::place`): a leaf of a `use` tree is a
  list element also when the tree has one leaf and no braces. The leaf of `use a::b::C;` is
  the part after the last `::` (`C`, `C as D`, `*`), and its place is the place of a leaf of
  the top group. So `use a::B;` and `use a::{B, C};` share the leaf `B`, and a statement that
  writes `B` again pairs equal elements. A pattern fits such a leaf as a list element
  (`after { B as X }`).
- **A scope for a `use` item** (`intent.rs`, `scope.rs`): `in use PATH` and `in use { TREE }`
  name the `use` item whose tree starts with PATH (or TREE); `in stmt { use a::B }` names it
  too, also outside a block. The braces of the tree do not count in the compare of the name, so
  the scope names one item before and after a leaf goes into a group.
- **The braces follow the count of the leaves** (`usegroup.rs`): an `add` of a leaf with an
  anchor next to a leaf with no braces writes `{` before the old leaf and the new leaf with
  its `,` and `}` on the side of the anchor (`add { C } after { B }`: `use a::{B, C};`). A
  `remove` of a leaf from a group of two takes the `,` and the braces away when the leaf that
  stays is a plain path (no `self`, no `*`, no group): `use a::{B, C};` becomes `use a::B;`. A
  new tree that keeps one leaf in braces (`use m::{F};`) needs a statement of its own.
- **The coarse rule** (`coarse.rs` `Finer::scope`, `Finer::use_leaves`): a whole `replace` of
  a `use` item that writes a kept leaf again is COARSE; the finer form is
  `in use { a::B } { add { C } after { B } }` (`before { B }` at the start of the group), or
  `in use { a::{B, C} } { remove { C } }`.
- **Not built:** two `remove` statements that leave one leaf of a larger group: each one sees
  more than one leaf, so the braces stay. A hole keeps the leaf: `replace { use a::{B, C, $k,
  D}; } => { use a::$k; }`.

### On real files

- 11 closed files, 1 open file, and 12 dogfood rows replaced a whole `use` item to add or
  remove a leaf. Each is COARSE now; `refine` writes the form of the leaf for each one (one
  dogfood row, 218, has two runs of removed leaves around the kept leaf: a hole keeps it).

## Part 36

### A plain comment that stays and gets new lines

- **The definition** (`keptcomment.rs`, `trace.rs` `Build::kept_head`): the plain comment lines
  above the place of an added node stay when no statement takes them away: a `remove … keep
  comment` of the node below them, a `replace` of that node (its hole keeps them), or a node
  below them that stays. When the plain comment lines above the added node in the new tree start
  with those old lines (as the `text` and `comment` statements inside them leave them), the old
  lines are the head of the comment of the added node: they stay at their place, the node goes
  under them, and the `add` writes only the comment lines after them. The rule runs after each
  statement has its edits, so the order of the statements does not count. As for a doc run
  (part 28), the new tree must not have the old lines above the next node too.
- **Example:** old `// A`, `// B`, `let target = x();`; new `// A`, `// B`, `// C`, `let place =
  y();`. `remove { let target = x(); } keep comment` and `add { let place = y(); }` give the new
  file (before, `// A` and `// B` were in the result two times). With `text "B" => "B\n// C"`
  the `text` writes the new line, and the `add` writes no comment line.
- **The origins:** a new comment unit whose first part is an old comment unit that the result
  carries whole is that old unit, kept (or carried); the old unit becomes it. A unit that a
  `text` changes inside is the text of that statement, as before.

### Old code that goes into new code

- **An inner `move` fills a hole of an `add`** (`into.rs` `fill_holes`, `move_to_hole`): with
  inner statements, a `$x` of the NEW of an `add` is a hole, and the inner `move { OLD } to $x`
  takes the one site of OLD (in the scope of the `add`) to the node of the new tree that `$x`
  fits. The `add` writes the text of the new tree around the hole, and the moved code fills the
  hole (the slot of part 7), so its tokens are moved, not written. The `add` has one site. So
  `let a = base.join(&n);` and `let b = root.join(&n);` that become the arguments of a new
  `let p = Place::take(&base.join(&n), &root.join(&n));` are `add { let p = Place::take(&$x,
  &$y); } { move { base.join(&n) } to $x move { root.join(&n) } to $y }` and a `remove` of each
  old `let`. A `move … to $x` with no outer `add` that has `$x` is false, and says so.
- **Into a new function:** for an `add fn` the form is `move { OLD } to fn NAME` (part 7): the
  `add` writes the function, and the move fills the node of the moved code in it.
- **A statement that moves into the block that a `wrap` makes** (`extract.rs` `wrap_node`):
  when the `…` of the NEW of a `wrap` holds more than the old code and ends with its tokens (a
  statement that goes into the new block before it), the wrapped code is that end, and the text
  of the new tree before it is a part of the text of the wrap. So `wrap { g(o, a) } => { if c
  { h() } else { … } }` and `move { let o = e(); } to fn f` give `else { let o = e(); g(o, a) }`.
- **Not built:** `move { S } to before { ANCHOR }` where a different statement wraps ANCHOR puts
  S outside the new node (an insertion at the edge of wrapped code stays outside, part 13);
  an inner `move` of a `wrap` searches its OLD only in the wrapped code. An `add` of a tail
  expression in the inner block of a move whose new tree has no twin of the moved code (it
  changes) has no new side; on the real file the tail is inside the code that an extract fills,
  and the extract states it already: the `replace` of the last statement says it (tried: a
  wider new side; it made the add a site inside the node of the extract).

### On real files

- No closed file, open file, or dogfood row changes its result. The writer of one dogfood row
  had two defects that these rules remove: its try with `keep comment` now gives the new file
  (with and without the `text` of the new line), and the two old `let` values that become the
  arguments of a new call are moved by `move … to $x` (the accepted file said "removed" and
  "added"). On a second row, a condition that goes into a new function is two `move … to fn`
  statements into the `add fn`.

## Part 37

### The review view prints each changed line under its statement, in full

- **No new line folds** (`viewfold.rs`, `ViewFold`). The view prints each added and each changed
  line of the new tree. It folds only: old code that a statement carries with no change (`… N
  lines, moved from FILE:A-B …`, where A-B are the old lines of its tokens and of the comment
  above them), and removed code above the limit (`… N more removed lines (`review --full`
  prints them)`). Tables of literals and long doc texts fold only on the removed side.
  `review --full` folds no removed line; `review --folded` gives the short form of part 23.
- **The statements of a changed line** (`viewstmts.rs`). The writers of a line are the
  statements that write or remove a token that starts on it or a plain comment unit on it (a
  move or a copy carries a line and does not write it). The statements of the line are its
  writers among the statements of the smallest units that hold it; with no such writer, the
  statements of those units; with no such unit, its writers.
- **Each changed line prints under its statement**: under the first of its statements in the
  order of the file, in the step of that statement. A unit that an earlier statement shows
  prints, under a later statement, only the lines of that statement, under its place. A block
  with the lines of more than one statement gives each changed line the marks of its
  statements (`[14][22]`). A later statement of a line says `see [14]: FILE:LINES, old
  FILE:LINES`. New code of a different statement inside a new node is a note `… N lines under
  [S] …`.
- **Each place prints its lines.** A place whose changed lines are equal token for token to
  those of an earlier place of the statement prints its place and `… the same changed lines as
  FILE:LINES …`; the view counts its lines.
- **The text of a statement prints in full**: no `=> { … }`.
- **Defects:** no `by [0]` (the `by` line goes: the marks name each statement); a blank line
  with a sign prints only with a changed line of its run; the places of a `see` print one time
  each, old places with `old`.
- **The property of the view lines** gets two parts: (i) no new line is folded (`folded new`);
  (ii) each printed changed line is under one of its statements (`not under its statement`).
  `lines` prints `view lines: complete` only when the three parts hold.
- **Not built in this part:** moved code that prints as removed and again as added (point 4),
  one line for each step of data files in the contents (point 7).

## Part 38

### A doc line that moves from a removed item

- **The definition** (`pairs.rs` `Pairs::targets`): a doc line or an attribute at the start of
  an old element links the element to the new child that holds its image only when the head of
  the element (its first token after them) has an image there. When the head has no image (a
  statement removes the element), a doc line or an attribute that a statement moves (`move
  comment … to before { … }`) goes to a different element: it is no link. So the removed item
  is `removed`, and the item that gets the doc line is its own pair, not a group of the two.
- **The carry of a new element** (`Pairs::carry`) is the carry of its first old token after
  its leading doc lines and attributes (else of its first old token): an item that gets a moved
  doc line is `changed`, not `moved and changed`. `Els::head_range` gives the range of those
  leading doc lines and attributes for the two sides.
- **Example:** old `/// Doc of a.`, `fn a() { … }`, `#[test] fn b() { … }`; new `/// Doc of
  a.`, `#[test] fn b() { … }`. `move comment "Doc of a." to before { fn b … }` and `remove fn
  a` give `removed fn a` and `changed (in parts) fn b`; before, a `group 2 to 1`, and the image
  map gave the old `fn b` the fate `Removed`, so "node images agree" failed.

### A kept comment above a node that a different statement changes

- **The definition** (`keptcomment.rs` `Head::of`): the rule of part 36 holds also when the
  plain comment lines above the added node in the new tree are exactly the old lines (no new
  line): the old lines stay at their place, the node goes under them, and the `add` writes no
  comment line. Before, only an `add` with new lines after the old ones took this rule, and an
  owner of the comment that a different statement changes (`wrap`, `replace`) gave the comment
  two times.
- **Example:** old `// A`, `let b = g(x);`; new `// A`, `let t = 2;`, `let b = g((x, t));`:
  `add { let t = 2; }` with `wrap { x } => { (…, t) }` (or a `replace` of `g(x)` or of the whole
  `let b`) gives the new file. A `remove` of the old node takes the comment with it, and a new
  tree that has the comment above the two nodes has two comments (controls).

### The new node of a local scope

- **The definition** (`eval.rs` `Eval::items_of`, `Eval::between_twins`): a local scope (`in
  let`, `in use`) whose name an inner statement changes has no new node of that name. Its new
  node is the node of its kind at the same index when the two places have equal counts of such
  nodes; else the one new node of its kind between the new twins (the one new node of an equal
  name) of its nearest old neighbors with a twin, that is no twin of an old node, and whose
  name holds the tokens of the old name in their order, or the reverse. With no such node or
  more than one, the scope has no new node.
- **A path in a `use` scope** (`intent.rs` `use_path`): `in use crate::intent { … }` and `in use
  std::collections { … }` name the `use` item whose tree starts with the path.

### The place of an added part of a node

- **The definition** (`place.rs` `Eval::prefix_point`): an `add` with no anchor whose node has
  no place by its neighbors, and whose smallest list element in the new tree is the node of its
  scope or holds it (a part of that node, not of an element inside it), goes after the first
  tokens of the old scope when the tokens of the new scope before the node equal them, one for
  one. A part of an element inside the scope (the fields of a variant) keeps the answer of part
  14. So `in let known { add { : u8 } }` and `in let { (a, b) } { add { : (A, B) } }` are true;
  a scope whose first tokens change too (`let mut known: u8`) keeps the answer of part 14.

### The review view

- **The place of a `see` line** (`review.rs` `View::stmt_place`): a statement whose unit an
  earlier statement prints says `see [S]: FILE:LINES`, where LINES are the new lines of the
  tokens of the unit that the statement writes, moves, or copies (with none there, the lines of
  the unit, as before). So a move into a new function of an `add impl` names the lines of the
  moved code, not the whole impl.
- **The data files of a step** (`review.rs` `View::step_contents`): when a step has more than
  one statement `file "P" changed`, the contents give them one line at the place of the first
  one: `[164] … [302] 139 data files changed in "FOLDER"  (COUNTS)`, with the folder that holds
  each of them and the sum of their counts. One such statement keeps its own line. The code part
  of the view does not change.
- **Not built in this part:** several `text` statements in one string literal (each changed
  line prints under the first statement), three statements on one line (a new line prints as
  kept under the first one), moved code that prints as removed at its old place, the removed
  comment lines inside a unit that a different statement prints (dogfood row 218), and the
  forms of point 6 of the task (a closure scope, a hole in the new side of a `wrap`, `except
  in` on `add`, the shorthand field, a list `remove fn a, b`, an unwrap, a variant scope).

### On real files

- No closed file and no open file changes its result. The dogfood row 286 is new in the set:
  its file is accepted, and its origin properties hold now (before: "node images agree: no").

## Part 39

### The quality notes of an accepted intent file

An accepted file is true, complete, and granular; it can still hide an edit from a reviewer. A
quality note says what a reviewer of the file does not see (`notes.rs`, `notecomment.rs`,
`noteruns.rs`, `notenames.rs`, `notesteps.rs`, `notetexts.rs`). A note never changes a result.
`spike-transform notes OLD NEW FILE` prints the notes of an accepted file; `check` prints them
after the measure, under the head line `quality notes: N (a note does not change the result)`,
and adds `; N quality notes` at the end of the result line when N is above 0 (a file with no
note keeps its result line). The library gives them as `Verdict::notes` (`Note`, `NoteRule`).
Each note names its statement and its intent line, the rule, and the better form.

The rules read the token map: the new tokens and comment units that each statement writes
(`Made`), the old ones that it removes, and the statements that carry code (`move`, `copy`, a
hole that takes code to a new place, a file move). A hole keeps its tokens, so a hole is no part
of a written side.

1. **No effect**: a statement of Rust code that no token and no comment unit of the two trees
   names (it writes, removes, or carries none), and no inner statement of it does. A statement
   whose effect the review view prints under a different statement (an edit in code of a
   different statement) still names itself in the token map, so it is not this case.
2. **Moved comment**: a plain comment unit that a `comment "X" => ""` or a `remove` removes,
   when one comment unit of the same file (or its new path) has the same text (each line with no
   indent), a statement writes it, and the text occurs one time among the removed units and one
   time among the written units. The note names `move comment` or `keep comment`.
3. **Pasted code**: a `replace`, a `rewrite`, or a `replace` of an item whose written tokens
   align with the tokens that it removes (one longest common run; two names count as equal, as
   a name that changes is one edit inside pasted code) in blocks of at least 3 tokens, with at
   least one block of 6, when the blocks are at least 50 % of at least 10 written tokens. A
   `comment "X" => "Y"` that writes at least 80 % of the words of its old comment again (at least
   8 words) and adds words is the same case. The note gives the share and the longest run, and
   names a hole or a statement on the part that changes. `replace { a + 1 } => { a + 2 }` has
   3 written tokens: no note.
4. **Possibly moved**: a run of tokens that statement A removes and a different statement B
   writes, cut to the largest expression, statement, or item inside it, with at least 7 tokens,
   when it is no common code: the run occurs at most 2 times on each side of the changed Rust
   files. A window of the run that more than 2 removed places hold is common too. The
   elements of the note "possibly moved" of part 21 (a whole element) are notes of this rule
   too. One note for each pair of statements, on B; it names `move`, or an `add` with a hole and
   an inner `move`.
5. **Hidden name**: an `add` or a `replace` whose new side has a `…` (or `$..`), and a new
   element that it writes whole at the top of its run (a definition with a name, also in a
   written impl, trait, or module; a field or a `let` whose parent is old code) whose name the
   intent file does not write as code: no statement writes it, and no comment or step text has
   it in backticks. The note lists the names.
6. **One shape**: three or more statements of one step of kind `add`, `remove`, `replace`,
   `rewrite`, `move`, or `wrap` whose texts are equal after each name and each literal becomes a
   hole, with at least 2 other tokens (no brace, no `=>`) and no `…` in the first pattern. The
   note proposes one `rewrite` with a hole where the statements differ, and lists the sites (and
   the count of the files when they are more than one).
7. **Step text**: (a) a step whose text equals the text of an earlier step after one word goes
   or changes (the words with no punctuation); (b) a step with more than 40 statements and a text
   of one sentence. A third part was measured and is not built: a step text that names a file,
   or a name in backticks of an item, that no statement of the step touches. On the 18 files it
   gave 5 notes and none was right: a step text names an item that the step uses or implements
   (`impl CtSelect for …`, a call of `generic_levenshtein`), and the item is no node that the step
   changes.
8. **Not built**: a comment of the intent file that speaks about the tool ("the tool finds no
   place for …"). Its meaning is in its words, not in the trees: no rule on the two trees and the
   mapping decides it.

The thresholds come from the measure on 18 real files that six readers judged, the dogfood
set, and 60 closed files. The limits: rule 5 counts a name as named when any statement writes
it as code, also as a different item (a field `made` names a new `fn made`); rule 3 sees a pasted
block whose names all change, and also an edit whose old and new sides share a long common form
by chance.

## Part 40

### The review view as data

- **The definition** (`viewdata.rs`, `viewsink.rs`): the library gives the review view as data,
  and the text of the view is a print of that data. `Verdict::review_data(fold)` gives a
  `ReviewData` for each fold mode. `ReviewData::text` prints the view; `ReviewData::frame`
  prints the head and the contents. `Verdict::review_with` and `Verdict::frame` are these
  prints, with each control character other than a line break and a tab as its escape.
- **The data**: the lines of the head; each step (`ReviewStep`) with its text (none for
  statements outside each step), its lines of the contents, and its statements; each statement
  (`ReviewStatement`) with its number, its depth, the header lines of its `file` and `in`
  scopes, its text as the file has it, its text on one line, its count line, the outline of a
  new Rust file, and its blocks; each block (`ReviewBlock`) with its indent, its place line
  (`ReviewPlace`: the kind, and the old and the new place, each `FILE:LINES LABEL`), and its
  lines; each line (`ReviewLine`): a line of code with its side (`LineSide`: old, new, or both
  for a kept line), its file, its line number on its side, its text, and the numbers of the
  statements that change it; a gap `…`; a note; a fold or a note of equal lines with the lines
  that it counts; a `see` line with its target statement and its places; a flag.
- **The print** of a block cuts the indent that each code line of the block has, and prints the
  marks in a column when the code lines of the block have more than one statement. A block holds
  the lines of one write of the view, so the print equals the text of part 39 byte for byte.
- **Not built:** the old line number of a kept line (a kept line carries its new number).

### A new Rust file in the view

- **The outline** (`View::outline`): the statement `add file "P"` of a Rust file prints, under
  its text, `outline:` and one line for each item at the top of the file: its kind, its name
  (for a `use`, its path), its first and last line, and the first line of its doc text. The
  data holds it as `ReviewStatement::outline` (`ReviewOutline`).
- **Each line of a new file prints** (`View::gap_lines`): two new nodes of one statement that
  print as one run (no place line between them) print the lines between them too, also the
  empty ones, and count them as new lines. So a new file of 89 lines counts `new 89`.
- **Example:** `add file "src/b.rs"` of `//! The b file.`, an empty line, `use std::fmt;`, an
  empty line, `/// The first item.`, `pub struct A;`, an empty line, `fn f() {}` prints
  `outline:`, `use std::fmt  3-3`, `struct A  5-6  The first item.`, `fn f  8-8`, then the
  eight lines, and counts `new 8` (before: `new 5`, no outline).

### Not built in this part

- Moved code that prints at its old place as removed lines and at its new place again (point 2
  of the task, first part), the lines of several statements on one line or one literal (point
  3), and the points 4 to 9 of the task.


## Part 41

### Each entry of an intent file has an answer

- **Rule:** each entry of an intent file has an answer: true, FALSE, COARSE, or an error of the
  file. An entry that does not parse is one error, and its parts stay a part of it.
- **The parse after an error** (`Parser::recover`) goes on at the next `;`, or at the next start
  word that is the first word of its line or that comes after a `}`. A start word between the
  other parts of the entry is a part of it. Before, the parse went on at `file` in
  `move const N in file "A" to file "B" { remove { pub(crate) } }`, so the block became the
  entry `file "B" { … }`, with an answer for a statement that the writer did not write.
- **An error names the range that it does not check:** the place where the parse goes on is a
  choice by the layout of the file, so the message of each error ends with that place ("no
  statement is checked from there to the `remove` at line 7", or "to the end of its block").
  Each token of the file is thus in an entry with an answer, or in the range that an error names.
- **An error in a body that no evaluation reads** (`Eval::report_errors`): the body of an
  `add file` that is false, the inner statements of a statement that does not apply. Each
  parse error of the file (`Entry::errors`) is an error of the result. The statements there
  are `not checked` (`Outcome::not_checked`), as before.
- **The list of the forms with the same mechanism:** a start word after the word of the
  statement (`add comment`, `remove file`: before, a special case of `recover`), `in` and
  `file` inside a scope chain or a target (`move const N in file "A" to …`, `doc fn f in file
  "P"`), and the bodies of `add file`, `file "A" => "B"`, `in`, `step`, and the inner
  statements of each statement (`Op::inner`).
- **`in let mut NAME`** names the `let` of the binding NAME, as `in let NAME` does.
- **`move KIND NAME … to file "P"`** is an error that names the form: an item by its kind and
  name moves into an item; a move to the top level of a file is `move { HEAD … } to file "P"`.
- **Public types:** no new type. `Verdict::report` lists each error as `ERROR intent line N:
  MESSAGE`. Example: `add file "src/x.rs" { in let mut { … } }` with no new file `src/x.rs`
  answers `statement 1 … add: FALSE` and `ERROR intent line 2: a name expected`.

### A scope names old code

- **Rule:** a scope names OLD code. A statement that changes the head of a block does not hide
  the block: `doc fn add in impl { Found<'_> }` with `replace { impl Found<'_> } => { impl
  Found }` is true. The new node of an item scope with no new item of its name is the node of
  its kind at its index when the two places have equal counts of such nodes, else the one
  node between the new twins of its old neighbors (`Eval::scope_items_of`), as for a local
  scope. A `remove` or a `replace` of an item does not use this rule: an item that goes has
  no new node.
- **The message** of a scope with no new node names the scope and its old line, never a file
  that exists (`Eval::new_side`).

### The alternatives of a pattern are list elements

- **Rule:** the alternatives of an or-pattern are list elements with the separator `|`, with
  the rules of the elements with `,`: an `add` of an alternative writes the `|` (before it when
  the old token before its place ends a pattern, after it when the old token after its place
  starts a pattern, `Source::alternative_join`); a `remove` (and each statement that takes a
  whole element) takes one `|` with it (`Source::alternative_bytes`). An added alternative
  whose text writes its own `|` takes no other one, and an anchor on an alternative is the
  alternative with no `|`.
- **Example:** `remove { (Some(7), _) }` on `(Some(7), _) | (None, 3) => 1` gives `(None, 3)
  => 1` (before: `| (None, 3)`, a true statement and a file that differs); `add { 5 } before
  { 4 }` in `Some(4)` gives `Some(5 | 4)`.

### The braces of a `use` group follow its result

- **Rule:** the braces of a `use` group follow the count of the leaves of the RESULT of its
  scope, after each statement of the scope (`Eval::use_braces`). A group with braces whose
  `remove` statements leave one plain leaf, and that no `add` writes into, loses its braces;
  the cut belongs to the first statement that changes the group. The last leaf of a group
  takes the `,` before it when no other removed leaf takes that `,` (`Eval::last_leaf_seps`).
- **Example:** two `remove` statements on `use a::{E, K, W};` give `use a::W;` (before:
  `use a::{ W};`); `remove { H }` and `remove { S }` on `use a::{B, H, S};` give `use a::B;`
  (the last leaf takes the `,` before it only when no other removed leaf takes it); `remove { R }` and `add { F } before { M }` on `use a::{M, R};` give
  `use a::{F, M};` (before: `use a:: F, M;`, which does not parse).

### Not built in this part

- Point 5 (sites in code that goes or comes), the view points 6 to 8d, and the forms of group C:
  the part stopped at the limit of its context.

## Part 42

### A changed text file prints its minimal line diff

- **Rule:** the lines of a `file "P" changed` statement (and of each diff of the view) are the
  changed lines of a minimal line diff of the two texts, with the folds of the view. The view
  uses the split of the text diff of the property "the view prints each changed line"
  (`textdiff.rs`, `TextDiff::matched_by`) with its own equality of two lines (equal text with no
  spaces at the start and at the end). Before, a part above the limit of one common run
  (4,000,000 for the product of the line counts) printed each line between the equal start and
  the equal end as removed and added.
- **Example:** a change of 36 lines in a text file of 17,800 lines prints 36 signed lines (before:
  6,353 removed and 6,452 added lines).

### The comment lines that a `text` statement writes print under it

- **Rule:** the statements of a changed pair are the statements that make or remove its own
  tokens, and the statements that make or remove its own plain comment units (outside its
  children) and no token of the pair. A statement that adds code with its comments shows that
  code as new. So a `text` statement that
  changes the comment above a match arm that two other statements change is a statement of the
  pair, and its comment lines print under it with a sign (before: "no own lines", the lines
  printed as kept lines under a different statement, and the property of the view lines failed).

### Code that moves out of a pair prints one time

- **Rule:** a moved or a copied unit whose old side lies inside a changed pair and whose new side
  lies outside the pair, or the reverse, is a carried unit of the pair when the other side is in
  a different file, or when the unit moves with the same text (it does not change on the way, and
  no line of it is a line of the text diff): the diff of the pair leaves out its lines. When a
  different statement carries a unit with the same text, that statement prints it at its new
  place, and the pair prints one line for each such statement:
  `… 10 lines, moved to FILE:LINES LABEL under [92] …`. A unit that changes on the way stays in
  the diff of the pair, so each of its changed lines prints one time. Before, a carried unit had to
  be in a different file, so the old lines of a run of statements that moves into a new function
  of the same file printed as removed lines under the statement of the pair.

### The review data

- `ReviewPlace::side(at, old)` is the one constructor of the place of removed code (`old`) or of
  new code.

### Not built in this part

- The doc line that a `remove fn` takes away and a `doc fn` writes again at the same text place
  prints as removed and as new: the view follows the statements, and a form that moves one line
  of a doc run does not exist.
- Point 3b in part: moved lines that change on the way into an added `impl`, the "kept inside"
  fragments, and the outline of a new file; points 4, 5, 5a, 5b (iii); groups B and C: the part
  stopped at the limit of its context.

## Part 43

### A true statement changes each site of its pattern

- **The definition:** a `rewrite` changes each site of its pattern in its scope. A site in the
  input of a macro call is a site, and a site in the code of a hole of a different site is a
  site. A site is a node of the tree that fits the pattern. A site that the statement does not
  change is only a site that a different statement takes away, a site in a part of an outer
  site that its NEW text does not take (a note says so for both), or a site in an `except`
  scope.
- **A hole in a macro input** (`source.rs` `Source::macro_nodes`): a macro input is a token
  tree, not parsed code. Each element of the input of a macro call (a run between two `,` of
  its outer tree) that parses as the body of a block with no error gives the nodes of that
  parse, and a hole binds them as it binds a node outside a macro input, with the precedence
  of Rust (`h($a.b)` fits no `h(x + y.b)`). Before, a hole there bound one token tree, so
  `rewrite { m::render($d, false) } => { … }` fit no site `m::render(&e(), false)` inside
  `assert!(…)`, and the statement was true while the site stayed.
- **A site inside a hole** (`pattern.rs` `Matcher::sites`, `edits.rs` `Compose::own_hole`): the
  edit of the inner site has the hole of the outer site as its home, so `rewrite { f($a) } =>
  { h($a) }` makes `f(f(1))` into `h(h(1))`. A hole is a named hole `$a` or a named run `$..a`
  (`f($..a)` changes both calls of `f(f(1), 2)`); a run `…` binds nothing, so its code holds
  no site. A statement for one site (`replace`) that fits such a pair fits two sites, and the
  message names both.
- **A site is a node** (`Matcher::fits_at`): each node of the tree that fits the pattern is a
  site, also when two sites start at one token. `x + y + z` is `(x + y) + z`, so `rewrite { $a
  + $b } => { add($a, $b) }` makes it `add(add(x, y), z)`: the inner site is in the hole `$a`
  of the outer site. The fits of a start are its shortest fit and each longer node from that
  start whose fit holds the shortest fit in a named hole. In an element of a macro input that
  parses, a site is a node of that parse, the whole element, a run of whole children of one
  node (`Source::macro_node`), or a run of elements of the input between `,` or `|`
  (`Matcher::input_run`: `add { | "c" } after { "b" }` in `matches!(x, "a" | "b")`), as
  outside a macro input; a path of a pattern fits only a whole path there too, and `$x == c`
  binds `$x` = `(a) + b` in `assert!((a) + b == c)` (a `(` there starts a token tree of the
  file and a node of the parse).
- **A hole that occurs two times** (`Bind::again`): the first place of the hole is its binding,
  and NEW takes the text of that binding. A fit inside the later place is code of a hole of
  the outer site too, so the outer site stays a site: `rewrite { g($x, $x) } => { h($x) }` makes
  `g(g(a, a), g(a, a))` into `h(h(a))`. When NEW uses a hole two times, each use gets the
  changed text of the hole (`Edit::first_part`): `rewrite { f($a) } => { g($a, $a) }` makes
  `f(f(1))` into `g(g(1, 1), g(1, 1))`. An insertion of a different statement at an edge of
  the hole is a place next to the hole, not a change of its code, so it renders only at the
  first use (`Compose::changes_only`).
- **A site in a part that NEW does not take**: when NEW drops a hole that holds a site, or the
  site is in the later place of a hole that occurs again, the code of the inner site is not in
  the result, so its edit has no place. The result is the edit of the outer site alone, and
  that is right: the outer site gives the text there, and the inner site has no code in the
  result to change. A note names the inner site ("a site at "FILE" line N lies in a part of an
  outer site of this statement that its NEW text does not take"). This rule holds only for an
  outer edit with a hole: the removal of an item that an `inline` takes is no site with a hole,
  and an edit inside it is a conflict as before.
- **A macro input inside a macro input** (`Source::macro_nodes`): the input of a macro call in
  the parse of an element of a macro input is a macro input too, so `f($a)` fits `f(&x)` in
  `assert!(vec![f(&x)].len() == 1)`.
- **The limit of a macro input** (`macrosites.rs`): Semilla does not know the grammar of a
  macro. It reads an element of a macro input as Rust code when the element parses as the
  body of a block, so a site there can be a node of a different grammar: the alternative
  `A | B` of `matches!(x, A | B)` fits `$a | $b`, and `f($a)` changes the quoted tokens of
  `quote! { f(x) }`. Each such site is a site, and the answer of the statement names them apart
  ("N sites in the input of a macro call: LINES"), so a writer whose file DIFFERS sees them.
  `except in` takes a local scope too (`except in let t`, `except in stmt { HEAD }`), so one
  statement that holds a macro call can be left out. No scope names a macro call itself.
- **The other forms with sites:** `rename` and `text` find each name token and each comment or
  string literal, also in a macro input; they have no holes, so neither cause applies to them.
  An `add` with no anchor finds its sites in the new tree with the same matcher, so it has the
  same two rules.


### The separator of the last element follows the grammar of its list

- **The definition** (`ops.rs` `Eval::rest_of_record`): the `,` after a list element belongs to
  the element. When a `replace` or a `rewrite` makes a field of a struct expression into the
  base of the struct (`..T::default()`), the `,` after the field goes with it: the base is the
  last element, and the grammar takes no `,` after it. Before, the `,` stayed, and the result
  did not parse ("cannot use a comma after the base struct"). The rest `..` of a struct pattern
  is the last element of its list too: a field of a struct pattern that becomes `..` takes its
  `,` away (`T { a, b, }` becomes `T { a, .. }`, not `T { a, .., }`, which the compiler rejects).
  A field that stays a field keeps its `,`.

### The two sides of a `text` over line breaks follow one rule

- **The definition** (`texts.rs` `Eval::broken`, `Eval::from_lines`): a line of FROM or of TO
  after a line break is the comment line as written. A line that starts with the marker of the
  comment (`//!`, `///`, `//`) keeps its marker and its spaces as written, after the indent of
  the line in the file; a FROM line with its marker fits only an old line with that marker and
  those spaces. A line with no marker is the text after the marker and the spaces of the old
  line: in FROM it fits that text, in TO it gets that marker and those spaces.
- Before, a TO line with its marker lost the marker and one space and took the spaces of the
  old line (`text "x.\n" => "x.\n//! - y\n"` wrote `//!   - y` under `//!   that is x.`), and a
  FROM line with its marker fit no comment ("no comment holds the text").

### A path of a pattern fits a whole path only

- **The definition** (`ops.rs` `Eval::longer_paths`): a site is a whole node, so a path of a
  pattern fits only a whole path of the code: `rewrite { Followers::split(b) }` fits no site
  `followers::Followers::split(b)`. A pattern is the text of the code, and a hole says the
  part that the writer leaves out (`$p::split(b)`). When a pattern that starts with a path fits
  no site, the message names each site where it fits the end of a longer path, with its full
  path and its line; before, it named at most the left-out part of the first one.

### A line with several statements

- **The definition** (`viewstmts.rs`): the statements of a changed line are its writers: each
  statement that writes or removes a token of it (a `rename` changes the name token) or a plain
  comment unit on it; a line with no writer takes the statements of the smallest units that
  hold it. The line prints under the first of its statements in the order of the view that has
  a unit that holds the line, its marks name each of its statements, and each other statement
  of it says `see [N]: FILE:LINES`. Before, the statements of a line were its writers among the
  statements of the smallest units that hold it, so a `rename` of a function whose line an
  `add` of a parameter and a `replace` of the body also change printed "(no own lines)" and was
  in no mark.
- **The property of the view statements** (`viewcover.rs` `ViewLines::silent`,
  `ReviewStatement::shows_lines`: a fact of the data, not of the print, the line
  `view statements:` of `lines`): each statement that writes or removes a token or a comment
  unit of a changed line has a line of its own or a `see` line. So "no own lines" is possible
  only for a statement that changes no line of code: a `file "A" => "B"` or a `folder` move with
  no change, a `move` or a `copy` whose lines another statement prints, and a statement whose
  only edits go away with the code of a different statement. The tests of the view ask it.
- **A statement before the statement that prints its line** (`review.rs` `View::see_later`):
  a line prints under a statement that has a unit that holds it; an earlier statement of the
  line with no such unit (a `comment` on the first line of a body that a `replace` writes)
  gets its `see [N]: FILE:LINES` line after the view writes each statement.

### What the product needs from the review data

- `ReviewStatement::print` and `ReviewBlock::print` give the print of one statement and of
  one block, with the escapes of the view; `view_escape` is that escape for any text of the
  view (`Verdict::review_with` is `view_escape(ReviewData::text)`).
- `ReviewStatement::indent()` is the count of spaces before the second line of the head of the
  statement and before its blocks: a method, as it follows from the depth and the number; `Verdict::notes_head` is the head line of the notes.
- **The statements of a moved pair** name the `move` and a later `rename` of it (`move { fn
  a … } to file "src/b.rs"` and `rename fn a => c`: `by 1,2`; also for `move fn a in impl { S }
  to mod m`). A test asks it; the case of the product with no node for the move is not found
  with these forms (`move fn a to file "P"` is an error of the intent file).

### On real files

- Four rows of the dogfood set change their answer, each by a definition of this part:
  rows 192, 232, and 315 have a `rewrite` that now fits a site in a macro input, and a second
  statement that the writer added for that site (because a hole there bound one token tree)
  now has no effect or meets the `rewrite`; row 250 has a `text` TO line `//! diff …` that
  now writes the one space that it has, where the new file has three.
- The site rules change the answer of two real files, each by the rule that a site in a
  parsed element of a macro input is a node: dogfood row 218 has `replace { !second.lines() }`
  in a macro input where `!` applies to the whole call chain after it, so the pattern fits no
  node (write `replace { second.lines() }`); one file of the closed set has a `replace` whose
  short path fits only the end of a longer path in a macro input, and the answer names it.

### Not built in this part

- Point 9b (a sink with no open step), the other shapes of point 6, the moved lines of points
  7 and 7b, point 8, and group C: the part stopped at the limit of its context.
- A scope that names a macro call (`except in macro { NAME }`): a local scope names the
  statement that holds the call, which is enough to leave one site out.

## Part 44

### The full map and the mixed holes

An accepted intent file is the certificate of a MAP of the two trees. The check builds the map
from the token origins and from the local diff of each site of each statement.

- **The full map** (`mapcount.rs`): each token of the new tree is KEPT from an old token, MOVED
  (carried by a move or a copy), or made by a statement; each old token with no image is removed
  by a statement. A trailing `,` that does not count is kept. A SEPARATOR goes and comes with
  its list element: an old `,` that the new tree keeps as a trailing `,` is kept (its image is
  that `,`); an old `,` with no image and no edit of its own is removed by the statement that
  removes the token before it, else the token after it, else by the smallest edit that holds
  the token before it, else the token after it (`g(a, b)` to `g(a)` with `remove { b }`: the
  `remove`; `0 => a,` to `0 => { a; }` with a `wrap`: the `wrap`). The token origins
  (`Build::deleters`, `Map::fill_images`) hold this answer, so `origins`, `lines`, `pairs`,
  the review, and the map agree. A file has a FULL map when each
  token has exactly one of these answers and no statement has a mixed hole. `check` prints one
  line for a file whose result equals the new tree (also a `COARSE` or a `MIXED` file; a file
  that differs gets no line, because its map is not the map of the new tree): `map: N kept, R removed, A added, M moved; U under a mixed hole; C
  written again by a statement and equal at its place: S at the start or the end of the
  statement (context), D in the middle`, then `; the map is full` or `; the map is not full`
  (with `; X with no answer` when a token has no answer). The counts are tokens: a comment unit
  is not in them.
- **The kind of a change** (`holders.rs`): a `,` that goes (no image, or an image that a move
  carries) or comes (made, carried by a move or a copy, or a trailing `,` that the result does
  not have) is a part of the list element next to it that also goes or comes and whose lines
  hold no token of a different element (the element before it, else the element after it).
  Each reader that decides the kind of a change asks this one rule (`Pairs::holder`): the own
  change of a pair in the view (a unit of the review shows or hides it), the statements of a
  unit of the review, the lines that a unit holds whole (`lines`), and the unit of a changed
  line in the measure. So `struct P { x: u8, y: u8, }` to `struct P { x: u8, }` with
  `remove { y: u8 }` shows a removed block of the line `y: u8,`, and the review shows no
  changed block of `P`; the same for a field that a
  statement adds or a move carries on lines of its own. On a line with code that stays
  (`fn f(a: u8, b: u8)`), the `,` stays a token of the list and the line is a changed line.
- **The pairs that a statement changes** (`stated.rs`): a second answer, for the judgment (the
  `own` field of the pairs export), the check answers (`coarse.rs`, `slots.rs`), the `pairs`
  text (`changed` or `changed (in parts)`), and the count `own tokens` of the measure line. A
  changed pair is changed by its statements when its own tokens change, or when a list of a
  shape that it holds gets or loses an element: the two lists have different counts, or an
  element of one list has no partner in the other list. The rule reads the pairs of the
  elements, never a separator. The lists of a shape are the fields, the variants, the items of
  a trait, the parameters, the generic parameters, the leaves of a `use` group, and the fields
  of a struct pattern or literal. The lists of code (the items of a file or a module, the
  statements of a block, the arms of a match) are not in it. The items of an impl and of an
  extern block are not in it: the impl and the block have no name of their own, each item is a
  definition with its own pair, and the judgment reads a changed holder as a change of each
  definition in it. So with `add { pub y: i32 }`, `struct P` is `changed` by the statement,
  and the review shows the new block of the field. A trait that gets an item is `changed`.
- **The written tokens** (`stmttokens.rs`): a token of a site is under a hole when a hole of
  the statement holds it. The match of a `replace` or a `rewrite` records the token ranges of
  the holes of OLD at each site, and of the holes of a NEW that the check reads from the new
  tree (`SiteHoles`); a later use of one hole in NEW is under that hole (`Map::repeats`). Each
  other token of the site is written.
- **The text of a statement side** (`Pattern::side_text`): each form that the tool writes
  (`holeforms.rs`, the finer forms of `coarse.rs`, `refine`) writes the code with `$$` for each
  `$` token. A `$` inside a literal or a comment is no token: it stays, as the parser reads it.
- **The site of a statement** (`holes.rs`): one edit of the statement in the old tree, with the
  new code between the images of the kept old tokens before and after the edit. A statement
  with one edit or none (an `add`) has one site; made or removed tokens of no edit form one more
  site. O is the list of the old tokens that the statement removes at the site: the tokens that
  its old side names and the tokens that its holes bind and that it does not carry. N is the
  list of the new tokens that it makes there: the tokens that its new side writes and the tokens
  that the check fills into a `…`. A token that a named hole carries is kept by the map and is in
  neither. A token that an inner statement makes or removes is a token of the inner statement.
- **The local diff of a site:** the alignment of the trees of O and N (`treealign.rs`, see "The
  alignment of a site by the trees" below), else one longest common run of the token texts of O
  and N. It gives each position of O and of N: kept at this site (with its partner), removed, or
  added. A kept
  pair is written again by the statement unless both of its tokens are under a hole (then it is
  code that stays under the hole, and the map counts it as kept).
- **Two equal places:** a run of changed tokens of one side between two kept pairs can move
  when the tokens at its two ends are equal (`b(1); b(1);` for one new `b(1);`). The run takes
  the first place, in the order: its place, one token back, one token on, two back, two on, ...
  where its tokens are one node of the tree, with or without a `,` at one end. With no such
  place, the run stays where the longest common run puts it.
- **The rule of the mixed holes** is gone: a mixed hole is one case of a hole over a change
  (see "A hole is context").
- **Context:** the scope (`in …`), the anchor (`after { … }`), and the pairs of the local diff
  from the first position of the site on and back from its last position are context: they find the place and
  claim nothing (S of the `map:` line).
- **Written text in the middle:** a pair of the local diff outside a hole between the first and
  the last changed position is code that the statement writes again (D of the `map:` line).
  Their exact form has a `$keep` hole there. They are counted, not refused.
- **Carried code:** a `move`, an extract, a `wrap`, or a `rename` carries old code; a change of
  that code with no inner statement gives a result that differs, so the check asks for an inner
  statement for it.
- **A fix:** a NEW text with a run `…` and named holes whose kept ranges do not follow each
  other in the new range takes the whole new text (before, the check stopped with a panic).
- **On real files:** the rule refuses no statement of the 85 dogfood rows, none of the 7
  files of the open set, and 2 statements (2 files, `replace { … }`) of 60 real closed files;
  `refine` writes an exact form of each one that the check accepts. An accepted file has no
  coarse statement, and the coarse rule refuses a statement that pairs equal elements: the rule
  of the mixed holes finds the same equal elements where a hole hides them from the statement
  text. `check` prints the `MIXED:` answer and the `map:` line; `refine` writes the exact form.
  No other command prints the holes.
- **Measured and not built:** four other definitions of kept code under a hole were measured
  and are not built. Each count is the count of the statements that the definition refuses on
  the 85 dogfood rows / the 7 open files / the 60 closed files:
  - hidden tokens by a match of token texts (with a variant where new code is written in full,
    and a count of the pattern fits outside the diff): 64 / 0 / 26;
  - a kept word (an equal name, keyword, or literal of the minimal token diff): 128 / 1 / 64;
  - a kept run of two words of the minimal token diff: 83 / 0 / 28;
  - a token kept in its context (its kind and its ancestor elements): 96 / 1 / 29, and a `check`
    that is 1.7 times slower.
- **Limits:**
  - Written text (a list element that a statement writes on its two sides with equal tokens,
    between its first and its last changed element) is counted, not refused.
  - A comment unit is not in the local diff and not in the counts of the `map:` line.
  - Two holes with no written token between them are one run.
  - The written tokens of a `replace` and of a `rewrite` come from the match (see "The written
    tokens" above). A statement of a different kind has no record of its holes: one longest
    common run of its tokens and of the token texts of its text outside the holes gives its
    written tokens, and a token under a hole with the text of a written token can count as
    written.

## A hole is context

The rule of the user: the intent file explains exactly the diff and nothing more. The written
text of a statement states the change; the code that stays is in holes or is written as
explicit context. With its switch on (`REFUSE_HOLE_OVER_CHANGE`, `REFUSE_SIMILAR_WHOLE` in
`convert.rs`), the check refuses a hole over a change (`HOLE:`) and a removed and an added thing
in one place that are more than 50 % similar (`SIMILAR:`). The two switches are on; off, the
two answers are not shown and the verdict does not change, and the unit tests pass in the two
states.

### The definition

- **A statement with two sides** (`replace`, `rewrite`, `wrap`, an extract, `move { … } => { … }
  to let`): the written text that differs on the two sides is the change. A hole of any kind
  (`…`, `$x`, `$..x`, `$keepN`) is context: the code under it is equal on the two sides. Written
  text that is equal on the two sides is explicit context (an anchor): always allowed.
- **The class of a hole comes from the match** (`holes.rs`, `SiteHoles`): at each site, the
  match records the token ranges of the runs `…` of OLD and of a NEW that the check reads from
  the new tree, in their order. The k-th run of OLD and the k-th run of NEW are one hole. The
  code under a hole is the code in its range that the statement removes (OLD) or makes (NEW).
  The hole is context when the token texts of the two sides are equal, else it is a HOLE OVER A
  CHANGE. No local diff of the tokens of the site decides the class.
- **A hole on one side only:** a run of OLD with no run of NEW (code that goes), a run of NEW
  with no run of OLD (new code), and a named hole of OLD that NEW does not use (code that goes)
  are each a hole over a change when they hold code. A named hole that NEW uses carries its code
  (the map keeps it): context. A later place of a name that occurs again in OLD (`$a + $a`) is a
  test of equal code, no hole of its own.
- **The composition:** a token that a different statement makes or removes is a token of that
  statement, so it is no code under the hole: `replace { if c { $..b } } => { if !c { $..b } }`
  with `replace { b(1) } => { b(2) }` is context. A site of the statement inside a different
  site of it (`rewrite { f($a) } => { g($a) }` over `f(f(1))`) changes its own tokens, and a
  site inside the code of a later place of a repeated name is a part of that place. The order of
  the statements does not count: the token origins of the full apply give each token to one
  statement.
- **The units under a hole:** the code under a hole is a list of units: its tokens (a doc
  comment is a token) and its comment units (a plain comment, or a run of `//` lines), in their
  order. A comment unit is under a run when it lies between the end of the token before the run
  and the start of the token after it, inside the site. So a comment line or a doc line that
  differs on the two sides makes a hole over a change, as a token does. With the lead (below),
  this refuses no statement of the 92 dogfood rows, of the 7 open files, and of the 58 closed
  files. The form of the converter writes a changed comment with the list element that it is
  above (`replace { // One.⏎ c(4); } => { // Two.⏎ c(4); }`, ⏎ is a line break): the key of
  a token of the form holds the comments before it, and a pair whose first tokens have
  different comments before them is a list element.
- **The lead:** a NEW that the check reads from the new tree takes the docs, the attributes,
  and the comments above the new site in place of those above the old site. That code is one
  more hole of the site, with no comment that the text of the statement writes:
  `in fn a { replace { g(1); } => { … g(2); } }` over `// One.` to `// Two.` above `g(…)` is a
  hole over a change.
- **An empty side:** a `replace` or a `rewrite` with an empty side names one whole removed (or
  added) thing, as a `remove` (or an `add`) does: `rewrite { g(…); } => { }` removes each site
  whole, and its holes abbreviate the thing.
- **A whole thing** (`add fn f`, `remove fn f`, `add file`, `remove file`, `add { … }` and
  `remove { … }` of whole elements, `replace fn f` and `replace item`): the statement names one
  whole new or removed thing; a `…` in it abbreviates the thing. Its guard is the similarity: a
  removed and an added whole thing in the same gap of one list that are more than 50 % similar
  (`similar.rs`: by the measure M3 of "The warnings of the similarity", the counted tokens of one
  longest common run, in order, divided by the counted tokens of the larger of the two) are one
  change in place.
- **A statement inside a `copy` or a `move`:** an inner statement with two sides changes the
  copied or moved code, and the rule of the holes holds for it as for each other statement. The
  old side of a hole of a statement inside a `copy` is the old code in its range that the copy
  does not carry (the old item stays, so no old token goes): `copy fn f to g { replace { a(…);
  b(1); } => { a(…); b(2); } }` over `a(1)` to `a(2)` in the copy is `HOLE:`, and over `a(1)` in
  the two items it is context. A code token, a doc line, and a comment line count the same.

### The answers

- `HOLE: a hole of the statement holds code that changes: SIDE "FILE" lines A-B: `CODE`, …; a
  hole is context, the code under it stays; write the change, and keep a named hole for the code
  that stays (`refine` or `convert` writes the form when the tool has one)`. The check makes no
  trial of a form: its time is the time of the check with the switches off and the similarity
  measure. `refine` and `convert` run the converter: their answer shows the converted form that
  the check accepts, else `no form that the check accepts (WHY)`. Example (`g(a, 2)` to `g(a, 3)`
  with `replace { let b = …; } => { let b = …; }`): the form is `replace { 2 } => { 3 }`.
- The trials of the converter start for at most N seconds (`convert --seconds N`, default 600):
  at the bound, the forms that are proved are written, and each other form gets `no form: not
  tried`. A trial reads only the answers of the statements of its forms: an answer of a
  different statement (a `SIMILAR:` answer that the file has with each form) does not refuse it.
- `SIMILAR: the added KIND NAME ("FILE" line L, N tokens) is P % similar to the removed … (…, in
  the same place): state the change, the move, or the copy with its edits` and the restated
  form (`restate` writes and tries it; the check does not try it). Only the added thing of a
  pair gets the answer (the measure is the same in the two directions). The limit is the
  constant `SIMILAR_PERCENT` (50, the choice of the user). N is the count of the tokens that
  the measure M3 counts.
- `warning: similar: …` for a whole item or file at a different place (see "The warnings of
  the similarity"); `note: similar: …` only for a near copy (above 90 % by M3) of a small item of a
  kind that gets no warning.
- An inner statement in code that a run `…` of NEW reads from the new tree has no effect: its
  answer names the outer statement that reads its NEW from the new tree and gives the form with
  a named run (`replace { if c { $..b } } => { if !c { $..b } }`).
- The result line gets `, N holes over a change` (the count of the holes) and `, N similar
  pairs at one place` (the count of the `SIMILAR:` answers); the verdict is `HOLE` or
  `SIMILAR` (the word of the first answer) when no statement is coarse. The `map:` line has `H
  holes over a change` in place of the count under a mixed hole; with the switch on, an
  accepted file has 0, and the map is full only with 0.
- `Verdict::answers` gives each statement with a `HOLE:` or a `SIMILAR:` answer as one answer,
  with the line of the statement and the text of the answer, as for a `COARSE` statement. The
  product prints these answers in `semilla step` and `semilla expand`.
- A trial of a form of the converter gets the `SIMILAR:` answers of its forms too, so the
  converter writes no removed and added similar pair in one place.
- The check reads the similarity only where an answer can use it: the class (i-same) of each
  thing, and the classes (i-other) and (ii) of a whole item or file; a candidate whose bound is
  below 50 % is not compared. The command `similar` shows the full measure.
- The rule of the mixed holes and its answer `MIXED:` are gone: a mixed hole is one case of a
  hole over a change.

### The causes of `COARSE`

Each cause was decided by the two sentences of the user: "we never map diff that didn't change"
and "context should be fully explicit". The counts are the answers on the first versions of the
writer loops (73 files, 16 with `COARSE`) / on each version (501 files, 94 with `COARSE`).

| cause | example | now | first / all |
|---|---|---|---|
| E1: one statement writes an equal element on its two sides | `replace { a(); b(1); } => { a(); b(2); }` | explicit context: accepted | 16 / 53 |
| E2: an equal element under a `…` of each side | `replace { f(…) } => { g(…) }` | context when the runs are equal, else `HOLE:` | 1 / 12 |
| E3: a whole item by name with an equal part | `replace fn f` | `SIMILAR:` above 50 %, else accepted | 0 / 1 |
| I: one element inside the other | `replace { a() } => { b(a()) }` | explicit context: accepted | 0 / 1 |
| S: an equal child written again where a part is added | `replace { let x = 1; } => { let x: u8 = 1; }` | explicit context: accepted | 1 / 7 |
| M1: one statement removes and writes an equal run at a different place | a reorder inside one `replace` | explicit context (or `HOLE:` under a run): accepted | together with M2 |
| M2: an equal definition that one statement removes and a different one adds | `remove fn f` + `add fn f` elsewhere | stays `COARSE`: a claim of change for code that did not change | 10 / 295 (M1 + M2) |

The units of E, I, and S, and the finer forms of I and S (`slots.rs`, `inside.rs`) are removed;
the trials of the finer forms of M2 stay.

### The commands

`check` (the answers and the `map:` line), `holes` (the holes over a change), `similar` (the
similarity of each whole thing, with the refusal of each rule), `convert OLD NEW FILE OUT` (the
forms of the converter, written by `refine`), `restate OLD NEW FILE OUT [KEYS]` (the restated
forms of the similar pairs), and `refine`. The converter and the similarity measure are as
written in the code docs of `convert.rs`, `sitepairs.rs`, `similar.rs`, and `restate.rs`.

### On real files

- **The dogfood rows** (the switches on): at the start 51 of 90 rows are accepted (34 `HOLE`,
  4 `SIMILAR`, 1 row that does not end). After the conversion, 90 of 90 rows are accepted: 26
  rows by `convert` alone (1 to 3 rounds), 13 rows with a part by hand. The hand forms: a
  similar pair written as one `replace` (also with the comment of the removed code), or as
  `text` statements in a literal; a rename with edits as `rename` with its inner `replace`; the
  removed code (a branch, a condition, a closure, the asserts of a test, with its plain
  comments) written in place of a hole; and for a form that the converter cannot prove (a form
  that holds the code of a `comment` or `text` statement), the old code written in the
  statement. Row 218 (196 holes over a change in 123 statements): one round of `convert` (110
  forms in 600 s), 13 statements and 10 similar pairs by hand and by `restate`; it grows from
  2185 to 3743 lines.
- **The open files** (the switches on): 5 of 7 accepted; refused: 2 statements of one file (a
  `rewrite` whose `$d:tt` holds the changed string literals; a `replace` with a removed `match`
  under a run) and 1 statement of a second file. One run of `convert` converts the 3 statements:
  the 2 files are then accepted.
- **The closed files** (65 files, masked): the switches off: 65 accepted; on: 31 accepted, 32
  `HOLE`, 2 `SIMILAR` (127 refused statements). The check takes 98.3 s on and 97.8 s off (the
  sum of the rows).
- **The time of the check** (the switches on / off): row 218 (the largest) 6.8-7.4 s / 6.0-6.2 s (3
  runs each); the closed files 98.3 s / 97.8 s.
- **The unit tests:** 571 pass in the two states of the switches (630 before). 69 tests of the
  removed causes of `COARSE`, of their finer forms, and of the rule of the mixed holes go; 10 new
  tests (3 of them: the check makes no trial, a trial ignores an answer outside its forms, the
  bound of the time); 15 tests assert the answer of a switch
  when it is on and the accepted file when it is off; the fixtures with a `…` over a change get
  the form of the rule (the run holds equal code, or the change is written).

### Limits

- The `SIMILAR:` answer shows its restated form untried; `restate` and `refine` try it.
- The converter has no form for a statement with inner statements, a `wrap`, or an extract; a
  writer then writes the change by hand.
- A `…` of NEW with no run of OLD is always a hole over a change, also for code that a writer
  sees as layout.

## The warnings of the similarity

The decisions of the user: a whole thing that is added or removed and that is similar to a
thing at a DIFFERENT place gets a WARNING, not a refusal; the writer answers it; an option
refuses each open warning, as `-D warnings` of the Rust compiler.

### The measures

`similar.rs` has three measures of the similarity (`Measure`): the common tokens of one longest
common run, in order, divided by the tokens of the larger of the two things. Each decision (the
`SIMILAR:` answer in the same place, the warnings at a different place, and the note `similar:`)
uses one measure, M3 (`similar::MEASURE`): a keyword, a bracket, or a separator that two things
have in common does not make them similar. M1 and M2 are only printed for a reader (`similar`,
`set --measure yes`).

- M1 (`All`): each token (no layout, no plain comment), as before.
- M2 (`Content`): only the leaves with content, by the kind of the syntax token: a name
  (`IDENT`, a lifetime, `self`, `Self`), a literal (also `true`, `false`), or an operator (a
  punctuation that is no bracket `( [ {`, no `<` or `>` outside a binary expression, and no
  separator `, ; : :: . => -> #`). No keyword and no doc comment.
- M3 (`Unnamed`): M2 without the token of the name of the item itself (its `NAME` node). A
  thing with no counted token has no candidate.

`similar` prints the three measures of each thing (at a different place and in the same place);
`set --measure yes` writes them in the field `measure=` (kind names and numbers only), and the
field `same=GROUP.TOKENS.M1.M3`: each added whole thing with a candidate in the same place, by
M1 and by M3 (`x`: no candidate).

A whole thing has only tokens that its statement removes or makes: an element is a whole thing
only when each of its tokens is such a token (`covered`), and a file of `add file` or `remove
file` is made or removed whole (a `move` into an added file conflicts with it; a removed file
is no site of a different statement). So a `remove fn f` whose body parts a `move` carries is
no whole thing: its parts that the `remove` takes away are the whole things, and the moved
tokens count for no thing.

### The scope

A whole item of the kinds `fn`, `struct`, `enum`, `trait`, `impl`, `union`, `macro_rules!`, `macro`, or a whole file,
that a statement adds or removes and whose best candidate at a different place (a thing that
the file removes or adds, or the node with the same name) is more than 50 % similar by M3,
gets a warning (`warnings.rs`: `SCOPE_KINDS`). The top items of an added or a
removed file are whole things too, as the items of a file that stays; an item of a file with a
warning gets no second warning. A removed thing whose best candidate is an added thing with a
warning for this pair gets no second warning. A run of old code that one statement removes and
a different one writes again (the note "possibly moved" before) is a warning of 100 %, when no
added whole thing of its writer with a warning holds its new place. The `SIMILAR:` refusal in
the same place does not change.

### The answers

- Under the statement: `warning: similar: the added fn g ("F" line L, N tokens) is P % similar
  to the removed fn f (…, at a different place): state the move, the copy with its edits, or
  the rename; or confirm at the statement that it is new: `unlike fn f: "reason"``; a confirmed
  one: `warning: similar (confirmed: "reason"): …`.
- The elements that the measure lists as "possibly moved" under the pair of statements of a
  warning (`Warning::moved`) belong to the warning: the measure does not list them, and under
  an open warning the check prints each of them one time (`possibly moved: old … = new …`).
- The review view (each fold, and `ReviewData`): the head line `warnings: W open, C confirmed`
  when the file has a warning, and after the head of each statement one line for each of its
  warnings (`ReviewStatement::warnings`, `Warning::view_line`): `! warning (open): the added fn
  g is P % similar to the removed fn f at old F:L`, or `! warning (confirmed: "reason"): …`; for
  a run: `the code `…` at F:L is 100 % similar to the code that statement S removes at old
  F:L`.
- The result line: `, W warning(s) open, C confirmed` when the file has a warning. The set line:
  `warnings=open:W,confirmed:C,runs:R`.
- `Verdict::warnings` gives each warning as data (`Warning`: the statement, the two things and
  their places, the share, `run`, the state); `ReviewData::warnings` carries them. `semilla
  step` prints them in its review view, after the quality notes, each under its statement, and
  the head line of the notes counts them; the print of each statement of its stored review
  (`StatementReview::print`) has the lines of the review view.

### The confirmation

`add fn g unlike fn f: "reason"` (also after `remove`, `add { … }`, `add file`, `replace fn`): the
clause `unlike THING: "reason"` ends a statement; `THING` is `KIND NAME`, `file "P"`, or `{ CODE }`
(the first tokens of the compared code). It confirms the warning of its statement whose
compared thing it names. The warning prints the name (`Unlike::run_name`, `Unlike::item_name`,
`Unlike::file_name`), and the check compares the clause with that name: for a run, its first
six tokens, and when they cut a bracket a `…` and the close of each open bracket (`{ assert !
( v [ 0 … ] ) }`); for an `impl`, its header in a block (`impl { S }`); for a file, `file
"P"`. A `{ CODE }` also names a run whose code starts with the part before its first `…`. A
clause whose brackets do not pair, or that does not parse, is an error of the intent file at
its line; the statement is checked with no confirmation, and the parse goes on after it. Two errors: a confirmation that names no warning of its statement
refuses the file (`UNLIKE:`, the verdict `UNLIKE`); an empty reason is an error of the intent
file.

### The option

`check --deny-warnings` and `set … --deny-warnings` (`Mapping::check_denying`): each open
warning is an error, and the verdict is `WARNING`. The dogfood test does not use it.

## The parts of a new file

The decision of the user: fix the gaps where a writer cannot state a change, so that the rule
(the written text is the change; a hole is code that stays) or a warning leaves the writer with
a removal and an addition where the code moved, was copied, or was split.

- `add file "P"` with no body, when other statements also put code into P (a `move … to file
  "P"` with its inner edits, a `file "P" { … }` entry, a target `… in file "P"`): the other
  statements run first; then `add file` adds each top-level element of the new file that no
  other statement puts there (`addfile.rs`), as an `add` of that element with no anchor would.
  An element is taken when it holds the new place of a moved node, the node of an `add` or a
  `copy`, or the order of an insertion. A moved item with a missing or false inner edit makes
  the file differ: `add file` never writes over it. With no other statement in P, `add file`
  takes the whole file, as before. A part that has no place makes the `add file` false.
- `remove file "P"` with moves out of P: the moves name their code in `file "P" { move … }`
  (the top scope has no file that the new tree does not have), and `remove file` removes the
  rest. This works with no new code; a test holds it.
- Limit: an element is a top-level element of P. A move into an item of P that `add file`
  writes (a `mod tests { … }`) is not built: write the item with `add` and the move with `to
  fn …`.
- `copy { OLD } { inner }` and `copy { OLD } to after { ANCHOR } { inner }` (also `to before`):
  a copy of old code with no name (a match arm, a field with its attributes, an argument, a run
  of statements). OLD fits one site of whole list elements; the old code stays; the copy goes
  after OLD, or to the anchor, in the same file; only the inner statements change it (as in
  `copy fn`). Its new node is the run of new elements next to the new twin of the anchor, with
  as many elements as OLD: the inner statements read it as their new side, and its place orders
  it among the other insertions. A copy into a comma list writes the `,` of the list. Limits:
  no copy to a different file; a copy with no edits of an element whose new twin is not one
  (the original and the copy are equal) has no new node, so an inner statement that reads the
  new side fails; the warning of the similarity does not suggest the form yet (`warnings.rs` is
  outside this part).
- A function that is split in two, and a helper that goes into new code (`tests_part48b.rs`):
  - `compare` becomes `check` and `verdict`: `rename fn compare => check` and `in fn compare {
    move { REST } => { self.verdict(a) } to fn verdict in impl { C } { inner } }`. The new
    function goes next to the renamed function: a neighbor of an added node now takes as its
    old partner the one old item that a `rename` with a kind gives its name
    (`Eval::renamed_partner`); before, the place was not found.
  - `run` becomes `run` and `trees`: `replace` of the first statement, and an extract of the
    rest whose call is the new code: `move { let Some(r) = … 0 } => { self.trees().map_or(…) }
    to fn trees in impl { C } { inner }`. This works with the forms of before.
  - `places` goes into a match arm (or a closure) of a new function: `remove fn places` and
    `add { fn reason(…) … $body … } { move { { BODY } } to $body { inner } }`: the body block
    moves into the hole of the new code. This works with the forms of before.
  - An expression that goes into a new closure and leaves a call: `add { let holds = …
    .any($m) … } { move { |part| … } to $m }`, as before.
  - Not built: an `inline fn f into $hole` (the body statements of f, not its block, into a
    hole of an `add`); a move of the body block says it when the new code has the block.
- Small gaps of the forms:
  - `remove variant A` and `remove field f` (with scopes): `remove`, `rename`, and `doc` take the
    kinds of one list for a member of an item (`MEMBER_KINDS`). The one old member goes with its
    docs, attributes, and `,`; a new scope that still has the member makes it false.
  - `add fn c in impl { B }` (also as the last statement of a block): `add KIND NAME` takes scopes
    after its name, as `remove` does; the scope names the old code, as an `in` entry does.
  - Not built in this part: a choice of one of two `impl B` for `move fn f … to impl { B }`, and
    `after { … }` for a move into an item; `move { E } => { a } to $a`; a `rename fn` in a
    `file` entry that reaches a call in a different file.

## The better forms of the notes

The decision of the user: each note of a weaker form prints the better form, proved by the
check, and `refine` applies it.

- **Code that stays, written again** (`keptforms.rs`): the local diff of a site of a `replace`
  or a `rewrite` pairs the equal old and new tokens. A statement with at least 5 kept pairs in
  the middle (outside a hole) gets a trial form: in each run of old tokens that it removes, the
  largest whole node of at least 5 tokens that is no whole run and whose tokens occur one time
  in its made tokens as a whole new node becomes the named hole `$keepN` on the two sides. The
  hole goes at the one place of the tokens of the node in OLD and in NEW of the text of the
  statement; a node with no such place gets no hole.
- **A named hole stands for whole nodes** (in the candidates of `keptforms.rs`, not in the
  print): a kept hole is one whole node of the tree. Two holes with no written token between
  them are one hole when their two parts together are one whole node of the old tree and of
  the made tokens; else the statement gets no form. A new hole with no written token between
  it and a hole that the statement already has (`$x`, `$..x`, `…`) gives no form too. So no form cuts the closure
  `|(_, other)| other.h.get(k)` into `$keep2 $keep3` when the old closure body also holds
  `== s.h.get(k)`. `refine` proves the forms of the file
  together (`Checker::proved_forms`): the file with the form is accepted, and the form states
  each token that the statement changes. `refine` writes a proved form: `replace { let parts =
  $keep1; } => { … None => ($keep1, None), … }` for a `replace` that wrote `Eval::join(…)` on
  its two sides.
- **The check makes no trial of a better form of a note.** The check is a fixed function of
  the two trees and the intent file. It retains the bounded proof of finer forms for
  `COARSE` answers (`coarse.rs`); the hole converter and the better forms of notes and
  similarity warnings are tried by `refine`. A note of the check names the weaker form, its
  measure, and how the writer states it. A note never says that `refine` writes a form: only a trial knows that. A note
  says "run `refine` to try the form" only when its statement has a candidate that `refine`
  tries (the same test that makes the candidates of `refine`, with no apply of the file); a
  statement with a candidate and no note `pasted code` gets one with the count of the kept
  tokens. A note with no candidate does not name `refine`. `refine` makes the
  trials. Its bound is a count of the applies of the intent file in the whole run (see "The
  bound of a refine run"), never a time: two runs of `refine` on one file write the same
  file. The measured time of `check` excludes the trials of the better forms: the sum of the
  dogfood rows and the twenty open files is 218.0 s, and 220.9 s for the build before the trial forms. The trials
  of `refine` take time: 3,600 s are not enough for the largest dogfood row.
- A statement with a confirmation `unlike` gets no form: the form can take away the warning
  that the confirmation names, and the check then refuses the file (`UNLIKE:`).
- `refine` writes the proved form of each note when the check has no other form (a converted
  form of a `HOLE:` answer goes first). The lines of the form keep the layout of the statement.
- **Hidden name:** a name counts as named when the code of the file writes it, a comment or a
  step text has it in backticks, or the `//` lines directly above the statement have it, as
  the note says ("name them in the statement or in a comment above it").
- **No rename** (rule 8): `rename a => b` that writes no name of a definition (a `NAME` node),
  where the old tree has an item `b` (of the kind of the statement) and the new tree still has
  an item `a`, gets the note `no rename`: a use of `a`
  becomes a use of a different item; the note gives `replace { a } => { b }`.
- **One shape:** the note shows the form by its kind. A group of `replace` and `rewrite`
  statements gets the `rewrite` that can say them; a group of other statements (`add`,
  `remove`, …) gets its shape only (`add { $h1: Vec<crate::$h2::$h3> }`), with no claim of one
  statement and no line on `refine`: `refine` has no form for it. The `rewrite` of the note
  `one shape` of a group of `replace` and `rewrite` statements is a trial: the `rewrite` at the place of the first statement, and the other
  statements of the group removed. Two holes with the same text in each statement of the group
  get one name (`rewrite { $h1.get(0) } => { $h1.first() }`). When the check accepts the trial,
  the note prints the `rewrite`, and `refine` writes it. A group in different scopes (`in fn a`,
  `in fn b`) gets no proved form: the `rewrite` stays in the scope of the first statement.
- Not built: the form of a smaller pair of nodes for kept code; the note `one shape` as a
  warning with a confirmation, and a group of two statements; the `text` form of a whole
  comment or string written again.

## The forms of a move

The top proposal of the reviewers for the tool: a removal and an addition where the code
moved get the form that states the move (`moveforms.rs`). `refine` writes, for each open
`warning: similar:`, the first form of the list below that the check proves: the check accepts
the file with the form, the warning of the pair is closed, and no new warning is open. The
better forms of the notes come before the forms of a move (see "The bound of a refine run");
a form whose edits overlap a proved form, or whose warning a proved form closes, gets no trial. `refine` prints one line
for each written form (`refine: the form of a move (KIND) closes the warning at P (old Q)`,
`refine: the better form of a note (pasted code, intent line N)`).

- **A node** (`remove { X }` and `add { Y } before { A }` with no inner block): one `move { X }
  to before { A }` in place of the two. It goes after the outer statement of the writer (the
  anchor can be in the code that an extract moves), else at the place of the writer, else at
  the place of the remover.
- **A new `let`** (`replace { E } => { a }` and `add { let a = …; }`): `move { E } => { a } to
  let a` at the place of the `replace`; the `add` goes.
- **Into new code** (an `add` that writes the run): the run in the `add` becomes the hole
  `$moved`, and the inner statement `move { RUN } to $moved` fills it. When a `…` of the `add`
  holds the run, the `add` gets the new code of its one run of made tokens, with `{ … }` for
  each block that holds no token of the run: `add { let ((start, end), _) = if gone { … } else
  { ((start, $moved), None) }; } { move { src.tokens.toks[site.hi - 1].end } to $moved }`.
- **A whole thing**: the restated form of the pair (see "The similarity by place").
- No form: the extract of a run with edits inside it (the inner edits are not found), a move
  between two `in` scopes (the anchor of a `move` takes no scope), and code that goes into the
  new side of a `replace`, a `rewrite`, or a `move … => { … }` (only an `add` has a hole that an
  inner `move` fills).

## The bound of a refine run

The decision of the user: `refine` always ends, in a time that the writer can plan
(`refineround.rs`, `refinerun.rs`).

- **One bound over the run:** `refine --trials N` is the count of the applies of the intent
  file in the whole run: the checks of the rounds, the trials of the converter, and the trials
  of the better forms. No round and no trial starts after the bound; a check that starts runs
  to its end, so a run can use the applies of one more check. The trials of the better forms
  of the notes keep one apply for the check of their forms with the warnings. A trial reads
  only the files that the check reads. The default is 40: on the largest dogfood row (about
  1,300 statements) one apply takes about 6 s, the load and the first check about 10 s, so a
  run ends in less than 300 s.
- **The order of value** of each round:
  1. The finer forms already proved by the check: this stage writes them without another trial.
  2. The better forms of the notes, the form that removes the most written tokens first (the
     tokens of the statement less the tokens of the form). The forms with a named hole for
     code that stays go first, as one group: one trial can prove them all. The forms of a
     group of statements of one shape come next. Of two forms that edit one statement, only the
     first one is taken. When the check refuses the file with all of them, they are kept one at
     a time in the same order.
  3. The forms of a move, in the order of the warnings: each closes a warning and takes one
     check. On a large file most of them are refused, so they go after the notes.
- **The result at the bound:** the run writes the file with each form that it proved up to
  there. Its last line gives the applies, the written forms by kind, and the count of the
  candidates that the bound leaves with no trial: `refine: 60 of 60 trials, 31 forms written
  (0 finer, 0 move, 31 note), 12 candidates not tried; run it again to continue`.
- **A second run continues:** a proved form is in the file, so the next run tries the
  candidates that are left. When no candidate is left, a run changes nothing. A candidate that
  the check refuses stays a candidate: each run tries it again. A run whose bound such
  refusals use up writes no new form.
- **Fewer applies for one proof:** a trial text with a parse error gets no check; the check
  does not accept it.
- The command `convert --seconds N` keeps its bound of time for the converter, and the count
  of the run bounds it too.

## Conditions on holes and shared bindings

`replace` and `rewrite` accept `where $name == { VALUE }`, `!= { VALUE }`,
`in { VALUE, VALUE }`, and `not in { VALUE, VALUE }`, joined by `and`. The clause is after
NEW and before `except` and inner statements. A value is a literal token sequence; nested
commas are part of a value. Conditions refer to named holes of OLD and compare token text.
The matcher tests the condition before it accepts a binding, so a failed candidate does
not hide a later valid candidate. A constrained run does not use a tail failure cached
for a different start. The smallest-site and overlap rules still apply.

`bind { PATTERN } [where …] { ENTRIES }` finds exactly one old-tree site in the current
scope. Its named holes constrain the same names in the enclosed searches. Each local hole
keeps its own token origins. The block keeps the outer search scope; it has no edits and
covers no changed token. The result still has to equal the new tree. A binding is lexical,
including in deferred file entries, and a nested block cannot shadow a shared name.
Missing or ambiguous captures fail the block and the file. The review prints the capture
and its conditions above the enclosed statements.

The file prefilter reads the capture pattern and the patterns inside its body. In
particular, an unchanged file can supply the capture or hold a site that a rewrite must
change. Leaving such a file out would make an incomplete intent appear complete.

See the [writer guide](GUIDE.md#conditions-and-shared-bindings) for examples and limits.
The [real-intent evaluation](tests/dogfood/CONDITIONS.md) separates gains from the new forms
from simplifications that the existing `rewrite` already expresses.

## The places of the view lines

The view writes each changed line one time and counts it there (the property `lines`). The
review data then places the lines of each statement by the origins of the tokens: the statement
that removes each old token and comment unit, and the statement that makes each new one.

### The rules

- **Moved code** (`viewacross.rs`): a line of a side of a changed pair whose tokens each move
  across the pair with one `move` or `copy` statement is moved code. The diff of the pair leaves
  it out and prints one note for each carrier and direction: `… 4 lines, moved to FILE:LINES
  under [S] …`. A moved or a copied unit with no change on the way that a different statement
  shows (a new function that holds it, or a fold) prints again under the statement that moves
  it: `moved OLD -> NEW` and its lines by the rules of a moved unit. The head counts it one time.
- **Context** (`viewalso.rs`): a line of Rust code with a sign under a statement that removes or
  makes no token or comment unit of it is context there: a new line prints with no sign, and an
  old line goes. An empty line and a line of a file that is not Rust keep their sign.
- **One time under a statement**: under one statement, each line prints one time; a line with
  a sign wins over a context line of the same line.
- **Each statement shows its lines**: each statement that removes or makes a token or a comment
  unit that starts on a line shows the line with its sign and the marks of the statements of the
  line. A context line of the statement gets the sign; else the line prints in a block at the end
  of the lines of the statement. The view does not count such a line again, so `lines` and the
  counts of the head do not change.

- **The changed tokens of a statement** (`holes.rs`, `Context`): the local diff of each site
  of a statement pairs the tokens that it writes on its two sides with equal text at their
  place: they are the CONTEXT of the statement. The changed tokens of a statement are the tokens
  that it removes or makes minus its context. `Context` is the one source: the origins of the
  view lines, the properties below, and the counts of the `map:` line read it. A token over more
  than one line that a statement changes to one token (a string) keeps the statement only on its
  lines between the lines that are equal at its start and at its end. A line whose tokens of a
  statement are all context is a context line of the statement.
- **The alignment of a site by the trees** (`treealign.rs`): the local diff of a site takes its
  pairs from the trees of its two sides, from the smallest node that holds the tokens of the site
  on each side. Two lists of elements (the children of two nodes) pair their elements with equal
  tokens in order. Between two such pairs, one old and one new node: when the text of one equals
  a child of the other (a node that wraps it), that child is its pair; else two nodes of the same
  kind align their children by the same rule. Each other run with elements on its two sides
  aligns by one longest common run of its token texts. So a whole added or removed list element
  is one run of changed tokens with its separator: `(sides, Free::default())` to `(sides,
  Free::default(), Vec::new())` changes `, Vec::new()`. The alignment applies when the tokens of
  each side are in one file and in the order of the file, and when it pairs as many tokens as
  one longest common run of the token texts (a chain of calls nests to the left, so a tree can
  pair less); else the site takes that longest common run. The view, the properties, and the
  counts of the `map:` line read this one alignment through `Context`.
- **The order of a block** (`vieworder.rs`): a block prints in the order of the file. An old
  line prints at its place, before the new lines that replace it; in a run of lines with a
  sign, the k-th new line that becomes context takes the place of the k-th old line that goes.
  A line that a statement shows in addition to the lines of its diffs goes into the block of
  its file at its place; the lines with no such block go into one block for each file.
- **A place line for each place**: a block with no place line gets one when its first line of
  code is in a different file than the last line of code before it under its statement, or
  before that line in the order of the file, or when no line of code is before it. The place
  line has the kind of the place before it: `- FILE:LINES`, `+ FILE:LINES`, or for a changed
  place `FILE:OLD -> NEW` (`old FILE:LINES` or `FILE:LINES` with lines of one side only).
- **The side of a number**: when an old line and a kept line of one block have the same number,
  each of them says its side before the number: `-old 25` and ` new 25`.
- **The counts of a head**: the counts `new`, `removed`, and `changed -A +B` of a statement are
  its lines with a sign (as code, or in a fold or a note of equal lines), by the kind of the
  place of their block. The head of the view counts each changed line one time.

### The properties (`viewprops.rs`, `ViewPlaces`)

- **P1** (`foreign`): a line with a `-` or a `+` under statement S (as code, or counted by a fold
  or a note of equal lines) holds a token or a comment unit that S removes or makes. A token over
  more than one line is on each of its lines. A line with no token and no origin is layout.
- **P2** (`unshown`): each statement that removes or makes a token or a comment unit shows the
  line where it starts with a sign.
- **P3** (`twice`): under one statement, no line of a side prints two times as code.
- **P5** (`order`): in each block, the lines of each side of one file print in the order of
  their numbers (a kept line is a line of the new side).
- **P6** (`counts`): the counts of the head of a statement are its lines with a sign.

The command `lines` prints `view places: complete` or the count of each kind and the first one
(with P4 below).
The `set` runner and the dogfood test give the field `view-places=yes|no`. A row passes only when
it is `yes` (a required property, as `named`, `origins`, and `map-full`).

### The marks, the parts of a token, and no repeated code

- **The parts of a token** (`tokparts.rs`): a `text`, `comment`, or `doc` statement can change a
  part of a string literal or of a comment, and more than one statement can change parts of one
  such token. A layer next to the origins names the statement of each changed part: on the old
  side, each edit that holds a part of a token and not all of it (when the smallest edit that
  holds the token does not hold all of it); on the new side, each part of the result that a
  statement writes inside a token that also holds old text. The view and the properties read
  the parts in place of the origin of the whole token, so each such statement shows the line of
  its own part, and only that line of a token over many lines.
- **The marks of the changed tokens** (`viewalso.rs`): a line with a sign under statement S holds
  the byte ranges of the tokens and parts that S removes (an old line) or makes (a new line)
  (`ReviewLine::Code::changed`). The text form puts each run of them between ONE pair of marks,
  `«` before and `»` after: the sign of the line says the side (`-    8  v[«0»]`, `+    8
  v[«1»]`). Two runs with only white space between them are one run. Each `«` and `»` of the
  code prints two times (`««`, `»»`), so a single `«` or `»` is always a mark. Each print of the
  review (the text forms, the stored form, and the frontends) writes a marked line with one
  method, `ReviewLine::marked`. A line that S removes or makes as a whole (each byte that is not white
  space is in a range of S or in a token that does not count in the compare, a trailing `,`) has
  no marks. A line that two statements change shows under each with the marks of that statement.
- **The list of the statements of a line**: each line with a sign has the list of the statements
  that change a token of it (`[1][2]`), in the order of the view; each block that holds a line
  with two or more statements prints the list of each line.
- **The count of a line** (`viewalso.rs`): a line that the view counts under a statement that
  does not change it counts under the first statement, in the order of the file, that shows it
  with a sign and writes it.
- **No `see` line for a statement with lines**: a statement that shows a line with a sign has no
  `see` line; its count in the contents is `shows -A +B` when a different statement counts its
  lines. A `see` line stays for a statement with no line of its own (a `move` with no edit, a
  `rename` of a file).
- **The fold of a head** (`viewhead.rs`): when more than 2 lines of the head of a statement (each
  of 12 characters or more, not a comment) are in a line of code below it, the head is the
  statement on one line after its comments, with each block of code (a block after the kind word
  or after `=>`) as `{ … }`, and one line `… N more lines of the statement, as the code below
  shows`. The folded head keeps each part that is no code of the lines below: the kind, the
  scope, the anchor, `except`, and `unlike` (`add { … } after { start(); }`).
- **The contents line and the scope lines**: the contents line of a statement keeps the spaces
  inside a string literal (only a run of white space outside a string is one space); a scope
  prints with one space inside each brace (`in impl { Counts }`). The data counts the lines that the fold
  leaves out (`ReviewStatement::head_folded`).
- **A text statement in a long doc, comment, or string** (`viewhead.rs`): a `text`, `comment`, or
  `doc` statement shows the lines that it changes and at most 2 kept lines before and after them;
  a run of other kept lines is one `…`.
- **P4** (`heads`, `ViewPlaces`): the head of a statement does not print again below it: at most 2
  lines of the head are in a line of code below it.

### Not built

- A comment that becomes the doc of an extracted function still shows as removed and added: its
  text changes, so a statement writes it.
