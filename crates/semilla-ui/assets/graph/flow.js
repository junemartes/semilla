// The boxes of the control flow.
//
// A box is [kind, ranges, ways, ends, chains]. Its kinds are `b` (statements), `if`, `match`,
// `loop`, `chain`, `fn` (a closure), `def` (a closure with a name, or an inner function), and
// `scope` (a block with a head that runs one time, such as `try`, with its handlers).
// A way is [label, ranges, boxes, number, tail, chains]. The number has the bit 1 when the way ends,
// and the bit 2 when a case runs on into the next case. A chain in a head is [calls, ranges].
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
  const ENDS = 1;
  const FALLS = 2;
  const allEnd = ways => ways.every(([, , , number]) => number & ENDS);
  const hasElse = ways => ways.some(([label]) => label === 'else');
  const labelHtml = text => `<div class="way-label">${text}</div>`;

  // The word at the arrow after a box, when only one way goes on.
  function wordAfter(box) {
    if (box?.[0] !== 'if' || hasElse(box[2]) || !allEnd(box[2])) return '';
    return box[2][0][0] === 'no match' ? 'match' : 'no';
  }

  // Only a `break` leaves a loop with no condition.
  const isEndless = box => box?.[0] === 'loop' && Boolean(box[3]);

  // True when the box after these boxes can run.
  function goesOn(boxes) {
    const box = last(boxes);
    if (!box) return true;
    const [kind, , ways, ends] = box;
    if (kind === 'b') return !ways;
    if (kind === 'chain' || kind === 'fn' || kind === 'scope') return !ends;
    return !((kind === 'match' || kind === 'if' && hasElse(ways)) && allEnd(ways));
  }

  // The boxes with their arrows. `top` is a box above them.
  function flowHtml(boxes, rows, top = '') {
    const html = boxes.map((box, k) => {
      const noArrow = isEndless(boxes[k - 1]) ? ' data-no-arrow="1"' : '';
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
      const names = `way call${kind === 'fn' ? ' closure' : ''}`;
      this.list.push(`<div class="${names}">${code}${this.bodyHtml(boxes)}${tail?.length ? rowsHtml(rows, tail) : ''}</div>`);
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
  function wayHtml(name, boxes, rows, { kind = '', after = '' } = {}) {
    const html = insideHtml(boxes, rows);
    const isShort = name.startsWith('<div class="way-label') && isPlain(boxes) &&
      (html.match(/<div class="(line|joined)/g) || []).length === 1 &&
      plainText(html).trim().length < SHORT_WAY && !/<ins|<del|data-note/.test(html);
    return `<div class="way${kind}${isShort ? ' short' : ''}">${name}${html}${after}</div>`;
  }

  // The rows after the inner boxes: the other arguments of a call, the condition of a `do` loop, or
  // the directive `#endif`.
  const tailHtml = (tail, rows) => tail?.length ? `<div class="tail">${rowsHtml(rows, tail)}</div>` : '';

  // An `else if` is the way "no" with a new question.
  function branchHtml([label, lead, boxes, , tail, chains], rows) {
    const code = lead.length ? headHtml(rows, lead, chains, { elseIf: true }) : '';
    const end = tailHtml(tail, rows);
    if (label !== 'else if') return wayHtml(labelHtml(label === 'else' ? 'no' : label) + code, boxes, rows) + end;
    return `<div class="else-if"><div class="head">${code}</div></div>${wayHtml(labelHtml('yes'), boxes, rows)}${end}`;
  }

  // A case that runs on into the next case says it: in most languages with a `switch`, this is a
  // missing `break`.
  function matchCase([label, lead, boxes, number], rows) {
    const after = number & FALLS ? '<div class="falls">runs on into the next case</div>' : '';
    const head = label ? labelHtml(label) : `<div class="case-head">${caseHtml(rows, lead)}</div>`;
    return wayHtml(head, boxes, rows, { kind: ' case', after });
  }

  // The first way of a scope is its block. The other ways have a head: `catch`, `finally`.
  function scopeHtml([, , [[, , boxes], ...parts]], rows) {
    const rest = parts.map(([label, lead, inner]) => `<div class="part">${label ? labelHtml(label) : ''}` +
      `<div class="head">${rowsHtml(rows, lead)}</div></div>${nestedHtml(inner, rows)}`);
    return nestedHtml(boxes, rows) + rest.join('');
  }

  const nestedHtml = (boxes, rows) =>
    isPlain(boxes) ? wayHtml('', boxes, rows) : `<div class="way nested">${flowHtml(boxes, rows)}</div>`;

  const closureHtml = ([, , [[, , boxes, , tail]]], rows) => nestedHtml(boxes, rows) + tailHtml(tail, rows);

  // The `else` of a loop runs when no `break` leaves it.
  function loopHtml([, , [[, , boxes, , tail], ...others]], rows) {
    const other = others.map(([label, , inner]) => wayHtml(labelHtml(label), inner, rows)).join('');
    return `<div class="way round">${flowHtml(boxes, rows)}</div>${tailHtml(tail, rows)}${other}<svg></svg>`;
  }

  const WAYS = {
    chain: (box, rows) => chainHtml(box[2], rows),
    loop: loopHtml,
    fn: closureHtml,
    match: ([, , cases], rows) => cases.map(one => matchCase(one, rows)).join(''),
    if: ([, , ways], rows) => ways.map(way => branchHtml(way, rows)).join(''),
    scope: scopeHtml,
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
