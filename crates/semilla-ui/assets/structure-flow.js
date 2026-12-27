// A declaration has a local parent in each tree. Type references are source
// paths, so keep equally plausible targets visible instead of picking one.
'use strict';
(function () {
  const site = (item) => item.new || item.old;
  const at = (item, side) => item[side] || (item.status === 'same' ? item.new : null);
  const local = (file, id) => file + '\0' + id;
  const display = (s) => s.name.replace(/^item /, '');
  const short = (file) => file.split('/').pop();
  const bare = (name) => name.split(' ').pop().replace(/^r#/, '');
  const types = new Set(['struct', 'enum', 'union', 'type', 'trait', 'class', 'interface']);
  const put = (map, key, value) => {
    if (!map.has(key)) map.set(key, []);
    map.get(key).push(value);
  };

  function directory(file) {
    // A module of Python or JavaScript is a file too, or a directory with one of two names.
    const pieces = file.replace(/(\.d)?\.\w+$/, '').split('/');
    const rust = ['lib', 'main', 'mod'], other = ['index', '__init__'];
    if ((file.endsWith('.rs') ? rust : other).includes(pieces.at(-1))) pieces.pop();
    return pieces;
  }

  function revision(items, side) {
    const nodes = new Map(), definitions = new Map(), imports = new Map(), origins = new Map(), members = new Map();
    const parent = (s) => nodes.get(local(s.file, s.parent));
    function scope(s) {
      const parts = [];
      for (let p = parent(s); p; p = parent(at(p, side))) {
        const owner = at(p, side);
        if (owner.kind === 'mod') parts.unshift(bare(owner.name));
      }
      return directory(s.file).concat(parts);
    }
    for (const item of items) {
      const s = at(item, side);
      if (!s) continue;
      nodes.set(local(s.file, s.id), item);
      if (types.has(s.kind)) put(definitions, bare(s.name), item);
      for (const [alias, path] of s.imports || []) put(imports, local(s.file, s.parent) + ':' + alias, path);
    }
    const rootOf = (parts) => parts.slice(0, parts.lastIndexOf('src') + 1);
    function targets(s, path, trait) {
      const names = path.split('::');
      const imported = imports.get(local(s.file, s.parent) + ':' + names[0]);
      const paths = imported ? imported.map((value) => value.split('::').concat(names.slice(1))) : [names];
      const result = new Map();
      for (const parts of paths) {
        const name = bare(parts.pop());
        const own = scope(s);
        const root = rootOf(own);
        let prefix = root;
        // An empty first part is the root of the repository.
        const whole = parts[0] === '';
        if (whole) prefix = [];
        if (whole || parts[0] === 'crate') parts.shift();
        else if (['self', 'super'].includes(parts[0])) {
          prefix = own.slice();
          if (parts[0] === 'self') parts.shift();
          while (parts[0] === 'super') { prefix.pop(); parts.shift(); }
        } else if (!parts.length) prefix = own;
        const wanted = prefix.concat(parts).join('/');
        const pool = (definitions.get(name) || []).filter((item) => {
          const candidate = at(item, side);
          return trait === (candidate.kind === 'trait') && (whole || rootOf(scope(candidate)).join('/') === root.join('/'));
        });
        const exact = pool.filter((item) => scope(at(item, side)).join('/') === wanted);
        // A re-export can make a short name visible outside its defining module.
        const possible = exact.length ? exact : parts.length ? [] : pool;
        possible.forEach((item) => result.set(item, exact.length === 0));
      }
      return [...result];
    }
    for (const item of items) {
      const s = at(item, side);
      if (!s) continue;
      const owner = parent(s);
      if (owner) put(members, owner, { item, label: s.kind === 'fn' ? 'Method' : 'Member' });
      const bases = (s.bases || []).map(name => [name, 'Base']);
      for (const [name, label] of [[s.target, 'Type'], [s.trait_path, 'Trait'], ...bases]) {
        if (!name) continue;
        const matches = targets(s, name, label === 'Trait');
        for (const [target, inferred] of matches) {
          const possible = inferred || matches.length > 1 ? 'Possible ' : '';
          put(origins, item, { item: target, label: possible + label });
          put(members, target, { item, label: possible + (label === 'Base' ? 'Subclass' : 'Implementation') });
        }
      }
    }
    function relations(item) {
      const s = at(item, side);
      if (!s) return [];
      const owner = parent(s);
      const above = owner ? [{ item: owner, label: 'Inside' }, ...(origins.get(owner) || [])] : [];
      const links = [...above, ...(origins.get(item) || [])];
      if (s.kind === 'fn' && owner) {
        for (const { item: ref, label } of origins.get(owner) || []) {
          if (label !== 'Trait') continue;
          for (const entry of members.get(ref) || []) {
            if (at(entry.item, side).name === s.name) links.push({ item: entry.item, label: 'Trait declaration' });
          }
        }
      }
      const children = members.get(item) || [];
      if (types.has(s.kind)) {
        for (const link of children.filter(link => link.label.endsWith('Implementation'))) {
          for (const method of members.get(link.item) || []) {
            if (at(method.item, side).kind === 'fn') {
              links.push({ item: method.item, label: link.label.startsWith('Possible') ? 'Possible method' : 'Method' });
            }
          }
        }
      } else if (s.kind === 'fn' && owner && at(owner, side).kind === 'trait') {
        for (const impl of members.get(owner) || []) {
          if (impl.label !== 'Implementation') continue;
          for (const method of members.get(impl.item) || []) {
            if (at(method.item, side).name === s.name) links.push({ item: method.item, label: 'Implements' });
          }
        }
      }
      return [...links, ...children];
    }
    return { nodes, parent, relations };
  }

  const indexes = new WeakMap();
  function index(project, graphs) {
    if (indexes.has(project)) return indexes.get(project);
    const items = project.items || [];
    const old = revision(items, 'old'), next = revision(items, 'new');
    const methods = new Map(), owners = new Map();
    for (const entry of [...graphs, ...(project.context || [])]) {
      const item = entry.new ? next.nodes.get(local(entry.new.file, entry.new.item)) : old.nodes.get(local(entry.old.file, entry.old.item));
      if (item) { put(methods, item, entry); owners.set(entry, item); }
    }
    function relations(item) {
      const links = new Map();
      for (const entry of next.relations(item)) links.set(entry.item, entry.label);
      for (const entry of old.relations(item)) {
        if (!links.has(entry.item)) links.set(entry.item, item.new ? 'Before · ' + entry.label : entry.label);
      }
      return Array.from(links, ([item, label]) => ({ item, label }));
    }
    const records = items.map((item) => {
      const s = site(item), owner = (item.new ? next : old).parent(s);
      const prefix = owner ? display(site(owner)) + ' › ' : '';
      const text = [prefix, s.name, s.file, item.old?.name, item.old?.file].join(' ').toLowerCase();
      return { item, prefix, text, owner };
    });
    const data = { records, methods, owners, relations };
    indexes.set(project, data);
    return data;
  }

  window.structureIndex = index;
  window.structureFlow = function (host, project, graphs, selected, focus, options) {
    const { h, action, badge, method, diff } = options;
    const { records, methods, owners, relations } = index(project, graphs);
    const includes = (item, ids) => item.statements?.some((id) => ids.has(id));
    const active = (item) => includes(item, selected);
    const rank = (item) => (active(item) ? 0 : item.status === 'same' ? 8 : 4) + (types.has(site(item).kind) ? 0 : site(item).kind === 'impl' ? 1 : site(item).kind === 'fn' ? 2 : 3);
    const ordered = records.slice().sort((a, b) => rank(a.item) - rank(b.item));
    const search = h('input', { type: 'search', placeholder: 'Type, method or path…', 'aria-label': 'Search declarations' });
    const kinds = [...new Set(records.map(({ item }) => site(item).kind))].sort();
    const kind = h('select', { 'aria-label': 'Syntax kind' }, h('option', { value: '' }, 'All kinds'),
      kinds.map((key) => h('option', { value: key }, key.replaceAll('_', ' '))));
    const filter = h('select', { 'aria-label': 'Declaration changes' },
      focus?.number && h('option', { value: 'stmt' }, 'Statement [' + focus.number + ']'),
      options.filtered && h('option', { value: 'step' }, 'Selected step'),
      h('option', { value: 'all' }, 'All objects'), h('option', { value: 'edits' }, 'Changes only'));
    const list = h('div', { class: 'sg-list' }), total = h('span', { class: 'note', role: 'status' });
    const panel = h('div', { class: 'sg-panel' });
    const finder = h('div', { class: 'sg-finder' }, search, h('div', {}, kind, filter), total, list);
    host.append(h('section', { class: 'sg-browser' }, finder, panel));
    let choice = owners.get(focus?.entry), limit, result, relatedLimit, openFlow;
    const history = [];
    function choose(item, viaLink = true) {
      if (choice && choice !== item && viaLink) history.push(choice);
      choice = item;
      openFlow = viaLink || choice === owners.get(focus?.entry) && !!focus?.entry;
      relatedLimit = 12;
      draw();
      renderList();
      if (viaLink && window.matchMedia('(max-width: 780px)').matches) panel.scrollIntoView({ block: 'start' });
    }
    function renderList() {
      total.textContent = result.length.toLocaleString() + (result.length === 1 ? ' object' : ' objects');
      const rows = result.slice(0, limit).map(({ item, prefix }) => {
        const s = site(item);
        const btn = action('sg-result', [h('code', {}, prefix, display(s)),
          h('span', {}, short(s.file) + ':' + s.line, badge(item.status))], () => choose(item), s.file);
        btn.setAttribute('aria-pressed', item === choice);
        return btn;
      });
      if (limit < result.length) rows.push(action('sg-more', 'Show more objects', () => { limit += 60; renderList(); }));
      list.replaceChildren(...rows);
    }
    function refresh() {
      const words = search.value.toLowerCase().trim().split(/\s+/);
      limit = 60;
      result = ordered.filter(({ item, text }) =>
        (!kind.value || site(item).kind === kind.value) && words.every((word) => text.includes(word)) &&
        (filter.value === 'all' || (filter.value === 'edits' && item.status !== 'same') ||
        (filter.value === 'step' && active(item)) || (filter.value === 'stmt' && item.statements?.includes(focus.number))));
      list.scrollTop = 0;
      if (!result.some(({item}) => choice === item)) choice = result[0]?.item;
      choose(choice, false);
    }

    function draw() {
      const back = action('pf-link', '← Back', () => choose(history.pop(), false));
      back.disabled = !history.length;
      if (!choice) {
        panel.replaceChildren(h('p', { class: 'note' }, records.length ? 'No declarations match these filters.' :
          'No declarations in these trees. Review the changes by step or file.'));
        return;
      }
      const s = site(choice);
      const priority = (link) => ['Type', 'Trait', 'Base', 'Trait declaration', 'Inside'].includes(link.label) ? -1 : rank(link.item);
      const links = relations(choice).sort((a, b) => priority(a) - priority(b));
      const flows = methods.get(choice) || [];
      const info = h('div', { class: 'sg-info' }, h('strong', {}, display(s)), badge(choice.status),
        h('code', {}, s.file + ':' + s.line + '–' + s.end));
      if (choice.old && choice.new && choice.status !== 'same') {
        info.append(h('code', {}, 'Before · ' + display(choice.old) + ' · ' + choice.old.file + ':' + choice.old.line));
      }
      const refs = h('div', { class: 'sg-refs' }, (choice.statements || []).filter((id) => selected.has(id)).map(diff));
      const box = h('div', { class: 'sg-canvas', tabindex: 0, 'aria-label': 'Related declarations' });
      const stage = h('div', { class: 'sg-stage' });
      box.append(stage);
      const minus = action('', '−', () => view.zoom(.8), 'Zoom out'), plus = action('', '+', () => view.zoom(1.25), 'Zoom in');
      const fit = action('', 'Fit', () => view.fit());
      const tools = h('div', { class: 'sg-tools' }, back, h('span', {}, links.length + ' related'), minus, plus, fit, window.graphScreen(panel, h));
      const details = h('div', { class: 'sg-details' });
      panel.replaceChildren(info, refs, tools, box, details);
      if (links.some(link => link.label.includes('Possible '))) {
        tools.append(h('small', { class: 'sg-hint' }, 'Possible links use a name match. Check the source to confirm the type.'));
      }
      if (links.length > relatedLimit) tools.append(action('pf-link', 'More relations', () => { relatedLimit += 24; draw(); }));
      const panels = flows.map((entry, i) => method(entry, i === 0 && openFlow));
      if (panels.length) {
        details.append(...panels);
        const jump = action('sg-jump', 'Control flow ↓', () => {
          panels[0].open = true;
          panels[0].scrollIntoView({ block: 'start' });
        });
        refs.prepend(jump);
      }
      if (document.body.dataset.intentKey) window.syntaxInspector(details, choice, h);
      const visible = links.slice(0, relatedLimit);
      const width = 228, gap = 18;
      const layout = {};
      const world = h('div', { class: 'sg-world' });
      stage.replaceChildren(world);
      const wires = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      world.append(wires);
      function card(item, label) {
        const other = site(item);
        const title = display(other) + ' · ' + other.file + ':' + other.line;
        const button = action('sg-node ' + item.status, [
          h('span', {}, label, badge(item.status)), h('code', {}, display(other)), h('small', {}, short(other.file) + ':' + other.line)
        ], () => item === choice ? view.center(button) : choose(item), title);
        button.style.width = width + 'px';
        if (item === choice) button.classList.add('current');
        world.append(button);
        return button;
      }
      const current = card(choice, 'Selected');
      const cards = visible.map(({ item, label }) => {
        const path = document.createElementNS(wires.namespaceURI, 'path');
        wires.append(path);
        return { button: card(item, label), path };
      });
      // Reposition the cards in place. The selected method and syntax tree stay open.
      function arrange() {
        const cols = Math.max(1, Math.min(3, cards.length, Math.floor((box.clientWidth - 32) / (width + gap))));
        layout.width = cols * (width + gap) + 32;
        // Measure before moving any cards. A row clears its tallest label.
        const origin = 10 + current.offsetHeight;
        const heights = cards.map(({ button }) => button.offsetHeight);
        const tops = [];
        layout.height = origin + 30;
        for (let i = 0; i < heights.length; i += cols) {
          tops.push(layout.height);
          layout.height += Math.max(...heights.slice(i, i + cols)) + 12;
        }
        layout.height += 6;
        world.style.width = layout.width + 'px';
        world.style.height = layout.height + 'px';
        wires.setAttribute('width', layout.width);
        wires.setAttribute('height', layout.height);
        box.style.height = Math.min(435, layout.height + 8) + 'px';
        const cx = layout.width / 2;
        current.style.left = (cx - width / 2) + 'px';
        current.style.top = '10px';
        cards.forEach(({ button, path }, i) => {
          const x = 26 + (i % cols) * (width + gap), y = tops[Math.floor(i / cols)];
          button.style.left = x + 'px';
          button.style.top = y + 'px';
          path.setAttribute('d', 'M' + cx + ' ' + origin + ' v14 H' + (x - 10) + ' V' + (y + heights[i] / 2) + ' h10');
        });
      }
      arrange();
      const view = window.graphViewport(box, stage, layout, (k) => {
        stage.style.width = layout.width * k + 'px';
        stage.style.height = layout.height * k + 'px';
        world.style.transform = 'scale(' + k + ')';
      }, arrange);
      view.follow(() => view.size(view.widthScale()));
    }
    search.oninput = kind.onchange = filter.onchange = refresh;
    refresh();
  };
})();
