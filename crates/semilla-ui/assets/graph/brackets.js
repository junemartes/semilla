// The punctuation that the layout replaces: a pair of brackets that opens at the end of a row,
// and the `;` and `,` at the end of a row. A bracket with a meaning stays: a group, a tuple, an
// index. A change of only punctuation stays too.
'use strict';

(graph => {
  const { plainText, span, units } = graph.text;
  const { KIND, isChange, numbersIn } = graph.rows;
  const { signsOf } = graph.signs;
  const OPENING = '([{';
  const CLOSING = ')]}';
  const done = new WeakSet();

  // The positions of the changes that have only punctuation.
  function changedPunctuation(row) {
    const kept = new Set();
    let at = 0;
    for (const [part] of row.html.matchAll(/<(ins|del)>.*?<\/\1>|<[^>]+>|[^<]+/g)) {
      const text = plainText(part);
      if (isChange(part) && /^[\s{}()[\],;]*$/.test(text)) span(at, text.length).forEach(i => kept.add(i));
      at += text.length;
    }
    return kept;
  }

  // A changed row with only brackets. Its change has no other word that shows it.
  const isBare = row => row.isChange && !row.touched.size && !/[\p{L}\p{N}_"']/u.test(row.text);

  // Reads the rows of one side of the change: the old code, or the new code. `skipped` has the kinds
  // of the rows that are not in this side.
  class Side {
    constructor(rows, skipped, hides) {
      Object.assign(this, { rows, skipped, hides });
      this.open = [];
      this.textBefore = '';
    }

    run() {
      this.rows.forEach((row, k) => this.readRow(row, k));
    }

    readRow(row, k) {
      if (row.kind === KIND.note) this.open = [];
      if (!row.start || this.skipped.includes(row.kind)) return;
      row.punctuation ||= new Set(signsOf(row).hide);
      const place = { row, kept: changedPunctuation(row), hides: this.hides(row), after: this.textBefore };
      const goesOn = Boolean(this.rowAfter(k)?.marks('j').length);
      for (let i = 0; i < row.text.length; i++) {
        if (!row.classes[i] && '([{}]),;'.includes(row.text[i])) this.readSign({ ...place, i }, goesOn);
      }
      if (row.text.trim()) this.textBefore = row.text.trim();
    }

    rowAfter(k) {
      let next = k + 1;
      while ([...this.skipped, KIND.note].includes(this.rows[next]?.kind)) next++;
      return this.rows[next];
    }

    readSign(place, goesOn) {
      const { row: { text }, i } = place;
      const sign = text[i];
      const after = text.slice(i + 1).trim();
      const isLast = !goesOn && !after;
      const top = this.open[this.open.length - 1];
      if (OPENING.includes(sign)) {
        const layout = isLast && (isRust(place.row) ? isLayout(text, i) : isBlock(place.row, i));
        this.open.push({ sign, place, layout, commas: [], packed: false });
      } else if (sign === ',') this.comma(top, place, isLast, after);
      else if (sign === ';') {
        if (isLast && (!top || top.sign === '{')) this.hide(place);
      } else if (top && OPENING.indexOf(top.sign) === CLOSING.indexOf(sign)) this.close(top, place);
      else this.open = [];
    }

    comma(top, place, isLast, after) {
      if (!top) return;
      if (isLast) top.commas.push(place);
      else if (after) top.packed = true;
    }

    // `call(...)?` keeps its brackets, so the `?` stays at its call.
    close(top, place) {
      this.open.pop();
      if (isMoved(top.place, place)) {
        [top.place.row, place.row].filter(isBare).forEach(row => { row.isBlockEnd = true; });
        return;
      }
      if (!top.layout) {
        if (isLastComma(top, place)) top.commas.slice(-1).forEach(comma => this.hide(comma));
        return;
      }
      if (place.row.text[place.i + 1] === '?') return;
      this.hide(top.place);
      this.hide(place);
      if (!top.packed) top.commas.forEach(comma => this.hide(comma));
    }

    hide({ row, i, kept, hides }) {
      if (hides && !kept.has(i) && !signsOf(row).swap.has(i)) row.punctuation.add(i);
    }
  }

  // True when a changed row has only the start or the end of a block, and the other end is not in
  // a changed row with a word. Then only the brackets show the change.
  function isMoved(start, end) {
    const isBlock = isBare(start.row) && /(^|[;{}])$/.test(start.after);
    return isBlock || isBare(end.row) && start.row.kind !== end.row.kind;
  }

  // The syntax tree says which brackets of the other languages are the braces of a block. An object
  // keeps its braces.
  const isRust = row => row.start[1] === 'rust';
  const isBlock = (row, i) => row.marks('b').some(([at]) => at === i);

  // True when the row above a closing bracket ends with a comma that says nothing: in a call or in
  // an object. In a group, the comma can make a tuple.
  function isLastComma({ sign, place: { row, i } }, end) {
    const isGroup = sign === '(' && !/[\w$\])>]$/.test(row.text.slice(0, i));
    return !isRust(row) && !isGroup && !end.row.text.slice(0, end.i).trim() && end.after.endsWith(',');
  }

  // True when the layout can replace the bracket at the end of a row.
  function isLayout(text, i) {
    const before = text.slice(0, i);
    if (text[i] === '{') return true;
    if (!/\w/.test(before) || /<$/.test(before)) return false;
    const isCall = /(\w!?|>)$/.test(before);
    return text[i] === '(' ? isCall : !isCall || /\w!$/.test(before);
  }

  // A row with only closing brackets goes to the end of the row before it, in the same box.
  function joinClosing(rows, boxOf) {
    let before = null;
    rows.forEach((row, k) => {
      const hide = row.punctuation;
      if (!hide) {
        before = null;
        return;
      }
      const shown = units(row.text).filter((sign, i) => sign.trim() && !hide.has(i)).join('').replace(/else$/, '');
      if (!shown) return;
      const isClosing = /^[)\]}?,;]+$/.test(shown) && !signsOf(row).swap.size && !/<(ins|del)>/.test(row.html);
      if (isClosing && before?.row.kind === row.kind && boxOf(before.k, true) === boxOf(k)) {
        const size = shown.replace(/[,;]+$/, '').length;
        const places = units(row.text).flatMap((sign, i) => ')]}?,;'.includes(sign) && !hide.has(i) ? [i] : []);
        before.row.closing.push(...places.slice(0, size).map(at => ({ row, at })));
        places.forEach(at => hide.add(at));
        return;
      }
      before = row.text.includes('//') ? null : { row, k };
    });
  }

  // The new code and the old code of a card. A row that moves to the card is only in the new code.
  const SIDES_OF_CARD = [
    [[KIND.removed], () => true],
    [[KIND.added, KIND.moved], row => row.kind === KIND.removed],
  ];
  // The rows of one end of a move are one text.
  const SIDES_OF_MOVE = [[[], () => true]];

  // Find the punctuation of the rows one time. `boxOf(row, atEnd)` gives the box of a row.
  function hidePunctuation(rows, sides = SIDES_OF_CARD, boxOf = () => 0) {
    if (done.has(rows)) return rows;
    done.add(rows);
    sides.forEach(([skipped, hides]) => new Side(rows, skipped, hides).run());
    joinClosing(rows, boxOf);
    return rows;
  }

  // The box of each row: of its start, or of its end. The numbers after the last row are the
  // parts of rows: [row, from, to].
  function boxesOf(flow, count, pieces) {
    const first = {};
    const last = {};
    let box = 1;
    const put = ranges => numbersIn(ranges).forEach(k => {
      const row = k < count ? k : pieces[k - count][0];
      first[row] ??= box;
      last[row] = box;
    });
    const putNext = ranges => {
      box++;
      put(ranges);
    };
    const chains = list => (list || []).forEach(([calls, after]) => {
      lanes(calls);
      putNext(after);
    });
    const lanes = list => list.forEach(([, head, inner, , tail, more]) => {
      putNext(head);
      chains(more);
      walk(inner);
      if (tail) putNext(tail);
    });
    const walk = list => list.forEach(([kind, head, ways, , more]) => {
      putNext(head);
      if (kind === 'b') return;
      chains(more);
      lanes(ways);
    });
    walk(flow);
    return (k, atEnd) => (atEnd ? last : first)[k] || 0;
  }

  graph.brackets = { hidePunctuation, boxesOf, SIDES_OF_CARD, SIDES_OF_MOVE };
})(SemillaGraph);
