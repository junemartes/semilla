// Moved code stays in its place, with a link to the other place. A panel shows the other place.
'use strict';

(graph => {
  const { breakable } = graph.text;
  const { KIND, headWords } = graph.rows;
  const { together, flowing, rowHtml, runs, shownRows, spans } = graph.lines;
  const NEAR = 14;     // the most rows of the panel on each side of the move
  const PLAIN = 2;     // the most rows with no change on each side

  // The rows of one end of a move.
  function rowsOf(end, indent) {
    const rows = graph.brackets.hidePunctuation(end.rows, graph.brackets.SIDES_OF_MOVE);
    return runs(rows).map(run => {
      const shown = run.note || !graph.mode.flow ? [] : shownRows(run.rows);
      if (shown.length < 2) return run.rows.map(row => rowHtml(row, -indent)).join('');
      return together(shown.map(({ row }) => row), -indent, flowing(spans(shown, -indent)));
    }).join('');
  }

  function html(id, indent) {
    const move = graph.project.moves[id];
    const [own, other] = move.endsFor(graph.state.at?.member);
    const link = `<span>moved ${own === move.to ? 'from' : 'to'}</span> <b>${breakable(other.member.place)}</b>`;
    return `<div class="move"><a class="move-link" data-act="move" data-move="${id}" style="--indent:${indent}">` +
      `${link}</a>${rowsOf(own, indent)}</div>`;
  }

  // The words of the head of an item that moves as a whole, as `headWords` gives them. A word that
  // the item does not have now is in a removed row of the old place.
  function headOf(member) {
    const row = member.content.rows?.find(({ kind, isCode }) => isCode || kind === KIND.move);
    if (row?.kind !== KIND.move) return [];
    const [own, other] = graph.project.moves[row.move].endsFor(member);
    const headRow = ({ rows }) => rows.filter(({ isCode }) => isCode).filter(one => one.marks('n').length).slice(0, 1);
    return headWords([...headRow(other).filter(({ kind }) => kind === KIND.removed), ...headRow(own)]);
  }

  // The first or the last row that the panel shows, from the row of the move.
  function edge(rows, at, direction) {
    let k = at;
    let plain = 0;
    const isNear = next => next && next.kind !== KIND.note && Math.abs(k + direction - at) < NEAR;
    while (isNear(rows[k + direction])) {
      if (rows[k + direction].kind === KIND.same && ++plain > PLAIN) break;
      k += direction;
    }
    return k;
  }

  // The change around the place of a move.
  function codeHtml(id, member) {
    const { rows } = member.content;
    const at = rows.findIndex(row => row.move === id);
    const near = rows.slice(edge(rows, at, -1), edge(rows, at, 1) + 1);
    const base = Math.min(...near.map(row => row.indent));
    return near.map(row => {
      if (row.move === null) return rowHtml(row, base);
      const [own] = graph.project.moves[row.move].endsFor(member);
      return `<div class="${row.move === id ? 'from' : ''}">${rowsOf(own, row.indent - base)}</div>`;
    }).join('');
  }

  // Open the panel with the other place of a move.
  function open(id) {
    const move = graph.project.moves[id];
    const [, other] = move.endsFor(graph.state.at?.member);
    const isFrom = other === move.from;
    const { member } = other;
    graph.dialog.openPanel({
      color: member.item.color,
      above: `Moved ${isFrom ? 'from' : 'to'}`,
      title: breakable(member.place),
      below: `${breakable(other.shortPath)}, ${other.lineText}`,
      body: codeHtml(id, member),
      end: `<button type="button" class="button primary" data-act="follow" data-move="${id}" ` +
        `data-member="${member.id}">${isFrom ? 'Open the original diff' : 'Open the new place'}</button>`,
    });
    const body = document.querySelector('#panel .panel-body');
    const start = body.querySelector('.from');
    if (start) body.scrollTop = start.offsetTop - body.offsetTop - 44;
  }

  graph.moves = { html, headOf, open };
})(SemillaGraph);
