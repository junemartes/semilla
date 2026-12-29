// The taps and the keys of the page.
'use strict';

(graph => {
  const { byId } = graph.dom;
  const { state, route, names, focus, map, bars, scroll } = graph;
  const TARGETS = '[data-act],[data-go],[data-item]';
  const PAN = 60;   // the way of the map for one arrow key

  const keepsPlace = { keeps: true, aims: true };

  // Turn an option of the map on or off, and draw the map again.
  function toggle(options, key, value = true) {
    options[key] = options[key] ? false : value;
    map.render();
  }

  // The work of each `data-act`. The parameter is the data of the element.
  const ACTS = {
    back: () => history.length > 1 ? history.back() : route.toMap(),
    map: route.toMap,
    menu: bars.openMenu,
    switch: bars.openSwitch,
    'open-step': ({ step }) => {
      location.hash = `#${step}/map`;
      graph.dialog.close();
    },
    step: ({ step, substep }) => route.toStep(Number(step), substep),
    close: graph.dialog.close,
    retry: graph.message.retry,

    change: ({ direction }) => route.move(Number(direction)),
    done: route.finish,
    unseen: () => {
      route.setSeen(false);
      bars.render();
    },
    open: ({ place }) => route.toPlace(Number(place)),
    resume: route.resume,
    'step-text': () => {
      state.showStep = !state.showStep;
      bars.render();
      focus.fit();
    },

    use: ({ direction }) => names.choose(state.name.key, state.name.k + Number(direction)),
    unname: () => names.choose(null),
    definition: names.toDefinition,
    users: names.openUsers,
    user: ({ member }) => names.follow(graph.project.members[member], state.name.key),
    type: ({ member }) => {
      if (Number(member) === state.at.member?.id) names.toDefinition();
      else names.follow(graph.project.members[member], `g${member}`);
    },

    full: () => {
      location.hash = state.isFull ? location.hash.replace(/\/full$/, '') : `${location.hash}/full`;
    },
    view: ({ key, view }) => {
      state.views[key] = Number(view);
      focus.redraw();
    },
    notes: () => {
      graph.showNotes(!state.notesOpen);
      focus.redraw({ keeps: true });
    },
    jump: ({ direction }) => scroll.jump(Number(direction)),
    side: ({ direction }) => {
      state.closedSides[direction] = !state.closedSides[direction];
      focus.redraw(keepsPlace);
    },
    wide: ({ side }) => {
      state.wideSides[side] = true;
      focus.redraw(keepsPlace);
    },
    'all-members': ({ owner }) => {
      state.allMembers[owner] = true;
      focus.redraw({ keeps: true });
    },
    move: ({ move }) => graph.moves.open(Number(move)),
    follow: ({ move, member }) => {
      state.flashMove = Number(move);
      route.toMember(graph.project.members[member]);
    },

    unchanged: ({ group, all }) => {
      if (all) state.showUnchanged[group] = false;
      toggle(state.showUnchanged, group, all ? 'all' : 'some');
    },
    'all-links': ({ group }) => map.toggleLinks(group),
    group: ({ group }) => graph.camera.showGroup(byId('map').querySelector(`[data-number="${group}"]`)),
    region: ({ region }) => toggle(state.openRegions, region),
    project: () => toggle(state, 'showProject'),
  };

  function act({ dataset }) {
    const { act: name, go, item } = dataset;
    if (name) ACTS[name](dataset);
    else if (go === undefined) route.toItem(graph.project.items[item]);
    else if (state.at?.member?.id !== Number(go)) route.toMember(graph.project.members[go]);
  }

  // A tap next to the card goes to the map.
  function tapNothing(target) {
    if (state.at && target.closest('#view') && !target.closest('.card,.neighbours')) route.toMap();
  }

  document.addEventListener('click', event => {
    const { target } = event;
    if (target.closest('#view') && graph.gestures.takeDrag()) return;
    if (target.matches('#panel,#menu')) {
      graph.dialog.close();
      return;
    }
    if (target.closest('a[href]')) return;
    const note = target.closest('[data-note]');
    if (note) {
      graph.bubble.toggle(note);
      return;
    }
    if (target.closest('#bubble')) return;
    graph.bubble.hide();
    const name = names.nameAt(event);
    if (name) {
      names.tap(name);
      return;
    }
    if (!target.closest('#results,#search')) graph.search.hide();
    const element = target.closest(TARGETS);
    if (element) act(element);
    else tapNothing(target);
  });

  // ---------- the keyboard ----------
  // Close the part that is on top.
  function escape() {
    if (graph.dialog.close()) return;
    if (byId('bubble').classList.contains('on')) graph.bubble.hide();
    else if (graph.search.isOpen) graph.search.leave();
    else if (state.name) names.choose(null);
    else if (state.isFull) ACTS.full();
    else if (state.at) route.toMap();
  }

  // The keys up and down read the card, or move the map.
  function pan(direction) {
    const body = scroll.bodyOf();
    if (!body) {
      graph.camera.moveBy(0, -direction * PAN);
      return;
    }
    body.scrollTop += direction * PAN;
    scroll.update();
  }

  // Only a button takes these keys by itself.
  function press(target) {
    if (!target.matches('[role=button]')) return false;
    graph.gestures.takeDrag();
    target.click();
    return true;
  }

  const KEYS = {
    Enter: ({ target }) => press(target),
    ' ': ({ target }) => press(target),
    ArrowLeft: () => route.move(-1),
    ArrowRight: () => route.move(1),
    ArrowUp: () => pan(-1),
    ArrowDown: () => pan(1),
  };

  addEventListener('keydown', event => {
    if (event.altKey || event.ctrlKey || event.metaKey || !graph.project) return;
    if (event.key === 'Escape') {
      escape();
      return;
    }
    if (graph.search.onKey(event)) {
      event.preventDefault();
      return;
    }
    const isArrow = event.key.startsWith('Arrow');
    if (event.target.matches('input') || isArrow && event.target.closest('#panel,#menu,#results')) return;
    const work = KEYS[event.key];
    if (work && work(event) !== false) event.preventDefault();
  });

  // The canvas has no scroll bar. The camera brings the element with the focus into view.
  byId('view').addEventListener('focusin', ({ target }) => {
    byId('view').scrollTo(0, 0);
    if (!target.matches('[role=button]:focus-visible,button:focus-visible')) return;
    if (target.closest('.body')) scroll.update();
    graph.camera.showFocus(target);
  });
})(SemillaGraph);
