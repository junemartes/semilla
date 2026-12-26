// The definition of a type: a list of its fields, its variants, or its methods. Each one has its
// name, its type, and who can use it. No sign of the language is necessary for this.
'use strict';

(graph => {
  const { breakable, plainText, unique } = graph.text;
  const { KIND, Piece } = graph.rows;
  const { inFlow, showRow } = graph.show;
  const { isNote, notesHtml, buttonFor } = graph.notes;
  const { line, flowing, rowHtml, runs, bracketsAfter, textOf } = graph.lines;
  const TYPE_WORD = /^(struct|enum|union|trait)$/;
  const colorOf = rows => rows.every(row => row.kind === rows[0].kind) ? ` ${rows[0].kindName}` : '';
  const hasWord = (row, pattern) => row.marks('n').length > 0 && row.wordsOf('n').some(word => pattern.test(word));

  const isType = member =>
    member.kind === 'def' && Boolean(member.content.rows?.some(row => hasWord(row, TYPE_WORD)));

  // Who can use an item, from the words before it.
  function visibility(word) {
    if (!word) return 'private';
    if (word === 'pub') return 'public';
    return word.replace(/^pub\s*\((?:in )?(.*)\)$/, '$1').replace(/^super$/, 'parent');
  }

  // The words of the head, for the title. The result is null when the change has another head.
  function headOf(rows) {
    const top = rows.findIndex(row => hasWord(row, TYPE_WORD));
    const head = rows.slice(0, top + 2).filter((row, k) => k <= top || row.isChange);
    const wordsWithout = kind => head
      .filter(row => row.isCode && row.kind !== kind)
      .flatMap(row => row.wordsOf('n'));
    const words = wordsWithout(KIND.removed);
    const before = wordsWithout(KIND.added);
    if (!words.length || before.length && before.join(' ') !== words.join(' ')) return null;
    head.forEach(row => { row.nameInTitle = true; });
    const at = words.findIndex(word => TYPE_WORD.test(word));
    const about = words.slice(0, at);
    const isPublic = word => word.startsWith('pub');
    return {
      seen: [visibility(about.find(isPublic)), ...about.filter(word => !isPublic(word))].join(' '),
      kind: words[at],
      more: words.slice(at + 2).join(''),
    };
  }

  // The rows of a trait with no body of a method: each method has its own card. A change stays.
  function withoutBodies(rows) {
    let level = -1;   // the indent of the method with the open body
    return rows.filter(row => {
      if (level >= 0) {
        if (!row.isCode || row.isChange) return true;
        if (row.indent <= level && row.text.trim()) level = -1;
        return false;
      }
      const [body] = row.marks('B');
      if (body && body[0] + body[1] > row.text.length) level = row.indent;
      return true;
    });
  }

  // The rows in one line, with no element around them.
  function put(rows) {
    const shown = rows.map(row => ({ row, ...showRow(row) })).filter(({ some }) => some);
    return flowing(shown.map(({ row, html }) => line(row, row.indent, html, 'span')));
  }

  const attributeHtml = rows => `<small class="attribute-text">${put(rows)}</small>`;

  // One field, variant, or method.
  class Field {
    constructor(rows, main) {
      this.indent = rows[0].indent;
      this.color = colorOf(rows);
      this.main = main;
      this.end = '';
    }

    html(base) {
      const place = `--indent:${Math.max(0, this.indent - base)}`;
      return `<div class="field${this.color}" style="${place}"><div>${this.main}</div>${this.end}</div>`;
    }
  }

  // A part that has no name: a comment, a gap, or a move.
  class Block {
    constructor(indent, html) {
      this.indent = indent;
      this.html = () => html;
    }
  }

  class Shape {
    constructor(member) {
      this.rows = member.content.rows;
      this.parts = [];
      this.derives = [];
      this.waiting = [];      // comments that wait for their field
      this.attributes = [];   // attributes that wait for their field
      this.depth = 0;
      this.method = null;     // the last method of a trait
      this.shownIds = new Set();
      this.isTrait = this.rows.some(row => hasWord(row, /^trait$/));
    }

    read() {
      const code = this.rows.findIndex(row => !isNote(row));
      const docs = graph.state.notesOpen ? [] : this.rows.slice(0, Math.max(0, code));
      const doc = docs.length ? buttonFor(docs) : '';
      const list = (this.isTrait ? withoutBodies(this.rows) : this.rows).slice(docs.length);
      const parameters = this.takeParameters(list);
      runs(list).forEach(run => this.readRun(run));
      this.attributes.forEach(rows => this.parts.push(
        new Block(0, `<div class="field"><div>${attributeHtml(rows)}</div></div>`)));
      this.waiting.forEach(rows => this.parts.push(new Block(0, notesHtml(rows, 99))));
      return { html: this.html, derives: this.derivesHtml, doc, shownIds: this.shownIds, parameters };
    }

    // The type parameters that are too long for the title have their own part.
    takeParameters(list) {
      const ends = list.flatMap((row, k) => row.marks('G').map(([at]) => ({ k, at })));
      if (ends.length < 2) return '';
      const [first] = ends;
      const end = ends[ends.length - 1];
      const rows = list.slice(first.k, end.k + 1);
      const notes = rows.filter(isNote);
      const pieces = new Parameters(first.at + 1, end.at).read(rows);
      const html = `<b>${put(pieces)}</b>${notes.length ? buttonFor(notes) : ''}`;
      list.splice(first.k, rows.length, new Piece(list[end.k], end.at + 1, Infinity));
      return `<div class="field"><div>${html}</div></div>`;
    }

    readRun({ note, rows }) {
      const [first] = rows;
      if (note) {
        if (graph.state.notesOpen) this.parts.push(new Block(first.indent, notesHtml(rows, first.indent)));
        else this.waiting.push(rows);
        return;
      }
      if (!first.isCode) {
        this.parts.push(new Block(first.indent, rowHtml(first, first.indent)));
        return;
      }
      const text = rows.map(textOf).join(' ');
      if (this.readAttribute(rows, text)) return;
      const name = this.isTrait && rows.find(row => hasWord(row, /^fn$/));
      if (name) this.addMethod(rows, name);
      else if (!this.readBound(rows, text)) this.addField(rows);
    }

    // The result is true when the rows have only an attribute.
    readAttribute(rows, text) {
      const isOpen = this.depth > 0 || /^\s*#!?\[/.test(text);
      if (!isOpen) return false;
      this.depth = rows.reduce(bracketsAfter, this.depth);
      if (!this.depth && !/\][^\w]*$/.test(text)) return false;
      if (rows.some(row => row.marks('D').length)) this.derives.push(rows);
      else if (!graph.mode.library) this.attributes.push(rows);
      return true;
    }

    // The question marks and the attributes above a field.
    takeWaiting() {
      const parts = {
        notes: this.waiting.map(buttonFor).join(''),
        attributes: this.attributes.map(attributeHtml).join(''),
      };
      this.waiting = [];
      this.attributes = [];
      return parts;
    }

    // A method of a trait: its name, its arguments, and its result.
    addMethod(rows, first) {
      const [nameAt, nameSize] = first.marks('n')[first.wordsOf('n').indexOf('fn') + 1];
      const [body] = rows.flatMap(row => row.marks('B').map(([from]) => ({ row, from })));
      const cut = (row, from) => body?.row === row ? new Piece(row, from, body.from) : null;
      const start = nameAt + nameSize;
      const rest = [
        cut(first, start) || new Piece(first, start, Infinity),
        ...rows.slice(rows.indexOf(first) + 1).map(row => cut(row, 0) || row),
      ];
      const name = put([new Piece(first, nameAt, start)]);
      const { notes, attributes } = this.takeWaiting();
      const field = new Field(rows, `<b>${name}</b>${put(rest)}${notes}${attributes}`);
      const id = first.html.match(/data-go=(\d+)(?: e)? d>/)?.[1];
      if (id) this.shownIds.add(Number(id));
      this.method = {
        field,
        code: id ? `<a class="visibility" data-go="${id}">default code</a>` : '<i class="visibility">has a default</i>',
      };
      if (body) field.end = this.method.code;
      this.parts.push(field);
    }

    // The bounds of a method are below its name. The result is true when the rows have them.
    readBound(rows, text) {
      const isBound = this.isTrait && this.method && rows.every(row => !row.marks('n').length) &&
        /^\s*(where\b|\w[\w:]*\s*:|\{$)/.test(text);
      if (!isBound) return false;
      const { field, code } = this.method;
      const bound = put(rows);
      if (bound && !field.end) field.main += ` <small>${bound}</small>`;
      if (rows.some(row => row.marks('B').length)) field.end ||= code;
      return true;
    }

    addField(rows) {
      const row = rows.find(other => other.marks('F').length);
      const k = rows.indexOf(row);
      const [colon] = row ? row.marks('F')[0] : [];
      const name = put(row ? [...rows.slice(0, k), new Piece(row, 0, colon)] : rows);
      const type = row ? put([new Piece(row, colon + 1, Infinity), ...rows.slice(k + 1)]) : '';
      if (/^[{}();\s]*$/.test(plainText(name + type))) return;
      const { notes, attributes } = this.takeWaiting();
      const typeHtml = type ? ` <span class="field-type">${type}</span>` : '';
      const field = new Field(rows, `<b>${name}</b>${notes}${typeHtml}${attributes}`);
      field.end = unique(rows.flatMap(visibilities)).join('');
      this.parts.push(field);
    }

    get html() {
      const heads = this.rows.filter(row => row.nameInTitle && row.marks('n').length).map(row => row.indent);
      const top = Math.min(...heads, 99);
      const inside = this.parts.map(part => part.indent).filter(indent => indent > top);
      const base = inside.length ? Math.min(...inside) : 0;
      const nothing = `<div class="field"><div class="no-change">no ${this.isTrait ? 'method' : 'field'}</div></div>`;
      const parts = this.parts.map(part => part.html(base)).join('');
      return `<div class="whole definition">${parts || nothing}</div>`;
    }

    get derivesHtml() {
      return this.derives.map(rows =>
        `<div class="field${colorOf(rows)}"><div>${put(rows)}</div><i class="visibility">derived</i></div>`).join('');
    }
  }

  // The visibility of a field, with the color of its change.
  function visibilities(row) {
    const written = row.marks('v').map(([at, size]) => {
      const color = row.touched.has(at) && row.kind !== KIND.same ? ` ${row.kindName}` : '';
      return `<i class="visibility${color}">${visibility(row.text.slice(at, at + size))}</i>`;
    });
    return [...written, ...row.marks('o').map(() => '<i class="visibility">private</i>')];
  }

  // The rows between `<` and `>` of a head. The attributes of a library do not show.
  class Parameters {
    constructor(start, end) {
      Object.assign(this, { start, end });
      this.inAttribute = false;
      this.pieces = [];
    }

    read(rows) {
      rows.forEach((row, k) => {
        if (isNote(row)) return;
        this.readRow(row, k ? 0 : this.start, k === rows.length - 1 ? this.end : Infinity);
      });
      return this.pieces;
    }

    readRow(row, start, end) {
      let from = start;
      (graph.mode.library ? row.marks('a') : []).forEach(([at]) => {
        if (row.text[at] === '#') {
          if (!this.inAttribute && at > from) this.pieces.push(new Piece(row, from, at));
          this.inAttribute = true;
        } else if (row.text[at] === ']') {
          this.inAttribute = false;
          from = at + 1;
        }
      });
      if (!this.inAttribute && from < Math.min(end, row.text.length)) this.pieces.push(new Piece(row, from, end));
    }
  }

  function shapeOf(member) {
    const { rows } = member.content;
    headOf(rows);
    graph.brackets.hidePunctuation(rows);
    return inFlow(member.isLibrary, () => new Shape(member).read());
  }

  // The traits of a type: the derived ones, and the ones with their own code.
  function traitsHtml(item, derives) {
    const traits = {};
    item.members.filter(member => member.trait).forEach(member => graph.text.addTo(traits, member.trait, member));
    const linkOf = member => {
      const size = member.changed ? ` ${graph.icons.sizeHtml(member.diff)}` : '';
      return `<a data-go="${member.id}">${breakable(member.name.replace(/^\w+ /, ''))}${size}</a>`;
    };
    const rows = Object.entries(traits).map(([name, members]) =>
      `<div class="field trait"><div><b>${breakable(name)}</b>${members.map(linkOf).join('')}</div></div>`).join('');
    if (!derives && !rows) return '';
    return `<div class="section-title">Implements</div><div class="definition">${derives}${rows}</div>`;
  }

  graph.shape = { isType, visibility, headOf, shapeOf, traitsHtml };
})(SemillaGraph);
