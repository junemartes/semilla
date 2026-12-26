// The markdown signs in the text of one block: code, emphasis, links, and tags.
'use strict';

(graph => {
  const TAG = new RegExp('^<(?:\\/?(a|b|br|blockquote|code|dd|del|details|div|dl|dt|em|h[1-6]|hr|i|img|kbd|li|ol|' +
    'p|pre|s|small|span|strong|sub|summary|sup|table|tbody|td|th|thead|tr|u|ul|var)(?:\\s[^<>]*)?\\/?|' +
    '!--[^]*?--)>', 'i');
  const QUIET_TAG = /^<\/?(br|p|div|code|b|i|em|strong|sup|sub|span)\s*\/?>$/i;
  const WEB_LINK = /^<([a-z][a-z0-9+.-]{1,31}:[^\s<>]*)>/i;
  const HTML_SIGN = /^&(#\d{1,7}|#x[\da-f]{1,6}|[a-z][a-z\d]*);/i;
  // The path of an item, as rustdoc accepts it for a link: `Type::method()`.
  const PATH = /^`?(?:\w+@)?[\w:]+(?:::[\w<>]+)*(?:[!()]*)(?:#[\w-]+)?`?$/;
  const TARGET = new RegExp('^\\(\\s*(<[^<>\\n]*>|(?:\\\\.|[^\\s()\\\\]|\\((?:\\\\.|[^\\s()\\\\])*\\))*)' +
    '(\\s+("(?:\\\\.|[^"\\\\])*"|\'(?:\\\\.|[^\'\\\\])*\'|\\((?:\\\\.|[^()\\\\])*\\)))?\\s*\\)');
  const REFERENCE = /^\[((?:\\.|[^[\]\\])*)\]/;
  const PUNCTUATION = /[\p{P}\p{S}]/u;
  const isPunctuation = sign => PUNCTUATION.test(sign);
  const isSpace = sign => /\s/.test(sign);

  class Inline {
    // `ranges` has [line, start, end] for each line of the block.
    constructor(lines, results, targets, ranges) {
      this.results = results;
      this.targets = targets;
      this.text = '';
      this.places = [];   // the line and the position of each character; null between two lines
      ranges.forEach(range => this.addLine(lines, range, range[0] === ranges[ranges.length - 1][0]));
      this.signs = [];
      this.brackets = [];
      this.codeStart = null;
    }

    addLine(lines, [n, from, to], isLast) {
      const line = lines[n].slice(from, to);
      const text = line.trimEnd();
      if (this.text) {
        this.text += '\n';
        this.places.push(null);
      }
      if (/ {2}$/.test(line) && !isLast) this.results[n].breaks = true;
      this.text += text;
      graph.text.span(from, text.length).forEach(i => this.places.push([n, i]));
    }

    run() {
      for (let i = 0; i < this.text.length;) i = this.read(i);
      this.emphasis(0);
    }

    // Do the work for each character of a range that is in a line.
    each(from, to, work) {
      this.places.slice(from, Math.max(from, to)).forEach(place => place && work(this.results[place[0]], place[1]));
    }

    hide(from, to) {
      this.each(from, to, (result, i) => result.hide.add(i));
    }

    paint(from, to, name) {
      this.each(from, to, (result, i) => (result.style[i] ||= new Set()).add(name));
    }

    // The range has a meaning that the text does not show.
    lose(from, to) {
      let start = from;
      for (let i = from; i <= to; i++) {
        if (i < to && this.places[i]) continue;
        if (i > start) {
          const [n, first] = this.places[start];
          this.results[n].gone.push([first, this.places[i - 1][1] + 1]);
        }
        start = i + 1;
      }
    }

    link(from, to, target) {
      this.paint(from, to, 'md-link');
      if (!/^<?https?:\/\//.test(target)) return;
      const address = target.replace(/^<|>$/g, '');
      this.each(from, to, (result, i) => { result.links[i] = address; });
    }

    // Read the sign at a position. The result is the next position.
    read(i) {
      const sign = this.text[i];
      const rest = this.text.slice(i);
      switch (sign) {
        case '\\': return this.escaped(i);
        case '`': return this.code(i, rest);
        case '<': return this.tag(i, rest);
        case '&': return this.htmlSign(i, rest);
        case ']': return this.closeBracket(i);
        case '*':
        case '_':
        case '~': return this.star(i, rest);
        default: return this.openBracket(i);
      }
    }

    escaped(i) {
      const next = this.text[i + 1] || '';
      if (next === '\n') this.results[this.places[i][0]].breaks = true;
      else if (!/[!-/:-@[-`{-~]/.test(next)) return i + 1;
      this.hide(i, i + 1);
      return i + 2;
    }

    code(i, rest) {
      const size = rest.match(/^`+/)[0].length;
      const start = i + size;
      const close = [...this.text.slice(start).matchAll(/`+/g)].find(run => run[0].length === size);
      if (!close) return start;
      const end = start + close.index;
      const inside = this.text.slice(start, end);
      const pad = /^[ \n].*[ \n]$/s.test(inside) && inside.trim() ? 1 : 0;
      this.hide(i, start + pad);
      this.hide(end - pad, end + size);
      this.paint(start + pad, end - pad, 'md-code');
      return end + size;
    }

    tag(i, rest) {
      const web = rest.match(WEB_LINK);
      if (web) {
        const end = i + web[0].length;
        this.hide(i, i + 1);
        this.hide(end - 1, end);
        this.link(i + 1, end - 1, web[1]);
        return end;
      }
      const tag = rest.match(TAG);
      if (!tag) return i + 1;
      const end = i + tag[0].length;
      this.hide(i, end);
      this.readTag(tag, i, end);
      return end;
    }

    readTag([tag, word = ''], i, end) {
      const name = word.toLowerCase();
      if (name === 'br') this.results[this.places[i][0]].breaks ||= this.text[end] === '\n';
      if (!QUIET_TAG.test(tag)) this.lose(i, end);
      if (name !== 'code') return;
      if (tag[1] !== '/') this.codeStart = end;
      else if (this.codeStart !== null) {
        this.paint(this.codeStart, i, 'md-code');
        this.codeStart = null;
      }
    }

    htmlSign(i, rest) {
      const sign = rest.match(HTML_SIGN);
      if (!sign) return i + 1;
      const [n, at] = this.places[i];
      this.results[n].swap.set(at, sign[0]);
      this.hide(i + 1, i + sign[0].length);
      return i + sign[0].length;
    }

    openBracket(i) {
      const image = this.text[i] === '!' && this.text[i + 1] === '[';
      if (!image && this.text[i] !== '[') return i + 1;
      const inside = i + (image ? 2 : 1);
      this.brackets.push({ i, inside, signs: this.signs.length, image, dead: false });
      return inside;
    }

    closeBracket(i) {
      const open = this.brackets.pop();
      if (!open || open.dead) return i + 1;
      const found = this.linkAfter(i, open);
      if (!found) return i + 1;
      const { target, end, lost } = found;
      this.emphasis(open.signs);
      this.hide(open.i, open.inside);
      this.hide(i, end);
      if (lost) this.lose(...lost);
      this.link(open.inside, i, target);
      if (!open.image) this.brackets.forEach(bracket => { bracket.dead ||= !bracket.image; });
      return end;
    }

    // The target of the link that ends at the bracket `i`, or null when the text is not a link.
    linkAfter(i, open) {
      const label = this.text.slice(open.inside, i);
      const after = this.text.slice(i + 1);
      const direct = after.match(TARGET);
      if (direct) {
        const end = i + 1 + direct[0].length;
        return { target: direct[1], end, lost: [i + 2, end - 1] };
      }
      const { keyOf } = graph.markdown;
      const key = keyOf(label);
      const free = !/[\w\])]/.test(this.text[open.i - 1] || '');
      const code = /^`[^`]+`$/.test(label.replace(/\n/g, ' '));
      const named = after.match(REFERENCE);
      if (!named) {
        if (this.targets.has(key)) return { target: this.targets.get(key), end: i + 1 };
        const path = free && (code || label.includes('::') && PATH.test(label));
        return path ? { target: label, end: i + 1 } : null;
      }
      const [all, name] = named;
      const known = name ? free && PATH.test(name) : this.targets.has(key) || code;
      if (!this.targets.has(keyOf(name)) && !known) return null;
      const end = i + 1 + all.length;
      const lost = name && !this.targets.has(name.toLowerCase()) ? [i + 2, end - 1] : null;
      return { target: this.targets.get(keyOf(name || label)) || name || label, end, lost };
    }

    star(i, rest) {
      const sign = this.text[i];
      const size = rest.match(/^(\*+|_+|~+)/)[0].length;
      const before = this.text[i - 1] || ' ';
      const next = this.text[i + size] || ' ';
      const left = !isSpace(next) && (!isPunctuation(next) || isSpace(before) || isPunctuation(before));
      const right = !isSpace(before) && (!isPunctuation(before) || isSpace(next) || isPunctuation(next));
      const word = sign === '_';
      const opens = word ? left && (!right || isPunctuation(before)) : left;
      const closes = word ? right && (!left || isPunctuation(next)) : right;
      if (sign !== '~' || size === 2) this.signs.push({ sign, i, count: size, all: size, opens, closes });
      return i + size;
    }

    // The rule of CommonMark for `*` and `_`, for the signs after `first`.
    emphasis(first) {
      const { signs } = this;
      for (let c = first; c < signs.length; c++) {
        const close = signs[c];
        for (let o = c - 1; close.closes && o >= first && close.count; o--) {
          if (!this.pair(signs[o], close)) continue;
          signs.splice(o + 1, c - o - 1);
          c = o + 1;
          o++;
        }
      }
      signs.length = first;
    }

    pair(open, close) {
      if (open.sign !== close.sign || !open.opens || !open.count) return false;
      const three = (open.all + close.all) % 3 === 0 && !(open.all % 3 === 0 && close.all % 3 === 0);
      if ((open.closes || close.opens) && three) return false;
      const size = open.count > 1 && close.count > 1 ? 2 : 1;
      const struck = open.sign === '~';
      if (struck && size < 2) return false;
      const start = open.i + open.count - size;
      this.hide(start, start + size);
      this.hide(close.i, close.i + size);
      this.paint(start + size, close.i, struck ? 'md-struck' : size === 2 ? 'md-bold' : 'md-italic');
      open.count -= size;
      close.count -= size;
      close.i += size;
      return true;
    }
  }

  graph.inline = { Inline, TAG };
})(SemillaGraph);
