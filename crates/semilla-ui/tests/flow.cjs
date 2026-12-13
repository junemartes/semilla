// Exercise the review's public entry points up to the ELK layout boundary.
// The tests need neither a browser nor a copy of the layout engine.
'use strict';
const check = require('node:assert/strict');
global.window = global;
require('../assets/project-flow.js');
require('../assets/flow-detail.js');
require('../assets/flow-code.js');
require('../assets/review-places.js');
require('../assets/review-map.js');
require('../assets/method-context.js');
require('../assets/method-flow.js');

function h(tag, attrs, ...items) {
  return {
    tag, value: '', ...attrs, isConnected: true, children: items.flat().filter(Boolean),
    append(...children) { this.children.push(...children); },
    replaceChildren(...children) { this.children = children; },
    setAttribute() {}
  };
}
const options = { h, show: String };
function find(root, cls) {
  if (!root?.children) return [];
  return [root, ...root.children.flatMap(child => find(child, cls))].filter(node => node.class === cls);
}

// The two revisions reuse [1]. Only the first edits both copies of run().
const method = file => ({ statements: [1], new: { file, name: 'run', line: 1 } });
const statement = (step, number) => ({ step, number, intent_step: 1, lines: [], head: 'rewrite' });
const host = h('main');
projectFlow(host, { 1: { statement_files: { 2: ['notes.md'] } } },
  { 1: [method('a.rs'), method('b.rs')], 2: [method('c.rs')] },
  [statement(1, 1), statement(1, 2), statement(2, 1)], null, options);
check.equal(find(host, 'pf-step').length, 2);
const panels = find(host, 'pf-statement');
check.deepEqual(panels.map(panel => panel.dataset.intent), ['1/1', '1/2', '2/1']);
check.equal(find(host, 'pf-method').length, 0);
check.ok(find(host, 'pf-step').every(step => step.tag === 'section'));
const visits = [], review = window.methodReview;
window.methodReview = (_, entry) => visits.push(entry.new.file);
panels.forEach(panel => { panel.open = true; panel.ontoggle(); });
check.deepEqual(visits, ['a.rs', 'c.rs']);
check.equal(find(panels[0], 'pf-method')[0].tag, 'section');
const picker = find(panels[0], 'pf-method')[0].children[0];
picker.value = '1';
picker.onchange();
check.deepEqual(visits, ['a.rs', 'c.rs', 'b.rs']);
window.methodReview = review;
check.equal(find(panels[1], 'pf-files')[0].children.at(-1).children[0], 'notes.md');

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
check.equal(flowData.operation({ new: { kind: 'exit' } }), false);
check.equal(flowData.operation({ old: { kind: 'statement' } }), true);

// A single source selector is safe only when each location identifies
// exactly one method on both sides, regardless of graph ordering.
const affected = [method('a.rs'), method('b.rs')].map(entry => ({ entry: { ...entry,
  old: { ...entry.new, item: 1 }, new: { ...entry.new, item: 2 } } }));
const spot = (file, old = file) => ({ sites: [{ file, old: false, method: 2 }, { file: old, old: true, method: 1 }] });
check.deepEqual(reviewPlaces.pairedMethods([spot('b.rs'), spot('a.rs')], affected), [...affected].reverse());
check.equal(reviewPlaces.pairedMethods([spot('a.rs'), spot('a.rs')], affected), undefined);
check.equal(reviewPlaces.pairedMethods([spot('a.rs', 'b.rs'), spot('b.rs')], affected), undefined);

// Supply font metrics for graph sizing without a browser.
global.getComputedStyle = () => ({ getPropertyValue: () => 'monospace' });
global.document = {
  createElement: () => ({ getContext: () => ({ measureText: text => ({ width: text.length * 8 }) }) })
};
let layout;
global.ELK = class {
  layout(input) { layout = input; return new Promise(() => {}); }
};
const node = (status, kind = 'statement') => {
  const label = { line: 1, text: kind, kind };
  return { status, old: status === 'added' ? null : label, new: status === 'removed' ? null : label };
};
const edge = (from, to, old, next) => ({
  from, to, old, new: next,
  status: old === null ? 'added' : next === null ? 'removed' : old === next ? 'same' : 'changed'
});
function routes(nodes, edges, mode = 0) {
  const host = h('section');
  const graph = { old: {}, new: {}, nodes, edges };
  const raw = JSON.stringify(graph);
  methodFlow(host, { graph }, null, options);
  if (mode) find(host, 'mf-modes')[0].children[mode].onclick();
  check.equal(JSON.stringify(graph), raw);
  return layout.edges.map(e => [e.sources[0], e.labels[0]?.text || '', e.targets[0]].join(' ')).sort();
}
const branch = node('same', 'branch'), join = node('same');
const nodes = [branch, node('removed'), node('added'), join, join];
const edits = [edge(0, 1, 'true', null), edge(1, 3, '', null), edge(0, 3, null, 'true'),
  edge(0, 4, 'false', null), edge(0, 2, null, 'false'), edge(2, 4, null, '')];
check.deepEqual(routes(nodes, edits), ['n0 false n2', 'n0 true n1', 'n1  n3', 'n2  n4']);
check.deepEqual(routes(nodes, edits, 1), ['n0 false n4', 'n0 true n1', 'n1  n3']);
check.deepEqual(routes(nodes, edits, 2), ['n0 false n2', 'n0 true n3', 'n2  n4']);

// The two branches share a join. Its direct edge switches labels.
const shared = [edits[0], edits[1], edge(0, 3, 'false', 'true'), edits[4], edge(2, 3, null, '')];
check.deepEqual(routes(nodes, shared), ['n0 false n2', 'n0 true n1', 'n1  n3', 'n2  n3']);
// A jump, an inserted decision or a different continuation needs both routes.
for (const path of [[edge(1, 3, 'return', null)], [edge(1, 4, '', null)],
  [edge(1, 3, 'true', null), edge(1, 4, 'false', null)]]) {
  const edges = [edits[0], edits[2], ...path];
  check.equal(routes(nodes, edges).length, edges.length);
}

// Both the method and its receiver can live outside the trait's file.
// A second, unrelated type with the same name must not acquire the impl.
require('../assets/structure-flow.js');
require('../assets/graph-viewport.js');
global.matchMedia = () => ({ matches: false });
global.document = {
  body: { dataset: {} },
  createElementNS: (_, tag) => element(tag, {})
};
function element(tag, attrs, ...items) {
  const item = h(tag, attrs, ...items);
  item.style = {};
  item.offsetHeight = 80;
  item.prepend = child => item.children.unshift(child);
  item.classList = { add(cls) { item.class += ' ' + cls; } };
  if (tag === 'select') item.value = item.children[0].value;
  return item;
}
const item = (file, id, kind, name, extra = {}) => ({
  status: 'same', new: { file: 'src/' + file + '.rs', id, kind, name, line: id, end: id, ...extra }
});
const model = item('model', 0, 'struct', 'struct Cell');
const read = item('model', 1, 'trait', 'trait Read');
const signature = item('model', 2, 'fn', 'fn get', { parent: 1 });
const shadow = item('other', 0, 'struct', 'struct Cell');
const use = item('lib', 0, 'use', 'model', { imports: [['Local', 'crate::model::Cell'], ['Read', 'crate::model::Read']] });
const impl = item('lib', 1, 'impl', 'impl Read for Local', { target: 'Local', trait_path: 'Read' });
const getter = item('lib', 2, 'fn', 'fn get', { parent: 1 });
const project = { items: [model, read, signature, shadow, use, impl, getter] };
const entry = { new: { file: 'src/lib.rs', item: 2 } };
const container = element('div', {});
const action = (cls, text, onclick) => element('button', { class: cls, onclick }, text);
structureFlow(container, project, [entry], new Set(), { entry }, {
  h: element, action, diff: String, badge: String, method: () => element('div', {})
});
const related = () => find(container, 'sg-node same');
const siteOf = (item) => item.children[2].children[0];
check.deepEqual(related().map(siteOf).sort(), ['lib.rs:1', 'model.rs:0', 'model.rs:1', 'model.rs:2']);
related().find(node => siteOf(node) === 'model.rs:0').onclick();
check.deepEqual(related().map(siteOf).sort(), ['lib.rs:1', 'lib.rs:2']);

// A straight-line edit changes the graph's point count. Its branch routes
// remain the same. A new jump or a changed condition changes control flow.
const flowChange = (nodes, edges) => flowData.change({ old: {}, new: {}, nodes, edges });
check.equal(flowChange(nodes, edits), 'Statement edit · flow unchanged');
check.equal(flowChange([node('changed', 'branch')], []), 'Control flow changed');
check.equal(flowChange(nodes, [...edits, edge(0, 3, null, 'return')]), 'Control flow changed');

// Token ids are local to the side and path. Inlining a closure must leave
// both source graphs intact and keep the closure return inside that body.
{
  const owner = node('same');
  owner.new.chains = [[{ name: 'run', callbacks: [12, 19] }]];
  const graph = { new: { file: 'b' }, old: { file: 'b' }, nodes: [owner], edges: [] };
  const make = (file, callback) => ({
    old: { file, callback, name: 'closure at column ' + callback, line: 6 },
    new: { file, callback, name: 'closure at column ' + callback, line: 6 },
    nodes: [node('same', 'entry'), node('same', 'exit')], edges: [edge(0, 1, 'return', 'return')]
  });
  const a = make('b', 12), b = make('b', 19);
  const resolve = flowData.callbacks({}, [a, b, make('a', 12)]);
  const raw = JSON.stringify([graph, a, b]);
  check.deepEqual(resolve(graph, owner, 'diff').map(c => c.line), ['6:12', '6:19']);
  const result = flowData.expand(graph, new Set([a, b]), 'diff', resolve);
  check.deepEqual(result.nodes.slice(1).map(n => n.new.enclosing.parent), [0, 0, 0, 0]);
  check.deepEqual(result.edges, [edge(1, 2, 'return', 'return'), edge(3, 4, 'return', 'return')]);
  check.equal(JSON.stringify([graph, a, b]), raw);
}

// Center the preview on the edit. Preserve indentation and the UTF-8 byte
// offsets of marks, even with multi-byte text before the changed tokens.
{
  const header = 'let café = Place {\n';
  const base = header + '    file: path,\n};';
  const edit = 'item: id,';
  const label = { text: header + '    ' + edit + '\n    file: path,\n};', kind: 'statement' };
  const at = Buffer.byteLength(header + '    ');
  label.edits = [[at, at + edit.length]];
  const method = { old: { text: base }, new: label, status: 'changed' };
  const preview = flowCode.preview(method, 'diff', String);
  check.deepEqual(preview.map(row => row.text), ['  let café = Place {', '+     item: id,', '      file: path,', '  };']);
  check.deepEqual(preview.flatMap(row => row.pieces.filter(p => p.edit).map(p => p.text)), [edit]);
  check.deepEqual(flowCode.preview({ ...method, new: method.old, old: label }, 'diff', String).map(row => row.side),
    ['', 'old', '', '']);
  const prefix = 'some().'.repeat(60);
  const rename = text => ({ text: prefix + text, edits: [[prefix.length, prefix.length + text.length]] });
  const renamed = flowCode.preview({ status: 'changed', old: rename('before'), new: rename('after') }, 'diff', String);
  check.deepEqual(renamed.flatMap(row => row.pieces.filter(p => p.edit).map(p => p.text)), ['before', 'after']);
  const code = rows => rows.map(row => row.text.trimStart().replace(/^[+−] /, '')).join('');
  check.equal(code(renamed), prefix + 'before' + prefix + 'after');
  const first = 'let start = build();';
  const last = 'finish(start);';
  const body = [first, '', ...Array.from({ length: 20 }, (_, i) => 'call(' + i + ');'), last];
  const changed = side => {
    const text = body.join('\n').replace('call(10)', side);
    const start = text.indexOf(side);
    return { text, edits: [[start, start + side.length]] };
  };
  const full = { status: 'changed', old: changed('before()'), new: changed('after()') };
  for (const mode of ['old', 'new', 'diff']) {
    const rows = flowCode.preview(full, mode, String);
    check.equal(rows.length, body.length + Number(mode === 'diff'));
    check.equal(rows[0].text.trim(), first);
    check.equal(rows[1].text.trim(), '');
    check.equal(rows.at(-1).text.trim(), last);
    check.equal(rows.some(row => row.text.includes('…')), false);
  }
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

// Only straight runs share a frame. A branch, a join, and the next scope
// retain their own endpoints and never change the underlying routes.
{
  const points = [2, 3, 4, 5, 6, 14].map((line, id) => ({
    id, line, last: line, kind: 'statement', callbacks: [], status: 'same', width: 220, height: 51
  }));
  const edges = [0, 1, 2, 3, 4].map(i => edge(i, i + 1, '', ''));
  points[3].enclosing = { parent: 2, part: 'then' };
  const path = flowData.blocks(points, edges);
  check.deepEqual(path.layout.map(p => p.id), [0, 2, 3, 4, 5]);
  check.deepEqual(path.groups.get(0).map(p => p.id), [0, 1]);
  check.equal(flowData.blocks(points, edges.concat(edge(5, 1, '', ''))).layout.length, 6);
  check.equal(flowData.blocks(points, edges.concat(edge(0, 5, 'true', 'true'))).layout.length, 6);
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
