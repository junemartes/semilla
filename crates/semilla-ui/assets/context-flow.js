// Unchanged methods carry syntax in source order. Only an opened method
// needs a control flow graph. Its identity belongs to this pair of trees.
'use strict';

(function () {
  const built = new WeakMap();

  function build(source) {
    const nodes = [], edges = [], frames = [];
    let residual = 1;
    function point(expr, kind = 'statement') {
      const label = { line: expr.line, text: expr.text, kind };
      if (expr.chains) label.chains = expr.chains;
      const old = expr.old_line ? { ...label, line: expr.old_line } : label;
      return nodes.push({ old, new: label, status: 'same', statements: [] }) - 1;
    }
    function edge(from, to, label = '') {
      edges.push({ from, to, old: label, new: label, status: 'same', statements: [] });
    }
    const boundary = (kind, text) => point({ text, line: source.new.line, old_line: source.old.line }, kind);
    const entry = boundary('entry', 'Entry'), exit = boundary('exit', 'Exit');

    // Nested statements already have a parent. Only the outermost points
    // of a newly built range attach to the surrounding statement.
    function enclose(parent, part, start, end = nodes.length) {
      for (let i = start; i < end; i++) {
        nodes[i].old.enclosing ??= { parent, part };
        nodes[i].new.enclosing ??= { parent, part };
      }
    }
    function inside(parent, part, draw) {
      const start = nodes.length, first = draw();
      enclose(parent, part, start);
      return first;
    }
    // A block is built backwards from the statement that follows it.
    const block = (items, next) => items.reduceRight((to, expr) => statement(expr, to), next);
    const body = (id, part, items, next) => inside(id, part, () => block(items, next));
    const evaluate = (expr, id) => expr.inputs ? body(id, 'value', expr.inputs, id) : id;

    function logical(expr, yes, no, right, part) {
      const start = nodes.length, rhs = right(), end = nodes.length;
      const decision = test(expr.left, expr.and ? rhs : yes, expr.and ? no : rhs);
      enclose(decision.head, part, start, end);
      return decision;
    }
    function test(expr, yes, no) {
      if (expr.kind === 'logical') {
        return logical(expr, yes, no, () => test(expr.right[0], yes, no).first, 'condition');
      }
      const head = point(expr, 'branch');
      edge(head, yes, 'true');
      edge(head, no, 'false');
      return { head, first: evaluate(expr, head) };
    }
    function choose(expr, next) {
      const start = nodes.length, yes = block(expr.yes, next), middle = nodes.length;
      const no = block(expr.no, next), end = nodes.length;
      const decision = test(expr.condition, yes, no);
      enclose(decision.head, 'then', start, middle);
      enclose(decision.head, 'else', middle, end);
      return decision.first;
    }
    function match(expr, next) {
      const head = point(expr);
      const first = inside(head, 'arm', () => expr.arms.reduceRight((other, arm) => {
        const id = point(arm, 'branch');
        const run = body(id, 'body', arm.body, next);
        const guard = arm.guard.length && other != null
          ? inside(id, 'guard', () => test(arm.guard[0], run, other).first) : run;
        edge(id, guard, 'match');
        if (other != null && !arm.wildcard) edge(id, other, 'next arm');
        return id;
      }, null));
      if (first != null) edge(head, first);
      return evaluate(expr, head);
    }
    function repeat(expr, next) {
      const id = point(expr, 'loop'), first = evaluate(expr, id);
      frames.push({ name: expr.name, after: next, restart: expr.keyword === 'for' ? id : first });
      const run = body(id, 'body', expr.body, expr.condition.length ? id : frames.at(-1).restart);
      frames.pop();
      if (expr.condition.length) {
        edge(id, inside(id, 'condition', () => test(expr.condition[0], run, next).first));
      } else {
        const [enter, leave] = { while: ['true', 'false'], for: ['item', 'done'], loop: ['body'] }[expr.keyword];
        edge(id, run, enter);
        if (leave) edge(id, next, leave);
      }
      return first;
    }
    function statement(expr, next) {
      if (expr.kind === 'if') return choose(expr, next);
      if (expr.kind === 'match') return match(expr, next);
      if (expr.kind === 'loop') return repeat(expr, next);
      if (expr.kind === 'logical') return logical(expr, next, next, () => block(expr.right, next), 'value').first;
      const id = point(expr, ['let_else', 'try'].includes(expr.kind) ? 'branch' : 'statement');
      switch (expr.kind) {
        case 'block': {
          const prior = residual;
          if (expr.catches) residual = next;
          if (expr.name) frames.push({ name: expr.name, after: next });
          edge(id, body(id, 'body', expr.body, next));
          if (expr.name) frames.pop();
          residual = prior;
          break;
        }
        case 'break':
        case 'continue': {
          const target = frames.findLast((frame) => expr.name ? frame.name === expr.name : frame.restart != null);
          edge(id, (expr.kind === 'break' ? target?.after : target?.restart) ?? exit, expr.kind);
          break;
        }
        case 'return': edge(id, exit, 'return'); break;
        case 'let_else':
          edge(id, next, 'match');
          edge(id, body(id, 'else', expr.failure, next), 'else');
          break;
        case 'try':
          edge(id, next, 'success');
          edge(id, residual, 'residual');
          break;
        default: edge(id, next);
      }
      return evaluate(expr, id);
    }
    edge(entry, block(source.body, exit));
    return { deferred: true, old: source.old, new: source.new, nodes, edges, statements: [] };
  }

  window.contextGraph = (source) => {
    if (!built.has(source)) built.set(source, build(source));
    return built.get(source);
  };
})();
