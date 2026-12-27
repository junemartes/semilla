// Exercise the source diff of the statement report through its public entry points.
// The tests need no browser.
'use strict';
const check = require('node:assert/strict');
global.window = global;
require('../assets/source-text.js');
require('../assets/review-places.js');

const statement = (step, number) => ({ step, number, intent_step: 1, lines: [], head: 'rewrite' });

// A move needs evidence in this statement, even inside a moved file.
const summary = (head, counts, lines = []) => reviewPlaces.sourceSummary({ head, counts, lines });
check.equal(summary('file "a.rs" => "b.rs" {', 'no own lines'), 'File moved');
check.equal(summary('rewrite { pub(crate) } => { pub }', 'changed -3 +3'), 'Lines -3 +3');
check.equal(summary('move fn run', 'moved 22'), 'Moved 22 lines');
check.equal(summary('add fn run', 'new 1, moved 4'), 'Added 1 line · Moved 4 lines');
check.equal(summary('move { x }', 'see [2]'), 'Moved · See [2]');
check.equal(summary('copy fn run', 'copied 2'), 'Copied 2 lines');
check.equal(summary('add fn run', 'new 1', [{ kind: 'place', text: 'moved a.rs -> b.rs' }]), 'Moved · Added 1 line');
check.equal(summary('add fn run', 'changed -0 +1'), 'Lines +1');

// The edits of a line are UTF-8 byte ranges. Two edits with only spaces between them show as one.
{
  const text = 'let café = one two;';
  const at = word => { const start = Buffer.byteLength(text.slice(0, text.indexOf(word))); return [start, start + word.length]; };
  const marks = edits => sourceText.fragments({ text, edits }, String);
  check.deepEqual(marks([at('one')]), [{ text: 'let café = ' }, { text: 'one', edit: true }, { text: ' two;' }]);
  check.deepEqual(marks([at('one'), at('two')]), [{ text: 'let café = ' }, { text: 'one two', edit: true }, { text: ';' }]);
  check.deepEqual(marks(undefined), [{ text }]);
  const h = (tag, _, value) => tag + ':' + value;
  check.deepEqual(sourceText.printed({ changed: [[0, 1]], print: '+ 1 «new»(««a»»)' }, h), ['+ 1 ', 'mark:new', '(', '«', 'a', '»', ')']);
  check.equal(sourceText.printed({ print: '  1 «a»' }, h), '  1 «a»');
}

// The next printed block can continue past a heading, and an older report
// can lack structured sites. Both still have exact code coordinates.
{
  const header = { kind: 'place', side: 'new', print: '+ a.rs:1',
    sites: [{ file: 'a.rs', old: false, first: 1, last: 1 }] };
  const code = line => ({ kind: 'code', file: 'a.rs', side: 'new', line, text: 'line ' + line });
  const note = { kind: 'note', print: 'review note' };
  const st = { lines: [note, header, code(1), code(2), { kind: 'place', print: '+ a.rs:3' }, code(3)] };
  const { intro, places } = reviewPlaces.group(st);
  check.deepEqual(intro, [note]);
  check.deepEqual(places.map(p => p.sites[0].label), ['After L1–2', 'After L3']);
  check.equal(places[1].sites[0].context.line(2), 'line 2');
  check.equal(header.sites[0].last, 1);
  check.equal(reviewPlaces.group({ lines: [header, code(1)] }).places, undefined);
}

{
  const file = 'lib.rs';
  const site = (old, n) => ({ old, file, first: n, last: n });
  const place = n => ({ kind: 'place', sites: [site(true, n), site(false, n)] });
  const item = name => ({ file, id: 1, name: 'fn run', line: 1, end: 9,
    function: { first: 1, text: ['fn run() {', name, name, 'mid();', 'next();', '', '', name, '}'].join('\n') } });
  const project = { items: [{ old: item('old();'), new: item('new();') }] };
  const code = (side, line, changed) => ({ kind: 'code', side, file, line, text: side + '();', changed });
  const checked = { ...statement(1, 1), lines: [place(2), code('old', 2, [[0, 3]]), code('new', 2, [[0, 3]]),
    place(3), { kind: 'same' }] };
  const folded = reviewPlaces.group(checked, project);
  check.equal(folded.places.length, 1);
  check.deepEqual(folded.places[0].lines.map(row => [row.side, row.line]), [['old', 2], ['new', 2], ['old', 3], ['new', 3]]);
  const row = (n, line, edits) => reviewPlaces.group({ ...statement(1, n), lines: [place(line),
    code('old', line, edits), code('new', line, edits)] }, project);
  const a = row(1, 2, [[0, 1]]), b = row(2, 2, [[2, 3]]);
  const together = reviewPlaces.sections([a, b]);
  check.deepEqual(together[0].lines.map(line => line.changed), [[[0, 1], [2, 3]], [[0, 1], [2, 3]]]);
  check.deepEqual(a.lines[1].changed, [[0, 1]]);
  check.equal(reviewPlaces.sections([a, { ...b, intent_step: 2 }]).length, 2);
  check.equal(reviewPlaces.sections([a, { ...b, step: 2 }]).length, 2);
  check.equal(reviewPlaces.sections([a, row(2, 8, [[2, 3]])]).length, 2);
}
