// A checked statement can visit the same file several times. Keep the review's
// place boundaries even when the code there was folded into an earlier place.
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
    let fn;
    for (let item = owner; item; item = items.get(item.parent)) {
      names.unshift(item.name);
      fn ||= item.function;
    }
    const label = (old ? 'Before' : 'After') + ' L' + first + (first === last ? '' : '–' + last);
    return { ...range, owner: names.join(' › '), label, fn };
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

  function group(st, project) {
    const starts = [];
    st.lines.forEach((row, i) => { if (row.kind === 'place') starts.push(i); });
    if (starts.length < 2) return st;
    const checked = new Map();
    let removed = false;
    for (const row of st.lines) {
      if (row.kind === 'place') removed = row.side === 'old';
      if (row.kind === 'code') checked.set(oldSide(row, removed) + '/' + row.line + '/' + row.file, row.text);
    }
    const places = starts.map((start, i) => {
      const heading = st.lines[start];
      const lines = st.lines.slice(start + 1, starts[i + 1]);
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
      return { number: i + 1, heading, sites, lines };
    });
    return { ...st, intro: st.lines.slice(0, starts[0]), places };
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
      const marks = row.marks?.length > 1 && row.marks.map(id => '[' + id + ']').join('');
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
      bar, title(place, h), controls, code);
  }
  window.reviewPlaces = { group, title, card };
})();
