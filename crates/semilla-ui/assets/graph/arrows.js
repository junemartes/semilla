// The arrows of the control flow. In a loop the left line goes to the next round, and the right
// line leaves the loop. Each `return` has an arrow out of its function or out of its closure.
'use strict';

(graph => {
  const LEFT = 8;     // the place of the left line in a loop
  const RIGHT = 7;    // the space at the right of the right line
  const HEAD = 6;     // the length of the head of an arrow

  const isReturn = word => word.matches('.return-sign') || word.textContent === 'return';

  // Positions in the box of an element, before the scale.
  class Frame {
    constructor(element, scale) {
      this.box = element.getBoundingClientRect();
      this.scale = scale;
      this.width = this.box.width / scale;
      this.height = this.box.height / scale;
    }

    x(value) {
      return (value - this.box.left) / this.scale;
    }

    y(value) {
      return (value - this.box.top) / this.scale;
    }
  }

  const headDown = (x, y) => `<polygon points="${x},${y} ${x - 4},${y - HEAD} ${x + 4},${y - HEAD}"/>`;
  const headUp = (x, y) => `<polygon points="${x},${y} ${x - 4},${y + HEAD} ${x + 4},${y + HEAD}"/>`;
  const headRight = (x, y) => `<polygon points="${x},${y} ${x - HEAD},${y - 4} ${x - HEAD},${y + 4}"/>`;
  // From a point to the left line, and up.
  const toLeft = (x, y) => `M${x} ${y}H${LEFT + 4}Q${LEFT} ${y} ${LEFT} ${y - 4}`;

  // The middle of a word, and the ends of the text on its line.
  function textAround(word, row, scale) {
    const { top, height } = word.getBoundingClientRect();
    const middle = top + height / 2;
    const range = document.createRange();
    range.selectNodeContents(row);
    const boxes = [...range.getClientRects()]
      .filter(box => box.width && Math.abs(box.top + box.height / 2 - middle) < 6 * scale);
    return {
      y: middle,
      left: Math.min(...boxes.map(box => box.left)),
      right: Math.max(...boxes.map(box => box.right)),
    };
  }

  // The loop that a `break`, a `continue`, or a `return` acts on. A `return` in a closure for
  // each item goes to the next item.
  function loopOf(word) {
    const closure = isReturn(word) ? word.closest('.each,.closure,.local') : null;
    const kind = word.textContent;
    if (kind !== 'break' && kind !== 'continue') return closure?.matches('.each') ? closure : null;
    const inner = word.closest('.loop');
    const label = word.parentNode.textContent.match(new RegExp(`${kind} +('?[\\w$]+)`))?.[1];
    return label ? loopWith(label, inner) || inner : inner;
  }

  function loopWith(label, inner) {
    const hasLabel = loop => [...loop.querySelectorAll(':scope>.head .line')]
      .some(line => line.textContent.trim().startsWith(`${label}:`));
    let loop = inner;
    while (loop && !hasLabel(loop)) loop = loop.parentNode.closest('.loop');
    return loop;
  }

  // The words that leave a round, by loop.
  function readExits(card, scale) {
    const exits = new Map();
    const words = [...card.querySelectorAll('.loop .line .keyword,.loop .line .return-sign')];
    words.forEach(word => {
      const loop = loopOf(word);
      if (!loop || word.closest('.head')?.parentNode === loop) return;
      if (!exits.has(loop)) exits.set(loop, []);
      const { y, left, right } = textAround(word, word.closest('.line'), scale);
      const label = word.closest('.way.short')?.querySelector('.way-label');
      const start = label ? textAround(word, label, scale).left : left;
      exits.get(loop).push({ isBreak: word.textContent === 'break', y, left: Math.min(left, start), right });
    });
    return exits;
  }

  function setPicture(loop, html) {
    loop.querySelector(':scope>svg').innerHTML = html;
  }

  // The calls for each item: from the end of the last call to the name of the first call.
  function drawRing(ring, exits, scale) {
    const frame = new Frame(ring, scale);
    const name = ring.querySelector('.call-name').getBoundingClientRect();
    const top = frame.y(name.top + name.height / 2);
    const end = frame.height - 7;
    const target = frame.x(name.left) - 2;
    const around = `M${LEFT + 9} ${end}H${LEFT + 4}Q${LEFT} ${end} ${LEFT} ${end - 4}V${top + 4}` +
      `Q${LEFT} ${top} ${LEFT + 4} ${top}H${target - 5}`;
    const next = exits.map(({ left, y }) => toLeft(frame.x(left) - 3, frame.y(y))).join('');
    setPicture(ring, `<path d="${around}${next}"/>${headRight(target, top)}`);
  }

  class LoopPicture {
    constructor(loop, exits, scale) {
      Object.assign(this, { loop, exits });
      this.frame = new Frame(loop, scale);
    }

    draw() {
      const next = this.nextRound();
      const out = this.wayOut();
      setPicture(this.loop, `<path d="${next.path}${out.path}"/>${next.head}${out.head}`);
    }

    // The last box and each `continue` go back to the top.
    nextRound() {
      const { loop, frame } = this;
      const head = loop.querySelector(':scope>.head').getBoundingClientRect();
      const top = frame.y(head.bottom) + 1;
      const box = loop.querySelector(':scope>.round>.flow').lastElementChild;
      const lows = [];
      let path = '';
      if (box && !loop.matches('.leaves')) {
        const { left, bottom } = box.getBoundingClientRect();
        const [x, y] = [frame.x(left) + 19, frame.y(bottom)];
        path += `M${x} ${y}V${y + 3}Q${x} ${y + 7} ${x - 4} ${y + 7}H${LEFT + 4}Q${LEFT} ${y + 7} ${LEFT} ${y + 3}`;
        lows.push(y + 3);
      }
      this.exits.filter(exit => !exit.isBreak).forEach(({ left, y }) => {
        path += toLeft(frame.x(left) - 3, frame.y(y));
        lows.push(frame.y(y) - 4);
      });
      if (!lows.length) return { path, head: '' };
      return { path: `${path}M${LEFT} ${Math.max(...lows)}V${top + 5}`, head: headUp(LEFT, top) };
    }

    // Each `break` goes to the box after the loop.
    wayOut() {
      const { loop, frame } = this;
      const breaks = this.exits.filter(exit => exit.isBreak);
      if (!breaks.length) return { path: '', head: '' };
      const x = frame.width - RIGHT;
      const after = loop.parentNode.matches('.flow') && loop.nextElementSibling;
      const end = after ? frame.y(after.getBoundingClientRect().top) : frame.height;
      const parts = breaks.map(({ right, y: at }) => {
        const y = frame.y(at);
        return `M${frame.x(right) + 4} ${y}H${x - 4}Q${x} ${y} ${x} ${y + 4}`;
      });
      const top = Math.min(...breaks.map(({ y }) => frame.y(y) + 4));
      return { path: `${parts.join('')}M${x} ${top}V${end - 5}`, head: headDown(x, end) };
    }
  }

  function drawReturns(card, scale) {
    const picture = card.querySelector('.return-arrows');
    if (!picture) return;
    const frame = new Frame(picture, scale);
    let path = '';
    let heads = '';
    card.querySelectorAll('.flow .line .keyword,.flow .line .return-sign').forEach(word => {
      if (!isReturn(word) || word.closest('.move,[data-inner]')) return;
      const closure = word.closest('.each,.closure,.local');
      if (closure?.matches('.each')) return;
      const text = textAround(word, word.closest('.joined') || word.closest('.line'), scale);
      const y = frame.y(text.y);
      const start = frame.x(text.right) + 4;
      const end = (closure ? frame.x(closure.getBoundingClientRect().right) : frame.width) + 8;
      path += `M${Math.min(start, end - 7)} ${y}H${end - 5}`;
      heads += headRight(end, y);
    });
    picture.innerHTML = `<path d="${path}"/>${heads}`;
  }

  // Draw all arrows of a card. The right line of a loop needs its own space first.
  function draw(card) {
    if (!card.querySelector('.flow')) return;
    const scale = card.getBoundingClientRect().width / card.offsetWidth;
    const loops = [...card.querySelectorAll('.loop')];
    let exits = readExits(card, scale);
    loops.forEach(loop => {
      loop.classList.toggle('exit', (exits.get(loop) || []).some(({ isBreak }) => isBreak));
    });
    if (loops.some(loop => loop.matches('.exit'))) exits = readExits(card, scale);
    loops.forEach(loop => {
      const own = exits.get(loop) || [];
      if (loop.matches('.ring')) drawRing(loop, own, scale);
      else new LoopPicture(loop, own, scale).draw();
    });
    drawReturns(card, scale);
  }

  graph.arrows = { draw, isReturn };
})(SemillaGraph);
