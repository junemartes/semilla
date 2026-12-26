// The layer over the map with the open card and its neighbours.
'use strict';

(graph => {
  const { byId, fill } = graph.dom;
  const { VIEW } = graph.body;
  const { itemOf, textOwner, viewAt, fileOf, keyOf, cardHtml } = graph.card;
  const [layer, map, world] = ['focus', 'map', 'world'].map(byId);
  const COLUMN = 400;       // the width of a column of the map with its gap
  const FARTHEST = 900;     // the longest way of a neighbour that flies in
  const FLIGHT = { duration: 380, easing: 'cubic-bezier(.2,.8,.2,1)' };
  let turn = 0;             // a late answer for an older card does not open it

  const tileOf = item => byId(`item-${item.id}`);

  // Read the texts that the card needs. The result is false when another card is open by then.
  async function load(at) {
    turn += 1;
    const own = turn;
    const { project } = graph;
    await project.loadText(fileOf(at));
    if (viewAt(at) === VIEW.file) await project.loadSource(fileOf(at));
    return own === turn;
  }

  // Open a card.
  //   keep   the scroll position of its text
  //   aims   the camera goes to the card, also when it is open already
  async function show(at, how = {}) {
    try {
      if (await load(at)) render(at, how);
    } catch (error) {
      if (!(error instanceof graph.data.LoadError)) throw error;
      graph.message.show('The text of this item did not load.', () => show(at, how));
    }
  }

  function render(place, { keep, aims = false }) {
    const { state, camera } = graph;
    const old = boxesNow();
    const near = graph.neighbours.around(place);
    const at = { ...place, recursive: near.recursive };
    const isNew = graph.focus.shown !== keyOf(at);
    if (!state.at) camera.leaveMap();
    state.at = at;
    graph.focus.shown = keyOf(at);
    document.body.classList.toggle('full', state.isFull);
    layer.style.width = `${camera.cardWidth()}px`;
    const [above, below] = state.isFull ? ['', ''] : graph.neighbours.sidesHtml(near, at);
    fill(layer, above + cardHtml(at) + below);
    map.classList.add('back');
    map.inert = true;
    graph.bars.render();
    const card = graph.scroll.cardOf();
    graph.scroll.fit();
    putAt(card, camera.placeForCard(tileOf(itemOf(at))));
    graph.arrows.draw(card);
    startAt(at, keep);
    graph.scroll.update();
    if (state.name?.card !== graph.focus.shown) state.name = null;
    graph.bars.render();
    graph.names.land(isNew);
    if (isNew || aims) camera.aimAtCard(card);
    if (isNew && !camera.isCalm()) fly(old);
    // The keyboard goes on from the new card. The map behind the card cannot have the focus.
    const { activeElement } = document;
    if (isNew && (activeElement === document.body || map.contains(activeElement))) card.focus({ preventScroll: true });
  }

  // The card covers its item on the map.
  function putAt(card, { x, y }) {
    layer.style.left = `${Math.max(0, Math.floor(x / COLUMN)) * COLUMN}px`;
    layer.style.top = `${y - card.offsetTop}px`;
  }

  // The first place in the text: the one from before, the line in the file, or the first change.
  function startAt(at, keep) {
    const { state, scroll } = graph;
    const first = viewAt(at) === VIEW.file && (textOwner(at) || itemOf(at).members[0]);
    if (keep !== undefined) scroll.bodyOf().scrollTop = keep;
    else if (!first || !scroll.toLine(first.line)) scroll.toFirstChange();
    if (state.atEnd) scroll.toLastChange();
    if (state.flashMove !== null) showMove(state.flashMove);
    Object.assign(state, { atEnd: false, flashMove: null });
  }

  function showMove(id) {
    const link = graph.scroll.cardOf().querySelector(`[data-move="${id}"]`);
    if (!link) return;
    graph.scroll.toElement(link, graph.scroll.LEAD);
    link.parentNode.querySelectorAll('.line').forEach(row => row.classList.add('flash'));
  }

  const boxesNow = () => new Map([...layer.querySelectorAll('[data-place]')]
    .map(element => [element.dataset.place, element.getBoundingClientRect()]));

  // The item of a place: `m` and the number of a member, or `n` and the number of an item.
  const itemAt = place => place[0] === 'm'
    ? graph.project.members[place.slice(1)].item : graph.project.items[place.slice(1)];

  // Each part comes from its last place, or from its place on the map.
  function fly(old) {
    const scale = world.getBoundingClientRect().width / world.offsetWidth || graph.camera.camera.scale;
    const limit = way => Math.max(-FARTHEST, Math.min(FARTHEST, way)) / scale;
    layer.querySelectorAll('[data-place]').forEach(element => {
      const { place } = element.dataset;
      const now = element.getBoundingClientRect();
      const from = old.get(place) || tileOf(itemAt(place))?.getBoundingClientRect();
      if (!from || !now.width) return;
      const way = `translate(${limit(from.left - now.left)}px,${limit(from.top - now.top)}px)`;
      const size = `scale(${Math.max(0.05, from.width / now.width)})`;
      element.animate([
        { transform: `${way} ${size}`, transformOrigin: '0 0', opacity: old.has(place) ? 1 : 0.2 },
        { transform: 'none', transformOrigin: '0 0', opacity: 1 },
      ], FLIGHT);
    });
  }

  // Draw the open card again.
  function redraw({ keeps = false, aims = graph.state.isFull } = {}) {
    return show(graph.state.at, { keep: keeps ? graph.scroll.bodyOf().scrollTop : undefined, aims });
  }

  // The size of the text after a change of a bar or of the window.
  function fit() {
    if (!graph.scroll.cardOf()) return;
    graph.scroll.fit();
    graph.scroll.update();
  }

  // Close the card. The map shows the item of the card.
  function close() {
    const { state } = graph;
    turn += 1;
    const from = state.at && itemOf(state.at);
    Object.assign(state, { at: null, name: null, trail: [], isFull: false });
    graph.focus.shown = null;
    document.body.classList.remove('full');
    layer.innerHTML = '';
    map.classList.remove('back');
    map.inert = false;
    graph.map.render();
    graph.bars.render();
    if (!from) return;
    const tile = tileOf(from);
    if (tile) graph.camera.showItem(tile);
    else graph.camera.comeBack();
  }

  graph.focus = { shown: null, show, redraw, fit, close };
})(SemillaGraph);
