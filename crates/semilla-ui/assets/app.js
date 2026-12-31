// semilla review UI. This script has no build step and loads no remote code.
'use strict';

(function () {
  // ---------------------------------------------------------------- helpers

  const $ = (selector, root) => (root || document).querySelector(selector);
  const enc = encodeURIComponent;

  // Makes a DOM element. Text children become text nodes, so the data cannot inject HTML.
  function h(tag, attrs, ...children) {
    const node = document.createElement(tag);
    for (const [key, value] of Object.entries(attrs || {})) {
      if (value === undefined || value === null || value === false) continue;
      if (key === 'class') node.className = value;
      else if (key.startsWith('on') && typeof value === 'function') node.addEventListener(key.slice(2), value);
      else if (key === 'dataset') Object.assign(node.dataset, value);
      else if (value === true) node.setAttribute(key, '');
      else node.setAttribute(key, key === 'title' ? show(value) : String(value));
    }
    append(node, children);
    return node;
  }

  // Text of the agent or of the repository can hold hidden characters: control characters,
  // bidirectional controls, zero-width characters (batch 5k, A2). The UI shows each one as an
  // escape. A line break stays: the browser shows it as a space or, in a code block, as a line.
  const HIDDEN = /[\u0000-\u0009\u000b-\u001f\u007f-\u009f\u061c\u200b-\u200f\u202a-\u202e\u2028\u2029\u2060\u2066-\u2069\ufeff]/g;
  const escapeOf = (c) => (c === '\n' ? '\\n' : c === '\r' ? '\\r' : c === '\t' ? '\\t' : '\\u{' + c.charCodeAt(0).toString(16) + '}');
  function show(text) {
    return String(text).replace(HIDDEN, escapeOf);
  }
  // The words of the agent, in quote marks (A3): the text cannot close its quote, and a line
  // break shows as an escape.
  function quoted(text) {
    return '"' + show(String(text).replace(/["\\]/g, '\\$&')).replace(/\n/g, '\\n') + '"';
  }

  function append(node, children) {
    for (const child of children.flat(Infinity)) {
      if (child === undefined || child === null || child === false) continue;
      node.appendChild(child instanceof Node ? child : document.createTextNode(show(child)));
    }
    return node;
  }

  function clear(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
    return node;
  }

  async function api(path) {
    const response = await fetch(path);
    let body = null;
    try {
      body = await response.json();
    } catch (_) {
      body = null;
    }
    if (!response.ok) {
      const error = new Error((body && body.error) || response.statusText);
      error.status = response.status;
      throw error;
    }
    return body;
  }

  let toastTimer = null;
  function toast(text) {
    const node = $('#toast');
    node.textContent = show(text);
    node.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { node.hidden = true; }, 3500);
  }

  function fail(error) {
    console.error(error);
    toast('Error: ' + (error && error.message ? error.message : String(error)));
  }

  const MARKERS = { same: '≡', added: '+', removed: '−', changed: '~', moved: '→' };
  function marker(status) {
    return h('span', { class: 'marker m ' + (status || 'same'), title: status || '' }, MARKERS[status] || '·');
  }

  function shortId(id) {
    const item = String(id).split('/')[0];
    const parts = item.split('::');
    return parts.length > 2 ? parts.slice(-2).join('::') + String(id).slice(item.length) : String(id);
  }

  // ---------------------------------------------------------------- state

  const state = {
    view: 'changeset',
    changeset: null,
    intentStep: '',
    intentMode: 'diff',
    openGroups: null,
    tree: null,
  };

  // ---------------------------------------------------------------- theme

  const THEMES = ['auto', 'light', 'dark'];

  function storedTheme() {
    try {
      return localStorage.getItem('semilla-theme') || 'auto';
    } catch (_) {
      return 'auto';
    }
  }

  function applyTheme(theme) {
    if (theme === 'auto') delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = theme;
    $('#theme').title = 'Theme: ' + theme + ' (click to change)';
    try {
      localStorage.setItem('semilla-theme', theme);
    } catch (_) {
      // The browser does not keep the theme. That is not a problem.
    }
  }

  // ---------------------------------------------------------------- routing

  const VIEWS = ['changeset', 'tree'];

  function showView(view) {
    state.view = view;
    for (const name of VIEWS) {
      $('#view-' + name).hidden = name !== view;
    }
    for (const link of document.querySelectorAll('.tabs a')) {
      link.classList.toggle('active', link.dataset.view === view);
    }
    if (view === 'tree' && !state.tree) loadTree().catch(fail);
  }

  function route() {
    const hash = decodeURIComponent(location.hash.replace(/^#\/?/, ''));
    const [view, ...rest] = hash.split('/');
    const arg = rest.join('/');
    if (view === 'node' && arg) {
      openPanel(arg);
    } else if (VIEWS.includes(view)) {
      showView(view);
    } else {
      showView('changeset');
    }
  }

  // ---------------------------------------------------------------- change-set view

  async function loadChangeset() {
    state.changeset = await api('/api/changeset');
    renderChangeset();
  }

  // The steps of a group for its title, for example "steps 4–5".
  function stepsLabel(steps) {
    const sorted = steps.map((step) => step.index).sort((a, b) => a - b);
    if (!sorted.length) return 'no steps';
    if (sorted.length === 1) return 'step ' + sorted[0];
    const first = sorted[0], last = sorted[sorted.length - 1];
    if (last - first + 1 === sorted.length) return 'steps ' + first + '–' + last;
    return 'steps ' + sorted.join(', ');
  }

  // A count with its noun: `1 step`, `2 steps`.
  const counted = (noun, count) => [h('b', null, count), ' ' + noun + (count === 1 ? '' : 's')];

  function renderChangeset() {
    const cs = state.changeset;
    const root = clear($('#view-changeset'));
    if (!cs) return;
    root.appendChild(
      h('div', { class: 'cs-head' },
        h('h1', null, 'Change set'),
        h('span', { class: 'chip ' + (cs.accepted ? 'ok' : cs.not_complete ? 'warn' : 'bad') }, cs.accepted ? 'accepted' : cs.not_complete ? 'not complete' : 'rejected'),
        h('span', { class: 'facts' }, counted('group', cs.groups.length), ' · ', counted('step', cs.step_count), ' · ', counted('statement', cs.statement_count)),
      ),
    );
    // A3: the reviewer must know which text is not a result.
    root.appendChild(h('p', { class: 'facts agent-text-note' }, 'Text in quote marks is the text of the agent. Semilla does not check it.'));
    const messages = [];
    // The base commit and its Semilla check come first.
    for (const text of cs.notices || []) messages.push(h('li', { class: text.startsWith('!') ? 'warning' : 'notice' }, text));
    for (const text of cs.organization) messages.push(h('li', { class: 'error' }, '✗ ', text));
    for (const text of cs.warnings) messages.push(h('li', { class: 'warning' }, '⚠ ', text));
    if (messages.length) root.appendChild(h('ul', { class: 'messages' }, messages));
    // [R152-5] The review by statement comes first: each statement with its lines and its judgment.
    if (cs.statements && cs.statements.length) root.appendChild(renderStatements(cs.statements, cs.review_notes, cs.projects));
    if (state.openGroups === null) {
      // At the start, open the first group.
      state.openGroups = new Set(cs.groups.slice(0, 1).map((group) => group.id));
    }
    for (const group of cs.groups) root.appendChild(renderGroup(group));
    if (!cs.groups.length) root.appendChild(h('p', { class: 'empty' }, 'The change set has no groups.'));
  }

  // [R152-5] Each statement of a step with a tree intent file: its head, the lines of the view
  // under it as the library prints them (the side of a line colors it; the file and the number
  // of a line come from its data), the outline of a new file, its judgment, and its notes.
  // [R152-7] The count of the notes of a step and each note on the step come after its head.
  function renderStatements(list, notes, projects) {
    const section = h('section', { class: 'statements' }, state.intentFile ? null : h('h3', {}, 'Review by statement'));
    const key = (st) => st.step + '/' + (st.intent_step || 0);
    const steps = new Map();
    for (const st of list) {
      if (steps.has(key(st))) continue;
      const title = state.intentFile ? 'Intent step ' + st.intent_step :
        'Step ' + st.step + (st.intent_step ? ' · Intent ' + st.intent_step : '');
      steps.set(key(st), title + (st.step_text ? ' — ' + st.step_text : ''));
    }
    if (!steps.has(state.intentStep)) state.intentStep = '';
    const body = h('div', { class: 'intent-body' });
    const count = h('span', { class: 'note', role: 'status' });
    const update = () => {
      const shown = (state.intentStep ? list.filter((st) => key(st) === state.intentStep) : list)
        .map(st => window.reviewPlaces.group(st, projects?.[st.step]));
      const controls = shown.filter((st) => (st.control_flow || []).length).length;
      count.textContent = shown.length + (shown.length === 1 ? ' statement' : ' statements')
        + (state.intentMode === 'notes' ? ' · ' + controls + ' with control changes' : '');
      const hidden = new Set();
      if (state.intentStep) {
        for (const st of list) {
          if (key(st) === state.intentStep) continue;
          let sites;
          for (const line of st.lines) {
            if (line.kind === 'place') sites = line.sites;
            if (line.kind === 'code' && line.side !== 'both') hidden.add(sourceLine(st.step, line.side === 'old', line.file, line.line));
            if (line.kind === 'same' && sites) {
              for (const site of sites) {
                for (let n = site.first; n <= site.last; n++) hidden.add(sourceLine(st.step, site.old, site.file, n));
              }
            }
          }
        }
      }
      body.replaceChildren(statementDiff(window.reviewPlaces.sections(shown), notes, state.intentMode === 'notes', hidden));
    };
    section.appendChild(h('div', { class: 'intent-tools' },
      h('label', {}, 'Filter diff ', h('select', {
        onchange: (event) => { state.intentStep = event.target.value; update(); }
      }, h('option', { value: '' }, 'All steps'),
      Array.from(steps, ([value, title]) => h('option', { value, title, selected: state.intentStep === value }, title)))),
      h('label', {}, 'View ', h('select', {
        onchange: (event) => { state.intentMode = event.target.value; update(); }
      }, [['diff', 'Source diff'], ['notes', 'Flow notes']].map(([value, name]) =>
        h('option', { value, selected: state.intentMode === value }, name)))), count));
    section.append(body);
    update();
    return section;
  }

  // Each recorded step compares a different pair of revisions.
  function sourceLine(step, old, file, line) {
    return step + '/' + old + '/' + line + '/' + file;
  }

  function statementSource(st, hidden) {
    const omitted = (old, file, n) => hidden.has(sourceLine(st.step, old, file, n));
    const visible = rows => rows.map((line) =>
      line.side === 'both' && omitted(!!line.contextOld, line.file, line.line) ? { kind: 'gap', print: '…' } : line
    ).filter((line, i, rows) => !i || line.kind !== 'gap' || rows[i - 1].kind !== 'gap');
    const render = line => h('div', {
      class: 'line' + (line.kind !== 'code' ? ' note' : line.side === 'new' ? ' add' : line.side === 'old' ? ' del' : ''),
      title: line.line ? (line.side === 'old' ? 'old ' : 'new ') + line.file + ':' + line.line : line.target ? 'see [' + line.target + ']' : '',
    }, line.kind === 'code' ? window.sourceText.printed(line, h) : line.print);
    return st.places ? h('div', { class: 'source places' }, visible(st.intro).map(render),
      st.places.map(place => window.reviewPlaces.card(place, st.places.length, visible(place.lines), omitted, h, render)))
      : st.lines.length ? h('pre', { class: 'source' }, visible(st.lines).map(render)) : null;
  }

  function statementDiff(list, notes, showControl, hidden) {
    const section = document.createDocumentFragment();
    let step = null;
    let intent = null;
    for (const st of list) {
      if (st.step !== step) {
        step = st.step;
        intent = null;
        if (!state.intentFile) section.appendChild(h('h4', {}, 'Step ' + step));
        const own = (notes || []).find((item) => item.step === step);
        if (own && own.head) section.appendChild(h('pre', { class: 'notes' }, [own.head].concat(own.notes.filter((note) => note.statement == null).map((note) => note.text)).join('\n')));
      }
      if (st.intent_step && intent !== st.intent_step) {
        intent = st.intent_step;
        section.appendChild(h('h4', { class: 'intent-title' }, 'Intent step ' + intent, st.step_text ? ' · ' + st.step_text : ''));
      }
      const control = showControl && st.control_flow && st.control_flow.length
        ? h('div', { class: 'intent-control' }, h('strong', {}, 'Control flow'),
          h('pre', {}, st.control_flow.map((line) => h('div', {
            class: line.startsWith('- ') ? 'del' : line.startsWith('+ ') ? 'add' : 'note'
          }, line)))) : null;
      // The head of a substep is a scope only of its first statement. So each statement has the text here.
      const parts = (st.substeps || []).map((part) => part.text);
      const before = (!st.intent_step && st.step_text ? ['step "' + st.step_text + '"'] : [])
        .concat(st.scopes.filter((scope) => !parts.some((text) => scope === 'step "' + text + '"')));
      const numbers = [st.intent_step].concat((st.substeps || []).map((part) => part.number));
      const outline = (st.outline || []).map((item) => h('li', {}, item.kind + ' ' + item.name + ' (lines ' + item.first + '-' + item.last + ')' + (item.doc ? ' — ' + item.doc : '')));
      // [R152-8] The lines of a new file are folded at the start; the outline shows its items.
      const code = statementSource(st, hidden);
      section.appendChild(
        h('details', { class: 'statement', open: true, dataset: { statement: st.step + '/' + st.number,
          members: window.reviewPlaces.members(st).map(item => item.step + '/' + item.number).join(' ') } },
          h('summary', null,
            h('span', { class: 'twisty' }),
            h('span', { class: 'gid' }, window.reviewPlaces.numbers(st)),
            h('span', { class: 'title mono' }, st.head),
            st.places?.length > 1 && h('span', { class: 'place-count' }, st.places.length + ' places'),
            st.judgment ? h('span', { class: 'right chip' }, st.judgment) : null),
          window.reviewPlaces.intents(st, h),
          parts.map((text, at) => h('p', { class: 'substep' }, h('strong', {}, numbers.slice(0, at + 2).join('.')), ' ' + text)),
          before.length ? h('p', { class: 'why' }, before.join(' · ')) : null,
          control,
          outline.length ? h('ul', { class: 'outline' }, outline) : null,
          code && st.new_file ? h('details', { class: 'new-file' }, h('summary', null, st.lines.length + ' lines of the new file'), code) : code,
          st.details.length ? h('pre', { class: 'judgment' }, st.details.join('\n')) : null,
          (st.notes || []).length ? h('ul', { class: 'notes' }, st.notes.map((note) => h('li', {}, note))) : null));
    }
    return section;
  }

  // A group: its reason, then each step with its intent and its errors.
  function renderGroup(group) {
    const details = h('details', { class: 'group', open: state.openGroups.has(group.id) || undefined });
    details.addEventListener('toggle', () => {
      if (details.open) state.openGroups.add(group.id);
      else state.openGroups.delete(group.id);
    });
    const agent = group.synthetic ? String : quoted;
    const failed = group.steps.filter((step) => step.errors.length).length;
    details.appendChild(
      h('summary', null,
        h('span', { class: 'twisty' }),
        h('span', { class: 'gid' }, group.id),
        h('span', { class: 'steps' }, stepsLabel(group.steps)),
        h('span', { class: 'title' }, agent(group.title)),
        group.synthetic ? h('span', { class: 'chip warn' }, 'made by the UI') : null,
        failed ? h('span', { class: 'right chip bad' }, failed + (failed === 1 ? ' step' : ' steps') + ' with errors') : null,
      ),
    );
    details.appendChild(
      h('div', { class: 'body' },
        group.why ? h('p', { class: 'why' }, agent(group.why)) : null,
        h('ul', { class: 'messages' }, group.steps.map((step) => [
          h('li', null, 'Step ' + step.index + ': ', quoted(step.intent)),
          step.errors.map((text) => h('li', { class: 'error' }, '✗ ', text)),
        ]))),
    );
    return details;
  }

  // ---------------------------------------------------------------- change tree

  async function loadTree() {
    state.tree = await api('/api/tree');
    renderTree();
  }

  function treeHasChange(node) {
    return node.status !== 'same' || (node.children || []).some(treeHasChange);
  }

  // `mode` is undefined (changes open, unchanged folded), 'all' (all open), or 'changes' (only changes).
  function renderTreeNode(node, mode) {
    const status = node.status || 'same';
    const row = h('span', { class: 'row st-' + status + '-row' },
      marker(status),
      h('span', { class: 'label', title: node.id, onclick: (event) => { event.preventDefault(); openPanel(node.id); } }, node.label),
      node.summary ? h('span', { class: 'summary' }, node.summary) : null,
    );
    const children = (node.children || []).filter((child) => mode !== 'changes' || treeHasChange(child));
    if (!children.length) return h('li', null, h('span', { class: 'leaf-pad' }), row);
    const open = status !== 'same' || mode === 'all';
    return h('li', null,
      h('details', { open: open || undefined },
        h('summary', null, h('span', { class: 'twisty' }), row),
        h('ul', null, children.map((child) => renderTreeNode(child, mode)))));
  }

  function renderTree(mode) {
    const root = clear($('#tree'));
    if (!state.tree) return;
    root.appendChild(h('ul', { class: 'tree' }, renderTreeNode(state.tree, mode)));
  }

  // ---------------------------------------------------------------- details panel

  // A line diff with the longest common subsequence. The texts are small.
  function lineDiff(before, after) {
    const a = before.split('\n');
    const b = after.split('\n');
    const n = a.length;
    const m = b.length;
    if (n * m > 400000) return null;
    const table = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
    for (let i = n - 1; i >= 0; i--) {
      for (let j = m - 1; j >= 0; j--) {
        table[i][j] = a[i] === b[j] ? table[i + 1][j + 1] + 1 : Math.max(table[i + 1][j], table[i][j + 1]);
      }
    }
    const out = [];
    let i = 0;
    let j = 0;
    while (i < n && j < m) {
      if (a[i] === b[j]) {
        out.push([' ', a[i]]);
        i++;
        j++;
      } else if (table[i + 1][j] >= table[i][j + 1]) {
        out.push(['-', a[i++]]);
      } else {
        out.push(['+', b[j++]]);
      }
    }
    while (i < n) out.push(['-', a[i++]]);
    while (j < m) out.push(['+', b[j++]]);
    return out;
  }

  function sourceBlock(before, after) {
    if (before === null && after === null) return h('p', { class: 'source-note' }, 'No source text.');
    let lines;
    let note;
    if (before === null) {
      lines = after.split('\n').map((line) => ['+', line]);
      note = 'The node is new: it is not in the before version.';
    } else if (after === null) {
      lines = before.split('\n').map((line) => ['-', line]);
      note = 'The node is removed: it is not in the after version.';
    } else if (before === after) {
      lines = after.split('\n').map((line) => [' ', line]);
      note = 'The source text did not change.';
    } else {
      lines = lineDiff(before, after) || after.split('\n').map((line) => [' ', line]);
      note = 'Before → after.';
    }
    return [
      h('p', { class: 'source-note' }, note),
      h('pre', { class: 'source' },
        lines.map(([sign, text]) => h('div', { class: 'line' + (sign === '+' ? ' add' : sign === '-' ? ' del' : '') }, h('span', { class: 'sign' }, sign), text))),
    ];
  }

  function nodeLinks(list) {
    if (!list || !list.length) return h('span', { class: 'note' }, 'none');
    return h('span', { class: 'links' },
      list.map((node) => h('a', { title: node.id, onclick: () => openPanel(node.id) }, marker(node.status), ' ', node.label || shortId(node.id))));
  }

  async function openPanel(id) {
    const panel = $('#panel');
    const body = $('#panel-body');
    panel.hidden = false;
    panel.dataset.node = id;
    let info;
    try {
      info = await api('/api/node/' + enc(id));
    } catch (error) {
      clear(body).appendChild(h('p', { class: 'empty' }, 'No data for ' + id + ': ' + error.message));
      return;
    }
    if (panel.dataset.node !== id) return;
    const [before, after, neighbors] = await Promise.all([
      api('/api/source/' + enc(id) + '?v=before').catch(() => null),
      api('/api/source/' + enc(id) + '?v=after').catch(() => null),
      info.graph ? api('/api/node/' + enc(id) + '/neighbors').catch(() => null) : Promise.resolve(null),
    ]);
    if (panel.dataset.node !== id) return;
    clear(body);
    body.appendChild(h('h2', null, marker(info.status), ' ', info.label));
    body.appendChild(h('div', { class: 'mono note' }, info.id));
    body.appendChild(
      h('div', { class: 'note' }, info.kind, info.status ? ' · ' + info.status : '', ' · module ', info.module, info.file ? ' · file ' + info.file : ''),
    );
    if (info.parent) body.appendChild(h('div', { class: 'actions' }, h('button', { type: 'button', onclick: () => openPanel(info.parent) }, 'Parent')));
    if (info.tree && info.tree.summary) body.appendChild(h('div', { class: 'note' }, info.tree.summary));
    if (neighbors) {
      body.appendChild(h('h3', null, 'Callers'));
      body.appendChild(nodeLinks(neighbors.callers));
      body.appendChild(h('h3', null, 'Callees'));
      body.appendChild(nodeLinks(neighbors.callees));
      if (neighbors.impact.length) {
        body.appendChild(h('h3', null, 'Impact'));
        body.appendChild(h('div', { class: 'note' }, neighbors.impact.length + ' function(s) can reach this node: ', neighbors.impact.map(shortId).join(', ')));
      }
    }
    body.appendChild(h('h3', null, 'Source'));
    const beforeText = before ? before.text : null;
    const afterText = after ? after.text : null;
    if (before && before.from !== 'sources' && before.key) {
      body.appendChild(h('p', { class: 'source-note' }, 'From ', before.key, '.'));
    }
    append(body, [sourceBlock(beforeText, afterText)]);
    panel.scrollTop = 0;
  }

  function closePanel() {
    $('#panel').hidden = true;
    delete $('#panel').dataset.node;
    if (location.hash.startsWith('#/node/')) history.replaceState(null, '', '#/' + state.view);
  }

  // ---------------------------------------------------------------- search

  let searchTimer = null;
  let searchSeq = 0;

  function pickHit(hit) {
    hideSearch();
    openPanel(hit.id);
  }

  function hideSearch() {
    $('#search-results').hidden = true;
  }

  async function runSearch() {
    const text = $('#search').value.trim();
    const box = $('#search-results');
    if (!text) {
      hideSearch();
      return;
    }
    const seq = ++searchSeq;
    let data;
    try {
      data = await api('/api/search?q=' + enc(text));
    } catch (error) {
      fail(error);
      return;
    }
    if (seq !== searchSeq) return;
    clear(box);
    for (const error of data.query.errors) box.appendChild(h('div', { class: 'error' }, '⚠ ', error));
    if (data.paths.length) {
      box.appendChild(h('div', { class: 'heading' }, data.paths.length + ' call path' + (data.paths.length === 1 ? '' : 's')));
      for (const path of data.paths) {
        const parts = [];
        path.forEach((id, index) => {
          if (index) parts.push(' → ');
          parts.push(h('a', { title: id, onclick: () => { hideSearch(); openPanel(id); } }, shortId(id)));
        });
        box.appendChild(h('div', { class: 'path' }, parts));
      }
    }
    if (data.results.length) {
      box.appendChild(h('div', { class: 'heading' }, data.total + ' result' + (data.total === 1 ? '' : 's') + (data.truncated ? ' (first ' + data.results.length + ')' : '')));
    }
    data.results.forEach((hit, index) => {
      box.appendChild(
        h('div', { class: 'hit' + (index === 0 ? ' focus' : ''), onclick: () => pickHit(hit) },
          marker(hit.status || 'same'),
          h('span', null, h('b', null, hit.label)),
          h('span', { class: 'meta' }, hit.kind, hit.matched.length ? ' · ' + hit.matched.join(', ') : ''),
          h('span', { class: 'id' }, hit.id)),
      );
    });
    if (!data.results.length && !data.paths.length && !data.query.errors.length) box.appendChild(h('div', { class: 'heading' }, 'No results.'));
    box.hidden = false;
    box.firstResult = data.results[0] || null;
  }

  // ---------------------------------------------------------------- start

  function bind() {
    $('#theme').addEventListener('click', () => {
      const next = THEMES[(THEMES.indexOf(storedTheme()) + 1) % THEMES.length];
      applyTheme(next);
    });
    window.addEventListener('hashchange', route);
    $('#tree-expand').addEventListener('click', () => renderTree('all'));
    $('#tree-changed').addEventListener('click', () => renderTree('changes'));
    $('#panel-close').addEventListener('click', closePanel);
    const input = $('#search');
    input.addEventListener('input', () => {
      clearTimeout(searchTimer);
      searchTimer = setTimeout(runSearch, 180);
    });
    input.addEventListener('focus', () => { if (input.value.trim()) runSearch(); });
    input.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') {
        hideSearch();
        input.blur();
      } else if (event.key === 'Enter') {
        clearTimeout(searchTimer);
        const box = $('#search-results');
        if (!box.hidden && box.firstResult) pickHit(box.firstResult);
        else runSearch();
      }
    });
    document.addEventListener('click', (event) => {
      if (!event.target.closest('.search')) hideSearch();
    });
    document.addEventListener('keydown', (event) => {
      const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement && document.activeElement.tagName);
      if (event.key === '/' && !typing) {
        event.preventDefault();
        input.focus();
        input.select();
      } else if (event.key === 'Escape' && !typing) {
        closePanel();
      }
    });
  }

  async function start() {
    applyTheme(storedTheme());
    bind();
    try {
      await loadChangeset();
    } catch (error) {
      fail(error);
    }
    route();
  }

  // For the browser console: the state of the UI.
  window.semilla = { state, openPanel };

  // A standalone review embeds its checked statements and needs no API.
  const embedded = $('#intent-data');
  if (embedded) {
    const report = JSON.parse(embedded.textContent);
    state.intentFile = true;
    state.intentMode = report.flow ? 'notes' : 'diff';
    state.intentStep = report.step ? '1/' + report.step : '';
    $('#intent-review').appendChild(renderStatements(report.statements, report.review_notes, report.projects));
  } else {
    start();
  }
})();
