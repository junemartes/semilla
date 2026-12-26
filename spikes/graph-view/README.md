# Spike: review a change as a graph

The question: can a reviewer read a large change on a phone, with less text and with the
control flow in sight? The spike is a web page with a map of the project and a card for each
item. A card shows the code as boxes that follow the control flow. The product does not use
this spike: `semilla-ui` has its own graph pages.

## Build and run

```sh
cargo build -p semilla
work=$(mktemp -d)
spikes/graph-view/run.sh OLD_COMMIT NEW_COMMIT step.intent "$work" "PR 360"
python3 -m http.server --bind 127.0.0.1 --directory "$work/site"
```

- The script needs `rust-analyzer`, `python3`, and a new or empty folder.
- `step.intent` is the accepted intent file of the change, for example a file of the
  [dogfood set](../../crates/semilla-transform/tests/dogfood/README.md).
- rust-analyzer runs the build scripts of the two trees. Use the script only on code that you
  trust.
- The build of the pull request 360 of this repository takes 4.5 minutes (12 cores).

| File | Work |
|---|---|
| `build/review_data.py` | takes the checked diff out of the report of `semilla intent review --html` |
| `build/typedefs.py`, `build/externals.py`, `build/exprs.py` | ask rust-analyzer for the types, the library items, and the type of each short call |
| `build/flow.py` | makes the boxes of a function from the tree of `semilla intent syntax` |
| `build/sametype.py` | decides which calls keep the same data, from their types |
| `build/graph_build.py` | writes the data of the page |
| `page/` | the page, the syntax colors, and the markdown of the comments |

## The rules of the page

- **Map**: changed items that work together are near each other. A button shows the items
  with no change.
- **Flow view**: a decision, a match, a loop, and a method chain are each one box that holds
  its code. A closure is a part of the box of its call. Arrows show `return`, `break`, and the
  next round of a loop.
- **Code view** and **File view**: the exact text of the item and of its file.
- **Words**: the operators are `and`, `or`, `not`, `is`. A path shows its last part, and a tap
  shows the full path.
- **Types**: a type shows its fields, variants, and implementations as lists. The flow view
  hides explicit types. A tap on a name shows its type, its definition, and its uses.
- **Quiet calls**: a call that only borrows, copies, or converts a value does not show. The
  types from rust-analyzer decide this. A call that changes the order or the result stays.
- **Comments** are behind a `?` and show their markdown.
- **Moves**: a link at the code opens the other place and the change there.
- **Changes**: the background color shows the diff. A hidden part with a change always shows.

A rule uses a name list only when the compiler gives no fact. `sametype.py` has the list of the
words for ownership (`clone`, `into`, `borrow`, …), and `graph_build.py` has the list of the
attributes with no effect on the behavior.

## Tests

```sh
cd spikes/graph-view/tests
npm install && npx playwright install chromium
node check.js http://127.0.0.1:8000/
```

| Test | What it checks | Result on the pull request 360 |
|---|---|---|
| `allwords.js URL` | the flow view has each word of the code one time, in the same order | 16,471 items: no word is missing or out of order in the project |
| `changes.js URL` | a change never disappears in the flow view | 58 changed items: no hidden change |
| `check.js URL` | the map, the cards, the arrows, and the review of each changed line; it needs the graph of the pull request 360 | 1,864 of 1,864 changed lines show; three small layout notes |
| `hints.js URL` | each comment has a hint with its text | some comments of library types have no hint (see the limits) |
| `libs.js URL` | a library name opens its signature and its definition | 219 of 220 names; the operator `..` has no name |
| `paths.js URL` | a tap on a short path shows the full path | 172 taps, no problem |
| `mdref.js GRAPH_DIR` | the markdown agrees with `markdown-it` | 20,671 of 20,676 comments are the same; five links are different |
| `lextest.js TREE SEMILLA < FILES` | the syntax colors agree with the syntax tree, for a list of Rust files | 29 files: 16 of 9,235 keywords are different, in `cfg` attributes |
| `size.js URL` | the rows and the characters of the flow view (a measure) | 9,649 functions, 172,879 rows |

## Known limits

- A file that uses the crates of the compiler (`rustc_*`) has no types, so its quiet calls show.
- The text view of a library type does not show a comment between its attributes. The Code view
  shows it.
- The index has the library items that the project uses, one level deep.
- The input is the diff that Semilla checks, but the boxes are only for Rust.
