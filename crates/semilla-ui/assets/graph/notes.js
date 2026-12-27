// The comments of the code: their markdown as HTML, and the question marks that open them.
// A changed line keeps its color. It also shows the parts that markdown hides, such as the
// target of a link.
'use strict';

(graph => {
  const { escapeHtml, span } = graph.text;
  const { KIND } = graph.rows;
  const { lex, languageOf } = graph.lexer;

  // The signs of a comment in Rust, JavaScript, CSS, and Python.
  const NOTE_SIGN = /^\s*(\/\/[/!]?|\/\*[*!]?|\*(?!\/)|#+(?=\s)|)[ \t]?/;
  const NOTE_END = /\s*\*\/\s*$/;
  // The words after the fence of an example that tell rustdoc how to run it.
  const RUN_WORD =
    /^(rust|no_run|ignore.*|should_panic|compile_fail|test_harness|custom|edition\d+|standalone\w*|E\d{4}|\{.*)$/;
  const LANGUAGE_NAMES = {
    javascript: 'js', typescript: 'js', ts: 'js', python: 'py', bash: 'sh', shell: 'sh', console: 'sh',
    yaml: 'yml', markdown: 'md',
  };
  const isBoxed = kind => kind === 'code' || kind === 'table';
  const isRemoved = line => line.row.kind === KIND.removed;
  const last = list => list[list.length - 1];

  function isNote(row) {
    const { source, from } = row;
    if (!graph.mode.flow || !source.start || !row.isCode) return false;
    const at = from + source.text.slice(from).search(/\S/);
    if (at < from || source.classes[at] !== 'comment') return false;
    return !/^\/\*.*\*\/\s*\S/.test(source.text.slice(at));
  }

  // One line of a comment: a row, and the range of its text without the signs of the comment.
  class NoteLine {
    constructor(row, from, to) {
      Object.assign(this, { row, from, to });
      this.source = row.source;
      this.text = this.source.text.slice(from, to);
      const sign = this.source.text.slice(0, from).match(/\/\/[/!]?(?=\s*$)/);
      this.sign = sign ? sign[0] : '/*';
    }

    static of(row) {
      const text = row.source.text.slice(row.from);
      const size = text.match(NOTE_SIGN)[0].length;
      const end = text.search(NOTE_END);
      return new NoteLine(row, row.from + size, row.from + (end >= size ? end : text.length));
    }

    isTouched(i) {
      return this.source.touched.has(this.from + i);
    }

    // The HTML of each character, with the tag of its change.
    get characters() {
      const characters = [];
      let tag = '';
      this.source.html.split(/(<[^>]+>)/).forEach((part, k) => {
        if (k % 2) tag = part.match(/^<(ins|del)>/)?.[1] || '';
        else (part.match(/&#?\w+;|[^]/g) || []).forEach(sign => characters.push([sign, tag]));
      });
      return characters.slice(this.from);
    }
  }

  // The language of an example. In a Rust comment it is Rust when nothing else is written.
  function languageIn(block, row) {
    const words = block.lang.split(/[\s,]+/).filter(Boolean);
    if (words.every(word => RUN_WORD.test(word))) return row.source.start?.[1] === 'rust' ? 'rust' : 'text';
    const name = words[0].toLowerCase();
    return languageOf(LANGUAGE_NAMES[name] || name);
  }

  // The HTML of one line of a comment.
  class LineView {
    constructor(line, reading) {
      Object.assign(this, { line, reading, block: reading.block });
      const { gone } = reading;
      this.isChange = line.row.isChange;
      this.paint = null;
      // A changed line shows the hidden parts with a meaning.
      const isNew = ([from, to]) => !line.source.touched.size || span(from, to - from).some(i => line.isTouched(i));
      this.targets = this.isChange ? gone.filter(isNew) : [];
    }

    get isCode() {
      return this.block.kind === 'code' && !this.reading.bar;
    }

    // Color a line of an example. The line `# use x;` is a helper that the documentation does not
    // show: the result is false for it.
    readCode() {
      const { line, reading, block } = this;
      const code = line.text.slice(reading.from);
      const language = languageIn(block, line.row);
      const helper = language === 'rust' && reading.doc ? code.match(/^\s*#(?=#|\s|$)/) : null;
      const isEscaped = helper && code[helper[0].length] === '#';
      if (helper && !this.isChange && !isEscaped) return false;
      [this.paint, block.state] = lex(code, block.state, language);
      if (isEscaped) reading.hide.add(reading.from + helper[0].length - 1);
      return true;
    }

    // The sign of the list item, when this line is the first one of the item. A changed sign stays in
    // the text, with the mark of its change.
    listMark(isFirst) {
      const { marks } = this.block;
      if (!isFirst || !marks?.length) return '';
      if (this.isChange && marks.some(([at]) => this.line.isTouched(at))) {
        marks.flatMap(([at, sign]) => span(at, sign.length + 1)).forEach(i => this.reading.hide.delete(i));
        return '';
      }
      const signs = marks.map(([, sign]) => /\d/.test(sign) ? sign : '•');
      return `<i class="list-mark">${signs.join(' ')}</i>`;
    }

    styleOf(i, tag) {
      const { reading } = this;
      const isTarget = this.targets.some(([from, to]) => i >= from && i < to);
      if (reading.hide.has(i) && !this.line.isTouched(i) && !isTarget) return null;
      if (isTarget) return { tag, names: 'md-target', address: '' };
      const names = [...(reading.style[i] || []), this.paint?.[i - reading.from]].filter(Boolean).join(' ');
      return { tag, names, address: reading.links[i] || '' };
    }

    // The characters of a range, in runs with one style.
    htmlOf(from, to) {
      const characters = this.line.characters;
      const runs = [];
      span(from, to - from).forEach(i => {
        const [sign, tag] = characters[i];
        const style = this.styleOf(i, tag);
        if (!style) return;
        const key = Object.values(style).join('\n');
        if (last(runs)?.key !== key) runs.push({ ...style, key, html: '' });
        last(runs).html += this.reading.swap.get(i) || sign;
      });
      return runs.map(runHtml).join('');
    }

    get html() {
      const { cells } = this.reading;
      if (!cells) return this.htmlOf(0, this.line.text.length);
      return cells.map(([from, to]) => `<span class="cell">${this.htmlOf(from, to).trim()}</span>`).join(' ');
    }
  }

  function runHtml({ tag, names, address, html }) {
    let run = html;
    if (address) {
      const link = `href="${escapeHtml(address)}" target="_blank" rel="noopener noreferrer"`;
      run = `<a class="${names}" ${link}>${run}</a>`;
    } else if (names) run = `<span class="${names}">${run}</span>`;
    return tag ? `<${tag}>${run}</${tag}>` : run;
  }

  // The rows of the old text and of the new text are two texts. A `//` line between `///` lines
  // is a comment of its own.
  function textsOf(lines) {
    const texts = [];
    const docs = {};
    let text = null;
    lines.forEach(line => {
      const isPlain = line.sign === '//';
      const open = isPlain ? text?.sign === '//' && text : docs[line.sign];
      text = open || { sign: line.sign, lines: [] };
      if (!open) texts.push(text);
      if (!isPlain) docs[line.sign] = text;
      text.lines.push(line);
    });
    return texts;
  }

  function readSide(lines, isOld, readings) {
    const side = lines.filter(line => line.row.kind !== (isOld ? KIND.added : KIND.removed));
    textsOf(side).forEach(text => {
      const doc = text.sign !== '//' && text.sign !== '/*';
      graph.markdown.read(text.lines.map(line => line.text)).forEach((reading, k) => {
        const line = text.lines[k];
        if (isRemoved(line) === isOld) readings.set(line, { ...reading, doc });
      });
    });
  }

  // The lines that go together: a block, or the old lines and the new lines of an example.
  function partsOf(lines, readings) {
    const parts = [];
    lines.forEach(line => {
      const { block } = readings.get(line);
      const part = last(parts);
      const before = part && last(part.lines);
      const goesOn = part && (part.block === block
        ? isBoxed(block.kind) || before.row.kind === line.row.kind
        : isBoxed(block.kind) && part.block.kind === block.kind && isRemoved(before) !== isRemoved(line));
      if (goesOn) part.lines.push(line);
      else parts.push({ block, lines: [line] });
    });
    return parts;
  }

  class PartView {
    constructor({ block, lines }, readings, base) {
      this.block = block;
      this.mark = '';
      this.lines = [];   // [row, html, end]
      this.indent = Math.max(0, lines[0].row.indent - base);
      lines.forEach(line => this.read(new LineView(line, readings.get(line))));
    }

    read(view) {
      const { kind } = this.block;
      if (view.isCode && !view.readCode()) return;
      const isFirst = !view.block.started;
      view.block.started = true;
      const mark = view.listMark(isFirst);
      this.mark = mark || this.mark;
      const { html } = view;
      const isItem = isFirst && view.block.marks?.length;
      const isEmpty = !html.trim() && !view.isChange && !isItem;
      if (isEmpty && kind !== 'gap' && kind !== 'rule' && !view.isCode) return;
      const end = view.reading.breaks && kind === 'p' ? '<br>' : '';
      this.lines.push([view.line.row, html || (view.isCode ? ' ' : ''), end]);
    }

    get isGap() {
      const { kind } = this.block;
      return kind === 'gap' || kind !== 'rule' && !this.mark && !this.lines.some(([, html]) => html.trim());
    }

    // A gap with no color of its own is not necessary at the end.
    get isPlainGap() {
      return this.isGap && !this.block.quote && ['', ' same'].includes(this.color);
    }

    get isChange() {
      return this.lines.some(([row]) => row.kind !== KIND.same);
    }

    // The color of the block, when all its lines have the same one.
    get color() {
      const [[first]] = this.lines;
      return this.lines.every(([row]) => row.kind === first.kind) ? ` ${first.kindName}` : '';
    }

    get gapHtml() {
      const lines = this.lines.map(([row, html]) => graph.lines.line(row, 0, html, 'span'));
      return `<div class="note-gap${this.color}${this.block.quote ? ' quote' : ''}">${lines.join('')}</div>`;
    }

    get html() {
      const { kind, deep, quote, level } = this.block;
      const place = ` style="--indent:${this.indent};--depth:${deep}"`;
      const names = `${deep ? ' list-item' : ''}${quote ? ' quote' : ''}`;
      if (isBoxed(kind)) {
        const lines = this.lines.map(([row, html]) => graph.lines.line(row, 0, html));
        const box = kind === 'code' ? 'code-block' : 'table-block';
        return `<div class="joined prose ${box}${names}"${place}>${this.mark}<div>${lines.join('\n')}</div></div>`;
      }
      const own = kind === 'h' ? ` heading level-${Math.min(level, 3)}` : kind === 'rule' ? ' rule' : '';
      const lines = this.lines.map(([row, html, end], k) =>
        graph.lines.line(row, 0, (k ? '' : this.mark) + html + end, 'span'));
      return `<div class="joined prose${own}${names}${this.color}"${place}>${lines.join(' ')}</div>`;
    }
  }

  // The HTML of a comment. One gap is sufficient between two blocks.
  function proseHtml(lines, base) {
    const readings = new Map();
    readSide(lines, false, readings);
    if (lines.some(isRemoved)) readSide(lines, true, readings);
    const views = partsOf(lines, readings)
      .map(part => new PartView(part, readings, base))
      .filter(view => view.lines.length);
    const shown = views.filter((view, k) => !view.isGap || view.isChange || k > 0 && !views[k - 1].isGap);
    if (shown.length > 1 && last(shown).isPlainGap) shown.pop();
    return shown.map(view => view.isGap ? view.gapHtml : view.html).join('');
  }

  const notesHtml = (rows, base) => proseHtml(rows.map(NoteLine.of), base);

  let bubbles = [];            // the HTML of each question mark
  let buttonOf = new Map();    // the question mark of a row with a comment after its code

  // A question mark that opens a comment. It has the color of the change of its rows.
  function button(html, rows) {
    const number = bubbles.push(html) - 1;
    const kinds = [KIND.added, KIND.removed].map(kind => rows.find(row => row.kind === kind)).filter(Boolean);
    const names = ['note-button', ...kinds.map(row => row.kindName)].join(' ');
    return `<button type="button" class="${names}" data-note="${number}" aria-label="Show the comment"></button>`;
  }

  const buttonFor = rows => button(notesHtml(rows, 99), rows);

  // The comment after the code of a row: it starts at `start`, and its text starts at `from`.
  function buttonAfter(row, start, from) {
    const end = row.text.search(NOTE_END);
    const line = new NoteLine(row, from, end > start ? end : row.text.length);
    if (!buttonOf.has(row)) buttonOf.set(row, button(proseHtml([line], 99), [row]));
    return buttonOf.get(row);
  }

  // Start a new card.
  function reset() {
    bubbles = [];
    buttonOf = new Map();
  }

  graph.notes = {
    NOTE_SIGN, isNote, notesHtml, buttonFor, buttonAfter, reset,
    get count() { return bubbles.length; },
    textOf: number => bubbles[number],
  };
})(SemillaGraph);
