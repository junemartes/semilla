# Guide for a writer of a transformation file
You explain a change from an old tree to a new tree: for each node that changed, you say what happened to it. An added or a removed node is only named. You need only the git diff.

```
spike-transform inventory OLD_DIR NEW_DIR [FILE]   # what is not mapped yet
spike-transform check     OLD_DIR NEW_DIR FILE     # exit 0 only when the mapping is complete and true
spike-transform result|pairs|notes OLD_DIR NEW_DIR FILE  # the result text; the pairs and the measure; the quality notes (also after `check`): what a reviewer does not see
spike-transform review    OLD_DIR NEW_DIR FILE     # each statement with its `//` comments and each line it changes (--full: no fold); a new Rust file: its outline, then each line
```

## Write only what changes

A statement must not pair an element that did not change. `check` says `COARSE` when the old and the new side of one statement have an element with
equal tokens (a statement, a field, an arm, a parameter, an attribute), also inside a `replace fn x` or a `…` on the NEW side, and also when a
file differs. It names the equal elements, and it shows a finer form only when its check accepts that form (`refine` writes it; a closure or a parameter that stays gets a hole `$keepN`); else it names the kind of statement to write:

```
    COARSE: it pairs 3 old element(s) (…) with 4 new element(s) (…), and 1 of them have equal tokens …:
        keep: old line 14 = new line 14: `let b = a * 2;`
      a finer form (the check accepts it in place of this statement):
        in fn depot { replace { let a = g.level + 1; } => { let a = g.level + 7; } }
```

- A hole stands for code that stays, or for whole new or removed code; never for a list element that stays next to one that changes. The unit is the list element (a statement, an item, an arm, a field, a variant): a hole is MIXED when it holds an element that stays (equal tokens, in order) and an element that changes, goes, or comes, also inside a changed element (`replace { if c { … } } => { if d { … } }` over a block that keeps `a();` and changes `b(1);`). Write the change outside the hole: `in fn f { replace { b(1); } => { b(2); } }`, or an inner statement in a named hole. A changed statement is a whole: `replace { let b = …; } => { let b = …; }` over `g(a, 2)` and `g(a, 3)` is not mixed; nor are `remove { let x = …; }` and `add { let y = …; }`. One old and one new changed element of the same kind are a pair: the rule looks into them. A group of more changed elements (or of two kinds) is a whole: the rule does not look into it, as the `COARSE` rule does not. `refine` writes the exact form when the check accepts it. A named hole `$x` carries kept code. `check` prints the `map:` line of a file whose result equals the new tree (also a `COARSE` or a `MIXED` file); a file that differs gets no `map:` line.
- Keep equal code with a hole, also at a new depth: `rewrite { { let g = $e; $..b } } => { let g = $e; $..b }`.
  One statement that becomes two (`a()` to `a()?; b()`) is coarse too, also when a hole keeps `a()`: `wrap { a() } => { …?; }` and `add { b() } after { a() }`.
  A statement that adds or removes a part of a node and writes an equal pattern, type, operand, or condition of it again is coarse: say only the part, in its scope (`in let known { remove { : T } }`, `add { : T }`, `in arm { None } { wrap … }`, `in let { (a, b) } { add { _ } after { b } }`), or keep the equal part with a hole.
  These two rules make a statement coarse only when the check accepts a finer form that writes fewer old tokens again; else the answer is `note: possibly coarse: …` and the file can be `EQUAL`; `spike-transform refine OLD NEW FILE [OUT]` writes each accepted form in place of its statement (each other byte stays; also with false statements).
- A swap, an item that leaves its file or goes into a new item, and an equal definition (an item
  with a name, an impl, a `mod m { … }`) that one statement removes and a different one adds are a
  `move`; a run that goes into a new block is a
  `wrap` (also one statement: a `replace` that writes it again is coarse); the body of a removed fn at its call is an `inline`. An equal `///` line is layout.
  Equal statements, `mod NAME;`, and macro calls under two statements are a note ("possibly moved"): say `move` where the code moved. A file that differs gets no coarse check; `pairs` and `review` show each other file.

## The statements

```
step "Why the change is made." {                 // a step holds statements for any files
    add fn nth_back    add fn x after { fn a … }  // a new item by kind and name: one such item in the scope
    add impl { Display for Gauge }               // an impl by its header
    add { c: … }                                 // a new field, variant, arm, statement, parameter, attribute
    add { macro_rules! a … b!(z); }              // a run of new nodes: the first tokens of A to the end of B
    add { let p = take(&$a); } { move { base.join(&n) } to $a }   // old code into new code: the move fills the hole `$a` of NEW
    add { pub fn a … pub fn d }                  // a run of items: the last one by its first tokens (also `remove`)
    add { : Index<usize> } after { pub trait S }   add comment "// Why." before { fn f … }   // a bound: write its `:` or `+`; a new comment above a node
    remove fn old_name   remove { b: u8 }   remove { let s = …; } keep comment   // a removed node with its docs, attributes, `,`; `keep comment`: the plain comment above it stays
    replace fn parse                             // the item is new code: read it in the new tree
    replace { OLD } => { NEW }                   // OLD fits exactly one site
    rewrite { $a.unwrap() } => { $a? }           // each site where OLD fits
    rewrite { g(1) } => { g(2) } except in fn c, in let t  // each site, but not in these scopes (an item or a local scope)
    rewrite { h(); } => { }                      // an empty NEW removes each site (an element with its `,`)
    rewrite { fn $f:ident($..p) } => { fn ${f}_impl($..p) }   // a new name made from a hole
    move { OLD } to after { ANCHOR } { inner statements }
    move { pub struct Gauge<T> … } to file "src/b.rs" { inner }   // at the place of its code in the new tree
    move fn g to impl { B } in file "src/b.rs"   wrap { a(); } => { if c { … } }   // a target with scopes; into new code (`move { S } to fn f`: into the block that a wrap or an `add` writes)
    copy fn new to new_with_hasher { inner statements }       // the old item stays; `to x in impl { B } { inner }`: the inner statements change the copy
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
file "Cargo.toml" changed   file "a/G.md" => "b/G.md" changed   folder "a" => "b"   // not Rust; each file under a/
file "run.sh" mode   // the mode changes: the executable bit, a file that becomes a link, a new link target
```

- A target, and an item of `remove`, `replace`, `doc`, `inline`, `copy`, `move fn`, takes scopes
  after its name: `fn s in impl { D for K } in file "src/b.rs"` (a target scope names the new tree).
- A scope and a `doc` name an old item by its old name and old head (`in old fn new` says it when a statement
  adds a new `fn new`); its new side is the item of its `rename fn new => x` (an impl: `impl B` after `rename struct A => B`).
  `in file "P"` keeps the item at the top level of P when P has twins of the name.
- With no `file`, a statement applies in each Rust file of the new tree. `replace`, `remove`,
  `move`, `copy` fit one site; `rewrite`, `add`, `rename`, `text`, `comment` fit each site.
- Nest `file` outside `in`. Each changed file needs a statement (not Rust: `changed`; a mode: `mode`).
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
- `add fn level` is false when the old tree has `fn level` and no statement renames or moves it.
- A site inside an item that a statement adds whole is no site of an `add`. In a new file that
  moves fill, an `add` takes its place from the new tree; `in` and an anchor name a moved node by its new place.
- A trait fn that the old tree declares with `;` takes a body: `add { { … } }` in its scope, or
  `move { BODY } to fn a in trait I` (the same head, or the one decl of the name; it can move).
- A move whose code the new tree has in code that a different statement writes (an `add` from
  the new tree, a `wrap` NEW) fills it there. An `add` into an empty body takes its one gap.

## Patterns

- Code inside `{ }` is Rust tokens; spaces and line breaks do not count.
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
  new `impl T` that holds only the new item is made by the extract, also beside other `impl T`.
- A move whose code stays is false. `add file "P"` and a `move` into P conflict. Order never counts. A new file that a statement names (`in file "P"`, a target `… in file "P"`, `doc file "P"`) starts empty. A file in a moved folder keeps its own statements: name it by its old path or its new path. A new statement in the function that an extract makes: `add { S }` inside the extract (in an impl that `add impl` makes: `add { S } after { OLD }`).

## How to read `check`
- `statement 6 … add: FALSE: the node of new line 40 is at a wrong place: …`; "no effect at": a site is gone. "fits N sites": add tokens or narrow the scope. "DIFFERS": the result is not the new tree.
  "the run is split at new line N": a new node lies inside the moved run there; move each part.
