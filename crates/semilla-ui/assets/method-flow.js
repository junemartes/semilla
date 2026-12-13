// Source-level method graphs for both the offline and live intent reviews.
// ELK sees only sizes and generated ids. Repository text stays in text nodes.
'use strict';

(function () {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = (name, attrs, value) => {
    const node = document.createElementNS(ns, name);
    for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, v);
    if (value !== undefined) node.textContent = value;
    return node;
  };
  const names = { added: '+ Added', removed: '− Removed', changed: 'Δ Changed', same: 'Unchanged' };
  const sides = [['diff', 'Changes'], ['old', 'Before'], ['new', 'After']];
  const site = (at) => at.file + ':' + at.line;
  const title = (method) => {
    const a = method.old, b = method.new;
    const name = a && b && a.name !== b.name ? a.name + ' → ' + b.name : (b || a).name;
    return (a ? b ? '' : '− ' : '+ ') + name + '  ·  ' + site(b || a);
  };

  // ELK needs the final box sizes before it routes the edges. Measure in
  // the graph fonts, including fallback glyphs for non-ASCII source.
  function measure(font) {
    const context = document.createElement('canvas').getContext('2d');
    context.font = font;
    return text => Math.ceil(context.measureText(text).width);
  }
  function chunks(text, length) {
    const chars = Array.from(text), result = [];
    for (let i = 0; i < chars.length; i += length) result.push(chars.slice(i, i + length).join(''));
    return result;
  }
  function rows(node, mode, show) {
    if (['entry', 'exit'].includes((node.new || node.old).kind)) return [{ text: (node.new || node.old).text }];
    const content = window.flowCode.preview(node, mode, show);
    const pair = mode === 'diff' && node.status === 'changed';
    const chains = (side) => (node[side]?.chains || []).map(chain => chain.map(stage => show(stage.name)).join(' → '));
    const before = chains('old'), after = chains('new');
    const changed = mode === 'diff' && pair && before.join() !== after.join();
    for (const side of changed ? ['old', 'new'] : [mode === 'old' || !node.new ? 'old' : 'new']) {
      for (const chain of side === 'old' ? before : after) {
        if (!chain.includes(' → ')) continue;
        const prefix = changed ? (side === 'old' ? '− ' : '+ ') : '';
        for (const text of chunks(prefix + chain, 42)) content.push({ text, side: 'mf-chain' });
      }
    }
    return content;
  }

  function partLabel(graph, node, mode, enclosing) {
    const before = node.old?.enclosing;
    const moved = before?.parent !== enclosing?.parent || before?.part !== enclosing?.part;
    if (mode === 'diff' && node.old && node.new && moved) {
      const part = (at, side) => at ? 'L' + graph.nodes[at.parent][side].line + ' ' + at.part : 'top level';
      return part(before, 'old') + ' → ' + part(enclosing, 'new') + '  ·  ';
    }
    return enclosing ? enclosing.part + '  ·  ' : '';
  }

  function describe(graph, node, mode, show, resolve, codeWidth, titleWidth) {
    const label = mode === 'old' ? node.old : node.new || node.old;
    const kind = label.kind;
    const boundary = kind === 'entry' || kind === 'exit';
    const lines = rows(node, mode, show);
    const line = mode === 'diff' && node.old && node.new && node.old.line !== node.new.line
      ? node.old.line + ' → ' + node.new.line : label.line;
    const enclosing = label.enclosing;
    const caption = (kind === 'branch' ? 'decision' : kind) + '  ·  L' + line;
    const heading = partLabel(graph, node, mode, enclosing) + caption;
    const header = (kind === 'branch' ? '◇ ' : kind === 'loop' ? '↻ ' : '') + heading;
    const status = node.status === 'same' ? '' : names[node.status];
    let width = Math.max(220, 40 + titleWidth(header) + titleWidth(status));
    let height = 34 + 17 * lines.length;
    for (const row of lines) width = Math.max(width, 32 + codeWidth(row.text));
    const callbacks = (node.callbacks || resolve(graph, node, mode)).map(({ entry, name, line }) => {
      const caption = show(name) + ' · L' + line + ' · ' + window.flowData.change(entry).replace('Statement edit · ', '');
      const rows = chunks(caption, 37);
      const button = { entry, caption, rows, y: height, height: 32 + 17 * (rows.length - 1) };
      for (const text of rows) width = Math.max(width, 300, 36 + codeWidth('▸ ' + text));
      height += button.height + 6;
      return button;
    });
    return { kind, lines, callbacks, boundary, enclosing, caption, heading, header, status,
      line: label.line, last: label.line + label.text.split('\n').length - 1,
      width: boundary ? 92 : width, height: boundary ? 34 : height };
  }

  function edgeLabel(edge, mode) {
    if (edge.status === 'changed' && mode === 'diff') return (edge.old || 'next') + ' → ' + (edge.new || 'next');
    return (mode === 'old' ? edge.old : edge.new ?? edge.old) || '';
  }

  // The enclosing statement and its contents share a box. Keep its own
  // point as an edge endpoint, including when a path leaves the box early.
  function hierarchy(nodes) {
    const children = new Map();
    for (const node of nodes) {
      const parent = node.enclosing?.parent;
      if (!children.has(parent)) children.set(parent, []);
      children.get(parent).push(node);
    }
    function place(node) {
      const point = { id: 'n' + node.id, width: node.width, height: node.height };
      const inside = children.get(node.id);
      if (!inside) return point;
      // Back edges can push a loop below its own body. An operand such as
      // read()? in a loop header still has to run before that header.
      if (node.kind === 'loop' && !inside.some((child) => child.enclosing.part === 'value')) {
        point.layoutOptions = { 'elk.layered.layering.layerConstraint': 'FIRST' };
      }
      return { id: 's' + node.id, children: [point, ...inside.map(place)],
        layoutOptions: { 'elk.padding': '[top=30,left=20,bottom=18,right=20]' } };
    }
    return children.get(undefined).map(place);
  }

  // ELK positions points relative to their parent and routes relative to
  // the common ancestor of their endpoints. Draw in one coordinate system.
  function placeScopes(root, diagram, byId) {
    const origins = new Map(), points = [];
    function visit(box, x, y, depth) {
      x += box.x;
      y += box.y;
      if (!box.children) {
        points.push({ ...box, x, y });
        return;
      }
      origins.set(box.id, { x, y });
      if (depth) {
        const owner = byId.get(Number(box.id.slice(1)));
        const group = svg('g', { class: depth % 2 ? 'mf-scope' : 'mf-scope inset', 'data-owner': owner.id, 'data-depth': depth });
        group.append(svg('rect', { x, y, width: box.width, height: box.height, rx: 12 }));
        group.append(svg('text', { x: x + 12, y: y + 18 }, owner.caption));
        root.append(group);
      }
      box.children.forEach((child) => visit(child, x, y, depth + 1));
    }
    visit(diagram, 0, 0, 0);
    return { origins, points };
  }

  function location(graph, side, label) {
    const parts = [];
    let at = label.enclosing;
    while (at) {
      const parent = graph.nodes[at.parent][side];
      parts.unshift('L' + parent.line + ' ' + at.part);
      at = parent.enclosing;
    }
    return (label.file || graph[side].file) + ':' + label.line + (parts.length ? '  ·  ' + parts.join(' › ') : '');
  }

  let layoutEngine;
  async function arrange(graph, mode, show, resolve) {
    if (!layoutEngine) layoutEngine = new ELK();
    const visible = (item) => mode === 'diff' || item[mode] != null;
    const style = getComputedStyle(document.documentElement);
    const codeWidth = measure('bold 12px ' + style.getPropertyValue('--mono'));
    const titleWidth = measure('600 10.5px ' + style.getPropertyValue('--sans'));
    const nodes = graph.nodes.flatMap((node, id) => visible(node)
      ? [{ id, ...describe(graph, node, mode, show, resolve, codeWidth, titleWidth) }] : []);
    const edges = mode === 'diff' ? window.flowData.combinedEdges(graph) : graph.edges.filter(visible);
    const { layout, groups, head } = window.flowData.blocks(nodes, edges);
    const diagram = await layoutEngine.layout({
      id: 'method',
      layoutOptions: {
        'elk.algorithm': 'layered', 'elk.hierarchyHandling': 'INCLUDE_CHILDREN', 'elk.direction': 'DOWN', 'elk.edgeRouting': 'ORTHOGONAL',
        'elk.layered.spacing.nodeNodeBetweenLayers': '32', 'elk.spacing.nodeNode': '32',
        'elk.spacing.edgeNode': '18', 'elk.layered.nodePlacement.strategy': 'NETWORK_SIMPLEX',
        'elk.padding': '[top=15,left=22,bottom=15,right=22]'
      },
      children: hierarchy(layout),
      edges: edges.flatMap((e, i) => {
        const from = head.get(e.from), to = head.get(e.to);
        if (from === to && e.from !== e.to) return [];
        const label = edgeLabel(e, mode);
        return [{ id: 'e' + i, sources: ['n' + from], targets: ['n' + to],
          labels: label ? [{ width: label.length * 7 + 12, height: 17, text: label }] : [] }];
      })
    });
    return { diagram, nodes, edges, groups };
  }

  function definitions(root, prefix) {
    const defs = svg('defs', {});
    for (const status of Object.keys(names)) {
      const arrow = svg('marker', { id: prefix + status, markerUnits: 'userSpaceOnUse', markerWidth: 9, markerHeight: 9, refX: 8, refY: 4.5, orient: 'auto' });
      arrow.append(svg('path', { d: 'M 0 0 L 9 4.5 L 0 9 Z', class: 'mf-arrow ' + status }));
      defs.append(arrow);
    }
    root.append(defs);
  }

  function drawEdge(root, edge, layout, muted, origin, prefix) {
    const group = svg('g', { transform: 'translate(' + origin.x + ',' + origin.y + ')',
      class: 'mf-edge ' + edge.status + (muted ? ' muted' : '') });
    for (const section of layout.sections || []) {
      const points = [section.startPoint, ...(section.bendPoints || []), section.endPoint];
      group.append(svg('polyline', { points: points.map((p) => p.x + ',' + p.y).join(' '),
        'marker-end': 'url(#' + prefix + edge.status + ')' }));
    }
    for (const label of layout.labels || []) {
      group.append(svg('rect', { x: label.x, y: label.y, width: label.width, height: label.height, rx: 5 }));
      group.append(svg('text', { x: label.x + label.width / 2, y: label.y + 12, 'text-anchor': 'middle' }, label.text));
    }
    root.append(group);
  }

  function splitBlock(root, box, run, graph) {
    if (run.length === 1) return [box];
    const { x, y, width, height } = box;
    const first = run[0];
    const frame = svg('g', { class: 'mf-block ' + graph.nodes[first.id].status });
    frame.append(svg('rect', { x, y, width, height, rx: 8 }),
      svg('text', { x: x + 12, y: y + 16 }, 'Statements · L' + first.line + '–' + run.at(-1).last),
      svg('text', { x: x + width - 12, y: y + 16, 'text-anchor': 'end' }, first.status));
    root.append(frame);
    let offset = y + 22;
    return run.map(n => {
      const row = { id: 'n' + n.id, compact: true, x: x + 4, y: offset, width: width - 8, height: n.height - 18 };
      offset += row.height;
      return row;
    });
  }

  function drawPoint(root, node, info, box, select, muted, toggle, opened) {
    const { width, height } = box;
    const group = svg('g', {
      transform: 'translate(' + box.x + ',' + box.y + ')',
      class: 'mf-node ' + node.status + ' ' + info.kind + (box.compact ? ' compact' : '') + (muted ? ' muted' : ''),
      role: 'button', tabindex: 0, 'data-point': info.id,
      'aria-label': names[node.status] + ' ' + info.heading + ' ' + info.lines.map((l) => l.text).join(' ')
    });
    group.append(svg('rect', { width, height, rx: info.boundary ? 17 : 8 }));
    if (!info.boundary && !box.compact) {
      group.append(svg('text', { class: 'mf-kind', x: 12, y: 17 }, info.header));
      if (info.status) group.append(svg('text', { class: 'mf-kind', x: width - 12, y: 17, 'text-anchor': 'end' }, info.status));
    }
    info.lines.forEach((row, i) => {
      const line = svg('text', { x: info.boundary ? width / 2 : 12, y: info.boundary ? 22 : (box.compact ? 19 : 36) + i * 17,
        'text-anchor': info.boundary ? 'middle' : 'start', class: row.side, 'xml:space': 'preserve' });
      if (row.pieces) {
        for (const piece of row.pieces) line.append(svg('tspan', { class: piece.edit ? 'mf-edit' : piece.sign ? 'mf-sign' : '' }, piece.text));
      } else line.textContent = row.text;
      group.append(line);
    });
    info.callbacks.forEach(({ entry, caption, rows, y, height }) => {
      const open = opened.has(entry);
      const button = svg('g', { role: 'button', class: 'mf-callback', tabindex: 0,
        transform: 'translate(8,' + y + ')',
        'aria-label': (open ? 'Hide ' : 'Show ') + caption, 'aria-expanded': open });
      button.append(svg('rect', { width: width - 16, height, rx: 5 }));
      rows.forEach((text, i) => button.append(svg('text', { x: 8, y: 20 + i * 17 },
        (i ? '  ' : open ? '▾ ' : '▸ ') + text)));
      const activate = (event) => {
        event.stopPropagation();
        event.preventDefault();
        toggle(entry, info.id);
      };
      button.addEventListener('click', activate);
      button.addEventListener('keydown', (event) => {
        if (event.key === 'Enter' || event.key === ' ') activate(event);
      });
      group.append(button);
    });
    group.addEventListener('click', () => select(group, node));
    group.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); select(group, node); }
    });
    root.append(group);
    return group;
  }

  // Scroll within the diagram. A focus change must not move the page past the diff.
  function viewport(canvas, root, layout, changed, zoom, fit, next, anchor) {
    let index = -1;
    const view = window.graphViewport(canvas, root, layout, (scale) => {
      root.setAttribute('width', layout.width * scale);
      root.setAttribute('height', layout.height * scale);
    });
    const { center, size, fitted } = view;
    // A tall statement can extend beyond the viewport on both sides.
    // Bring its first edit into view even when that edit is near the end.
    function showChange(point) {
      const edit = point.getBoundingClientRect().height > canvas.clientHeight && point.querySelector('.mf-edit');
      center(edit || point);
    }
    zoom.forEach((button, i) => { button.onclick = () => view.zoom(i ? 1.25 : .8); });
    fit.onclick = view.fit;
    next.disabled = !changed.length;
    const position = (point) => point.transform.baseVal.getItem(0).matrix.f;
    changed.sort((a, b) => position(a) - position(b));
    next.onclick = () => {
      index = (index + 1) % changed.length;
      size(Math.max(view.scale(), 1));
      showChange(changed[index]);
      changed[index].dispatchEvent(new Event('click'));
    };
    // Keep the first edit visible when a full fit would make labels too small.
    view.follow(() => {
      if (fitted() >= .72) {
        size(fitted());
        canvas.scrollTo(0, 0);
      } else {
        size(Math.max(.88, view.widthScale()));
        const focus = root.querySelector('.mf-node[data-point="' + anchor + '"]') || changed[0] || root.querySelector('.mf-node.entry');
        if (focus) showChange(focus);
      }
    });
    return (point) => {
      const area = point.getBBox();
      size(Math.min(2, (canvas.clientWidth - 32) / area.width, (canvas.clientHeight - 32) / area.height));
      center(point);
    };
  }

  // Keep the layout promise, including while ELK is working. An identical
  // body can have different line numbers on each side of an insertion.
  const layouts = new WeakMap();
  function layout(graph, mode, show, resolve) {
    if (!layouts.has(graph)) layouts.set(graph, new Map());
    const cache = layouts.get(graph);
    if (!cache.has(mode)) cache.set(mode, arrange(graph, mode, show, resolve).catch((error) => {
      cache.delete(mode);
      throw error;
    }));
    return cache.get(mode);
  }

  let serial = 0;
  window.methodFlow = function (host, choice, body, { h, show, filtered, byStatement }) {
    let graph = choice.graph;
    const opened = choice.opened || new Set(), resolve = choice.resolve || (() => []);
    const prefix = 'mf-' + ++serial + '-';
    const pick = h('select', { 'aria-label': 'Zoom to statement or block' });
    const canvas = h('div', { class: 'mf-canvas', tabindex: 0, 'aria-label': 'Scrollable method graph' });
    const details = h('div', { class: 'mf-detail', 'aria-live': 'polite' });
    const legend = h('div', { class: 'mf-legend' });
    const button = (text, label) => h('button', { type: 'button', title: label, 'aria-label': label }, text);
    const zoom = [button('−', 'Zoom out'), button('+', 'Zoom in')];
    const close = button('Close callbacks', 'Collapse nested callbacks');
    const fit = button('Fit', 'Fit whole method'), next = button('Next change', 'Next changed node');
    const tabs = sides.map(([, label]) => button(label, label));
    let mode = choice.side || 'diff', generation = 0, focus, routes = [];
    function follow(id) {
      const point = canvas.querySelector('.mf-node[data-point="' + id + '"]');
      if (!point) return;
      point.dispatchEvent(new Event('click'));
      focus(point);
    }
    function steps(id) {
      return routes.filter(e => e.to === id || e.from === id).map(edge => {
        const forward = edge.from === id;
        const to = forward ? edge.to : edge.from;
        const node = graph.nodes[to];
        const at = mode === 'old' ? node.old : node.new || node.old;
        const place = ['entry', 'exit'].includes(at.kind) ? at.text : 'L' + at.line;
        const direction = (edgeLabel(edge, mode) || (forward ? 'Next' : 'From'));
        const side = edge.status === 'removed' ? 'Before · ' : edge.status === 'added' ? 'After · ' : '';
        return h('button', { type: 'button', title: at.text, onclick: () => follow(to) },
          side + direction + (forward ? ' → ' : ' ← ') + place);
      });
    }
    const inspector = (group, node) => {
      canvas.querySelectorAll('.selected').forEach((el) => el.classList.remove('selected'));
      group.classList.add('selected');
      context?.select(node);
      const labels = sides.slice(1).filter(([side]) => node[side]).map(([side, name]) =>
        h('div', {}, h('strong', {}, name + ' · ' + location(graph, side, node[side])),
          h('code', { class: side }, window.flowData.fragments(node[side], show).map(part =>
            part.edit ? h('mark', {}, part.text) : part.text))));
      const links = node.statements.filter((id) => choice.ids.has(id)).map((id) => h('button', {
        onclick: (event) => {
          if (section.classList.contains('mf-full')) expand.click();
          window.jumpToDiff(event.currentTarget, body, choice.step, id, h);
        }
      }, 'Statement [' + id + '] ↓'));
      const id = group.dataset.point;
      pick.value = id;
      const label = mode === 'old' ? node.old : node.new || node.old;
      const scope = (key) => canvas.querySelector('.mf-scope[data-owner="' + key + '"]');
      const area = scope(id) || scope(label.enclosing?.parent);
      const zoomTo = (target, text) => h('button', { type: 'button', onclick: () => focus(target) }, text);
      const source = context ? [h('button', { type: 'button', onclick: () => context.source(label.line) }, 'Source L' + label.line)] : [];
      details.replaceChildren(h('nav', { class: 'mf-routes', 'aria-label': 'Follow control flow' }, ...steps(Number(id)), ...source),
        ...labels, zoomTo(group, 'Focus statement'),
        ...(area ? [zoomTo(area, 'Focus block')] : []), ...links);
    };

    function toggle(entry, id) {
      if (!opened.delete(entry)) opened.add(entry);
      render(id);
    }
    async function render(owner) {
      graph = window.flowData.expand(choice.graph, opened, mode, resolve);
      const current = ++generation;
      const anchor = context?.update(mode, graph);
      close.hidden = !opened.size;
      pick.disabled = true;
      if (mode !== 'diff' && !graph[mode]) mode = 'diff';
      tabs.forEach((tab, i) => {
        const side = sides[i][0];
        tab.setAttribute('aria-pressed', mode === side);
        tab.disabled = side !== 'diff' && !graph[side];
      });
      // Unassigned operations are context in a statement review. Synthetic
      // endpoints and connecting edges often have no statement of their own.
      const muted = item => filtered && item.status !== 'same' && !choice.active(item) &&
        (item.statements.length || (byStatement && window.flowData.operation(item)));
      canvas.replaceChildren(h('p', { class: 'note' }, 'Drawing method…'));
      details.replaceChildren('Select a node to inspect its source and intent statements.');
      try {
        const { diagram, nodes, edges, groups } = await layout(graph, mode, show, resolve);
        if (current !== generation || !host.contains(canvas)) return;
        routes = edges;
        const root = svg('svg', { viewBox: '0 0 ' + diagram.width + ' ' + diagram.height, role: 'group', 'aria-label': show(title(graph)) });
        definitions(root, prefix);
        const byId = new Map(nodes.map((n) => [n.id, n]));
        const { origins, points } = placeScopes(root, diagram, byId);
        diagram.edges.forEach((edge) => {
          const data = edges[Number(edge.id.slice(1))];
          drawEdge(root, data, edge, muted(data), origins.get(edge.container), prefix);
        });
        const changed = [];
        points.flatMap(box => splitBlock(root, box, groups.get(Number(box.id.slice(1))), graph)).forEach((box) => {
          const id = Number(box.id.slice(1)), node = graph.nodes[id];
          const point = drawPoint(root, node, byId.get(id), box, inspector, muted(node), toggle, opened);
          point.ondblclick = () => focus(root.querySelector('.mf-scope[data-owner="' + id + '"]') || point);
          if (node.status !== 'same' && !muted(node) && !byId.get(id).boundary) changed.push(point);
        });
        // Match the statement totals. Entry and exit are synthetic, and
        // changes assigned to other statements are only here for context.
        const operations = nodes.filter(n => !n.boundary).map(n => graph.nodes[n.id]).filter(node => !muted(node));
        const counts = [];
        for (const status of Object.keys(names)) {
          const number = operations.filter(node => node.status === status).length;
          if (number) counts.push(h('span', { class: status }, names[status] + ' ' + number));
        }
        if (!changed.length) {
          const routesChanged = edges.some(edge => edge.status !== 'same' && (!filtered || choice.active(edge)));
          counts.unshift(h('span', { class: 'note' }, routesChanged ? 'Paths changed' : 'No operation edits'));
        }
        legend.replaceChildren(...counts, graph.nodes.some(muted) ? h('span', { class: 'note' }, byStatement ? 'Other changes dimmed' : 'Other steps dimmed') : '');
        canvas.replaceChildren(root);
        canvas.scrollTo(0, 0);
        focus = viewport(canvas, root, diagram, changed, zoom, fit, next, anchor);
        if (owner != null) {
          const point = root.querySelector('.mf-node[data-point="' + owner + '"]');
          if (point) focus(point);
        }
        const label = (id) => mode === 'old' ? graph.nodes[id].old : graph.nodes[id].new || graph.nodes[id].old;
        const byLine = nodes.filter((n) => !n.boundary).sort((a, b) => label(a.id).line - label(b.id).line);
        pick.replaceChildren(h('option', { value: '' }, 'Choose a statement or block…'), ...byLine.map(({ id }) =>
          h('option', { value: id }, 'L' + label(id).line + '  ' + label(id).text)));
        pick.disabled = !byLine.length;
        pick.onchange = () => {
          if (!pick.value) return;
          const point = root.querySelector('.mf-node[data-point="' + pick.value + '"]');
          point.dispatchEvent(new Event('click'));
          focus(root.querySelector('.mf-scope[data-owner="' + pick.value + '"]') || point);
        };
      } catch (error) {
        if (current === generation) canvas.replaceChildren(h('p', {}, 'Cannot draw this method. ' + error.message + ' Use Flow notes for the text view.'));
      }
    }
    tabs.forEach((tab, i) => { tab.onclick = () => { mode = sides[i][0]; render(); }; });
    close.onclick = () => { opened.clear(); render(); };
    const expand = button('Full screen', 'Full screen method');
    const section = h('section', { class: 'method-flow' },
      h('div', { class: 'mf-top' }, h('label', {}, 'Zoom to ', pick), h('div', { class: 'mf-modes' }, tabs)),
      h('div', { class: 'mf-tools' }, legend, h('div', { class: 'mf-zoom' }, ...zoom, fit, next, close, expand)), canvas, details);
    expand.onclick = () => {
      const full = section.classList.toggle('mf-full');
      expand.textContent = full ? 'Restore' : 'Full screen';
      expand.setAttribute('aria-label', full ? 'Restore method size' : 'Full screen method');
      expand.title = expand.getAttribute('aria-label');
      if (full) canvas.focus({ preventScroll: true });
      else {
        section.scrollIntoView({ block: 'nearest' });
        expand.focus({ preventScroll: true });
      }
    };
    section.onkeydown = (event) => {
      if (event.key === 'Escape' && section.classList.contains('mf-full')) { event.preventDefault(); expand.click(); }
    };
    expand.className = 'mf-expand';
    const context = choice.project && window.methodContext(section, choice, h, () => follow(0));
    if (context) {
      canvas.before(context.heading, context.nearby, context.pane);
      // A checked callback can hold the only decisions in its caller.
      // Keep other callbacks and all unchanged methods demand-driven.
      for (const node of graph.nodes) {
        for (const { entry } of resolve(graph, node, mode)) {
          if (!entry.body && entry.nodes.length > 3 && entry.statements?.some(id => choice.ids.has(id))) opened.add(entry);
        }
      }
    }
    host.append(section);
    render();
    if (choice.line) context.source(choice.line);
    return section;
  };
})();
