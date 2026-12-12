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

  function methods(graphs, shown) {
    const selected = new Map();
    for (const st of shown) {
      if (!selected.has(st.step)) selected.set(st.step, new Set());
      selected.get(st.step).add(st.number);
    }
    const result = [];
    for (const [step, ids] of selected) {
      const active = (item) => item.statements.some((id) => ids.has(id));
      for (const graph of graphs[step] || []) {
        if (!active(graph)) continue;
        const changes = graph.nodes.filter((node) => node.status !== 'same' && active(node));
        const score = changes.some((n) => [n.old, n.new].some((v) => v && ['branch', 'loop'].includes(v.kind))) ? 1 : 0;
        result.push({ graph, step, ids, active, score });
      }
    }
    // Start on a method with a changed decision when the step has one.
    return result.sort((a, b) => b.score - a.score);
  }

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

  function describe(node, mode, show) {
    const label = mode === 'old' ? node.old : node.new || node.old;
    const kind = label.kind;
    const boundary = kind === 'entry' || kind === 'exit';
    const lines = rows(node, mode, show);
    const line = mode === 'diff' && node.old && node.new && node.old.line !== node.new.line
      ? node.old.line + ' → ' + node.new.line : label.line;
    const heading = (kind === 'branch' ? 'decision' : kind) + '  ·  L' + line;
    const width = boundary ? 92 : Math.max(220, heading.length * 6 + 104, ...lines.map((l) => l.text.length * 7.7 + 34));
    return { kind, lines, boundary, heading, width, height: boundary ? 34 : 34 + 17 * lines.length };
  }

  function edgeLabel(edge, mode) {
    if (edge.status === 'changed' && mode === 'diff') return (edge.old || 'next') + ' → ' + (edge.new || 'next');
    return (mode === 'old' ? edge.old : edge.new ?? edge.old) || '';
  }

  let layoutEngine;
  async function arrange(graph, mode, show) {
    if (!layoutEngine) layoutEngine = new ELK();
    const visible = (item) => mode === 'diff' || item[mode] != null;
    const nodes = graph.nodes.map((node, id) => visible(node) ? { id, ...describe(node, mode, show) } : null).filter(Boolean);
    const edges = graph.edges.filter(visible);
    const diagram = await layoutEngine.layout({
      id: 'method',
      layoutOptions: {
        'elk.algorithm': 'layered', 'elk.direction': 'DOWN', 'elk.edgeRouting': 'ORTHOGONAL',
        'elk.layered.spacing.nodeNodeBetweenLayers': '32', 'elk.spacing.nodeNode': '32',
        'elk.spacing.edgeNode': '18', 'elk.layered.nodePlacement.strategy': 'NETWORK_SIMPLEX',
        'elk.padding': '[top=15,left=22,bottom=15,right=22]'
      },
      children: nodes.map((n) => ({ id: 'n' + n.id, width: n.width, height: n.height })),
      edges: edges.map((e, i) => {
        const label = edgeLabel(e, mode);
        return { id: 'e' + i, sources: ['n' + e.from], targets: ['n' + e.to],
          labels: label ? [{ width: label.length * 7 + 12, height: 17, text: label }] : [] };
      })
    });
    return { diagram, nodes, edges };
  }

  function definitions(root) {
    const defs = svg('defs', {});
    for (const status of Object.keys(names)) {
      const arrow = svg('marker', { id: 'mf-arrow-' + status, markerUnits: 'userSpaceOnUse', markerWidth: 9, markerHeight: 9, refX: 8, refY: 4.5, orient: 'auto' });
      arrow.append(svg('path', { d: 'M 0 0 L 9 4.5 L 0 9 Z', class: 'mf-arrow ' + status }));
      defs.append(arrow);
    }
    root.append(defs);
  }

  function drawEdge(root, edge, layout, muted) {
    const group = svg('g', { class: 'mf-edge ' + edge.status + (muted ? ' muted' : '') });
    for (const section of layout.sections || []) {
      const points = [section.startPoint, ...(section.bendPoints || []), section.endPoint];
      group.append(svg('polyline', { points: points.map((p) => p.x + ',' + p.y).join(' '),
        'marker-end': 'url(#mf-arrow-' + edge.status + ')' }));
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
      'aria-label': names[node.status] + ' ' + info.lines.map((l) => l.text).join(' ')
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
    zoom.forEach((button, i) => { button.onclick = () => size(Math.min(3, Math.max(.05, factor * (i ? 1.25 : .8)))); });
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
  }

  window.methodFlow = function (host, graphs, shown, body, { h, show, filtered, standalone }) {
    const choices = methods(graphs, shown);
    if (!choices.length) {
      host.append(h('p', { class: 'note' }, 'No Rust method graph for this selection.'));
      return;
    }
    const pick = h('select', { 'aria-label': 'Method' }, choices.map(({ graph, step }, i) =>
      h('option', { value: i }, (standalone ? '' : 'Step ' + step + ' · ') + title(graph))));
    const canvas = h('div', { class: 'mf-canvas', tabindex: 0, 'aria-label': 'Scrollable method graph' });
    const details = h('div', { class: 'mf-detail', 'aria-live': 'polite' });
    const legend = h('div', { class: 'mf-legend' });
    const button = (text, label) => h('button', { type: 'button', title: label, 'aria-label': label }, text);
    const zoom = [button('−', 'Zoom out'), button('+', 'Zoom in')];
    const fit = button('Fit', 'Fit whole method'), next = button('Next change', 'Next changed node');
    const tabs = sides.map(([, label]) => button(label, label));
    let mode = 'diff', generation = 0;
    const inspector = (choice, group, node) => {
      canvas.querySelectorAll('.selected').forEach((el) => el.classList.remove('selected'));
      group.classList.add('selected');
      const labels = sides.slice(1).filter(([side]) => node[side]).map(([side, name]) =>
        h('div', {}, h('strong', {}, name + ' · ' + choice.graph[side].file + ':' + node[side].line),
          h('code', {}, node[side].text)));
      const links = node.statements.filter((id) => choice.ids.has(id)).map((id) => h('button', {
        onclick: () => {
          const stmt = body.querySelector('[data-statement="' + choice.step + '/' + id + '"]');
          if (stmt) { stmt.open = true; stmt.scrollIntoView({ block: 'center' }); stmt.querySelector('summary').focus({ preventScroll: true }); }
        }
      }, 'Statement [' + id + '] ↓'));
      details.replaceChildren(...labels, ...links);
    };

    async function render() {
      const current = ++generation;
      const choice = choices[pick.selectedIndex], graph = choice.graph;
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
        const { diagram, nodes, edges } = await arrange(graph, mode, show);
        if (current !== generation || !host.contains(canvas)) return;
        const root = svg('svg', { viewBox: '0 0 ' + diagram.width + ' ' + diagram.height, role: 'group', 'aria-label': show(title(graph)) });
        definitions(root);
        diagram.edges.forEach((edge) => {
          const data = edges[Number(edge.id.slice(1))];
          drawEdge(root, data, edge, muted(data));
        });
        const changed = [];
        const byId = new Map(nodes.map((n) => [n.id, n]));
        diagram.children.forEach((box) => {
          const id = Number(box.id.slice(1)), node = graph.nodes[id];
          const point = drawPoint(root, node, byId.get(id), box, (g,n) => inspector(choice, g, n), muted(node));
          if (node.status !== 'same' && !muted(node)) changed.push(point);
        });
        const counts = Object.keys(names).map((status) => {
          const number = nodes.filter(({ id }) => graph.nodes[id].status === status && !muted(graph.nodes[id])).length;
          return h('span', { class: status }, names[status] + ' ' + number);
        });
        legend.replaceChildren(...counts, graph.nodes.some(muted) ? h('span', { class: 'note' }, 'Other steps dimmed') : '');
        canvas.replaceChildren(root);
        canvas.scrollTo(0, 0);
        viewport(canvas, root, diagram, changed, zoom, fit, next);
      } catch (error) {
        if (current === generation) canvas.replaceChildren(h('p', {}, 'Cannot draw this method. ' + error.message + ' Use Flow notes for the text view.'));
      }
    }
    tabs.forEach((tab, i) => { tab.onclick = () => { mode = sides[i][0]; render(); }; });
    pick.onchange = render;
    host.append(h('section', { class: 'method-flow' },
      h('div', { class: 'mf-top' }, h('label', {}, 'Method ', pick), h('div', { class: 'mf-modes' }, tabs)),
      h('div', { class: 'mf-tools' }, legend, h('div', { class: 'mf-zoom' }, ...zoom, fit, next)), canvas, details));
    render();
  };
})();
