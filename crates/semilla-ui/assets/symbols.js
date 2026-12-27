// Browse symbols in the pinned revision. Byte offsets come from the Rust
// syntax tree. The server converts them to the language server's positions.
'use strict';
(function () {
  const cache = new Map();
  async function resolve(url) {
    if (!cache.has(url)) {
      if (cache.size >= 128) cache.delete(cache.keys().next().value);
      cache.set(url, fetch(url).then(response => {
        if (!response.ok) throw new Error('Analysis unavailable. Try again or use Links for syntax matches.');
        return response.json();
      }).catch(error => { cache.delete(url); throw error; }));
    }
    return cache.get(url);
  }

  window.symbolBrowser = function (pane, h, side, site, line, index, visit) {
    const key = encodeURIComponent(document.body.dataset.intentKey);
    const button = (text, onclick, cls) => h('button', { type: 'button', class: cls, onclick }, text);
    const box = h('div', { class: 'sym-browser' });
    pane.replaceChildren(box);
    const suffix = site.file.slice(site.file.lastIndexOf('.')).toLowerCase();
    if (!document.body.dataset.symbols.split(' ').includes(suffix)) {
      box.append(h('p', { class: 'note' }, 'The library has no language server for ' + suffix + ' files. Use Links for matches by name.'));
      return;
    }
    const previous = [];
    let version = 0;
    function page(...parts) {
      const current = box.firstElementChild;
      if (current) previous.push({ current, scroll: pane.scrollTop });
      const back = previous.length && button('← Back', () => {
        version++;
        const { current, scroll } = previous.pop();
        box.replaceChildren(current);
        pane.scrollTop = scroll;
      }, 'pf-link');
      box.replaceChildren(h('div', {}, back || null, parts));
      pane.scrollTop = 0;
      return ++version;
    }
    function location(result) {
      const { file, line, column } = result;
      let target;
      for (const record of index.bodies.values()) {
        const s = record.item;
        if (s.file !== file || s.line > line || line > s.end) continue;
        if (!target || target.item.start < s.start) target = record;
      }
      const label = file + ':' + line + ':' + column;
      return button([h('code', {}, target?.site.name || file.split('/').at(-1)), h('small', {}, label)],
        () => target ? visit(target.entry, side, line) : read(file, line), 'mc-link');
    }
    function group(name, matches) {
      const list = h('div', { class: 'mc-list' }, h('strong', {}, name + ' · ' + matches.length));
      let offset = 0;
      const more = button('Show more', append);
      function append() {
        more.remove();
        list.append(...matches.slice(offset, offset + 30).map(location));
        offset += 30;
        if (offset < matches.length) list.append(more);
      }
      append();
      return list;
    }
    async function lookup(file, token, name) {
      const result = h('div', {}, 'Looking up the definition, the type and the uses…');
      const current = page(h('strong', {}, name), result);
      try {
        const url = '/symbols/' + key + '/' + side + '?file=' + encodeURIComponent(file) + '&offset=' + token.start;
        const { summary, definitions, types, references } = await resolve(url);
        if (current !== version) return;
        result.replaceChildren(...summary ? [h('pre', { class: 'sym-summary' }, summary)] : [], group('Definitions', definitions),
          ...types.length ? [group('Type definitions', types)] : [], group('References', references));
        if (!definitions.length) result.append(h('p', { class: 'note' }, 'No definition resolved in this revision. Try Links for possible project matches.'));
      } catch (error) {
        result.textContent = error.message;
      }
    }
    async function read(file, at) {
      const code = h('pre', { class: 'mc-source' }, 'Loading source…');
      const current = page(h('p', { class: 'mc-path' }, file + ' · ' + (side === 'old' ? 'Before' : 'After')),
        h('p', { class: 'note' }, 'Select an identifier to see its definition, its type and its references in this revision.'), code);
      try {
        const { text, nodes, source } = await window.syntaxSource(side, file);
        if (version !== current) return;
        const lines = text.split('\n'), encoder = new TextEncoder();
        const tokens = nodes.filter(n => n.token && ['IDENT', 'SELF_KW', 'SELF_TYPE_KW'].includes(n.kind));
        let offset = 0, id = 0;
        const first = Math.max(1, at - 35), last = Math.min(lines.length, at + 50);
        code.replaceChildren();
        if (first > 1) code.append(button('Earlier lines', () => read(file, first - 1)));
        for (let number = 1; number <= last; number++) {
          const start = offset, end = start + encoder.encode(lines[number - 1]).length;
          offset = end + 1;
          if (number < first) continue;
          while (id < tokens.length && tokens[id].start < start) id++;
          const parts = [];
          let pos = start;
          while (id < tokens.length && tokens[id].start < end) {
            const token = tokens[id++], name = source(token);
            parts.push(source({ start: pos, end: token.start }), button(name, () => lookup(file, token, name), 'mc-call'));
            pos = token.end;
          }
          parts.push(source({ start: pos, end }));
          code.append(h('div', { class: 'mc-row' + (at === number ? ' target' : '') },
            h('span', {}, number), h('code', {}, parts)));
        }
        if (last < lines.length) code.append(button('Later lines', () => read(file, last + 1)));
        const focus = code.querySelector('.target');
        if (focus) pane.scrollTop = focus.offsetTop - pane.clientHeight / 3;
      } catch (error) {
        code.textContent = error.message;
      }
    }
    read(site.file, line);
  };
})();
