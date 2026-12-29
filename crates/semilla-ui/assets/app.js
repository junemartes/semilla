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

  async function api(path, options) {
    const response = await fetch(path, options);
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

  const MARKERS = { same: '≡', added: '+', removed: '−', changed: '~', moved: '→', extracted: '⤴', uncovered: '✗' };
  const STATUS_ICONS = { verified: '✓', refuted: '✗', empty: '∅', malformed: '!', pending: '…', not_checked: '–', no_result: '·' };
  // Design 35: the names of the compare results. A compare result is an observation of the
  // compiled code. It is no verdict.
  const COMPARE_LABELS = { code_different: 'code different', code_equal: 'code equal', no_compare: 'no compare', pending: 'pending', not_checked: 'not checked', no_code: 'no code' };
  const MISMATCH = '! the compiled code changes';
  const CONFIG_SCOPE = 'Each compare result holds for the checked configurations.';
  const nameOf = (value) => COMPARE_LABELS[value] || String(value || '').replace(/_/g, ' ');
  // The title of a build code change of a step (design 28.3).
  const BUILD_CODE_SECTION = 'build code changed in this step; read this change first';
  // A folded fact has the count and the text of its sites in its description (batch 5x, part E).
  // Design 54.7: a long code text of a fact (a block text) has the mark `⏎` at its start, at
  // its end, and at each line end. The UI shows the full text on one line.
  const flatText = (text) => String(text || '').replace(/`⏎([^]*?)⏎`/g, (all, inner) => '`' + inner.replace(/ ?⏎ */g, ' ') + '`').replace(/^⏎|⏎$/g, '').replace(/ ?⏎ */g, ' ');
  const folds = (fact, group) => ['site(s)', 'bodies'].some((what) => fact.description.startsWith(group.sites.length + ' ' + what + ': ' + group.edit));
  // A list of more than 8 bodies shows the count and the scope (batch 5x, part E).
  function affectedText(list) {
    if (list.length <= 8) return list.length + ' affected: ' + list.join(', ');
    const crates = new Map();
    for (const body of list) {
      const name = body.replace(/^[<&]+/, '').split('::')[0];
      crates.set(name, (crates.get(name) || 0) + 1);
    }
    const names = [...crates.keys()].sort();
    const scope = names.length === 1 ? 'the crate `' + names[0] + '`' : names.length + ' crates: ' + names.map((name) => '`' + name + '` (' + crates.get(name) + ')').join(', ');
    return list.length + ' affected bodies of ' + scope + ' (the names: the Markdown report with `--full`)';
  }

  function marker(status) {
    return h('span', { class: 'marker m ' + (status || 'same'), title: status || '' }, MARKERS[status] || '·');
  }

  // The chip of a category and a compare result (design 35). Design 28, I6: `buildCode` is
  // the step whose build code change the compare with the result `code equal` used. The chip
  // then has the mark.
  function markChip(category, compare, buildCode) {
    if (!category && !compare) return null;
    const text = [category, compare].filter(Boolean).map(nameOf).join(' · ');
    return h('span', { class: 'chip cmp-' + (compare || 'none') }, text + (buildCode != null ? ' (with the build code of step ' + buildCode + ')' : ''));
  }

  // The text parts of one derived fact (design 22.5, 35): the text of the change with the
  // category and the compare result, then the details.
  function factParts(fact) {
    const parts = ['step ' + fact.step + ': ' + fact.id + ' ' + (fact.status || 'derived') + ': ' + flatText(fact.description) + ' [' + fact.label + ']' + (fact.mark || '')];
    for (const group of fact.sites || []) if (!fact.description.startsWith(group.edit + ' in ') && !folds(fact, group)) parts.push(group.sites.length + ' site(s): ' + flatText(group.edit));
    // Design 35.5: the mismatch mark.
    if (fact.mismatch) parts.push(MISMATCH + (fact.affected && fact.affected.length ? ': ' + (fact.affected.length <= 8 ? fact.affected.join(', ') : affectedText(fact.affected)) : ''));
    else if (fact.affected && fact.affected.length) parts.push(affectedText(fact.affected) + (fact.other_edits ? ' (with ' + fact.other_edits + (fact.other_edits === 1 ? ' other edit' : ' other edits') + ' of this body)' : ''));
    // Design 36.3: a public API change.
    if (fact.api_change) parts.push('! public API: the compare does not cover the code of a different crate');
    // Design 36.5: a changed body with `unsafe` code.
    if (fact.unsafe_code) parts.push('! unsafe code: the changed body has an `unsafe` block');
    if (fact.note) parts.push('note: ' + fact.note + (fact.part_mark || ''));
    if (!fact.spotlight_why && fact.reason) parts.push('note: no spotlight; the agent gave a reason: ' + quoted(fact.reason));
    if (fact.spotlight_why) parts.push('spotlight: ' + fact.spotlight_why + '; reason' + (fact.reason_key ? ' (key `' + fact.reason_key + '`)' : '') + ': ' + (fact.reason ? quoted(fact.reason) : 'MISSING'));
    return parts;
  }

  // Design 58.9: the comments of the changed item that show with a fact, as a text block.
  const commentLines = (fact) => (fact.comment_lines && fact.comment_lines.length ? h('pre', { class: 'comments' }, fact.comment_lines.join('\n')) : null);

  // The filter of the fact lists (design 35.7): a category, a compare result, or both.
  const shown = (fact) => (!state.factFilter.category || fact.category === state.factFilter.category) && (!state.factFilter.compare || fact.compare === state.factFilter.compare);
  // The order of the facts in a list (design 35.7). The sort is stable.
  const ordered = (facts) => facts.filter(shown).sort((a, b) => a.order - b.order);

  // Shows `⟦old⟧→⟦new⟧` parts as a deletion and an insertion.
  function diffText(text) {
    const out = [];
    const pattern = /⟦([^⟧]*)⟧→⟦([^⟧]*)⟧/g;
    let last = 0;
    let match;
    while ((match = pattern.exec(text)) !== null) {
      if (match.index > last) out.push(text.slice(last, match.index));
      if (match[1]) out.push(h('del', { class: 'd' }, match[1]));
      out.push('→');
      if (match[2]) out.push(h('ins', { class: 'd' }, match[2]));
      last = pattern.lastIndex;
    }
    if (last < text.length) out.push(text.slice(last));
    return out;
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
    factFilter: { category: '', compare: '' },
    intentStep: '',
    intentMode: 'diff',
    openGroups: null,
    openSubgroups: {},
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

  // The steps of a group for its title (C11): the groups are sorted by risk, so the title gives
  // the order of the work, for example "steps 4–5".
  function stepsLabel(steps) {
    const sorted = [...(steps || [])].sort((a, b) => a - b);
    if (!sorted.length) return 'no steps';
    if (sorted.length === 1) return 'step ' + sorted[0];
    const first = sorted[0], last = sorted[sorted.length - 1];
    if (last - first + 1 === sorted.length) return 'steps ' + first + '–' + last;
    return 'steps ' + sorted.join(', ');
  }

  function riskDots(level) {
    const dots = [];
    for (let i = 0; i < 3; i++) dots.push(h('span', { class: i < level ? 'on' : 'off' }, i < level ? '●' : '○'));
    return dots;
  }

  function signed(value) {
    if (value === null || value === undefined) return null;
    if (value > 0) return '+' + value;
    if (value < 0) return '−' + Math.abs(value);
    return '±0';
  }

  function reviewBox(target, checked, label) {
    const input = h('input', { type: 'checkbox', checked: checked || undefined, 'aria-label': 'Reviewed: ' + target });
    input.addEventListener('click', (event) => event.stopPropagation());
    input.addEventListener('change', () => {
      setReviewed(target, input.checked).catch((error) => {
        input.checked = !input.checked;
        fail(error);
      });
    });
    return h('label', { class: 'review-box', onclick: (event) => event.stopPropagation() }, input, label || 'reviewed');
  }

  async function setReviewed(target, reviewed) {
    await api('/api/review/' + enc(target), { method: reviewed ? 'POST' : 'DELETE' });
    await loadChangeset();
    if (!$('#panel').hidden && $('#panel').dataset.node) openPanel($('#panel').dataset.node, true);
  }

  function renderChangeset() {
    const cs = state.changeset;
    const root = clear($('#view-changeset'));
    if (!cs) return;
    const c = cs.counts;
    const facts = [
      h('b', null, cs.group_count), ' groups · ',
      h('b', null, cs.step_count), ' steps · ',
      h('b', null, c.claims), ' claims · ',
      cs.fact_counts.text, ' · API: ',
      h('b', null, cs.api_level),
    ];
    if (cs.panic_delta !== null && cs.panic_delta !== undefined) facts.push(' · panics ', h('b', null, signed(cs.panic_delta)));
    root.appendChild(
      h('div', { class: 'cs-head' },
        h('h1', null, 'Change set'),
        h('span', { class: 'chip ' + (cs.accepted ? 'ok' : cs.not_complete ? 'warn' : 'bad') }, cs.accepted ? 'accepted' : cs.not_complete ? 'not complete' : 'rejected'),
        h('span', { class: 'facts' }, facts),
        h('span', { class: 'facts' },
          c.verified, ' verified', c.marked_text || '',
          c.partial ? ' · ' + c.partial + ' partial' + (c.partial_marked_text || '') : '',
          c.refuted ? ' · ' + c.refuted + ' refuted' : '',
          c.empty ? ' · ' + c.empty + ' empty' : '',
          c.malformed ? ' · ' + c.malformed + ' malformed' : '',
          c.pending ? ' · ' + c.pending + ' pending' : '',
          c.not_checked ? ' · ' + c.not_checked + ' not checked' : '',
          c.uncovered ? ' · ' + c.uncovered + ' uncovered' : ''),
        h('span', { class: 'progress' }, c.reviewed + ' / ' + c.claims + ' claims reviewed'),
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
    if (cs.lines_text) root.appendChild(h('p', { class: 'facts lines' }, cs.lines_text));
    // [R152-5] The review by statement comes first: each statement with its lines and its judgment.
    if (cs.statements && cs.statements.length) root.appendChild(renderStatements(cs.statements, cs.review_notes, cs.projects));
    if (cs.facts && cs.facts.length) {
      // Design 35.6: the scope of each compare result, the count of each category, and the
      // filters of the fact lists.
      if (!(cs.notices || []).includes(CONFIG_SCOPE)) root.appendChild(h('p', { class: 'facts config-scope' }, CONFIG_SCOPE));
      const select = (key, rows) => h('select', { class: 'fact-filter', title: 'Show only the facts with this ' + (key === 'category' ? 'category' : 'compare result'), onchange: (event) => { state.factFilter[key] = event.target.value; renderChangeset(); } },
        h('option', { value: '' }, key === 'category' ? 'each category' : 'each compare result'),
        rows.map((row) => h('option', { value: row.name.replace(/ /g, '_'), selected: state.factFilter[key] === row.name.replace(/ /g, '_') || undefined }, row.name + ' (' + row.count + ')')));
      root.appendChild(h('p', { class: 'facts fact-filters' }, 'Facts by category: ', cs.fact_counts.category.map((row) => row.count + ' ' + row.name).join(' · '), ' · show ', select('category', cs.fact_counts.category), ' ', select('compare', cs.fact_counts.compare)));
    }
    if (cs.facts && cs.facts.length) {
      // The derived facts (design 22.5): Semilla computed them from the diff; no claim exists.
      const items = ordered(cs.facts).map((fact) => {
        const parts = factParts(fact);
        // A build code change says so (design 28.3). The server puts it first in its step.
        const first = fact.build_code_change ? h('b', null, BUILD_CODE_SECTION + ': ') : null;
        return h('li', { class: fact.spotlight || fact.mismatch ? 'warning fact' : 'fact' }, '◆ ', first, parts.join('; '), fact.content ? h('pre', { class: 'diff' }, fact.content) : null, commentLines(fact));
      });
      if (cs.gap_line) root.appendChild(h('p', { class: 'facts' }, cs.gap_line));
      // Design 58.8: the count of the comments of the changed items that have no edit.
      if (cs.comment_line) root.appendChild(h('p', { class: 'facts' }, cs.comment_line));
      root.appendChild(h('h3', {}, 'Derived facts'));
      root.appendChild(h('ul', { class: 'messages facts' }, items));
    }

    if (state.openGroups === null) {
      // At the start, open the first group that is not reviewed.
      const first = cs.groups.find((group) => !group.reviewed);
      state.openGroups = new Set(first ? [first.id] : []);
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

  function renderGroup(group) {
    const details = h('details', { class: 'group' + (group.reviewed ? ' reviewed' : ''), open: state.openGroups.has(group.id) || undefined });
    details.addEventListener('toggle', () => {
      if (details.open) state.openGroups.add(group.id);
      else state.openGroups.delete(group.id);
    });
    const strip = group.subgroups.map((sub) => sub.role_label + (sub.claims.length > 1 ? ' (' + sub.claims.length + ')' : '')).join(' · ');
    const right = [];
    if (group.all_equal) right.push(h('span', { class: 'chip' }, 'each fact: code equal or no code' + (group.mark || '')));
    if (group.counts.uncovered) right.push(h('span', { class: 'chip bad' }, group.counts.uncovered + ' uncovered'));
    const failed = group.counts.claims - group.counts.verified - (group.counts.partial || 0);
    if (failed) right.push(h('span', { class: 'chip warn' }, failed + ' not verified'));
    if (group.panic_delta) right.push(h('span', { class: 'chip' }, 'panics ' + signed(group.panic_delta)));
    right.push(h('span', { class: 'chip' }, group.counts.reviewed + '/' + group.counts.claims));
    right.push(reviewBox(group.id, group.reviewed, 'group reviewed'));
    details.appendChild(
      h('summary', null,
        h('span', { class: 'twisty' }),
        h('span', { class: 'gid' }, group.id),
        h('span', { class: 'steps' }, stepsLabel(group.steps)),
        h('span', { class: 'kind' }, group.kind + (group.kind_mark || '')),
        h('span', { class: 'title' }, group.synthetic ? group.title : quoted(group.title)),
        h('span', { class: 'risk', title: 'risk: ' + (group.risk_reasons.join(', ') || 'none') }, 'risk ', riskDots(group.risk)),
        group.synthetic ? h('span', { class: 'chip warn' }, 'made by the UI') : null,
        h('span', { class: 'right' }, right),
        h('span', { class: 'sub-strip' }, strip),
      ),
    );
    const body = h('div', { class: 'body' });
    if (group.why) body.appendChild(h('p', { class: 'why' }, group.synthetic ? group.why : quoted(group.why)));
    const facts = ['steps ' + group.steps.join(', ')];
    if (group.depends_on.length) facts.push('comes after ' + group.depends_on.join(', '));
    if (group.risk_reasons.length) facts.push('risk: ' + group.risk_reasons.join(', '));
    body.appendChild(h('p', { class: 'why' }, facts.join(' · ')));
    if (group.split_hint) body.appendChild(h('p', { class: 'hint' }, '⚠ ', group.split_hint));
    // The derived facts of the steps of the group (design 22.5): as visible as its claims.
    // The build code changes come first, each with its diff (design 28.3).
    const allFacts = ordered((state.changeset.facts || []).filter((fact) => group.steps.includes(fact.step)));
    const factList = (title, facts) => {
      if (!facts.length) return;
      body.appendChild(h('h4', {}, title + ' (' + facts.length + ')'));
      body.appendChild(h('ul', { class: 'messages facts' }, facts.map((fact) => {
        const parts = factParts(fact);
        return h('li', { class: fact.spotlight || fact.mismatch ? 'warning fact' : 'fact' }, '◆ ', parts.join('; '), fact.content ? h('pre', { class: 'diff' }, fact.content) : null, commentLines(fact));
      })));
    };
    factList('Build code changes: read these changes first', allFacts.filter((fact) => fact.build_code_change));
    // Design 54.5: the facts of the agent with the check results, then the items that are not
    // stated, then the facts of Semilla. The origin of each fact is in its line.
    const agent = (state.changeset.agent || []).filter((view) => group.steps.includes(view.step));
    const agentFacts = agent.flatMap((view) => view.facts.map((fact) => ({ step: view.step, fact })));
    if (agentFacts.length) {
      body.appendChild(h('h4', {}, 'Facts of the agent (' + agentFacts.length + '): Semilla checks each fact against the edit, not the sentence of a `change`, not the behavior after a `rewrite`'));
      body.appendChild(h('ul', { class: 'messages facts' }, agentFacts.map(({ step, fact }) => {
        const lines = [].concat(fact.places && fact.places.length ? ['places: ' + fact.places.join(', ')] : [], fact.facts && fact.facts.length ? ['states: ' + fact.facts.join(', ')] : [], fact.partial && fact.partial.length ? ['a part of: ' + fact.partial.join(', ')] : [], fact.notes || []);
        const sentences = (fact.sentences || []).map((text) => ' ' + quoted(text)).join('');
        return h('li', { class: fact.holds ? 'fact' : 'warning fact' }, (fact.holds ? '✓ ' : '✗ ') + 'step ' + step + ': ' + fact.id + ' ' + fact.kind + ': ' + fact.text + sentences + ' (' + fact.result + ')', lines.map((line) => h('div', { class: 'why' }, line)));
      })));
    }
    const gaps = agent.flatMap((view) => view.gaps.map((gap) => ({ step: view.step, gap })));
    if (gaps.length) {
      body.appendChild(h('h4', {}, 'Not stated (' + gaps.length + '): can change the behavior of existing code, and no fact of the agent states it'));
      body.appendChild(h('ul', { class: 'messages facts' }, gaps.map(({ step, gap }) =>
        h('li', { class: 'fact' }, '? step ' + step + ': ' + gap.places.length + (gap.places.length === 1 ? ' place: ' : ' places: ') + gap.text + ' (' + gap.facts.join(', ') + ')', h('div', { class: 'why' }, 'in: ' + gap.items.join(', '))))));
    } else if (agentFacts.length) {
      // Design 54.14: a group with a fact of the agent always has the count line.
      body.appendChild(h('p', { class: 'facts' }, 'not stated: 0 item(s)'));
    }
    factList('Derived facts', allFacts.filter((fact) => !fact.build_code_change));
    if (group.uncovered.length) {
      body.appendChild(
        h('ul', { class: 'uncovered-list' },
          group.uncovered.map((item) =>
            h('li', null,
              h('b', null, '✗ uncovered '),
              item.at ? h('a', { class: 'mono', href: '#/node/' + enc(item.at), onclick: (event) => { event.preventDefault(); openPanel(item.at); } }, item.at) : item.file || '',
              ' (', item.view, ', step ', item.step, ') ',
              h('span', { class: 'mono' }, item.description),
              item.hint ? h('div', { class: 'hint-text' }, 'hint: ', item.hint) : null,
            ),
          ),
        ),
      );
    }
    for (const sub of group.subgroups) body.appendChild(renderSubgroup(sub));
    details.appendChild(body);
    return details;
  }

  function renderSubgroup(sub) {
    const known = Object.prototype.hasOwnProperty.call(state.openSubgroups, sub.id);
    const open = known ? state.openSubgroups[sub.id] : !sub.folded;
    const details = h('details', { class: 'subgroup' + (sub.reviewed ? ' reviewed' : ''), open: open || undefined });
    details.addEventListener('toggle', () => { state.openSubgroups[sub.id] = details.open; });
    const right = [];
    for (const badge of sub.badges) right.push(h('span', { class: 'chip' }, badge));
    if (sub.counts.pending) right.push(h('span', { class: 'chip' }, sub.counts.pending + ' pending'));
    const bad = sub.counts.refuted + sub.counts.empty + sub.counts.malformed;
    if (bad) right.push(h('span', { class: 'chip bad' }, bad + ' failed'));
    right.push(reviewBox(sub.id, sub.reviewed));
    details.appendChild(
      h('summary', null,
        h('span', { class: 'twisty' }),
        h('span', { class: 'role' }, sub.role_label),
        h('span', { class: 'stitle' }, sub.title),
        sub.edited ? h('span', { class: 'chip edited', title: 'The agent changed the engine suggestion.' }, 'edited by agent') : null,
        sub.synthetic ? h('span', { class: 'chip warn' }, 'made by the UI') : null,
        sub.new_claims.length
          ? h('span', { class: 'chip new', title: 'The engine added these claims after the agent edited the subgroup: ' + sub.new_claims.join(', ') }, sub.new_claims.length + ' new')
          : null,
        sub.folded ? h('span', { class: 'note' }, '(folded) ' + sub.claims.length + ' claim' + (sub.claims.length === 1 ? '' : 's')) : null,
        h('span', { class: 'right' }, right),
      ),
    );
    if (sub.locations.length) details.appendChild(h('div', { class: 'locations' }, sub.locations.join(' · ')));
    if (sub.why) details.appendChild(h('div', { class: 'fold-reason' }, sub.why));
    if (sub.label_mismatch) details.appendChild(h('div', { class: 'mismatch' }, '⚠ ', sub.label_mismatch));
    details.appendChild(h('div', { class: 'fold-reason' }, (sub.folded ? 'Folded: ' : 'Open: ') + sub.fold_reason));
    details.appendChild(h('table', { class: 'claims' }, h('tbody', null, sub.claims.map(renderClaim))));
    return details;
  }

  function renderClaim(claim) {
    const result = claim.result || {};
    const details = [];
    if (result.proof) details.push(h('div', { class: 'detail' }, 'proof: ', result.proof));
    if (result.reason) details.push(h('div', { class: 'detail' }, claim.status, ': ', result.reason));
    if (result.effect) details.push(h('div', { class: 'detail' }, 'effect hint: ', result.effect, result.witness ? ' (for example ' + result.witness + ')' : ''));
    if (result.hint) details.push(h('div', { class: 'detail hint' }, 'hint: ', result.hint));
    if (claim.review === 'changed') details.push(h('div', { class: 'detail hint' }, 'The claim changed after the review.'));
    let ba = null;
    if (claim.property) {
      // A property claim states a checked fact; it changes no code.
      if (result.after) details.push(h('div', { class: 'detail' }, 'checked: ', result.after));
    } else if (result.before || result.after) {
      ba = h('div', { class: 'ba' },
        result.before ? h('del', { class: 'd' }, result.before) : null,
        result.before && result.after ? ' → ' : null,
        result.after ? h('ins', { class: 'd' }, result.after) : null);
    }
    const anchor = claim.at
      ? h('span', { class: 'anchor', title: claim.at, onclick: () => openPanel(claim.at) }, shortId(claim.at))
      : h('span', { class: 'anchor' }, claim.args && claim.args.file ? claim.args.file : '');
    return h('tr', null,
      h('td', { class: 'icon ' + claim.status, title: claim.status }, STATUS_ICONS[claim.status] || '·'),
      h('td', null,
        h('span', { class: 'op' }, claim.op), ' ', anchor, ' ', markChip(claim.category, null, claim.mark && claim.result ? claim.result.build_code : null),
        // The mark of a claim with no category (I6).
        !claim.category && claim.mark ? h('span', { class: 'chip' }, claim.mark.trim()) : null,
        claim.new_in_subgroup ? [' ', h('span', { class: 'chip new', title: 'The engine added this claim after the agent edited the subgroup.' }, 'new')] : null,
        h('div', { class: 'text' }, claim.summary),
        ba, details),
      h('td', { class: 'actions' },
        h('span', { class: 'mono note' }, claim.id), ' ',
        reviewBox(claim.id, claim.review === 'reviewed', '')),
    );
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
      h('span', { class: 'label', title: node.id, onclick: (event) => { event.preventDefault(); openPanel(node.id); } }, diffText(node.label)),
      node.diff ? h('span', { class: 'diff' }, diffText(node.diff)) : null,
      markChip(node.category, node.compare, node.build_code),
      node.summary ? h('span', { class: 'summary' }, node.summary) : null,
      (node.claims || []).length ? h('span', { class: 'claim-ref' }, node.claims.join(' ')) : null,
      (node.steps || []).length ? h('span', { class: 'summary' }, (node.steps.length === 1 ? 'step ' : 'steps ') + node.steps.join(', ')) : null,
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

  async function openPanel(id, keepScroll) {
    const panel = $('#panel');
    const body = $('#panel-body');
    const scroll = panel.scrollTop;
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
      h('div', { class: 'note' }, info.kind, info.status ? ' · ' + info.status : '', ' · module ', info.module, info.file ? ' · file ' + info.file : '', ' ', markChip(info.category, info.compare, info.build_code)),
    );
    const actions = [];
    if (info.parent) actions.push(h('button', { type: 'button', onclick: () => openPanel(info.parent) }, 'Parent'));
    if (actions.length) body.appendChild(h('div', { class: 'actions' }, actions));
    if (info.tree && (info.tree.diff || info.tree.summary)) {
      body.appendChild(h('div', null, info.tree.diff ? h('span', { class: 'diff mono' }, diffText(info.tree.diff)) : null, ' ', info.tree.summary ? h('span', { class: 'note' }, info.tree.summary) : null));
    }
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
    if (info.claims.length) {
      body.appendChild(h('h3', null, 'Claims'));
      body.appendChild(h('table', { class: 'claims' }, h('tbody', null, info.claims.map(renderClaim))));
    }
    body.appendChild(h('h3', null, 'Source'));
    const beforeText = before ? before.text : null;
    const afterText = after ? after.text : null;
    if (before && before.from !== 'sources' && before.key) {
      body.appendChild(h('p', { class: 'source-note' }, 'From ', before.from === 'claim' ? 'claim ' + before.claim : before.key, '.'));
    }
    append(body, [sourceBlock(beforeText, afterText)]);
    if (keepScroll) panel.scrollTop = scroll;
    else panel.scrollTop = 0;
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
          h('span', null, h('b', null, hit.label), ' ', markChip(hit.category, hit.compare, hit.build_code)),
          h('span', { class: 'meta' }, hit.kind, hit.claims.length ? ' · ' + hit.claims.join(' ') : '', hit.matched.length ? ' · ' + hit.matched.join(', ') : ''),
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
