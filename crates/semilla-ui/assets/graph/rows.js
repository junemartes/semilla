// The rows of the code, with their colors and their signs.
//
// The syntax tree gives the signs of a row as [position, length, sign, more]:
//   h c g  no meaning for the reader       l  the word `let`
//   =  the value of a definition           :  a field that goes to a pattern
//   >  the type of a result                t  the explicit type of a name
//   m  the name of a call                  j  the row goes on in the line of the row before
//   n  the name, which the title shows     p  the parentheses of the arguments of a function
//   x  the word `match`                    r  the word `return`; R has no value
//   y  the word `fn` of an inner function  a  the signs around an attribute
//   D  the word `derive`                   F  the colon of a field
//   G  the type parameters of the head     B  the body of a method in a trait
//   v  the visibility of a field           o  a field with no visibility
//   q  the path before a name              P  the full path of a short name
//   w W  a word in place of an operator    K  the type that a call changes a value to
//   u  a quiet call                        f  an argument that goes into the format string here
'use strict';

(graph => {
  const { plainText, span } = graph.text;
  const { lex, languageOf } = graph.lexer;

  // The first field of a row.
  const KIND = { same: 0, added: 1, removed: 2, note: 3, moved: 4, move: 5 };
  const KIND_NAMES = ['same', 'added', 'removed', 'note', 'moved', 'move'];
  const NO_START = [{}, 'text'];
  const CHANGE = /(<ins>.*?<\/ins>|<del>.*?<\/del>)/;
  const isChange = html => /^<(ins|del)>/.test(html);

  class Row {
    constructor([kind, indent, html, signs = []], list) {
      Object.assign(this, { kind, indent, html, signs, list });
      this.text = plainText(html);
      this.start = null;          // the state and the language of the lexer at the start of the row
      this.punctuation = null;    // the characters that the layout replaces
      this.closing = [];          // the closing brackets of the rows below: { row, at }
      this.nameInTitle = false;
      this.bareArguments = false;
      this.innerReturn = false;   // a `return` of the row does not leave the function
      this.isBlockEnd = false;    // the row is a change of only the start or the end of a block
    }

    get source() {
      return this;
    }

    get from() {
      return 0;
    }

    get to() {
      return Infinity;
    }

    get isCode() {
      return this.kind !== KIND.note && this.kind !== KIND.move;
    }

    get isChange() {
      return this.kind === KIND.added || this.kind === KIND.removed;
    }

    get kindName() {
      return KIND_NAMES[this.kind];
    }

    // The syntax class of each character.
    get classes() {
      this.lexed ||= lex(this.text, ...(this.start || NO_START))[0];
      return this.lexed;
    }

    // The places of one sign: [position, length].
    marks(sign) {
      return this.signs.filter(mark => mark[2] === sign);
    }

    wordsOf(sign) {
      return this.marks(sign).map(([at, size]) => this.text.slice(at, at + size));
    }

    // The characters in a changed range, with the text of the range.
    get touched() {
      this.touchedRanges ||= this.readTouched();
      return this.touchedRanges;
    }

    readTouched() {
      const touched = new Map();
      let at = 0;
      this.html.split(CHANGE).forEach(part => {
        const text = plainText(part);
        if (isChange(part)) span(at, text.length).forEach(i => touched.set(i, text.trim()));
        at += text.length;
      });
      return touched;
    }

    // The rows of a move have the number of the move as their text.
    get move() {
      return this.kind === KIND.move ? Number(this.html) : null;
    }
  }

  // A part of a row, from one character up to another one. It has no signs of its own.
  class Piece {
    constructor(source, from, to) {
      Object.assign(this, { source, from, to });
      this.signs = [];
    }

    get kind() {
      return this.source.kind;
    }

    get indent() {
      return this.source.indent;
    }

    get html() {
      return this.source.html;
    }

    get text() {
      return this.source.text;
    }

    get isCode() {
      return this.source.isCode;
    }

    get isChange() {
      return this.source.isChange;
    }

    get kindName() {
      return this.source.kindName;
    }

    get move() {
      return this.source.move;
    }

    marks() {
      return [];
    }
  }

  // Read the rows of one text. The lexer keeps its state from row to row. A removed row has the
  // state of the old code. After a gap the state is not known.
  function read(list, path) {
    const rows = [];
    list.forEach(fields => rows.push(new Row(fields, rows)));
    const language = languageOf(path.split('.').pop());
    let states = { now: {}, old: {} };
    rows.filter(row => row.kind !== KIND.move).forEach(row => {
      states = row.kind === KIND.note ? { now: {}, old: {} } : startRow(row, states, language);
    });
    return rows;
  }

  function startRow(row, { now, old }, language) {
    const state = row.kind === KIND.removed ? old : now;
    const [classes, end] = lex(row.text, state, language);
    const next = { ...end, line: false };
    row.start = [state, language];
    row.lexed = classes;
    if (row.kind === KIND.removed) return { now, old: next };
    return { now: next, old: row.kind === KIND.added ? old : next };
  }

  // The words of the head of an item, for its title: [word, tag]. The tag is `ins` for a new word,
  // `del` for a word that is not there now, and empty for each other word.
  function headWords(rows) {
    const marked = without => rows
      .filter(row => row.isCode && row.kind !== without)
      .flatMap(row => row.marks('n').map(([at, size]) => ({ row, at, size, word: row.text.slice(at, at + size) })));
    const now = marked(KIND.removed);
    const old = marked(KIND.added).map(({ word }) => word);
    const isPair = old.length > 0;
    const words = [];
    const takeGone = () => {
      while (old.length && now.every(({ word }) => word !== old[0])) words.push([old.shift(), 'del']);
    };
    now.forEach(({ row, at, size, word }) => {
      takeGone();
      const wasThere = old[0] === word;
      if (wasThere) old.shift();
      const isTouched = span(at, size).some(i => row.touched.has(i));
      words.push([word, isTouched || isPair && !wasThere ? 'ins' : '']);
    });
    if (now.length) takeGone();
    return words;
  }

  // The HTML of a row with its colors.
  //   hide    the positions of the characters that do not show
  //   swap    the HTML in place of a character
  //   paint   a class in place of the syntax class
  //   before  the HTML before a character
  function color(row, { hide, swap, paint, before } = {}) {
    let at = 0;
    const colorText = text => {
      let html = '';
      let open = '';
      (text.match(/&\w+;|[^]/g) || []).forEach(sign => {
        const k = at++;
        html += before?.get(k) || '';
        if (hide?.has(k)) return;
        const name = paint?.get(k) ?? row.classes[k] ?? '';
        if (name !== open) html += (open ? '</span>' : '') + (name ? `<span class="${name}">` : '');
        open = name;
        html += swap?.get(k) || sign;
      });
      return html + (open ? '</span>' : '');
    };
    return row.html.split(/(<[^>]+>)/).map((part, k) => k % 2 ? part : colorText(part)).join('');
  }

  // The rows that make one box: a list of ranges [first, last, first, last, …].
  const numbersIn = ranges => ranges.flatMap((first, k) => k % 2 ? [] : span(first, ranges[k + 1] - first + 1));

  graph.rows = { KIND, Piece, read, headWords, color, numbersIn, isChange };
})(SemillaGraph);
