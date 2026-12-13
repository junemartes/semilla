// Group nearby edits within a function. Keep unrelated locations separate
// even when their file, line numbers or printed text match.
'use strict';
(function () {
  const indexes = new WeakMap();
  const sources = new WeakMap();
  function declarations(project, old, file) {
    if (!project?.items) return;
    if (!indexes.has(project)) indexes.set(project, new Map());
    const index = indexes.get(project);
    if (!index.has(old)) {
      const files = new Map();
      for (const entry of project.items) {
        const site = old ? entry.old || (entry.status === 'same' && entry.new) : entry.new;
        if (!site) continue;
        if (!files.has(site.file)) files.set(site.file, new Map());
        files.get(site.file).set(site.id, site);
      }
      index.set(old, files);
    }
    return index.get(old).get(file);
  }

  function locate(range, project) {
    const { old, file, first, last } = range;
    const items = declarations(project, old, file);
    let owner;
    for (const item of items?.values() || []) {
      if ((item.function?.first || item.line) > first || item.end < last) continue;
      if (!owner || item.end - item.line < owner.end - owner.line) owner = item;
    }
    const names = [];
    let fn, method;
    for (let item = owner; item; item = items.get(item.parent)) {
      if (!fn && item.function) {
        names.length = 0;
        method = item.id;
      }
      names.unshift(item.name);
      fn ||= item.function;
    }
    const label = rangeLabel(old, first, last);
    return { ...range, owner: names.join(' › '), label, fn, method };
  }

  // Older reports have code coordinates but no separate ranges on the heading.
  const oldSide = (row, removed) => row.side === 'old' || (row.side === 'both' && removed);
  function ranges(lines, removed) {
    const sites = new Map();
    for (const row of lines) {
      if (row.kind !== 'code' || !row.file || !row.line) continue;
      const old = oldSide(row, removed), key = old + '/' + row.file;
      if (!sites.has(key)) sites.set(key, { old, file: row.file, first: row.line, last: row.line });
      const range = sites.get(key);
      range.first = Math.min(row.line, range.first);
      range.last = Math.max(row.line, range.last);
    }
    return [...sites.values()];
  }

  // Prefer a complete function. For declarations and older reports, use
  // only contiguous lines actually present on this side of this statement.
  function context(site, checked) {
    const { fn, file, old, first, last } = site;
    if (fn) {
      if (!sources.has(fn)) sources.set(fn, fn.text.split(/\r?\n/));
      const text = sources.get(fn);
      return { first: fn.first, last: fn.first + text.length - 1, line: n => text[n - fn.first] };
    }
    const line = n => checked.get(old + '/' + n + '/' + file);
    let start = first, end = last;
    while (start > first - 8 && line(start - 1) != null) start--;
    while (end < last + 8 && line(end + 1) != null) end++;
    if (start < first || end > last) return { first: start, last: end, line };
  }

  // Combine locations only where both source windows touch. A deletion can
  // adjoin a replacement on its old side and an insertion on its new side.
  function join(a, b) {
    if (!a || !b || !a.sites.length || !b.sites.length) return;
    if ([a, b].some(p => p.lines.some(l => !['code', 'gap'].includes(l.kind)) ||
        /^(moved|copied) /.test(p.heading.text))) return;
    const shared = [];
    for (const left of a.sites) {
      const right = b.sites.find(site => site.old === left.old);
      if (!right) continue;
      if (left.file !== right.file || !left.fn || left.fn !== right.fn ||
          right.first > left.last + 5 || left.first > right.last + 5) return;
      shared.push([left, right]);
    }
    if (!shared.length) return;
    const reverse = shared.every(([l, r]) => r.first <= l.first);
    if (!reverse && shared.some(([l, r]) => r.first < l.first)) return;
    const [first, second] = reverse ? [b, a] : [a, b];
    const sites = [...first.sites];
    for (const site of second.sites) {
      const i = sites.findIndex(s => s.old === site.old);
      if (i < 0) sites.push(site);
      else {
        const last = Math.max(sites[i].last, site.last);
        sites[i] = { ...sites[i], last, label: rangeLabel(site.old, sites[i].first, last) };
      }
    }
    sites.sort((l, r) => Number(r.old) - Number(l.old));
    const [l, r] = shared.at(-1);
    const [from, to] = reverse ? [r, l] : [l, r];
    const lines = first.lines.slice();
    for (let n = from.last + 1; n < to.first; n++) {
      const text = from.context.line(n);
      if (text == null) return;
      lines.push({ kind: 'code', side: 'both', contextOld: from.old, file: from.file, line: n, text });
    }
    const rows = mergeLines(lines.concat(second.lines));
    if (!rows) return;
    return { sites, heading: { ...first.heading, sites }, lines: rows, number: a.number };
  }

  // Context from one statement can be the edit of the next. Keep its
  // checked text once and take the union of the highlighted byte ranges.
  function mergeLines(lines) {
    const seen = new Map();
    const merged = [];
    for (const row of lines) {
      if (row.kind !== 'code') { merged.push(row); continue; }
      const key = (row.contextOld || row.side === 'old') + '/' + row.line + '/' + row.file;
      const at = seen.get(key);
      if (at == null) {
        seen.set(key, merged.length);
        merged.push(row);
        continue;
      }
      const prev = merged[at];
      if (prev.text !== row.text) return;
      if (row.side === 'both') continue;
      if (prev.side === 'both') { merged[at] = row; continue; }
      const changed = [];
      if (prev.changed?.length && row.changed?.length) {
        for (const [lo, hi] of [...prev.changed, ...row.changed].sort((a, b) => a[0] - b[0])) {
          const last = changed.at(-1);
          if (last && last[1] >= lo) last[1] = Math.max(hi, last[1]);
          else changed.push([lo, hi]);
        }
      }
      merged[at] = { ...prev, changed, marks: [...new Set([...(prev.marks || []), ...(row.marks || [])])] };
    }
    // When the second edit fills a hole in the first, the printed order
    // can go backwards. Keep each side in source order within that diff.
    const side = row => row.contextOld || row.side === 'old';
    const before = merged.filter(side), after = merged.filter(row => !side(row));
    const backwards = rows => rows.some((row, i) => i && row.line < rows[i - 1].line);
    const order = (x, y) => x.line - y.line;
    const rows = backwards(before) || backwards(after)
      ? before.sort(order).concat(after.sort(order)) : merged;
    return rows;
  }

  // A repeated one-line rewrite has no printed code. Reuse an edit only
  // when the checked text agrees with the indexed source on both sides.
  function repeated(place, examples) {
    if (place.lines.length !== 1 || place.lines[0].kind !== 'same' || place.sites.length !== 2) return place;
    const lines = place.sites.map(site => {
      if (!site.fn || site.first !== site.last) return;
      const text = site.context.line(site.first);
      const row = examples.find(l => l.side === (site.old ? 'old' : 'new') && l.text === text);
      if (row) return { ...row, file: site.file, line: site.first };
    });
    return lines.every(Boolean) ? { ...place, lines } : place;
  }

  function rangeLabel(old, first, last) {
    return (old ? 'Before' : 'After') + ' L' + first + (first === last ? '' : '–' + last);
  }

  function members(st) { return st.members || [st]; }
  const numbers = st => members(st).map(s => '[' + s.number + ']').join(' ');

  // The checked statement list stays intact for filtering and ownership.
  // The two review views share a display list and a single diff per region.
  function sections(shown) {
    const result = [];
    const region = row => row.region || (row.places?.length === 1 && row.places[0]);
    for (let st of shown) {
      while (result.length) {
        const prev = result.at(-1);
        if (prev.step !== st.step || prev.intent_step !== st.intent_step || prev.new_file ||
            st.new_file || prev.intro?.length || st.intro?.length) break;
        const match = join(region(prev), region(st));
        if (!match) break;
        result.pop();
        const items = [...members(prev), ...members(st)];
        match.lines = match.lines.map(row => row.side === 'old' || row.side === 'new' ? { ...row, grouped: true } : row);
        st = {
          ...items[0], members: items, places: [match], region: match, intro: [], lines: match.lines,
          head: match.sites.at(-1).owner, counts: items.length + ' statements', judgment: '',
          scopes: [], details: [], notes: [], control_flow: items.flatMap(item => item.control_flow || [])
        };
      }
      result.push(st);
    }
    return result;
  }

  // One selector can drive both views when the checked locations and
  // methods correspond one-to-one. Keep separate links for ambiguous sites.
  function pairedMethods(places, methods) {
    if (!places || places.length < 2 || places.length !== methods.length) return;
    const key = (old, file, item) => old + '/' + item + '/' + file;
    const owners = new Map();
    for (const method of methods) {
      const { old, new: next } = method.entry;
      if (old) owners.set(key(true, old.file, old.item), method);
      if (next) owners.set(key(false, next.file, next.item), method);
    }
    const matches = places.map(place => {
      const found = new Set(place.sites.map(s => owners.get(key(s.old, s.file, s.method))).filter(Boolean));
      if (found.size === 1) return [...found][0];
    });
    if (!matches.includes(undefined) && new Set(matches).size === places.length) return matches;
  }

  // The checked review counts source lines, independently of method graphs.
  // A file move can own no lines, and another statement can own a move's text.
  function sourceSummary(st) {
    const labels = [];
    const counts = st.counts || '';
    if (/^file\s+"(?:[^"\\]|\\.)*"\s*=>\s*"/.test(st.head)) labels.push('File moved');
    for (const [verb, past] of [['move', 'Moved'], ['copy', 'Copied']]) {
      const transfer = past.toLowerCase();
      if (counts.includes(transfer + ' ')) continue;
      if (st.head?.startsWith(verb + ' ') || st.lines.some(row => row.kind === 'place' && row.text?.startsWith(transfer + ' '))) {
        labels.push(past);
      }
    }
    const verbs = { moved: 'Moved', copied: 'Copied', new: 'Added', removed: 'Removed' };
    for (const part of counts.split(', ')) {
      const [verb, n] = part.split(' ');
      if (verbs[verb]) labels.push(verbs[verb] + ' ' + n + (n === '1' ? ' line' : ' lines'));
      else if (verb === 'changed') labels.push('Lines ' + part.slice(8).split(' ').filter(x => Number(x)).join(' '));
      else if (verb === 'shows') labels.push('Shown here ' + part.slice(6));
      else if (part && part !== 'no own lines') labels.push(part.replace(/^see /, 'See '));
    }
    return labels.join(' · ') || 'No separate line edits';
  }

  function intents(st, h, compact = false) {
    if (!st.members) return;
    return h('div', { class: 'place-intents' }, st.members.map(item =>
      h('div', {}, h('b', {}, '[' + item.number + '] '),
        h('code', {}, compact ? item.head : [...item.scopes, item.head].join(' · ')),
        h('span', { class: 'pf-source' }, ' · ' + sourceSummary(item)),
        !compact && [item.judgment, ...item.details, ...(item.notes || [])].filter(Boolean).map(note => h('p', {}, note)))));
  }

  function group(st, project) {
    const starts = [];
    st.lines.forEach((row, i) => { if (row.kind === 'place') starts.push(i); });
    if (!starts.length) return st;
    const checked = new Map();
    let removed = false;
    for (const row of st.lines) {
      if (row.kind === 'place') removed = row.side === 'old';
      if (row.kind === 'code') checked.set(oldSide(row, removed) + '/' + row.line + '/' + row.file, row.text);
    }
    const places = [];
    starts.forEach((start, i) => {
      const heading = st.lines[start];
      const lines = st.lines.slice(start + 1, starts[i + 1]).map(row =>
        row.side === 'both' && heading.side === 'old' ? { ...row, contextOld: true } : row);
      const printed = ranges(lines, heading.side === 'old');
      const kept = heading.sites?.length > 1 && lines.some(row => row.side === 'both');
      const sites = (heading.sites || printed).map(range => {
        // Use the visible extent even if the heading names a whole method or
        // the block continues past its end. Kept lines carry only new numbers.
        const span = printed.find(row => row.old === range.old && row.file === range.file);
        const site = locate(span && !(range.old && kept) ? span : range, project);
        site.context = context(site, checked);
        return site;
      });
      const place = { number: places.length + 1, heading, sites, lines };
      const merged = join(places.at(-1), repeated(place, st.lines));
      if (merged) places[places.length - 1] = merged;
      else places.push(place);
    });
    const intro = st.lines.slice(0, starts[0]);
    if (starts.length === 1) return { ...st, intro, region: places[0] };
    return { ...st, intro, places };
  }

  function title(place, h) {
    const { sites, heading } = place;
    const movement = /^(moved|copied) /.exec(heading.text)?.[1];
    if (!heading.sites || !sites.some(site => site.owner)) {
      return h('span', { class: 'place-path' }, heading.print,
        !heading.sites && sites.map(site => site.owner && h('strong', {}, site.owner)));
    }
    const together = sites.every(site => site.file === sites[0].file && site.owner === sites[0].owner);
    return (together ? sites.slice(0, 1) : sites).map(site =>
      h('span', { class: 'place-path', title: heading.print },
        h('span', { class: 'place-range' }, movement && movement + ' · ',
          together ? sites.map(item => item.label).join(' → ') : site.label),
        ' ', site.file, site.owner && h('strong', {}, site.owner)));
  }

  // Keep the surrounding source separate from the checked code, with gaps
  // wherever the step filter hides another edit.
  function nearby(site, radius, lines, hidden) {
    const { context, file, first, last, old } = site;
    function excerpt(from, to, kind = 'place-near') {
      const rows = [];
      for (let n = Math.max(context.first, from); n <= Math.min(context.last, to); n++) {
        if (hidden(old, file, n) || context.line(n) == null) {
          if (rows.at(-1)?.kind !== 'gap') rows.push({ kind: 'gap', print: '    …' });
        } else rows.push({ kind, line: n, text: context.line(n) });
      }
      return rows;
    }
    const focus = site.fn && lines.some(line => line.kind === 'same') ? excerpt(first, last, 'place-focus') : [];
    return [...excerpt(first - radius, first - 1), ...lines, ...focus, ...excerpt(last + 1, last + radius)];
  }

  // One gutter for the checked rows and their neighbors. Preserve the byte
  // offsets of the edits by splitting the original text before unindenting it.
  function excerptRows(rows, h, render) {
    const code = row => ['place-near', 'place-focus', 'code'].includes(row.kind);
    const margin = rows.filter(code).reduce((min, row) => {
      const indent = row.text.search(/[^ ]/);
      return indent < 0 ? min : Math.min(min, indent);
    }, 32);
    return rows.map(row => {
      if (!code(row)) return render(row);
      const sign = row.side === 'old' ? '−' : row.side === 'new' ? '+' : '';
      const change = row.side === 'old' ? ' del' : row.side === 'new' ? ' add' : '';
      const parts = window.flowData.fragments({ text: row.text, edits: row.changed }, String);
      if (parts.length) parts[0].text = parts[0].text.slice(margin);
      const marks = (row.marks?.length > 1 || row.grouped && row.marks?.length) && row.marks.map(id => '[' + id + ']').join('');
      return h('div', { class: 'place-row ' + (row.kind === 'code' ? 'line' + change : row.kind),
        title: row.file && (row.side === 'old' ? 'Before ' : 'After ') + row.file + ':' + row.line },
        h('span', { class: 'place-number' }, sign, row.line, marks && h('small', {}, marks)),
        h('span', {}, parts.map(part => part.edit ? h('mark', {}, part.text) : part.text)));
    });
  }

  function card(place, count, lines, hidden, h, render) {
    const { number, sites } = place;
    const step = (label, index) => h('button', { type: 'button', disabled: index < 1 || index > count,
      onclick: event => {
        const statement = event.currentTarget.closest('.statement');
        const target = statement.querySelector('[data-place="' + index + '"]');
        const back = statement.querySelector('.places > .pf-link');
        if (back) target.before(back);
        target.focus({ preventScroll: true });
        (back || target).scrollIntoView({ block: 'start' });
      } }, label);
    const bar = h('div', { class: 'place-bar' }, h('b', {}, 'Place ' + number + ' of ' + count),
      step('Previous', number - 1), step('Next', number + 1));
    const code = h('pre', {});
    const choices = sites.filter(site => site.context);
    let current = choices.at(-1), expanded = false;
    const buttons = choices.length > 1 ? choices.map(site =>
      h('button', { type: 'button', onclick: () => { current = site; update(); } }, site.old ? 'Before' : 'After')) : [];
    const more = h('button', { type: 'button', onclick: () => { expanded = !expanded; update(); } });
    function update() {
      const rows = current ? nearby(current, expanded ? 8 : 2, lines, hidden) : lines;
      code.replaceChildren(...excerptRows(rows, h, render));
      if (!current) return;
      buttons.forEach((button, i) => button.setAttribute('aria-pressed', String(current === choices[i])));
      more.hidden = current.first - current.context.first <= 2 && current.context.last - current.last <= 2;
      more.textContent = expanded ? 'Less context' : 'More context';
    }
    update();
    const controls = current && h('div', { class: 'place-controls' },
      buttons.length ? 'Context' : current.old ? 'Before context' : 'After context', buttons, more);
    return h('section', { class: 'source-place', dataset: { place: number }, tabindex: '-1' },
      count > 1 && bar, title(place, h), controls, code);
  }
  function lines(st) {
    return st.places ? st.intro.concat(st.places.flatMap(p => p.lines)) : st.lines;
  }
  window.reviewPlaces = { sourceSummary, pairedMethods, group, sections, members, numbers, intents, lines, title, card };
})();
