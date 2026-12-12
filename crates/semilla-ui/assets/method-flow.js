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

  const clip = (text, max) => text.length > max ? text.slice(0, max - 1) + '…' : text;
  function rows(node, mode, show) {
    const content = [];
    const pair = mode === 'diff' && node.status === 'changed';
    for (const side of ['old', 'new']) {
      if (!node[side] || (mode !== 'diff' && side !== mode)) continue;
      if (mode === 'diff' && !pair && side === 'old' && node.new) continue;
      const mark = pair ? (side === 'old' ? '− ' : '+ ') : '';
      const value = clip(show(node[side].text), 120);
      // Keep short paths compact. The detail panel has the full label.
      let rest = value, prefix = mark;
      while (rest) {
        const part = rest.slice(0, 40);
        const boundary = Math.max(part.lastIndexOf(' '), part.lastIndexOf('.'));
        const length = rest.length > 40 && boundary > 16 ? boundary : part.length;
        content.push({ text: prefix + rest.slice(0, length), side: pair ? side : '' });
        rest = rest.slice(length).trimStart();
        prefix = '  ';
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

  function describe(graph, node, mode, show) {
    const label = mode === 'old' ? node.old : node.new || node.old;
    const kind = label.kind;
    const boundary = kind === 'entry' || kind === 'exit';
    const lines = rows(node, mode, show);
    const line = mode === 'diff' && node.old && node.new && node.old.line !== node.new.line
      ? node.old.line + ' → ' + node.new.line : label.line;
    const enclosing = label.enclosing;
    const caption = (kind === 'branch' ? 'decision' : kind) + '  ·  L' + line;
    const heading = partLabel(graph, node, mode, enclosing) + caption;
    const width = boundary ? 92 : Math.max(220, heading.length * 6 + 104, ...lines.map((l) => l.text.length * 7.7 + 34));
    return { kind, lines, boundary, enclosing, caption, heading, width, height: boundary ? 34 : 34 + 17 * lines.length };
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
    return graph[side].file + ':' + label.line + (parts.length ? '  ·  ' + parts.join(' › ') : '');
  }

  // Compare like outcomes up to the first shared point. Only a run of
  // single-entry fallthrough statements can be read as an inline diff.
  // Keep the original routes for jumps, decisions and changed destinations.
  function combinedEdges({ nodes, edges }) {
    const incoming = nodes.map(() => 0), outgoing = nodes.map(() => []);
    for (const edge of edges) {
      incoming[edge.to]++;
      outgoing[edge.from].push(edge);
    }
    function run(first, side) {
      const path = [first];
      let at = first.to;
      while (!nodes[at].old || !nodes[at].new) {
        const next = outgoing[at];
        if (nodes[at][side]?.kind !== 'statement' || incoming[at] !== 1 ||
            next.length !== 1 || next[0][side] !== '') return null;
        path.push(next[0]);
        at = next[0].to;
      }
      return { path, at };
    }
    // A direct edge to the join can carry different labels on the two
    // sides when one branch loses its last statement and another gains one.
    // Track the two projections separately until both have been considered.
    const used = { old: new Set(), new: new Set() }, combined = [];
    function pair(routes, from) {
      const outcomes = new Map();
      for (const edge of routes) {
        for (const side of ['old', 'new']) {
          const label = edge[side];
          if (label == null) continue;
          if (!outcomes.has(label)) outcomes.set(label, { old: [], new: [] });
          outcomes.get(label)[side].push(edge);
        }
      }
      for (const [label, { old, new: next }] of outcomes) {
        if (old.length !== 1 || next.length !== 1 || old[0] === next[0]) continue;
        const left = run(old[0], 'old'), right = run(next[0], 'new');
        if (!left || !right || left.at !== right.at) continue;
        left.path.forEach((edge) => used.old.add(edge));
        right.path.forEach((edge) => used.new.add(edge));
        let prev = from;
        for (const edge of [...left.path.slice(0, -1), ...right.path]) {
          const text = prev === from ? label : '';
          combined.push({ from: prev, to: edge.to, old: text, new: text, status: 'same', statements: [] });
          prev = edge.to;
        }
      }
    }
    outgoing.forEach((routes, from) => {
      if (routes.length > 1 && nodes[from].old && nodes[from].new) pair(routes, from);
    });
    if (!combined.length) return edges;
    for (const edge of edges) {
      const old = used.old.has(edge), next = used.new.has(edge);
      if (!old && !next) combined.push(edge);
      else if (!old && edge.old != null) combined.push({ ...edge, new: null, status: 'removed' });
      else if (!next && edge.new != null) combined.push({ ...edge, old: null, status: 'added' });
    }
    return combined;
  }

  let layoutEngine;
  async function arrange(graph, mode, show) {
    if (!layoutEngine) layoutEngine = new ELK();
    const visible = (item) => mode === 'diff' || item[mode] != null;
    const nodes = graph.nodes.map((node, id) => visible(node) ? { id, ...describe(graph, node, mode, show) } : null).filter(Boolean);
    const edges = mode === 'diff' ? combinedEdges(graph) : graph.edges.filter(visible);
    const diagram = await layoutEngine.layout({
      id: 'method',
      layoutOptions: {
        'elk.algorithm': 'layered', 'elk.hierarchyHandling': 'INCLUDE_CHILDREN', 'elk.direction': 'DOWN', 'elk.edgeRouting': 'ORTHOGONAL',
        'elk.layered.spacing.nodeNodeBetweenLayers': '32', 'elk.spacing.nodeNode': '32',
        'elk.spacing.edgeNode': '18', 'elk.layered.nodePlacement.strategy': 'NETWORK_SIMPLEX',
        'elk.padding': '[top=15,left=22,bottom=15,right=22]'
      },
      children: hierarchy(nodes),
      edges: edges.map((e, i) => {
        const label = edgeLabel(e, mode);
        return { id: 'e' + i, sources: ['n' + e.from], targets: ['n' + e.to],
          labels: label ? [{ width: label.length * 7 + 12, height: 17, text: label }] : [] };
      })
    });
    return { diagram, nodes, edges };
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

  function drawPoint(root, node, info, box, select, muted) {
    const { width, height } = box;
    const group = svg('g', {
      transform: 'translate(' + box.x + ',' + box.y + ')',
      class: 'mf-node ' + node.status + ' ' + info.kind + (muted ? ' muted' : ''),
      role: 'button', tabindex: 0, 'data-point': info.id,
      'aria-label': names[node.status] + ' ' + info.heading + ' ' + info.lines.map((l) => l.text).join(' ')
    });
    group.append(svg('rect', { width, height, rx: info.boundary ? 17 : 8 }));
    if (!info.boundary) {
      const prefix = info.kind === 'branch' ? '◇ ' : info.kind === 'loop' ? '↻ ' : '';
      group.append(svg('text', { class: 'mf-kind', x: 12, y: 17 }, prefix + info.heading));
      if (node.status !== 'same') group.append(svg('text', { class: 'mf-kind', x: width - 12, y: 17, 'text-anchor': 'end' }, names[node.status]));
    }
    info.lines.forEach((row, i) => group.append(svg('text', { x: info.boundary ? width / 2 : 12, y: info.boundary ? 22 : 36 + i * 17,
      'text-anchor': info.boundary ? 'middle' : 'start', class: row.side }, row.text)));
    group.addEventListener('click', () => select(group, node));
    group.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); select(group, node); }
    });
    root.append(group);
    return group;
  }

  // Scroll within the diagram. A focus change must not move the page past the diff.
  function viewport(canvas, root, layout, changed, zoom, fit, next) {
    let factor = 1, index = -1;
    const size = (scale) => {
      factor = scale;
      root.setAttribute('width', layout.width * scale);
      root.setAttribute('height', layout.height * scale);
    };
    const fitted = () => Math.min(1, (canvas.clientWidth - 2) / layout.width, (canvas.clientHeight - 2) / layout.height);
    const reset = () => size(fitted());
    const selected = () => root.querySelector('.mf-node.selected');
    zoom.forEach((button, i) => { button.onclick = () => {
      const current = selected();
      const bounds = root.getBoundingClientRect();
      const view = canvas.getBoundingClientRect();
      const x = (view.left + view.width / 2 - bounds.left) / factor;
      const y = (view.top + view.height / 2 - bounds.top) / factor;
      size(Math.min(3, Math.max(fitted() / 2, factor * (i ? 1.25 : .8))));
      if (current) center(current);
      else canvas.scrollTo(x * factor - view.width / 2, y * factor - view.height / 2);
    }; });
    fit.onclick = reset;
    next.disabled = !changed.length;
    const center = (point) => {
      const rect = point.getBoundingClientRect(), view = canvas.getBoundingClientRect();
      canvas.scrollBy(rect.left - view.left + (rect.width - view.width) / 2, rect.top - view.top + (rect.height - view.height) / 2);
    };
    const position = (point) => point.transform.baseVal.getItem(0).matrix.f;
    changed.sort((a, b) => position(a) - position(b));
    next.onclick = () => {
      index = (index + 1) % changed.length;
      size(Math.max(factor, 1));
      center(changed[index]);
      changed[index].dispatchEvent(new Event('click'));
    };
    // Open a large diagram on its first edit. Fit reveals the full shape.
    if (fitted() >= .72) reset();
    else {
      size(1);
      const focus = changed[0] || root.querySelector('.mf-node.entry');
      if (focus) center(focus);
    }
    return (point) => {
      const area = point.getBBox();
      size(Math.min(2, (canvas.clientWidth - 32) / area.width, (canvas.clientHeight - 32) / area.height));
      center(point);
    };
  }

  // Keep the layout promise, including while ELK is working. An identical
  // body can have different line numbers on each side of an insertion.
  const layouts = new WeakMap();
  function layout(graph, mode, show) {
    if (!layouts.has(graph)) layouts.set(graph, new Map());
    const cache = layouts.get(graph);
    if (!cache.has(mode)) cache.set(mode, arrange(graph, mode, show).catch((error) => {
      cache.delete(mode);
      throw error;
    }));
    return cache.get(mode);
  }

  let serial = 0;
  window.methodFlow = function (host, choice, body, { h, show, filtered, byStatement }) {
    const graph = choice.graph, prefix = 'mf-' + ++serial + '-';
    const pick = h('select', { 'aria-label': 'Zoom to statement or block' });
    const canvas = h('div', { class: 'mf-canvas', tabindex: 0, 'aria-label': 'Scrollable method graph' });
    const details = h('div', { class: 'mf-detail', 'aria-live': 'polite' });
    const legend = h('div', { class: 'mf-legend' });
    const button = (text, label) => h('button', { type: 'button', title: label, 'aria-label': label }, text);
    const zoom = [button('−', 'Zoom out'), button('+', 'Zoom in')];
    const fit = button('Fit', 'Fit whole method'), next = button('Next change', 'Next changed node');
    const tabs = sides.map(([, label]) => button(label, label));
    let mode = 'diff', generation = 0, focus;
    const inspector = (group, node) => {
      canvas.querySelectorAll('.selected').forEach((el) => el.classList.remove('selected'));
      group.classList.add('selected');
      const labels = sides.slice(1).filter(([side]) => node[side]).map(([side, name]) =>
        h('div', {}, h('strong', {}, name + ' · ' + location(choice.graph, side, node[side])),
          h('code', {}, node[side].text)));
      const links = node.statements.filter((id) => choice.ids.has(id)).map((id) => h('button', {
        onclick: () => {
          const stmt = body.querySelector('[data-statement="' + choice.step + '/' + id + '"]');
          if (stmt) { stmt.open = true; stmt.scrollIntoView({ block: 'center' }); stmt.querySelector('summary').focus({ preventScroll: true }); }
        }
      }, 'Statement [' + id + '] ↓'));
      const id = group.dataset.point;
      pick.value = id;
      const label = mode === 'old' ? node.old : node.new || node.old;
      const scope = (key) => canvas.querySelector('.mf-scope[data-owner="' + key + '"]');
      const area = scope(id) || scope(label.enclosing?.parent);
      const zoomTo = (target, text) => h('button', { type: 'button', onclick: () => focus(target) }, text);
      details.replaceChildren(...labels, zoomTo(group, 'Focus statement'),
        ...(area ? [zoomTo(area, 'Focus block')] : []), ...links);
    };

    async function render() {
      const current = ++generation;
      pick.disabled = true;
      if (mode !== 'diff' && !graph[mode]) mode = 'diff';
      tabs.forEach((tab, i) => {
        const side = sides[i][0];
        tab.setAttribute('aria-pressed', mode === side);
        tab.disabled = side !== 'diff' && !graph[side];
      });
      const muted = (item) => filtered && item.status !== 'same' && item.statements.length && !choice.active(item);
      canvas.replaceChildren(h('p', { class: 'note' }, 'Drawing method…'));
      details.replaceChildren('Select a node to inspect its source and intent statements.');
      try {
        const { diagram, nodes, edges } = await layout(graph, mode, show);
        if (current !== generation || !host.contains(canvas)) return;
        const root = svg('svg', { viewBox: '0 0 ' + diagram.width + ' ' + diagram.height, role: 'group', 'aria-label': show(title(graph)) });
        definitions(root, prefix);
        const byId = new Map(nodes.map((n) => [n.id, n]));
        const { origins, points } = placeScopes(root, diagram, byId);
        diagram.edges.forEach((edge) => {
          const data = edges[Number(edge.id.slice(1))];
          drawEdge(root, data, edge, muted(data), origins.get(edge.container), prefix);
        });
        const changed = [];
        points.forEach((box) => {
          const id = Number(box.id.slice(1)), node = graph.nodes[id];
          const point = drawPoint(root, node, byId.get(id), box, inspector, muted(node));
          point.ondblclick = () => focus(root.querySelector('.mf-scope[data-owner="' + id + '"]') || point);
          if (node.status !== 'same' && !muted(node)) changed.push(point);
        });
        const counts = Object.keys(names).map((status) => {
          const number = nodes.filter(({ id }) => graph.nodes[id].status === status && !muted(graph.nodes[id])).length;
          return h('span', { class: status }, names[status] + ' ' + number);
        });
        legend.replaceChildren(...counts, graph.nodes.some(muted) ? h('span', { class: 'note' }, byStatement ? 'Other statements dimmed' : 'Other steps dimmed') : '');
        canvas.replaceChildren(root);
        canvas.scrollTo(0, 0);
        focus = viewport(canvas, root, diagram, changed, zoom, fit, next);
        const label = (id) => mode === 'old' ? graph.nodes[id].old : graph.nodes[id].new || graph.nodes[id].old;
        const byLine = nodes.filter((n) => !n.boundary).sort((a, b) => label(a.id).line - label(b.id).line);
        pick.replaceChildren(h('option', { value: '' }, 'Choose a statement or block…'), ...byLine.map(({ id }) =>
          h('option', { value: id }, 'L' + label(id).line + '  ' + clip(label(id).text, 95))));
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
    host.append(h('section', { class: 'method-flow' },
      h('div', { class: 'mf-top' }, h('label', {}, 'Zoom to ', pick), h('div', { class: 'mf-modes' }, tabs)),
      h('div', { class: 'mf-tools' }, legend, h('div', { class: 'mf-zoom' }, ...zoom, fit, next)), canvas, details));
    render();
  };
})();
