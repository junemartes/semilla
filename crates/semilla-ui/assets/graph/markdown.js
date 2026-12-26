// The markdown of a code comment. Each line keeps its place, so a changed line keeps its color.
//
// `markdown(lines)` gives one result for each line:
//   block   the block of the line. All lines of a block have the same object. Its kinds are
//           `p`, `h`, `code`, `table`, `rule`, `gap`, `def`, and `html`.
//   from    the position of the text after the signs of the block
//   hide    the positions of the characters that are only markdown signs
//   style   the classes of each character
//   swap    a sign of HTML, such as `&mdash;`, by the position of its first character
//   gone    the ranges with a meaning that the text does not show, such as the target of a link
//   links   the web address of each character of a link
//   cells   the ranges of the cells of a table row
//   bar     true for a line with only signs, such as the end of an example
//   breaks  true when the next line does not join this line
'use strict';

(graph => {
  const width = text => text.match(/^ */)[0].length;
  const last = list => list[list.length - 1];
  const FENCE = /^( {0,3})(`{3,})([^`]*)$|^( {0,3})(~{3,})(.*)$/;
  const HEAD = /^ {0,3}(#{1,6})(?:\s+|$)/;
  const RULE = /^ {0,3}([-*_])(\s*\1){2,}\s*$/;
  const LIST_SIGN = /^( {0,3})([-*+]|(\d{1,9})[.)])( +|$)/;
  const DEFINITION =
    /^ {0,3}\[((?:\\.|[^\]\\])+)\]:\s*(<[^>]*>|\S+)?(\s+("[^"]*"|'[^']*'|\([^)]*\)))?\s*$/;
  const STARTS = /^ {0,3}([-*+]|\d{1,9}[.)])( |$)|^ {0,3}(#{1,6}(\s|$)|`{3,}[^`]*$|~{3,}|>)/;

  // True when the text starts a block of its own.
  const opens = text => STARTS.test(text) || RULE.test(text);
  const isDelimiter = text => text !== undefined && text.includes('|') &&
    /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/.test(text);
  const keyOf = label => label.trim().toLowerCase().replace(/\s+/g, ' ');

  // The width of the `>` signs, and their count.
  function quoteOf(text, most = 9) {
    const signs = most ? text.match(new RegExp(`^(?: {0,3}> ?){1,${most}}`)) : null;
    return signs ? [signs[0].length, signs[0].replace(/[^>]/g, '').length] : [0, 0];
  }

  // The range of each cell of a table row.
  function cellsOf(row) {
    const cells = [];
    let from = row.match(/^\s*\|?/)[0].length;
    let inCode = false;
    for (let i = from; i < row.length; i++) {
      if (row[i] === '\\') i++;
      else if (row[i] === '`') inCode = !inCode;
      else if (row[i] === '|') {
        cells.push([from, i]);
        from = i + 1;
      }
    }
    if (row.slice(from).trim()) cells.push([from, row.length]);
    return cells;
  }

  // True when the line has HTML tags and no text.
  function hasOnlyTags(text) {
    let rest = text;
    for (let tag; (tag = rest.match(graph.inline.TAG));) rest = rest.slice(tag[0].length).trim();
    return !rest;
  }

  class Reader {
    constructor(lines) {
      this.lines = lines;
      this.results = lines.map(() => (
        { hide: new Set(), style: [], gone: [], links: [], swap: new Map(), breaks: false }
      ));
      this.blocks = [];
      this.targets = new Map();
      this.lists = [];   // the indent of the text of each open list item
      this.paragraph = null;
      this.fence = null;
      this.quote = 0;
      this.inHtml = false;
      this.marks = [];   // the list signs that wait for the block of their item
    }

    run() {
      for (let n = 0; n < this.lines.length; n++) n = this.line(n);
      this.blocks.forEach(block => this.readText(block));
      return this.results;
    }

    readText(block) {
      const read = ranges => new graph.inline.Inline(this.lines, this.results, this.targets, ranges).run();
      const isText = block.kind === 'p' || block.kind === 'h';
      if (isText) read(block.rows.map(([n, from]) => [n, from, this.lines[n].length]));
      if (block.kind !== 'table') return;
      block.rows.forEach(([n]) => (this.results[n].cells || []).forEach(([from, to]) => read([[n, from, to]])));
    }

    start(kind, more = {}) {
      const block = { kind, deep: this.lists.length, quote: this.quote, rows: [], ...more };
      this.blocks.push(block);
      this.paragraph = kind === 'p' ? block : null;
      return block;
    }

    // A block that can be the first one of a list item.
    startItem(kind, more = {}) {
      const { marks } = this;
      this.marks = [];
      return this.start(kind, { ...more, marks });
    }

    add(block, n, from) {
      block.rows.push([n, from]);
      Object.assign(this.results[n], { block, from });
      this.hide(n, 0, from);
    }

    hide(n, from, to) {
      graph.text.span(from, Math.max(0, to - from)).forEach(i => this.results[n].hide.add(i));
    }

    // Read one line, or more lines for a table. The result is the number of the last line.
    line(n) {
      const text = this.lines[n].replace(/\t/g, ' ');
      const inFence = this.fence;
      let [at, level] = quoteOf(text, inFence?.block.quote);
      if (inFence) {
        if (this.fenced(n, text, at, level)) return n;
        this.fence = null;
        [at, level] = quoteOf(text);
      }
      if (!text.slice(at).trim()) return this.gap(n, text, at);
      if (level !== this.quote && !(this.paragraph && !level)) {
        this.quote = level;
        this.lists = [];
        this.paragraph = null;
      }
      return this.content(n, text, at);
    }

    fenced(n, text, at, level) {
      const { block, sign, base, indent } = this.fence;
      const rest = text.slice(at);
      if (level !== block.quote || width(rest) < base && rest.trim()) return false;
      const end = rest.slice(Math.min(base, width(rest))).match(/^ {0,3}(`{3,}|~{3,})\s*$/);
      if (end && end[1][0] === sign[0] && end[1].length >= sign.length) {
        this.add(block, n, text.length);
        this.results[n].bar = true;
        this.fence = null;
      } else this.add(block, n, at + Math.min(width(rest), base + indent));
      return true;
    }

    gap(n, text, at) {
      const block = this.start('gap');
      this.add(block, n, text.length);
      if (!at) this.quote = 0;
      block.quote = this.quote;
      this.inHtml = false;
      return n;
    }

    // The lines of a list item have the indent of its text. A paragraph can also go on with less indent.
    content(n, text, at) {
      const rest = text.slice(at);
      const { lists } = this;
      const less = lists.findIndex(indent => width(rest) < indent);
      const keep = less < 0 ? lists.length : less;
      const goesOn = this.paragraph && !opens(rest.slice(keep ? lists[keep - 1] : 0));
      if (keep < lists.length && !goesOn) {
        this.lists = lists.slice(0, keep);
        this.paragraph = null;
      }
      let base = at + (keep ? lists[Math.min(keep, this.lists.length) - 1] || 0 : 0);
      this.marks = [];
      for (;;) {
        const next = this.listItem(n, text, at, base);
        if (next === null) return this.block(n, text, at, base);
        if (next >= text.length) {
          this.add(this.startItem('p'), n, text.length);
          return n;
        }
        base = next;
      }
    }

    // The start of the text of a list item, or null when the line is a different block.
    listItem(n, text, at, base) {
      const rest = text.slice(base);
      if (this.isIndented(rest) || this.isHead(rest)) return null;
      const item = rest.match(LIST_SIGN);
      if (!item) return null;
      const [all, before, sign, number, space] = item;
      const empty = !rest.slice(all.length);
      const inText = number && number !== '1' && !this.lists.length || !rest.slice(all.length).trim();
      if (this.paragraph && inText) return null;
      const next = base + before.length + sign.length + (space.length > 4 || empty ? 1 : space.length);
      this.lists.push(next - at);
      this.paragraph = null;
      this.marks.push([base + before.length, sign]);
      return next;
    }

    isIndented(rest) {
      return width(rest) >= 4 && !this.paragraph && !this.inHtml;
    }

    underline(rest) {
      const open = this.paragraph;
      return open && open.deep === this.lists.length ? rest.match(/^ {0,3}(=+|-+)\s*$/) : null;
    }

    // These blocks win over a list item.
    isHead(rest) {
      return FENCE.test(rest) || Boolean(this.underline(rest)) || HEAD.test(rest) || RULE.test(rest);
    }

    block(n, text, at, base) {
      const rest = text.slice(base);
      if (this.isIndented(rest)) return this.indented(n, base);
      return this.fenceStart(n, text, at, base) ?? this.headLine(n, text, base) ?? this.definition(n, text, base) ??
        this.table(n, base) ?? this.tags(n, text, base) ?? this.words(n, text, base);
    }

    // An indented example. An empty line can be in it.
    indented(n, base) {
      const open = this.blocks.findLast(block => block.kind !== 'gap');
      const same = open?.kind === 'code' && open.indented && open.deep === this.lists.length && !this.marks.length;
      const block = same ? open : this.startItem('code', { indented: true, lang: '' });
      if (same && last(this.blocks) !== open) {
        const first = last(open.rows)[0] + 1;
        graph.text.span(first, n - first).forEach(k => {
          this.blocks.splice(this.blocks.indexOf(this.results[k].block), 1);
          this.add(open, k, Math.min(this.lines[k].length, base + 4));
        });
      }
      this.add(block, n, base + 4);
      return n;
    }

    fenceStart(n, text, at, base) {
      const start = text.slice(base).match(FENCE);
      if (!start) return null;
      const sign = start[2] || start[5];
      const lang = (start[3] ?? start[6]).trim();
      const block = this.startItem('code', { lang });
      this.fence = { sign, base: base - at, indent: (start[1] ?? start[4]).length, block };
      this.add(block, n, text.length);
      this.results[n].bar = true;
      const place = text.lastIndexOf(lang);
      if (lang) this.results[n].gone.push([place, place + lang.length]);
      return n;
    }

    // A heading, or a line across the text.
    headLine(n, text, base) {
      const rest = text.slice(base);
      const line = this.underline(rest);
      const head = rest.match(HEAD);
      if (line) {
        Object.assign(this.paragraph, { kind: 'h', level: line[1][0] === '=' ? 1 : 2 });
        this.add(this.paragraph, n, text.length);
        this.paragraph = null;
      } else if (head) {
        this.add(this.startItem('h', { level: head[1].length }), n, base + head[0].length);
        const tail = rest.slice(head[0].length).match(/(^|\s+)#+\s*$/);
        if (tail) this.hide(n, text.length - tail[0].length, text.length);
      } else if (RULE.test(rest)) this.add(this.startItem('rule'), n, text.length);
      else return null;
      return n;
    }

    // The target of a link: `[name]: address`. The address can be in the next line.
    definition(n, text, base) {
      const rest = text.slice(base);
      const found = this.paragraph ? null : rest.match(DEFINITION);
      const next = this.lines[n + 1] || '';
      if (!found || found[1][0] === '^' || !found[2] && !/^\s*\S+\s*$/.test(next)) return null;
      const key = keyOf(found[1]);
      if (!this.targets.has(key)) this.targets.set(key, found[2] || next.trim());
      const block = this.start('def');
      this.add(block, n, text.length);
      this.results[n].gone.push([base + rest.search(/\S/), text.length]);
      if (found[2]) return n;
      this.add(block, n + 1, next.length);
      this.results[n + 1].gone.push([0, next.length]);
      return n + 1;
    }

    table(n, base) {
      const rowOf = k => this.lines[k]?.slice(base);
      if (this.paragraph || !rowOf(n).includes('|') || !isDelimiter(rowOf(n + 1))) return null;
      if (cellsOf(rowOf(n)).length !== cellsOf(rowOf(n + 1)).length) return null;
      const block = this.startItem('table');
      const put = k => {
        this.add(block, k, base);
        this.results[k].cells = cellsOf(rowOf(k)).map(([from, to]) => [from + base, to + base]);
      };
      put(n);
      this.add(block, n + 1, this.lines[n + 1].length);
      this.results[n + 1].bar = true;
      const isRow = k => this.lines[k]?.trim() && !opens(rowOf(k)) && width(this.lines[k]) >= base;
      let end = n + 1;
      while (isRow(end + 1)) put(++end);
      return end;
    }

    tags(n, text, base) {
      const tags = text.slice(base).trim();
      if (this.paragraph || !tags || !hasOnlyTags(tags)) return null;
      this.add(this.start('html'), n, text.length);
      this.inHtml = true;
      if (!tags.startsWith('<' + '!--')) this.results[n].gone.push([base, text.length]);
      return n;
    }

    words(n, text, base) {
      if (!this.paragraph) this.startItem('p');
      this.add(this.paragraph, n, base + width(text.slice(base)));
      return n;
    }
  }

  graph.markdown = { read: lines => new Reader(lines).run(), keyOf };
})(SemillaGraph);
