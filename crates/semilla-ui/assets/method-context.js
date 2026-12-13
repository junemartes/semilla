// Named calls are syntax evidence. Keep ambiguous project matches visible
// and separate them from control flow edges inside the current function.
'use strict';
(function () {
  const indexes = new WeakMap();
  const bare = name => name.split('::').at(-1).replace(/^r#/, '');
  const key = site => site.file + '\0' + site.item;
  function connections(project, graphs, side) {
    if (!indexes.has(project)) indexes.set(project, new Map());
    const cache = indexes.get(project);
    if (cache.has(side)) return cache.get(side);
    const bodies = new Map(), declarations = new Map(), names = new Map(), callers = new Map();
    const local = (file, id) => file + '\0' + id;
    const add = (map, name, value) => {
      if (!map.has(name)) map.set(name, []);
      map.get(name).push(value);
    };
    for (const item of project.items || []) {
      const site = item[side] || (item.status === 'same' && item.new);
      if (site) declarations.set(local(site.file, site.id), site);
    }
    for (const entry of [...graphs, ...(project.context || [])]) {
      const site = entry[side];
      if (!site || site.callback != null) continue;
      const item = declarations.get(key(site));
      if (!item?.function) continue;
      const owner = declarations.get(local(site.file, item.parent));
      const name = bare(item.name.replace(/^fn /, ''));
      const record = { entry, site, name, item, fn: item.function, owner: owner?.target || owner?.name };
      bodies.set(key(site), record);
      add(names, name, record);
      for (const call of record.fn.calls || []) add(callers, bare(call.name), { record, call });
    }
    function possible(from, call, to) {
      const receiver = call.qualifier;
      if (!receiver) return !to.owner || to.owner.startsWith('mod ');
      if (receiver === '.') return !!to.owner && !to.owner.startsWith('mod ');
      const target = receiver === 'Self' ? from.owner : receiver;
      return !target || !to.owner || bare(to.owner) === bare(target);
    }
    const outgoing = (from, call) => (names.get(bare(call.name)) || []).filter(to => possible(from, call, to));
    const incoming = to => (callers.get(to.name) || []).filter(({ record, call }) => possible(record, call, to));
    const index = { bodies, outgoing, incoming };
    cache.set(side, index);
    return index;
  }

  // Keep the previous section mounted. Returning restores the selected
  // revision, source scroll position, open callbacks and graph zoom.
  window.methodReview = function (host, entry, choice, body, options) {
    function visit(target, previous, side, line) {
      const full = previous?.classList.contains('mf-full');
      if (previous) previous.hidden = true;
      function back() {
        const expanded = current.classList.contains('mf-full');
        current.remove();
        previous.hidden = false;
        if (previous.classList.contains('mf-full') !== expanded) previous.querySelector('.mf-expand').click();
        if (!expanded) previous.querySelector('.mc-head').scrollIntoView({ block: 'center' });
      }
      const opened = new Set();
      const root = choice.resolve.root(target, opened);
      if (!previous) choice.callbacks?.forEach(callback => {
        choice.resolve.root(callback, opened);
        // The entire expression of a one-point callback is in the call.
        if (callback.nodes?.length === 3 && callback.nodes[2].status !== 'changed') opened.delete(callback);
      });
      const graph = root.body ? window.contextGraph(root) : root;
      const current = window.methodFlow(host, { ...choice, graph, opened, side, line,
        back: previous && back, visit: (next, revision, at) => visit(next, current, revision, at)
      }, body, options);
      if (full) current.querySelector('.mf-expand').click();
      else if (previous) current.scrollIntoView({ block: 'start' });
    }
    visit(entry);
  };

  window.methodContext = function (section, choice, h, start) {
    const { graph, project, graphs, visit, back } = choice;
    const button = (text, onclick, title, cls) => h('button', { type: 'button', class: cls, onclick, title }, text);
    const name = h('strong', {}), file = h('span', {}), summary = h('span', {});
    const pane = h('div', { class: 'mc-pane', hidden: true });
    const caption = h('button', { type: 'button', class: 'mc-caption' });
    const excerpt = h('div', { class: 'mc-excerpt' });
    const nearby = h('div', { class: 'mc-nearby' }, caption, excerpt);
    caption.onclick = () => {
      excerpt.hidden = !excerpt.hidden;
      caption.setAttribute('aria-expanded', String(!excerpt.hidden));
    };
    caption.setAttribute('aria-expanded', 'true');
    const pages = ['Flow', 'Source', 'Links'];
    if (document.body.hasAttribute('data-symbols')) pages.push('Symbols');
    const tabs = pages.map(label => button(label, () => open(label)));
    const walk = button('Entry', start, 'Start at function entry');
    const heading = h('div', { class: 'mc-head' },
      h('div', { class: 'mc-title' }, name, file),
      h('div', { class: 'mc-tabs' }, back && button('← Back', back, 'Return to previous function'), tabs, walk, summary));
    let side, site, point, mode, page = 'Flow';

    function list(title, entries) {
      const group = h('div', { class: 'mc-list' }, h('strong', {}, title + ' · ' + entries.length));
      let offset = 0;
      const more = button('Show more', append);
      function append() {
        more.remove();
        const batch = entries.slice(offset, offset + 30);
        for (const { record, line, from } of batch) {
          const s = record.site;
          const path = s.file + ':' + (line || s.line);
          group.append(button([h('code', {}, (from ? 'L' + from + ' → ' : '') + s.name), h('small', {}, path)],
            () => visit(record.entry, side, line), path, 'mc-link'));
        }
        offset += batch.length;
        if (offset < entries.length) group.append(more);
      }
      append();
      return group;
    }

    function links(index, record, only) {
      const targets = new Map();
      for (const call of only ? [only] : record.fn.calls || []) {
        for (const target of index.outgoing(record, call)) {
          if (!targets.has(target)) targets.set(target, { record: target, from: call.line });
        }
      }
      const groups = [list('Possible calls', [...targets.values()])];
      if (!only) groups.push(list('Possible callers', index.incoming(record).map(({ record, call }) => ({ record, line: call.line }))));
      pane.replaceChildren(h('p', { class: 'note' }, 'Project matches by Rust names and receiver paths. Select a function to follow it.'), ...groups);
      pane.scrollTop = 0;
    }

    function listing(index, record, at, compact = false) {
      const { fn } = record;
      const encoder = new TextEncoder(), decoder = new TextDecoder();
      const changes = choice.changes().filter(row => row.file === site.file && row.side === side && row.kind === 'code');
      const edits = new Map(changes.map(row => [row.line, row]));
      const code = h('pre', { class: compact ? 'mc-lines' : 'mc-source' });
      const calls = new Map();
      for (const call of fn.calls || []) {
        if (!calls.has(call.line)) calls.set(call.line, []);
        calls.get(call.line).push(call);
      }
      const lines = fn.text.split('\n');
      const margin = Math.min(64, ...lines.slice(1).map(text => text.search(/\S/)).filter(n => n >= 0));
      let offset = 0;
      const rows = new Map();
      lines.forEach((text, i) => {
        const line = fn.first + i, edit = edits.get(line);
        const bytes = encoder.encode(text);
        if (compact && Math.abs(line - at) > 2) {
          offset += bytes.length + 1;
          return;
        }
        if (compact && !edit && choice.omitted?.(side, site.file, line)) {
          code.append(h('div', { class: 'note' }, '    …'));
          offset += bytes.length + 1;
          return;
        }
        const skip = i ? Math.min(margin, Math.max(0, text.search(/\S/))) : 0;
        const origin = edit ? encoder.encode(edit.text.slice(0, Math.max(0, edit.text.indexOf(text)))).length : 0;
        const ranges = edit?.changed?.map(([lo, hi]) => [lo - origin, hi - origin]) || [];
        function slice(a, b) {
          const parts = [];
          let pos = a;
          for (const [lo, hi] of ranges) {
            if (hi <= pos || lo >= b) continue;
            if (pos < lo) parts.push(decoder.decode(bytes.subarray(pos, lo)));
            parts.push(h('mark', {}, decoder.decode(bytes.subarray(Math.max(lo, pos), Math.min(b, hi)))));
            pos = Math.min(hi, b);
          }
          if (pos < b) parts.push(decoder.decode(bytes.subarray(pos, b)));
          return parts;
        }
        const content = h('code', {});
        let cursor = encoder.encode(text.slice(0, skip)).length;
        for (const call of calls.get(line) || []) {
          const targets = index.outgoing(record, call);
          if (!targets.length) continue;
          const lo = call.offset - offset, hi = lo + encoder.encode(call.name).length;
          const follow = () => targets.length === 1 ? visit(targets[0].entry, side) : open('Links', null, call);
          content.append(...slice(cursor, lo).map(p => typeof p === 'string' ? h('span', {}, p) : p),
            button(slice(lo, hi), follow, 'Follow ' + call.name + ' · ' + targets.length + ' possible matches', 'mc-call'));
          cursor = hi;
        }
        content.append(h('span', {}, slice(cursor, bytes.length)));
        const row = h('div', { class: 'mc-row' + (edit ? ' ' + side : '') + (line === at ? ' target' : '') },
          h('span', {}, (edit ? (side === 'new' ? '+ ' : '− ') : '') + line), content);
        rows.set(line, row);
        code.append(row);
        offset += bytes.length + 1;
      });
      if (compact) {
        excerpt.replaceChildren(code);
        const row = rows.get(at);
        if (row) excerpt.scrollTop = row.offsetTop - (excerpt.clientHeight - row.offsetHeight) / 2;
        return;
      }
      pane.replaceChildren(h('div', { class: 'mc-path' }, site.file + ' · ' + (side === 'old' ? 'Before' : 'After')), code);
      const focus = rows.get(at) || rows.get(edits.keys().next().value) || rows.get(site.line);
      if (focus) pane.scrollTop = focus.offsetTop - pane.clientHeight / 3;
    }

    function open(label, at, only) {
      page = label;
      const flow = label === 'Flow';
      section.classList.toggle('mc-reading', !flow);
      pane.hidden = flow;
      walk.hidden = !flow;
      summary.hidden = !flow;
      tabs.forEach((tab, i) => tab.setAttribute('aria-pressed', pages[i] === label));
      nearby.hidden = !flow;
      if (!flow) excerpt.replaceChildren();
      const index = connections(project, graphs, side);
      const record = index.bodies.get(key(site));
      if (flow) {
        const line = point?.[side]?.line || site.line;
        nearby.hidden = !record;
        if (record) {
          caption.textContent = (side === 'old' ? 'Before' : 'After') + ' · L' + line + ' · Nearby source';
          listing(index, record, line, true);
        }
        return;
      }
      if (!record) {
        pane.textContent = 'Function source unavailable for this review.';
        return;
      }
      if (label === 'Symbols') {
        const edit = choice.changes().find(row => row.file === site.file && row.side === side &&
          row.line >= record.item.line && row.line <= record.item.end);
        window.symbolBrowser(pane, h, side, site, at || edit?.line || choice.line || site.line, index, visit);
      } else if (label === 'Links') links(index, record, only);
      else listing(index, record, at || point?.[side]?.line);
    }

    function select(node) {
      point = node;
      side = mode === 'old' || !graph.new || (mode === 'diff' && node && !node.new) ? 'old' : 'new';
      site = graph[side];
      name.textContent = choice.show(site.name);
      file.textContent = choice.show(site.file.split('/').at(-1)) + ':' + site.line;
      file.title = choice.show(site.file);
      open(page);
    }
    function update(revision, data) {
      mode = revision;
      const visible = data.nodes.filter(n => mode === 'diff' || n[mode]);
      const candidates = visible.filter(n => !['entry', 'exit'].includes((n.new || n.old).kind));
      const edits = candidates.filter(n => n.status !== 'same' && choice.active(n));
      const call = edits.find(n => (n.callbacks || choice.resolve(data, n, mode))
        .some(c => choice.opened.has(c.entry) || choice.callbacks?.includes(c.entry)));
      const line = n => (mode === 'old' ? n.old : n.new || n.old).line;
      const first = (edits.length ? edits : candidates).sort((a, b) => line(a) - line(b))[0];
      select(visible.includes(point) ? point : call || first);
      const count = data.nodes.filter(n => (mode === 'diff' || n[mode]) &&
        ['branch', 'loop'].includes((n[side] || n.old || n.new).kind)).length;
      summary.textContent = count + (count === 1 ? ' decision' : ' decisions');
      return data.nodes.indexOf(point);
    }
    return { heading, pane, nearby, update, select, source: line => open('Source', line) };
  };
})();
