// The rows of a box: one row on a line, rows that share a line, a comment, or a case of a match.
'use strict';

(graph => {
  const { plainText, units } = graph.text;
  const { KIND, numbersIn } = graph.rows;
  const { showRow } = graph.show;
  const { isNote, notesHtml, buttonFor } = graph.notes;
  const NO_ROW = 99;   // a level that is larger than the indent of each row
  const last = list => list[list.length - 1];
  const levelOf = rows => Math.min(...rows.map(row => row.indent), NO_ROW);

  // The part of the row that a line holds, for the search of a row in a page.
  const cutOf = ({ from, to }) => from === 0 && to === Infinity ? '' : `${from ? 1 : 0}${to === Infinity ? '' : '+'}`;

  function line(row, base, html, tag = 'div', cut = cutOf(row)) {
    const place = tag === 'div' ? ` style="--indent:${Math.max(0, row.indent - base)}"` : '';
    const marks = (cut ? ` data-cut="${cut}"` : '') + (row.source.innerReturn ? ' data-inner="1"' : '');
    return `<${tag} class="line ${row.kindName}"${marks}${place}>${html}</${tag}>`;
  }

  // Rows that share one line. The line has the color of its rows when they have the same one.
  function together(rows, base, html) {
    const [first] = rows;
    const color = rows.every(row => row.kind === first.kind) ? ` ${first.kindName}` : '';
    return `<div class="joined rows${color}" style="--indent:${Math.max(0, first.indent - base)}">${html}</div>`;
  }

  // The space between two rows in one line.
  function glue(before, after) {
    const [left, right] = [plainText(before), plainText(after)];
    const isCall = /^λ \w+$/.test(left.trim()) && right.startsWith('(');
    return /[([]$/.test(left) || isCall || /^\s*([)\],?;]|::|\.(?!\.))/.test(right) ? '' : ' ';
  }

  const flowing = list => list.reduce((html, part, k) => html + (k ? glue(list[k - 1], part) : '') + part, '');

  // One row on a line of its own. In the flow view a row with nothing to show has no line.
  function rowHtml(row, base, how) {
    if (row.kind === KIND.move) return graph.moves.html(row.move, Math.max(0, row.indent - base));
    if (row.kind === KIND.note) return line(row, base, row.html);
    const { html, some } = showRow(row, how);
    return some || !graph.mode.flow ? line(row, base, html || ' ') : '';
  }

  const joins = row => graph.mode.flow && row.from === 0 && row.source.marks('j').length > 0;
  // The end of a group goes to the row before it.
  const closes = row => graph.mode.flow && row.isCode &&
    /^[)\]]+(\(\))?[?,]?$/.test(plainText(showRow(row).html).trim());

  // Rows that go together: a comment, or a pattern that takes more than one row.
  function runs(rows) {
    const list = [];
    rows.forEach(row => {
      const run = last(list);
      const note = isNote(row);
      const goesOn = run && run.note === note &&
        (note || row.isCode && run.rows[0].kind === row.kind && (joins(row) || closes(row)));
      if (goesOn) run.rows.push(row);
      else list.push({ note, rows: [row] });
    });
    return list;
  }

  // The rows with something to show: { row, html }.
  const shownRows = (rows, howOf = () => undefined) => rows
    .map(row => ({ row, ...showRow(row, howOf(row)) }))
    .filter(shown => shown.some);

  const spans = (shown, base) => shown.map(({ row, html }) => line(row, base, html, 'span'));

  // The lines of a box, with the comments that wait for the code below them.
  class Lines {
    constructor(base) {
      this.base = base;
      this.html = [];
      this.waiting = [];
    }

    note(rows) {
      if (graph.state.notesOpen) this.html.push(notesHtml(rows, this.base));
      else this.waiting.push(rows);
    }

    // The question marks go to the end of the line. The comment of the line itself is the last one.
    hold(html) {
      const buttons = this.waiting.map(buttonFor).join('');
      this.waiting = [];
      return html.replace(/(<button [^>]*><\/button>)?<\/div>$/, (_, own = '') => `${buttons}${own}</div>`);
    }

    add(html, takesNotes = true) {
      if (html) this.html.push(this.waiting.length && takesNotes ? this.hold(html) : html);
    }

    // A comment with no code is the content.
    end(toLast) {
      if (toLast && this.waiting.length && this.html.length) this.html.push(this.hold(this.html.pop()));
      this.html.push(...this.waiting.map(rows => notesHtml(rows, this.base)));
      return this.html.join('');
    }
  }

  // The open brackets after a row.
  function bracketsAfter(depth, row) {
    const { text, classes } = row.source;
    const change = units(text).reduce((sum, sign, i) => {
      if (classes[i] === 'string' || classes[i] === 'comment') return sum;
      return sum + ('([{'.includes(sign) ? 1 : ')]}'.includes(sign) ? -1 : 0);
    }, depth);
    return Math.max(0, change);
  }

  const textOf = row => row.source.text.slice(row.from, row.to);
  const isAttribute = row => /^\s*#!?\[/.test(textOf(row));

  // The rows of some ranges. `how` can have:
  //   elseIf, letElse   see `showRow`
  //   head              what the head of a definition shows, by the number of the row
  //   oneLine           all rows go into one line
  function rowsHtml(all, ranges, how = {}) {
    const numbers = numbersIn(ranges);
    const rows = numbers.map(k => all[k]);
    const howOf = row => {
      const k = rows.indexOf(row);
      return {
        elseIf: how.elseIf && !k,
        letElse: how.letElse && k === rows.length - 1,
        ...how.head?.get(numbers[k]),
      };
    };
    const isShown = row => row.kind === KIND.move || row.isCode && showRow(row).some;
    const out = new Lines(levelOf(rows.filter(isShown)));
    const oneLine = how.oneLine && rows.every(row => row.isCode && !isNote(row));
    let depth = 0;
    let isLead = true;
    (oneLine ? [{ note: false, rows }] : runs(rows)).forEach(run => {
      if (run.note) {
        out.note(run.rows);
        return;
      }
      const inAttribute = depth > 0 || isAttribute(run.rows[0]);
      if (inAttribute) depth = run.rows.reduce(bracketsAfter, depth);
      isLead &&= inAttribute;
      const html = runHtml(run.rows, out.base, howOf);
      if (isLead && graph.mode.library) return;
      // A comment goes to the code below the attributes.
      const code = !inAttribute || !depth && /\][^\])]*\w[^\])]*$/.test(textOf(last(run.rows)));
      out.add(html, run.rows[0].kind !== KIND.note && code);
    });
    return out.end(true);
  }

  function runHtml(rows, base, howOf) {
    if (rows.length === 1) return rowHtml(rows[0], base, howOf(rows[0]));
    const shown = shownRows(rows, howOf);
    if (!shown.length) return '';
    return together(shown.map(({ row }) => row), base, flowing(spans(shown, base)));
  }

  graph.lines = {
    levelOf, line, together, flowing, joins, rowHtml, runs, shownRows, spans, Lines, bracketsAfter, textOf,
    isAttribute, rowsHtml,
  };
})(SemillaGraph);
