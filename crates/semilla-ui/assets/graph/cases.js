// The heads that need more than the colors of a row: the pattern of a case, and the head of a
// closure with a name.
'use strict';

(graph => {
  const { plainText, span } = graph.text;
  const { KIND, numbersIn } = graph.rows;
  const { showRow } = graph.show;
  const { isNote } = graph.notes;
  const { levelOf, line, together, flowing, joins, rowHtml, runs, shownRows, spans, Lines } = graph.lines;
  const LAMBDA = '<b class="sign">λ</b> ';
  const ARROW = '=&gt;';
  const SHORT_ARM = 36;
  const labelOf = html => `<span class="pattern">${html}</span>`;
  const armOf = html => `<span class="arm">${html}</span>`;

  // The pattern, and the text from the first arrow that is not in a tag or a string.
  function splitAtArrow(html) {
    const parts = [...html.matchAll(/'(?:\\.|[^'\\])'|"(?:[^"\\]|\\.)*"|<[^>]+>|=&gt;/g)];
    const arrow = parts.find(([part]) => part === ARROW);
    if (!arrow) return [html, null];
    const open = [];
    for (const [tag, isEnd, name] of html.slice(0, arrow.index).matchAll(/<(\/?)(\w+)[^>]*>/g)) {
      if (isEnd) open.pop();
      else open.push({ tag, name });
    }
    const ends = [...open].reverse().map(({ name }) => `</${name}>`).join('');
    const starts = open.map(({ tag }) => tag).join('');
    return [html.slice(0, arrow.index).trimEnd() + ends, starts + html.slice(arrow.index)];
  }

  // The rows of one case. The pattern has a label, so the arrow is not necessary.
  class Case {
    constructor(rows) {
      this.rows = rows;
      this.base = levelOf(rows.filter(row => row.kind !== KIND.note));
      this.out = new Lines(this.base);
      this.patterns = [];   // { row, pattern, arm } of each row before the arrow
      this.isDone = false;
    }

    get html() {
      runs(this.rows).forEach(run => {
        if (run.note && !this.patterns.length) this.out.note(run.rows);
        else this.readRun(run.rows);
      });
      if (!this.isDone) this.patterns.forEach(({ row }) => this.out.html.push(rowHtml(row, this.base)));
      return this.out.end(false);
    }

    readRun(rows) {
      let k = 0;
      while (k < rows.length) k += this.readRow(rows, k);
    }

    // Read the row `k` of a run. The result is the count of the rows that the line holds.
    readRow(rows, k) {
      const row = rows[k];
      if (this.isDone || !row.isCode || row.text.startsWith('#[')) {
        this.out.html.push(rowHtml(row, this.base));
        return 1;
      }
      const { html, some } = showRow(row);
      const [pattern, after] = splitAtArrow(html);
      if (!some && !this.patterns.length && after === null) return 1;
      const tail = (after || '').replace(/=&gt;\s?/, '').replace(/^\s+/, '');
      const hasArm = plainText(tail).trim() || /<i class="(return-sign|fork)/.test(tail);
      this.patterns.push({ row, pattern, arm: hasArm ? tail : '' });
      this.isDone = after !== null;
      return this.isDone ? this.close(row, hasArm ? tail : '', rows, k) : 1;
    }

    // The row has the arrow, so the pattern is complete.
    close(row, arm, rows, k) {
      const shown = this.patterns.filter(({ pattern }) => plainText(pattern).trim());
      if (shown.length > 1) this.wide(shown, row, arm);
      else {
        const label = shown[0]?.pattern || '';
        const isShort = arm && label && rows.length > k + 1 &&
          rows.every(other => other.kind === row.kind && !isNote(other));
        if (isShort) {
          this.oneLine(row, label, arm, rows.slice(k + 1));
          return rows.length - k;
        }
        this.out.add(line(shown[0]?.row || row, this.base, this.narrow(label, arm)));
      }
      return 1;
    }

    // The pattern has more than one row. The arm is below it.
    wide(shown, row, arm) {
      const { base } = this;
      const parts = shown.map(({ row: own, pattern }, k) =>
        line(own, base, pattern, 'span', arm && k === shown.length - 1 ? '0+' : undefined));
      const below = { kindName: row.kindName, indent: this.patterns[0].row.indent + 1, source: row.source };
      this.out.add(together(shown.map(({ row: own }) => own), base, labelOf(flowing(parts))) +
        (arm ? line(below, base, arm, 'div', '1') : ''));
    }

    // The rows of a short arm are one line.
    oneLine(row, label, arm, rest) {
      const { base } = this;
      const shown = shownRows(rest);
      const parts = [line(row, base, arm, 'span', '1'), ...spans(shown, base)];
      this.out.add(together([row, ...shown.map(other => other.row)], base,
        `${labelOf(line(row, base, label, 'span', '0+'))} ${armOf(flowing(parts))}`));
    }

    // A short arm does not break.
    narrow(label, arm) {
      if (!label) return arm;
      const isShort = plainText(arm).trim().length < SHORT_ARM && !/data-note|<div/.test(arm);
      return labelOf(label) + (arm ? ` ${isShort ? armOf(arm) : arm}` : '');
    }
  }

  const caseHtml = (rows, ranges) => new Case(numbersIn(ranges).map(k => rows[k])).html;

  // `let f = |x: T|` is the definition of a function: the head shows `f(x: T)`.
  class DefinitionHead {
    constructor(rows, ranges) {
      this.step = 'start';   // start, name, value, arguments, end
      this.depth = 0;
      this.home = null;      // the row with the name
      this.parts = new Map();
      numbersIn(ranges).forEach(k => {
        const row = rows[k];
        if (row.isCode && row.kind !== KIND.removed) this.readRow(row, k);
      });
    }

    readRow(row, k) {
      this.part = { hide: [], swap: new Map() };
      this.parts.set(k, this.part);
      this.row = row.source;
      this.text = this.row.text;
      if (this.step === 'start') this.readLet(k);
      const isHome = joins(row) || k === this.home;
      const start = k === this.home ? 'let '.length : 0;
      for (let i = start; this.step !== 'start' && i < this.text.length;) i = this.read(i, isHome);
    }

    readLet(k) {
      if (!this.text.startsWith('let ')) return;
      this.part.swap.set(0, LAMBDA);
      this.part.hide.push(1, 2);
      this.home = k;
      this.step = 'name';
    }

    // Read one character. The result is the next position.
    read(i, isHome) {
      const sign = this.text[i];
      const name = this.row.classes[i];
      if (name === 'comment' || name === 'string' || name && !'=|'.includes(sign)) return i + 1;
      if (this.step === 'name') return this.readEqual(i, sign);
      if (this.step === 'value' && sign === '|') this.bar(i, '(', 'arguments', isHome);
      else if (this.step === 'arguments' && sign === '|' && !this.depth) this.bar(i, ')', 'end', isHome);
      else if (this.step === 'arguments') this.depth += '([{'.includes(sign) ? 1 : ')]}'.includes(sign) ? -1 : 0;
      return i + 1;
    }

    readEqual(i, sign) {
      if (sign !== '=' || /[=<>!]/.test(this.text[i - 1])) return i + 1;
      const end = i + 1 + this.text.slice(i + 1).match(/^ */)[0].length;
      const start = this.text[end] === '|' && this.text[i - 1] === ' ' ? i - 1 : i;
      this.part.hide.push(...span(start, end - start));
      this.step = 'value';
      return end;
    }

    bar(i, sign, step, isHome) {
      if (isHome) this.part.swap.set(i, sign);
      else this.part.hide.push(i);
      this.step = step;
    }
  }

  const definitionHead = (rows, ranges) => new DefinitionHead(rows, ranges).parts;

  graph.cases = { caseHtml, definitionHead };
})(SemillaGraph);
