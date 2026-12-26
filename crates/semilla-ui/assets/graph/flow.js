// The boxes of the control flow.
//
// A box is [kind, ranges, ways, ends, chains]. Its kinds are `b` (statements), `if`, `match`,
// `loop`, `chain`, `fn` (a closure), and `def` (a closure with a name, or an inner function).
// A way is [label, ranges, boxes, ends, tail, chains]. A chain in a head is [calls, ranges].
// A range is the numbers of its first row and its last row.
'use strict';

(graph => {
  const { plainText } = graph.text;
  const { numbersIn } = graph.rows;
  const { showRow } = graph.show;
  const { rowsHtml } = graph.lines;
  const { caseHtml, definitionHead } = graph.cases;
  const SHORT_CALL = 24;
  const SHORT_WAY = 33;
  const last = list => list[list.length - 1];
  const isPlain = boxes => boxes.every(([kind]) => kind === 'b');
  const allEnd = ways => ways.every(([, , , ends]) => ends);
  const hasElse = ways => ways.some(([label]) => label === 'else');
  const labelHtml = text => `<div class="way-label">${text}</div>`;

  // The word at the arrow after a box, when only one way goes on.
  function wordAfter(box) {
    if (box?.[0] !== 'if' || hasElse(box[2]) || !allEnd(box[2])) return '';
    return box[2][0][0] === 'no match' ? 'match' : 'no';
  }

  // Only a `break` leaves a `loop`.
  function isEndless(box, rows) {
    return box?.[0] === 'loop' && /\bloop \{$/.test(rows[last(box[1])]?.text || '');
  }

  // True when the box after these boxes can run.
  function goesOn(boxes) {
    const box = last(boxes);
    if (!box) return true;
    const [kind, , ways, ends] = box;
    if (kind === 'b') return !ways;
    if (kind === 'chain') return !ends;
    return !((kind === 'match' || kind === 'if' && hasElse(ways)) && allEnd(ways));
  }

  // The boxes with their arrows. `top` is a box above them.
  function flowHtml(boxes, rows, top = '') {
    const html = boxes.map((box, k) => {
      const noArrow = isEndless(boxes[k - 1], rows) ? ' data-no-arrow="1"' : '';
      return boxHtml(box, rows, ` data-label="${wordAfter(boxes[k - 1])}"${noArrow}`);
    });
    return `<div class="flow">${top}${html.join('')}</div>`;
  }

  // The calls of a chain. Each call is a block. A line goes around the calls that run for each item.
  class Chain {
    constructor(calls, rows) {
      Object.assign(this, { calls, rows });
      this.html = [];
      this.ring = null;    // the blocks that run for each item
      this.quick = null;   // the short calls that share one line
    }

    get list() {
      return this.ring || this.html;
    }

    run() {
      this.calls.forEach(call => this.add(call));
      this.closeRing();
      return this.html.join('');
    }

    add([kind, head, boxes, , tail]) {
      if ((kind === 'each') !== Boolean(this.ring)) {
        this.closeRing();
        if (kind === 'each') this.ring = [];
      }
      if (!boxes.length && this.isShort(head)) {
        this.quick ||= [];
        this.quick.push(head);
        return;
      }
      this.closeQuick();
      const { rows } = this;
      const code = rowsHtml(rows, head, { oneLine: boxes.length > 0 });
      const end = tail?.length ? rowsHtml(rows, tail) : '';
      const names = `way call${kind === 'fn' ? ' closure' : ''}`;
      this.list.push(`<div class="${names}">${code}${this.bodyHtml(boxes)}${end}</div>`);
    }

    isShort(head) {
      if (head.length !== 2 || head[0] !== head[1]) return false;
      return plainText(showRow(this.rows[head[0]]).html).length < SHORT_CALL;
    }

    bodyHtml(boxes) {
      if (!boxes.length) return '';
      if (!isPlain(boxes)) return `<div class="call-flow">${flowHtml(boxes, this.rows)}</div>`;
      return `<div class="call-body">${boxes.map(([, ranges]) => rowsHtml(this.rows, ranges)).join('')}</div>`;
    }

    closeQuick() {
      if (!this.quick) return;
      const { rows, quick } = this;
      const first = rows[quick[0][0]];
      const color = quick.every(([k]) => rows[k].kind === first.kind) ? ` ${first.kindName}` : '';
      this.quick = null;
      this.list.push(`<div class="way call quick${color}">${quick.map(head => rowsHtml(rows, head)).join('')}</div>`);
    }

    closeRing() {
      this.closeQuick();
      if (!this.ring) return;
      this.html.push(`<div class="loop each ring">${this.ring.join('')}<svg></svg></div>`);
      this.ring = null;
    }
  }

  const chainHtml = (calls, rows) => new Chain(calls, rows).run();

  // A head can hold chains, with rows after each one.
  function headHtml(rows, ranges, chains, { elseIf, letElse, head } = {}) {
    const list = chains || [];
    const rest = list.map(([calls, after], k) =>
      chainHtml(calls, rows) + rowsHtml(rows, after, { letElse: letElse && k === list.length - 1 }));
    return rowsHtml(rows, ranges, { elseIf, letElse: letElse && !list.length, head }) + rest.join('');
  }

  const insideHtml = (boxes, rows) =>
    boxes.map(box => box[0] === 'b' ? rowsHtml(rows, box[1]) : boxHtml(box, rows)).join('');

  // One way through a box. A short way goes on the row of its label.
  function wayHtml(name, boxes, rows, kind = '') {
    const html = insideHtml(boxes, rows);
    const isShort = name.startsWith('<div class="way-label') && isPlain(boxes) &&
      (html.match(/<div class="(line|joined)/g) || []).length === 1 &&
      plainText(html).trim().length < SHORT_WAY && !/<ins|<del|data-note/.test(html);
    return `<div class="way${kind}${isShort ? ' short' : ''}">${name}${html}</div>`;
  }

  // An `else if` is the way "no" with a new question.
  function branchHtml([label, lead, boxes, , , chains], rows) {
    const code = lead.length ? headHtml(rows, lead, chains, { elseIf: true }) : '';
    if (label !== 'else if') return wayHtml(labelHtml(label === 'else' ? 'no' : label) + code, boxes, rows);
    return `<div class="else-if"><div class="head">${code}</div></div>${wayHtml(labelHtml('yes'), boxes, rows)}`;
  }

  const WAYS = {
    chain: (box, rows) => chainHtml(box[2], rows),
    loop: ([, , [[, , boxes]]], rows) => `<div class="way round">${flowHtml(boxes, rows)}</div><svg></svg>`,
    fn: ([, , [[, , boxes]]], rows) =>
      isPlain(boxes) ? wayHtml('', boxes, rows) : `<div class="way nested">${flowHtml(boxes, rows)}</div>`,
    match: ([, , cases], rows) => cases.map(([, lead, boxes]) =>
      wayHtml(`<div class="case-head">${caseHtml(rows, lead)}</div>`, boxes, rows, ' case')).join(''),
    if: ([, , ways], rows) => ways.map(way => branchHtml(way, rows)).join(''),
  };
  WAYS.def = WAYS.fn;

  function namesOf([kind, ranges, ways], rows) {
    if (kind === 'loop') return goesOn(ways[0][2]) ? 'loop' : 'loop leaves';
    if (kind === 'fn') return 'closure';
    if (kind !== 'def') return kind;
    return numbersIn(ranges).some(k => rows[k].source.text.startsWith('let ')) ? 'local let' : 'local';
  }

  function boxHtml(box, rows, attributes = '') {
    const [kind, ranges, ways, , chains] = box;
    const code = headHtml(rows, ranges, chains, {
      elseIf: kind === 'if',
      letElse: kind === 'if' && ways[0][0] === 'no match',
      head: kind === 'def' ? definitionHead(rows, ranges) : null,
    });
    if (kind === 'b') return code && `<div class="box"${attributes}>${code}</div>`;
    return `<div class="decision ${namesOf(box, rows)}"${attributes}><div class="head">${code}</div>` +
      `${WAYS[kind](box, rows)}</div>`;
  }

  graph.flow = { flowHtml };
})(SemillaGraph);
