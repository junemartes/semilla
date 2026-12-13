// Each callback has its own entry, exit and paths. Its opening token only
// identifies it within a file on one side of the current pair of trees.
'use strict';
(function () {
  const sides = ['new', 'old'];
  const indexes = new WeakMap();
  function callbacks(project, graphs) {
    if (indexes.has(project)) return indexes.get(project);
    const entries = new Map();
    const key = (side, file, token) => side + '/' + token + '/' + file;
    for (const entry of [...graphs, ...(project.context || [])]) {
      for (const side of sides) {
        const site = entry[side];
        if (site?.callback != null) entries.set(key(side, site.file, site.callback), entry);
      }
    }
    function resolve(graph, node, mode) {
      const result = [], seen = new Set();
      for (const side of mode === 'diff' ? sides : [mode]) {
        // Deferred bodies store the syntax of the new side once for both.
        const source = graph.deferred ? 'new' : side;
        for (const chain of node[side]?.chains || []) {
          for (const stage of chain) {
            for (const id of stage.callbacks || []) {
              const entry = entries.get(key(source, graph[source].file, id));
              if (!entry?.[side] || seen.has(entry)) continue;
              seen.add(entry);
              const column = stage.callbacks.length > 1 ? ':' + entry[side].name.split(' ').at(-1) : '';
              result.push({ entry, name: stage.name, line: entry[side].line + column });
            }
          }
        }
      }
      return result;
    }
    // Only checked bodies are indexed here. Do not construct unchanged graphs
    // to find their callbacks. A moved closure can have two distinct owners.
    const parents = new Map();
    for (const graph of graphs) {
      for (const node of graph.nodes || []) {
        for (const { entry } of resolve(graph, node, 'diff')) {
          if (!parents.has(entry)) parents.set(entry, graph);
          else if (parents.get(entry) !== graph) parents.set(entry, null);
        }
      }
    }
    resolve.root = (entry, path) => {
      const seen = new Set();
      while (parents.get(entry) && !seen.has(entry)) {
        seen.add(entry);
        path?.add(entry);
        entry = parents.get(entry);
      }
      return entry;
    };
    indexes.set(project, resolve);
    return resolve;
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

  function operation(item) {
    const kind = (item.new || item.old)?.kind;
    return !!kind && kind !== 'entry' && kind !== 'exit';
  }

  function change(entry) {
    if (!entry.old) return 'Body added';
    if (!entry.new) return 'Body removed';
    if (entry.body) return 'Flow unchanged';
    const decision = (label) => ['branch', 'loop'].includes(label?.kind);
    if (combinedEdges(entry).some(e => e.status !== 'same') ||
        entry.nodes.some(n => n.status !== 'same' && (decision(n.old) || decision(n.new)))) return 'Control flow changed';
    return entry.nodes.some(n => n.status !== 'same') ? 'Statement edit · flow unchanged' : 'Flow unchanged';
  }

  // Remap the nested indices into a temporary layout. Never add a
  // fallthrough edge between the callback and its enclosing method.
  function expand(base, opened, mode, resolve) {
    if (!opened.size) return base;
    const nodes = [], edges = [], drawn = new Set();
    function include(graph, owner, part) {
      const offset = nodes.length;
      function label(value, side) {
        if (!value) return value;
        const at = value.enclosing;
        const enclosing = at ? { ...at, parent: offset + at.parent } :
          nodes[owner]?.[side] ? { parent: owner, part } : undefined;
        return { ...value, file: graph[side].file, enclosing };
      }
      for (const node of graph.nodes) {
        nodes.push({ ...node, old: label(node.old, 'old'), new: label(node.new, 'new'),
          callbacks: resolve(graph, node, mode) });
      }
      for (const edge of graph.edges) edges.push({ ...edge, from: edge.from + offset, to: edge.to + offset });
      graph.nodes.forEach((_, i) => {
        for (const { entry, name } of nodes[offset + i].callbacks) {
          if (!opened.has(entry) || drawn.has(entry)) continue;
          drawn.add(entry);
          include(entry.body ? window.contextGraph(entry) : entry, offset + i, name);
        }
      });
    }
    include(base);
    return { ...base, nodes, edges };
  }

  // Only contract consecutive fallthrough points for layout. Keep every
  // original point and edge for selection, source links and route traversal.
  function blocks(nodes, edges) {
    const byId = new Map(nodes.map(node => [node.id, node]));
    const owners = new Set(nodes.map(n => n.enclosing?.parent));
    const incoming = new Map(), outgoing = new Map();
    for (const edge of edges) {
      incoming.set(edge.to, (incoming.get(edge.to) || 0) + 1);
      outgoing.set(edge.from, (outgoing.get(edge.from) || 0) + 1);
    }
    const simple = n => n.kind === 'statement' && !n.callbacks.length && !owners.has(n.id);
    const next = new Map(), tails = new Set();
    for (const edge of edges) {
      if (edge.old || edge.new || outgoing.get(edge.from) !== 1 || incoming.get(edge.to) !== 1) continue;
      const a = byId.get(edge.from), b = byId.get(edge.to);
      if (!simple(a) || !simple(b) || a.status !== b.status || a.line > b.line || b.line > a.last + 3) continue;
      if (a.enclosing?.parent !== b.enclosing?.parent || a.enclosing?.part !== b.enclosing?.part) continue;
      next.set(a.id, b);
      tails.add(b.id);
    }
    const groups = new Map(), head = new Map(), layout = [];
    function append(node) {
      let run = [];
      while (node && !head.has(node.id)) {
        if (!run.length || run.length === 6) {
          run = [];
          groups.set(node.id, run);
        }
        run.push(node);
        head.set(node.id, run[0].id);
        node = next.get(node.id);
      }
    }
    nodes.filter(n => !tails.has(n.id)).forEach(append);
    // A cycle without an external predecessor must retain its closing edge.
    for (const node of nodes) {
      if (!head.has(node.id)) {
        head.set(node.id, node.id);
        groups.set(node.id, [node]);
      }
    }
    for (const run of groups.values()) {
      if (run.length === 1) layout.push(run[0]);
      else layout.push({ ...run[0], width: Math.max(...run.map(n => n.width)) + 8,
        height: 28 + run.reduce((sum, n) => sum + n.height - 18, 0) });
    }
    return { layout, groups, head };
  }

  // Rust supplies UTF-8 byte ranges. Combine adjacent marked tokens, keeping
  // whitespace between them, before splitting text into display lines.
  function fragments(label, show) {
    if (!label.edits?.length) return [{ text: show(label.text) }];
    const bytes = new TextEncoder().encode(label.text);
    const decoder = new TextDecoder();
    const text = (start, end) => show(decoder.decode(bytes.subarray(start, end)));
    let cursor = 0;
    const parts = [];
    for (const [start, end] of label.edits) {
      const gap = text(cursor, start);
      if (parts.length && !gap.trim()) parts.at(-1).text += gap + text(start, end);
      else {
        if (gap) parts.push({ text: gap });
        parts.push({ text: text(start, end), edit: true });
      }
      cursor = end;
    }
    if (cursor < bytes.length) parts.push({ text: text(cursor) });
    return parts;
  }

  window.flowData = { blocks, callbacks, change, combinedEdges, expand, fragments, operation };
})();
