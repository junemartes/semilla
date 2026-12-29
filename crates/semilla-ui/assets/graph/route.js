// The address of the page, and the way through the change.
//
// The part of the address after `#` has the step and the place: `#1/map`, `#1/m12` for the member
// 12, `#1/n3` for the item 3. `/full` at the end is the full screen.
'use strict';

(graph => {
  const ADDRESS = /^#(\d+)\/(?:map|([mn])(\d+))(\/full)?$/;

  function parse(hash) {
    const [, step, kind, id, full] = hash.match(ADDRESS) || [];
    return { step: Number(step), kind, id: Number(id), isFull: Boolean(full) };
  }

  // Open an address. The same address reads again.
  function open(place) {
    const hash = `#${graph.review.step}/${place}`;
    if (location.hash === hash) read();
    else location.hash = hash;
  }

  // The full screen stays on while you move along the route.
  const openCard = place => open(place + (graph.state.isFull ? '/full' : ''));
  const toMap = () => open('map');
  const toMember = member => openCard(`m${member.id}`);

  // An item with one member, which is not its definition, opens that member.
  function toItem(item) {
    const [first] = item.members;
    if (item.members.length === 1 && first.kind !== 'def') toMember(first);
    else openCard(`n${item.id}`);
  }

  // Show the place that the address names.
  function read() {
    const { step, kind, id, isFull } = parse(location.hash);
    const { state, project, review } = graph;
    const isOwn = step === review.step;
    if (!isOwn && review.steps.some(other => other.step === step)) {
      review.openStep(step);
      return;
    }
    graph.search.hide();
    graph.dialog.close();
    graph.message.hide();
    const at = !isOwn || !kind ? {}
      : kind === 'm' ? { member: project.members[id] } : { item: project.items[id] };
    if (!at.member && !at.item) {
      graph.focus.close();
      return;
    }
    const aims = state.isFull !== isFull;
    state.isFull = isFull;
    if (at.member) moveOnRoute(id);
    graph.focus.show(at, { aims });
  }

  // A tap on another change moves the place on the route.
  function moveOnRoute(id) {
    const { state, project: { route } } = graph;
    const now = route[state.place];
    if (now?.member === id) return;
    const places = route.map((place, k) => ({ ...place, k })).filter(({ member }) => member === id);
    const place = places.find(({ step }) => step === now?.step) || places[0];
    if (place) Object.assign(state, { place: place.k, showStep: false });
  }

  // ---------- the way through the change ----------
  const isSeen = ({ member }) => graph.marks.has(graph.project.members[member]);

  // The open card is the place on the route.
  function isHere() {
    const { at, place } = graph.state;
    return Boolean(at?.member) && place >= 0 && graph.project.route[place].member === at.member.id;
  }

  // The next place that the reviewer did not read, or -1.
  function nextNew() {
    const { route } = graph.project;
    const next = route.findIndex((place, k) => k > graph.state.place && !isSeen(place));
    return next >= 0 ? next : route.findIndex(place => !isSeen(place));
  }

  // The step and the substeps of a place. Two places with the same ones have the same text.
  const partsOf = ({ step, substeps }) => [step, ...substeps.map(({ label }) => label)].join(' ');

  function toPlace(k, atEnd = false) {
    const { state, project: { route, members } } = graph;
    graph.dialog.close();
    const showStep = state.place < 0 || partsOf(route[state.place]) !== partsOf(route[k]);
    Object.assign(state, { trail: [], name: null, showStep, place: k, atEnd });
    toMember(members[route[k].member]);
  }

  // The next change: first in the open card, then on the route.
  function move(direction) {
    const { state, scroll, project: { route } } = graph;
    if (!isHere()) {
      if (route.length) toPlace(Math.max(0, state.place));
      return;
    }
    const change = scroll.changeOutside(direction);
    if (change) scroll.toChange(change);
    else if (route[state.place + direction]) toPlace(state.place + direction, direction < 0);
  }

  function setSeen(isRead) {
    graph.marks.set(graph.state.at.member, isRead);
  }

  function finish() {
    setSeen(true);
    const next = nextNew();
    if (next < 0) toMap();
    else toPlace(next);
  }

  // Start a step, or a substep of it, at its first place that the reviewer did not read.
  function toStep(number, substep) {
    const { state, project: { route } } = graph;
    const isIn = ({ step, substeps }) =>
      step === number && (!substep || substeps.some(({ label }) => label === substep));
    const places = route.map((place, k) => ({ ...place, k })).filter(isIn);
    state.place = -1;
    toPlace((places.find(place => !isSeen(place)) || places[0]).k);
  }

  function resume() {
    const { at, place } = graph.state;
    toPlace(at && place >= 0 ? place : nextNew());
  }

  graph.route = {
    read, toMap, toMember, toItem, isHere, nextNew, toPlace, move, setSeen, finish, toStep, resume,
  };
})(SemillaGraph);
