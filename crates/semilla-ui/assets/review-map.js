// Both maps use the same containment tree. Edges here mean membership.
// Execution paths appear only in the individual control flow diagrams.
'use strict';
(function () {
  const site = (item) => item.new || item.old;
  const branch = (label, kind, status = 'same') => ({ label, kind, status, children: [] });
  const title = node => node.kind + ' · ' + node.label;
  const marks = { same: '', added: '+ ', removed: '− ', changed: 'Δ ', moved: '↗ ' };
  function tree(host, root, { h, action }, inspect, allOpen) {
    const nodes = [], open = new Set([root]);
    function index(node, parent) {
      node.parent = parent;
      nodes.push(node);
      if (allOpen && node.children.length) open.add(node);
      node.children.forEach(child => index(child, node));
      node.modified = node.status !== 'same' || node.children.some(child => child.modified);
    }
    index(root);
    const search = h('input', { type: 'search', placeholder: 'Find in graph…', 'aria-label': 'Search graph' });
    const results = h('span', { class: 'note', role: 'status' });
    const world = h('div', { class: 'rm-world' });
    const stage = h('div', { class: 'rm-stage' }, world);
    const canvas = h('div', { class: 'sg-canvas rm-canvas', tabindex: 0, 'aria-label': root.label }, stage);
    const trail = h('nav', { class: 'rm-trail', 'aria-label': 'Selected path' });
    const details = h('div', { class: 'rm-info' });
    const layout = {}, gap = 16, width = 300;
    let visible, selected = root, matches = [], match = 0, frame;
    const zoom = (label, factor) => action('', label, () => view.zoom(factor), factor > 1 ? 'Zoom in' : 'Zoom out');
    function reset(expand) {
      open.clear();
      open.add(root);
      if (expand) nodes.forEach(node => { if (node.children.length) open.add(node); });
      search.value = '';
      find();
      select(root);
    }
    const code = h('input', { type: 'checkbox', checked: true, onchange: () => {
      if (!code.checked && selected.code) select(selected.parent);
      rebuild();
      view.follow(fit);
      find();
    } });
    const next = action('', 'Next match', () => select(matches[++match % matches.length]));
    const bar = h('div', { class: 'pf-toolbar' }, search, results, next, allOpen && h('label', {}, code, ' Changed lines'),
      action('', 'Expand all', () => reset(true)), action('', 'Collapse', () => reset(false)),
      zoom('−', .8), zoom('+', 1.25), action('', 'Fit width', () => view.follow(fit)));
    const panel = h('section', { class: 'project-flow rm-map' }, bar, canvas, trail, details);
    bar.append(window.graphScreen(panel, h));
    host.append(panel);

    // Assign every expanded node a row. Only the rows near the viewport
    // need DOM nodes, even when expanding tens of thousands of declarations.
    function arrange() {
      visible = [];
      let depth = 0;
      function visit(node, level) {
        if (node.code && !code.checked) return;
        node.row = visible.length;
        visible.push(node);
        depth = Math.max(depth, level);
        node.depth = level;
        if (open.has(node)) node.children.forEach(child => visit(child, level + 1));
      }
      visit(root, 0);
      const indent = Math.min(140, Math.max(38, (canvas.clientWidth - width - 32) / Math.max(1, depth)));
      layout.width = width + depth * indent + 32;
      layout.indent = indent;
      positions();
    }
    function positions() {
      let top = gap / 2;
      for (const node of visible) {
        node.top = top;
        node.height ??= 68;
        node.middle = top + node.height / 2;
        top += node.height + gap;
      }
      layout.height = top;
    }
    // Locate the row at a graph coordinate without scanning a large project on scroll.
    function rowAt(y) {
      let lo = 0, hi = visible.length;
      while (hi - lo > 1) {
        const mid = Math.floor((lo + hi) / 2);
        if (visible[mid].top <= y) lo = mid;
        else hi = mid;
      }
      return lo;
    }
    function card(node) {
      const current = node === selected;
      const children = node.children.filter(child => !child.code || code.checked).length;
      const prefix = marks[node.status] || '';
      const state = prefix || (node.modified ? '• ' : '');
      const fold = children && action('rm-fold', open.has(node) ? '−' : '+', () => {
        if (!open.delete(node)) open.add(node);
        select(node);
      }, 'Toggle ' + node.label);
      if (fold) fold.setAttribute('aria-expanded', open.has(node));
      const text = h('span', {}, state + node.kind, children ? ' · ' + children + ' inside' : '');
      const label = node.code
        ? action('rm-label rm-code', [h('span', {}, state + node.kind), h('code', {}, node.code.map(p => p.edit ? h('mark', {}, p.text) : p.text))], () => select(node, true), title(node))
        : action('rm-label', [text, h('strong', {}, node.label)], () => select(node, true), title(node));
      return h('div', { class: 'rm-card ' + node.status + (node.partial ? ' partial' : '') + (current ? ' current' : ''), dataset: { row: node.row } },
        label, fold || null);
    }
    // Match the rounded scroll extent. A fractional remainder can consume
    // the first swipe at the bottom instead of scrolling the review.
    function sizeStage(scale) {
      stage.style.height = Math.round(layout.height * scale) + 'px';
    }
    const rendered = new Map();
    function paint(scale, offset = canvas.scrollTop - parseFloat(stage.style.marginTop || 0)) {
      const first = rowAt(offset / scale), last = rowAt((offset + canvas.clientHeight) / scale);
      const rows = new Set(visible.slice(Math.max(0, first - 5), last + 6));
      for (const [node, el] of rendered) {
        if (rows.has(node)) continue;
        el.remove();
        rendered.delete(node);
      }
      const fresh = [];
      for (const node of rows) {
        if (rendered.has(node)) continue;
        const el = card(node);
        el.style.left = (node.depth * layout.indent + 16) + 'px';
        if (node.parent) el.append(h('i', { class: 'rm-edge' }));
        // Keep the trunk visible when the next sibling is off screen.
        for (let at = node; at.parent; at = at.parent) {
          if (at.parent.children.at(-1) === at) continue;
          const rail = h('i', { class: 'rm-rail' });
          rail.style.left = (15 - (node.depth - at.depth + 1) * layout.indent) + 'px';
          el.append(rail);
        }
        world.append(el);
        rendered.set(node, el);
        fresh.push(node);
      }
      if (!fresh.length) return;
      // Measure just the new cards in one layout pass. Keep the first visible
      // row in place if a card above it takes more room than expected.
      const anchor = visible[first].top;
      const bottom = offset > 0 && offset + canvas.clientHeight >= layout.height * scale - 1;
      let changed = false;
      for (const node of fresh) {
        const height = rendered.get(node).offsetHeight;
        if (height === node.height) continue;
        node.height = height;
        changed = true;
      }
      if (changed) {
        positions();
        sizeStage(scale);
        if (bottom) canvas.scrollTop = canvas.scrollHeight;
        else canvas.scrollTop += (visible[first].top - anchor) * scale;
      }
      for (const node of changed ? rows : fresh) {
        const el = rendered.get(node);
        el.style.top = node.top + 'px';
        const next = visible[node.row + 1];
        el.style.setProperty('--rail', (next ? next.middle - node.middle : 0) + 'px');
        if (node.parent) {
          const join = el.querySelector('.rm-edge');
          join.style.width = (layout.indent - 15) + 'px';
          join.style.height = (node.middle - node.parent.top - node.parent.height) + 'px';
        }
      }
    }
    function resize(scale, offset) {
      stage.style.width = layout.width * scale + 'px';
      sizeStage(scale);
      world.style.transform = 'scale(' + scale + ')';
      paint(scale, offset);
    }
    function rebuild() {
      rendered.clear();
      world.replaceChildren();
      arrange();
    }
    const view = window.graphViewport(canvas, stage, layout, resize, rebuild, .35);
    canvas.onscroll = () => {
      if (!frame) frame = requestAnimationFrame(() => { frame = null; paint(view.scale()); });
    };
    const fit = () => view.size(view.widthScale());
    function select(node, activate = false) {
      selected = node;
      const parents = [];
      for (let p = node.parent; p; p = p.parent) {
        open.add(p);
        parents.unshift(action('pf-link', p.label, () => select(p)), ' › ');
      }
      trail.replaceChildren(...parents, h('strong', {}, node.label));
      rebuild();
      view.size(Math.max(.75, view.scale()));
      // Measure the destination before centering it. Start at the first
      // line of a statement that is taller than the viewport.
      const scale = view.scale();
      const top = () => node.top * scale - Math.max(8, (canvas.clientHeight - node.height * scale) / 2);
      paint(scale, top());
      canvas.scrollTo((node.depth * layout.indent + width / 2 + 16) * scale - canvas.clientWidth / 2, top());
      details.replaceChildren();
      inspect(node, details, select, activate);
    }
    function find() {
      const query = search.value.trim().toLowerCase();
      matches = query ? nodes.filter(node => (!node.code || code.checked) && (node.search || title(node)).toLowerCase().includes(query)) : [];
      match = 0;
      results.textContent = query ? matches.length + ' matches' : nodes.length.toLocaleString() + ' nodes';
      next.disabled = matches.length < 2;
      if (matches.length) select(matches[0]);
    }
    search.oninput = find;
    search.onkeydown = event => { if (event.key === 'Enter' && !next.disabled) next.click(); };
    rebuild();
    view.follow(fit);
    find();
    trail.append(root.label);
    inspect(root, details, select);
  }

  window.projectMap = function (host, project, graphs, selected, focus, options) {
    const { h, action, method, diff, badge } = options;
    const { records, methods, relations } = window.structureIndex(project, graphs);
    const root = branch('Full project', 'Project'), folders = new Map([['', root]]), files = new Map();
    function file(path) {
      if (files.has(path)) return files.get(path);
      let parent = root, dir = '';
      const pieces = path.split('/');
      const name = pieces.pop();
      for (const piece of pieces) {
        dir += piece + '/';
        if (!folders.has(dir)) {
          const folder = branch(piece, 'Folder');
          folders.set(dir, folder);
          parent.children.push(folder);
        }
        parent = folders.get(dir);
      }
      const node = branch(name, 'File', project.files?.[path]);
      node.search = node.file = path;
      parent.children.push(node);
      files.set(path, node);
      return node;
    }
    Object.keys(project.files || {}).sort().forEach(file);
    const objects = new Map();
    for (const { item, text } of records) {
      const s = site(item);
      const node = branch(s.name, s.kind + ' · L' + s.line, item.status);
      node.search = text;
      node.item = item;
      objects.set(item, node);
    }
    for (const { item, owner } of records) (objects.get(owner) || file(site(item).file)).children.push(objects.get(item));
    const links = new Map();
    for (const [id, paths] of Object.entries(project.statement_files || {})) {
      if (!selected.has(Number(id))) continue;
      for (const path of paths) {
        if (!links.has(path)) links.set(path, []);
        links.get(path).push(Number(id));
      }
    }
    tree(host, root, options, (node, details, select) => {
      if (node === root) {
        details.append(h('strong', {}, files.size.toLocaleString() + ' files · ' + records.length.toLocaleString() + ' declarations'));
      } else if (node.item || node.file) {
        const ids = node.item?.statements || links.get(node.file) || [];
        details.append(h('div', { class: 'pf-links' }, badge(node.status), ids.filter(id => selected.has(id)).map(diff)));
      }
      if (node.children.length) details.append(h('p', { class: 'note' }, 'Use + to open a branch. A dot marks a branch containing edits.'));
      if (node.item) {
        const related = relations(node.item).filter(link => objects.get(link.item).parent !== node);
        if (related.length) details.append(h('div', { class: 'pf-links' }, related.map(link =>
          action('pf-link', link.label + ' · ' + site(link.item).name, () => select(objects.get(link.item)), site(link.item).file))));
        const bodies = methods.get(node.item) || [];
        bodies.forEach((entry, i) => details.append(method(entry, i === 0)));
      }
      if (node.file?.endsWith('.rs') && window.syntaxInspector) {
        const side = { file: node.file };
        window.syntaxInspector(details, { old: node.status !== 'added' && side, new: node.status !== 'removed' && side }, h);
      }
    }, false);
  };

  // Each source line remains a single searchable card, even when it wraps.
  function sourceNodes(file, lines, targets, source, show) {
    for (const line of lines) {
      if (!['old', 'new'].includes(line.side)) continue;
      const parts = window.flowData.fragments({ text: line.text || '', edits: line.changed }, show);
      const node = branch(parts.map(p => p.text).join(''), 'L' + line.line, line.side === 'old' ? 'removed' : 'added');
      node.code = parts;
      node.partial = !!line.changed?.length;
      file.children.push(node);
      targets.set(node, source);
    }
  }

  // Keep the entire checked diff under the map, including statements with
  // no methods. Share one diagram among all its owners within a step.
  window.stepMap = function (host, body, groups, options) {
    const { h, action, methodPanel, nameOf } = options;
    const root = branch('Step graph', 'Intent');
    const sources = new Map(Array.from(body.querySelectorAll('[data-statement]'), el => [el.dataset.statement, el]));
    const targets = new Map();
    const observer = new IntersectionObserver(entries => {
      for (const { target, isIntersecting } of entries) {
        if (!isIntersecting) continue;
        observer.unobserve(target);
        target.open = true;
      }
    }, { rootMargin: '400px' });
    body.querySelectorAll('.new-file').forEach(el => { el.open = true; });
    for (const { first, rows } of groups) {
      const prefix = options.standalone ? '' : 'Step ' + first.step + ' · ';
      const step = branch(first.step_text || 'Changes', prefix + 'Intent step ' + (first.intent_step || 1));
      root.children.push(step);
      const panels = new Map();
      const ids = new Set(rows.flatMap(row => window.reviewPlaces.members(row.st).map(st => st.number)));
      let source;
      for (const { st, files, methods } of rows) {
        source = sources.get(st.step + '/' + st.number);
        const statement = branch(st.head || st.summary, window.reviewPlaces.numbers(st) + ' ' + st.counts, 'changed');
        if (st.members) statement.search = title(statement) + ' ' + st.members.map(item => item.head).join(' ');
        step.children.push(statement);
        targets.set(statement, source);
        if (!targets.has(step)) targets.set(step, source);
        for (const path of files) {
          const lines = window.reviewPlaces.lines(st).filter(line => line.file === path && line.kind === 'code');
          const added = lines.filter(line => line.side === 'new').length;
          const removed = lines.filter(line => line.side === 'old').length;
          const file = branch(path, 'File · +' + added + ' −' + removed, 'changed');
          statement.children.push(file);
          targets.set(file, source);
          for (const method of methods) {
            const { entry, status } = method;
            if (path !== entry.new?.file && path !== entry.old?.file) continue;
            const leaf = branch(nameOf(entry), window.flowData.change(entry), status);
            file.children.push(leaf);
            if (!panels.has(entry)) {
              const panel = methodPanel(method, st.step, ids, false);
              panels.set(entry, panel);
              observer.observe(panel);
            }
            targets.set(leaf, panels.get(entry));
          }
          if (!st.places) {
            sourceNodes(file, lines, targets, source, options.show);
            continue;
          }
          sourceNodes(file, st.intro.filter(line => line.kind === 'code' && line.file === path), targets, source, options.show);
          for (const place of st.places) {
            const sites = place.sites.filter(site => site.file === path);
            const code = place.lines.filter(line => line.kind === 'code' && line.file === path);
            if (!sites.length && !code.length) continue;
            const label = sites.map(site => [site.label, site.owner].filter(Boolean).join(' · ')).join(' → ');
            const node = branch(label || place.heading.print, 'Place ' + place.number, 'changed');
            const location = source.querySelector('[data-place="' + place.number + '"]');
            file.children.push(node);
            targets.set(node, location);
            sourceNodes(node, code, targets, location, options.show);
          }
        }
      }
      if (panels.size) source.after(h('div', { class: 'pf-affected rm-flows' }, ...panels.values()));
    }
    const back = action('pf-link', '↑ Back to step graph', () => host.scrollIntoView({ block: 'start' }));
    function jump(node) {
      const target = targets.get(node);
      if (!target) return;
      host.querySelector('.gf-full .gf-toggle')?.click();
      if (target.dataset.place) {
        target.closest('.statement').open = true;
        target.closest('.new-file')?.setAttribute('open', '');
      } else target.open = true;
      target.before(back);
      back.scrollIntoView({ block: 'start' });
    }
    tree(host, root, options, (node, details, select, activate) => {
      details.append(h('div', { class: 'pf-links' },
        action('pf-link', 'Whole diff ↓', () => jump(root.children[0])),
        h('span', { class: 'note' }, 'Select a statement or method to jump to its changes.')));
      if (activate) jump(node);
    }, true);
    return () => observer.disconnect();
  };
})();
