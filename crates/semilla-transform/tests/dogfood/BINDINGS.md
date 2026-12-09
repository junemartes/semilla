# Shared bindings across the registered intents

Row 237 provides a reason to use `bind` when writing an intent. One move extracts a
block beginning at a diagnostic call. A second move puts the inventory calculation
before that same call. The original intent identifies the call twice by spelling out
its full message. The revised intent identifies it once by its position immediately
before the `"not mapped:"` message and uses the name `$notice` in both moves.
Read the complete [intent](237.intent).

| Form tried on row 237 | Outcome |
|---|---|
| Original literal call in both moves | EQUAL, 5,310 bytes |
| Shared `$notice` in the extraction and the insertion anchor | EQUAL, 5,168 bytes |
| Same body with independent local holes | The insertion anchor fits 35 sites |
| Local holes inside `put_line(&mut text, &format!($message),);` | The insertion anchor still fits three sites |
| Spell out the call only in the insertion anchor | The replay puts a later statement in the wrong place |
| Repeat the two-statement pattern including the neighboring diagnostic | The replay puts a later statement in the wrong place |

Both accepted forms have 20 statements, identical mapping counts, all six review
properties, and one existing similarity warning. The rendered review shows the extracted
block under the first move and points the second move back to it. The shorter intent still
depends on the neighboring diagnostic in the old revision. Authoring time was not measured.

## Corpus and method

The starting point is commit `8a92185f`, including the four conversions in the
[earlier evaluation](CONDITIONS.md). Its 92 tracked intent files match the 92 registrations
in `list.tsv`. In 32, every operation changes, adds, or removes a file by path. Shared
code captures have no operand in those files.

For the other 60, the first pass indexed braced operations and anchors, repeated names,
string literals, preserved paths, and repeated anchor text. Repetition only nominated
candidates. Common names can refer to unrelated values, a newly added name may have no
old site, and a hole over deleted code can fail the origin check.

Each of the 60 code-bearing intents received a pair of full historical replays. In 30
files the trial generalizes a value preserved by two nearby replace or rewrite statements
in the same scope. In 27 more it examines other pairs, including move, wrap, remove and
anchor patterns. The search favors repeated longer spellings and short capture patterns.
For these trials, one old side supplies the capture pattern. The other three rows
(237, 290, 302) use a hand-written capture. Within each pair, the control removes the
binding and retains the local holes. Additional trials test long repeated anchors,
relationships across scopes, and shorter ways to write a passing result.

The [row ledger](binding-audit.tsv) gives one pair per code-bearing file. Line numbers
refer to the starting intent. Byte deltas include the binding header and indentation.
EQUAL means the complete registered change replayed and all six review properties
passed. Warnings are separate. NOT-EQUAL and HOLE describe the proposed wording of the
trial. Every original historical intent already had a passing spelling without shared
bindings. The search covers the corpus, with a finite set of candidate wordings per file.

Across the 60 primary pairs, 35 passed both ways with all six properties. Row 237
passed only with the binding. Three passed only with local holes. In 20 neither form
replayed. Row 296 replayed both ways with the same failing line property as its
registered intent, marked `EQUAL(lines=no)` in the ledger.

In rows 311, 313, and 336, the local form passes and adding a capture makes it fail.
The proposed capture matches two, four, and two sites respectively. An ordinary rewrite
can intentionally match each site. A binding needs one old site to supply its value.

## What the controls changed

| Row | What the replay established |
|---|---|
| 200 | Capturing the checker receiver for a wrap and two anchors saves 179 bytes. Ordinary local holes pass and save 243. A different trial tries to capture a test string whose contents change. That one fails the hole check. |
| 222 | Capturing the long test intent once saves 121 bytes. Local holes pass and save 204 because the surrounding call already selects the right site. |
| 232 | Sharing the expression for the after-commit flag narrows the matches, but the rewrite removes that expression. The bound version fails the hole check. |
| 233 | The earlier declaration-and-assignment example passes using local holes. Its binding adds 74 bytes to the authored form. |
| 237 | The same old statement identifies both the start of an extraction and the destination of a move. Naming it once saves 142 bytes. |
| 240 | Both changes to calls on `self.repo` already match with local receiver holes. |
| 250 | Binding the closure used by `try_for_each` passes. Independent closure and receiver holes match two sites. Writing `nodes.new.iter().try_for_each(…)` directly in both operations passes and saves 262 bytes, compared with 193 for the binding. |
| 315 | The print of a rendered review is used by a wrap and by an anchor. The call with an ordinary local hole identifies it in both places. |
| 334 | Capturing `tb` makes the generalized tuple rewrite pass. Dropping the capture causes overlapping edits. The existing spelling with literal `tb` is 83 bytes shorter and has one fewer warning. |

The distinction is practical when writing a move. If its start and another edit's
destination must be the same old expression, a binding lets the writer state that
relationship once. For uniform method or tuple rewrites, a concrete receiver or a
local hole often communicates the change in fewer words.
