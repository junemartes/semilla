// The hosted review asks for one pinned file at a time. Its syntax is
// indexed by parent so only the open branches require DOM elements.
'use strict';
(function () {
  const cache = new Map();
  // The files with a syntax tree.
  const parsed = /\.(rs|[cm]?[jt]s|[jt]sx|pyi?)$/i;
  async function load(url) {
    if (!cache.has(url)) {
      if (cache.size >= 6) cache.delete(cache.keys().next().value);
      const request = fetch(url).then(async response => {
        if (!response.ok) throw new Error('Source unavailable for this revision.');
        const { text, nodes } = await response.json();
        const bytes = new TextEncoder().encode(text), decoder = new TextDecoder();
        const source = (n, size) => decoder.decode(bytes.subarray(n.start, size ? Math.min(n.start + size, n.end) : n.end));
        nodes.forEach((n, i) => {
          if (n.parent !== null) (nodes[n.parent].children ||= []).push(i);
        });
        return { text, source, nodes };
      }).catch(e => { cache.delete(url); throw e; });
      cache.set(url, request);
    }
    return cache.get(url);
  }

  window.syntaxSource = (side, file) => load('/syntax/' + encodeURIComponent(document.body.dataset.intentKey) +
    '/' + side + '?file=' + encodeURIComponent(file));

  window.syntaxInspector = function (host, item, h) {
    const key = document.body.dataset.intentKey;
    if (!key) return;
    const slot = h('div', { class: 'st-content' });
    const pane = h('details', { class: 'st-panel' }, h('summary', {}, 'Syntax tree & source'), slot);
    const sides = [['new', 'After'], ['old', 'Before']].filter(([side]) => item[side] && parsed.test(item[side].file));
    if (!sides.length) return;
    let generation = 0;
    async function open(side) {
      const current = ++generation, s = item[side];
      slot.replaceChildren('Loading ' + s.file + '…');
      try {
        const { nodes, source } = await window.syntaxSource(side, s.file);
        if (!pane.open || generation !== current) return;
        const expected = { field: 'record_field', type: 'type_alias', mod: 'module' }[s.kind] || s.kind;
        const match = nodes.findIndex(n => n.start === s.start && !n.token &&
          (n.kind.toLowerCase() === expected || (s.kind === 'field' && n.kind === 'TUPLE_FIELD')));
        const tree = h('div', { class: 'st-tree' }), code = h('pre', { class: 'st-code' });
        const trivia = h('input', { type: 'checkbox' });
        const tabs = sides.map(([id, name]) => h('button', { type: 'button', 'aria-pressed': String(id === side), onclick: () => open(id) }, name));
        const trail = h('div', { class: 'sg-refs' });
        slot.replaceChildren(h('div', { class: 'sg-tools' }, tabs, h('label', {}, trivia, ' Whitespace')),
          h('code', {}, s.file), trail, h('div', { class: 'st-split' }, tree, code));
        function show(n) {
          code.textContent = source(n);
          code.scrollTop = 0;
        }
        function branch(i, expanded) {
          const n = nodes[i];
          const row = h('details', { open: expanded });
          const text = source(n, 96).trim().replace(/\s+/g, ' ');
          const summary = h('summary', { onclick: () => show(n) }, h('b', {}, n.kind), ' ', text);
          row.append(summary);
          if (!n.children) return h('button', { class: 'st-token', type: 'button', onclick: () => show(n) },
            h('b', {}, n.kind), ' ', text || JSON.stringify(source(n, 32)));
          row.ontoggle = () => {
            if (!row.open || row.children.length > 1) return;
            const children = n.children.filter(id => trivia.checked || nodes[id].kind !== 'WHITESPACE');
            let offset = 0;
            const more = h('button', { type: 'button', onclick: append }, 'Show more');
            function append() {
              more.remove();
              row.append(...children.slice(offset, offset + 80).map(id => branch(id, false)));
              offset += 80;
              if (offset < children.length) row.append(more);
            }
            append();
          };
          return row;
        }
        function focus(id) {
          const trailItems = [];
          for (let i = id; i !== null; i = nodes[i].parent) {
            const here = i;
            trailItems.unshift(h('button', { type: 'button', onclick: () => focus(here) }, nodes[i].kind));
          }
          if (match >= 0 && id !== match) trailItems.push(h('button', { type: 'button', onclick: () => focus(match) }, 'Selected object'));
          trail.replaceChildren(...trailItems);
          tree.replaceChildren(branch(id, true));
          trivia.onchange = () => focus(id);
          show(nodes[id]);
        }
        focus(match < 0 ? 0 : match);
      } catch (e) {
        if (generation === current) slot.textContent = e.message;
      }
    }
    pane.ontoggle = () => { if (pane.open) open(sides[0][0]); else slot.replaceChildren(); };
    host.append(pane);
  };
})();
