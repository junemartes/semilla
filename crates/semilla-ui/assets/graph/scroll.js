// The text of the open card: its height, the marks of its changes, and the way to the next change.
// All positions are in the text, before the scale of the camera.
'use strict';

(graph => {
  const { byId } = graph.dom;
  const { plural } = graph.text;
  const LINE = 18;      // the height of a line
  const LEAD = 46;      // the space above a change that the page shows
  const NEAR = 30;      // changes with less space between them are one change
  const GLIDE = 260;    // the time of a movement, in milliseconds
  const KINDS = ['added', 'removed', 'moved'];
  // A changed row, or the question mark of a changed comment.
  const CHANGED = '.line.added,.line.removed,.line.moved,.note-button.added,.note-button.removed';
  const last = list => list[list.length - 1];

  const cardOf = () => byId('focus').querySelector('.card');
  const bodyOf = () => cardOf()?.querySelector('.body');

  // The position of an element in the text of the card.
  function placeIn(body, element) {
    const [box, base] = [element.getBoundingClientRect(), body.getBoundingClientRect()];
    const scale = base.width / body.offsetWidth;
    return { top: (box.top - base.top) / scale + body.scrollTop, height: box.height / scale };
  }

  // The color of the mark of a row. The mark of an attribute has no color.
  function kindOf(element) {
    if (element.parentNode.matches('.attribute-text')) return 'attribute-text';
    return KINDS.find(name => element.classList.contains(name));
  }

  // The runs of changed rows with one color.
  function runsIn(body) {
    const runs = [];
    body.querySelectorAll(CHANGED).forEach(element => {
      const { top, height } = placeIn(body, element);
      const kind = kindOf(element);
      const run = last(runs);
      if (run?.kind === kind && top - run.end < 3) run.end = top + height;
      else runs.push({ kind, top, end: top + height });
    });
    return runs;
  }

  function changesIn(body) {
    const changes = [];
    runsIn(body).forEach(({ top, end }) => {
      const change = last(changes);
      if (change && top - change.end < NEAR) change.end = end;
      else changes.push({ top, end });
    });
    return changes;
  }

  // Set the height of the text, so that the callers and the called functions stay in view.
  function fit() {
    const card = cardOf();
    const body = bodyOf();
    const signature = card.querySelector('.signature')?.offsetHeight || 0;
    const count = side => byId('focus').querySelector(side) ? 1 : 0;
    const sides = { above: count('.up'), below: count('.down') };
    const { full, most } = graph.camera.heightsFor(card.querySelector('header').offsetHeight + signature, sides);
    if (full) body.style.height = `${full}px`;
    else body.style.maxHeight = `${most}px`;
    const all = body.scrollHeight;
    card.classList.toggle('short', all <= body.clientHeight + 1);
    const marks = runsIn(body).map(({ kind, top, end }) =>
      `<i class="${kind}" style="top:${top / all * 100}%;height:${(end - top) / all * 100}%"></i>`);
    card.querySelector('.overview').innerHTML = `${marks.join('')}<u></u>`;
  }

  // The count of the changed members that are out of the view on one side.
  function hiddenMembers(body, direction) {
    return [...body.querySelectorAll('.member .size')].filter(element => {
      const top = placeIn(body, element).top - body.scrollTop;
      return direction > 0 ? top > body.clientHeight : top < 0;
    }).length;
  }

  // What is out of the view on one side: `space` in pixels, `count` changes, and whether the
  // change at the edge goes on.
  function edgeWords(body, direction, { space, count, goesOn }) {
    const lines = Math.round(space / LINE);
    const members = hiddenMembers(body, direction);
    if (members) return `<b>${members} more changed</b>`;
    if (goesOn) return `<span><b>the change goes on</b>, ${lines} lines</span>`;
    return count ? `<b>${plural(count, 'change')}</b>` : `${plural(Math.max(1, lines), 'line')}, no change`;
  }

  function setEdge(edge, body, direction, hidden) {
    const isIdle = hidden.space < 6;
    edge.classList.toggle('idle', isIdle);
    edge.setAttribute('tabindex', isIdle ? '-1' : '0');
    edge.setAttribute('aria-hidden', String(isIdle));
    edge.innerHTML = `${direction > 0 ? '↓' : '↑'} ${edgeWords(body, direction, hidden)}`;
  }

  // Show how much is above and below the frame.
  function update() {
    const card = cardOf();
    if (!card) return;
    const body = bodyOf();
    const changes = changesIn(body);
    const top = body.scrollTop;
    const end = top + body.clientHeight;
    const isCut = at => changes.some(change => change.top < at - 10 && change.end > at + 10);
    const above = changes.filter(change => change.end <= top + 10).length;
    const below = changes.filter(change => change.top >= end - 10).length;
    setEdge(card.querySelector('.edge.top'), body, -1, { space: top, count: above, goesOn: isCut(top) });
    setEdge(card.querySelector('.edge.bottom'), body, 1, {
      space: body.scrollHeight - end, count: below, goesOn: isCut(end),
    });
    const frame = card.querySelector('.overview u');
    if (!frame) return;
    frame.style.top = `${top / body.scrollHeight * 100}%`;
    frame.style.height = `${body.clientHeight / body.scrollHeight * 100}%`;
  }

  function glideTo(target, then) {
    const body = bodyOf();
    const start = body.scrollTop;
    const end = Math.max(0, Math.min(target, body.scrollHeight - body.clientHeight));
    const startTime = performance.now();
    const tick = now => {
      const part = graph.camera.isCalm() ? 1 : Math.min(1, (now - startTime) / GLIDE);
      body.scrollTop = start + (end - start) * (1 - (1 - part) ** 3);
      if (body === bodyOf()) update();
      if (part < 1) requestAnimationFrame(tick);
      else then?.();
    };
    requestAnimationFrame(tick);
  }

  // Go to the next change, or read on in a long change.
  function jump(direction) {
    const body = bodyOf();
    const changes = changesIn(body);
    const top = body.scrollTop;
    const edge = direction > 0 ? top + body.clientHeight : top;
    if (changes.some(change => change.top < edge - 10 && change.end > edge + 10)) {
      glideTo(top + direction * (body.clientHeight - 40));
      return;
    }
    const next = direction > 0 ? changes.find(change => change.top >= edge - 10)
      : last(changes.filter(change => change.end <= top + 10));
    glideTo(next ? next.top - LEAD : direction > 0 ? body.scrollHeight : 0);
  }

  // Start at the first change, or at its box when the box is near.
  function toFirstChange() {
    const body = bodyOf();
    const [first] = changesIn(body);
    if (!first || first.end < body.clientHeight * 0.75) {
      body.scrollTop = 0;
      return;
    }
    const row = body.querySelector(CHANGED);
    const box = row.closest('.way,.decision,.box');
    const lead = box ? placeIn(body, row).top - placeIn(body, box).top : LEAD;
    body.scrollTop = Math.max(0, first.top - (lead < 130 ? lead + 20 : 60));
  }

  function toLastChange() {
    const changes = changesIn(bodyOf());
    if (changes.length > 1) bodyOf().scrollTop = last(changes).top - LEAD;
  }

  // Show a line of the full file. The result is false when the card does not have it.
  function toLine(number) {
    const row = bodyOf().querySelector(`[data-line="${number}"]`);
    if (!row) return false;
    toElement(row, 60);
    row.classList.add('flash');
    return true;
  }

  function toElement(element, lead) {
    bodyOf().scrollTop = placeIn(bodyOf(), element).top - lead;
  }

  // The next change of the open card that is out of the view.
  function changeOutside(direction) {
    const body = bodyOf();
    if (!body) return null;
    const changes = changesIn(body);
    const top = body.scrollTop;
    const room = body.scrollHeight - body.clientHeight;
    if (direction < 0) return top > 2 && last(changes.filter(change => change.top < top - 10)) || null;
    const edge = top + body.clientHeight - 40;
    return top < room - 2 && changes.find(change => change.top >= edge) || null;
  }

  function flash(elements) {
    elements.forEach(element => {
      element.classList.remove('flash');
      void element.offsetWidth;   // the animation starts again
      element.classList.add('flash');
    });
  }

  function toChange(change) {
    const body = bodyOf();
    const rows = [...body.querySelectorAll(CHANGED)].filter(element => {
      const { top } = placeIn(body, element);
      return top >= change.top - 2 && top < change.end;
    });
    glideTo(change.top - LEAD, graph.bars.render);
    flash(rows);
  }

  graph.scroll = {
    LEAD, cardOf, bodyOf, placeIn, fit, update, glideTo, jump, toFirstChange, toLastChange, toLine, toElement,
    changeOutside, toChange,
  };
})(SemillaGraph);
