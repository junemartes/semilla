// The upper bar with the search and the progress, the lower bar with the way through the change,
// and the menu with the steps.
'use strict';

(graph => {
  const { breakable, escapeHtml, plural, unique } = graph.text;
  const { byId, fill } = graph.dom;
  const { back, next, check, ring } = graph.icons;
  const WAITING = '<p class="loading" role="status">Names and types are loading.</p>';

  // ---------- the upper bar ----------
  function progressHtml() {
    const part = graph.marks.lines / (graph.project.total || 1);
    const percent = part && part < 0.01 ? '&lt;1' : Math.floor(part * 100);
    return '<a class="bar-button progress" data-act="menu" aria-haspopup="dialog" ' +
      `aria-label="Progress and steps, ${percent}%">${ring(part)}${percent}%</a>`;
  }

  // The switch between the steps of the change set. One step has no switch.
  function switchHtml() {
    const { steps, step } = graph.review;
    if (steps.length < 2) return '';
    const place = steps.findIndex(other => other.step === step) + 1;
    return `<a class="bar-button" data-act="switch" aria-haspopup="dialog" ` +
      `aria-label="Step ${place} of ${steps.length} of the change set">${place}/${steps.length}</a>`;
  }

  function renderTop() {
    const { at } = graph.state;
    const buttons = `<a class="bar-button" data-act="back" aria-label="Back">${back}</a>` +
      '<a class="bar-button" data-act="map">Map</a>';
    fill(byId('top-start'), at ? buttons : '');
    fill(byId('top-end'), switchHtml() + progressHtml());
    const words = at ? 'Search' : `Search in ${graph.review.title}`;
    byId('search').placeholder = words;
    byId('search').setAttribute('aria-label', words);
  }

  // ---------- the lower bar ----------
  // The places of the route that are in the open item.
  const placesInItem = ({ item }) => graph.project.route
    .map((place, k) => ({ ...place, k }))
    .filter(({ member }) => graph.project.members[member].item === item);

  function changeButton(direction, isOn) {
    return `<button type="button" class="button" data-act="change" data-direction="${direction}" ` +
      `${isOn ? '' : 'disabled'} aria-label="${direction < 0 ? 'Previous' : 'Next'} change">` +
      `${direction < 0 ? back : next}</button>`;
  }

  const middleHtml = (act, words, below) =>
    `<a class="middle" data-act="${act}">${words}<small>${below}</small></a>`;

  const primary = (attributes, word) =>
    `<button type="button" class="button primary" ${attributes}>${word}</button>`;

  // The number of the step, or of the innermost substep when the change is in only one.
  function labelOf({ step, substeps }) {
    const last = substeps[substeps.length - 1];
    return last && substeps.every(({ label }) => `${last.label}.`.startsWith(`${label}.`)) ? last.label : step;
  }

  // The words in the middle, and the main button, for a card on the route.
  function onRoute() {
    const { place, showStep, at } = graph.state;
    const { route } = graph.project;
    const text = `step ${labelOf(route[place])} · ${showStep ? 'hide text' : 'text'}`;
    const isSeen = graph.marks.has(at.member);
    return {
      middle: middleHtml('step-text', `${place + 1} of ${route.length}`, text),
      main: isSeen ? `<button type="button" class="button" data-act="unseen">${check} Seen</button>`
        : primary('data-act="done"', 'Seen, next'),
    };
  }

  function resumeButton() {
    const { state, marks } = graph;
    if (graph.route.nextNew() < 0) return primary('data-act="resume" disabled', 'All seen');
    const isStart = state.place < 0 && !marks.lines;
    return primary('data-act="resume"', isStart ? 'Start' : state.at && state.place >= 0 ? 'Last change' : 'Continue');
  }

  // The same for the map, and for a card that is not on the route.
  function offRoute() {
    const { at } = graph.state;
    const { project, marks } = graph;
    if (!at) {
      const words = plural(project.steps.length, 'step');
      return { middle: middleHtml('menu', words, plural(project.route.length, 'place')), main: resumeButton() };
    }
    const inside = at.item ? placesInItem(at) : [];
    if (!inside.length) return { middle: middleHtml('menu', 'No change here', 'all steps'), main: resumeButton() };
    const count = unique(inside.map(({ member }) => member)).length;
    const steps = unique(inside.map(({ step }) => step)).join(', ');
    const first = inside.find(({ member }) => !marks.has(project.members[member])) || inside[0];
    return {
      middle: middleHtml('menu', `${plural(count, 'change')} in this ${at.item.word}`, `step ${steps}`),
      main: primary(`data-act="open" data-place="${first.k}"`, `Open ${count > 1 ? 'the first' : 'it'}`),
    };
  }

  function stepText() {
    const { state, project } = graph;
    const { step, substeps } = project.route[state.place];
    const { text } = project.steps.find(({ number }) => number === step);
    // The text of a substep says what this change does, so it comes first.
    const parts = substeps.map(({ label, text }) => `<p><b>${label}</b> ${escapeHtml(text)}</p>`).join('');
    const whole = parts ? `<p class="whole"><b>${step}</b> ${escapeHtml(text)}</p>` : escapeHtml(text);
    return `<div class="step-text">${parts}${whole} <a data-act="menu">All steps</a></div>`;
  }

  function dockHtml() {
    const { state, project, route } = graph;
    if (state.name && state.at) return graph.names.barHtml();
    const isHere = route.isHere();
    const last = project.route.length - 1;
    const { middle, main } = isHere ? onRoute() : offRoute();
    const hasBefore = isHere ? state.place > 0 || graph.scroll.changeOutside(-1) : state.place >= 0;
    const hasNext = isHere ? state.place < last || graph.scroll.changeOutside(1) : last >= 0;
    return `${isHere && state.showStep ? stepText() : ''}<div class="bar">${changeButton(-1, hasBefore)}${middle}` +
      `${main}${changeButton(1, hasNext)}</div>`;
  }

  function render() {
    renderTop();
    fill(byId('dock'), (graph.review.facts === 'working' ? WAITING : '') + dockHtml());
  }

  // ---------- the menu ----------
  // A link in the menu goes to a page of the same server. It is relative, or it starts with `/`.
  function isLocal(href) {
    if (typeof href !== 'string' || /^[a-z][a-z\d+.-]*:/i.test(href)) return false;
    const { protocol, host } = new URL(href, document.baseURI);
    return protocol === location.protocol && host === location.host;
  }

  function linksHtml() {
    const links = (graph.review.links || []).filter(({ href }) => isLocal(href)).map(({ label, href }) =>
      `<a class="bar-button" href="${escapeHtml(href)}">${escapeHtml(label)}</a>`);
    return links.length ? `<nav class="menu-links" aria-label="Other views">${links.join('')}</nav>` : '';
  }

  const stepHtml = ({ act, number, sign, text, small, isDone, substep }) =>
    `<a class="step${isDone ? ' done' : ''}${substep ? ' substep' : ''}" data-act="${act}" data-step="${number}"` +
    `${substep ? ` data-substep="${substep}"` : ''}><i>${sign}</i>` +
    `<p>${escapeHtml(text)}</p><small>${small}</small></a>`;

  // The entry of a step or of a substep in the menu.
  function partHtml(number, { label, text, members }) {
    const { project, marks } = graph;
    const done = members.filter(id => marks.has(project.members[id])).length;
    return stepHtml({
      act: 'step', number, sign: label || number, substep: label, text, isDone: done === members.length,
      small: `${done} of ${members.length} places seen`,
    });
  }

  function openMenu() {
    const { project, review } = graph;
    const steps = project.steps.flatMap(step => [step, ...step.substeps].map(part => partHtml(step.number, part)));
    const note = review.note ? `<p class="menu-note">${breakable(review.note)}</p>` : '';
    const title = `${plural(project.steps.length, 'step')}, ${plural(project.total, 'changed line')}`;
    graph.dialog.open('menu', `<h3>${title}</h3>${note}${linksHtml()}${steps.join('')}`, 'Steps');
  }

  function openSwitch() {
    const steps = graph.review.steps.map(({ step, title }, k) => stepHtml({
      act: 'open-step', number: step, sign: k + 1, text: title, isDone: step === graph.review.step,
      small: step === graph.review.step ? 'open now' : '',
    }));
    graph.dialog.open('menu', `<h3>${plural(steps.length, 'step')} of the change set</h3>${steps.join('')}`,
      'Steps of the change set');
  }

  graph.bars = { render, openMenu, openSwitch };
})(SemillaGraph);
