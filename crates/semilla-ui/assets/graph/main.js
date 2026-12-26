// The start of the page: the state of the review, the steps, and the facts that come later.
'use strict';

(graph => {
  const { byId } = graph.dom;
  const { LoadError, load } = graph.data;
  const WAIT = 3000;   // the time between two questions for the facts, in milliseconds
  const NO_REVIEW = { title: '', key: '', steps: [], facts: 'none', note: null, links: [], data: '' };
  let timer = 0;
  let turn = 0;        // only the last step that you open shows

  // Do some work with requests. A request that fails shows a message with a button to try again.
  async function attempt(text, work) {
    try {
      await work();
    } catch (error) {
      if (!(error instanceof LoadError)) throw error;
      graph.message.show(text, () => attempt(text, work));
    }
  }

  function setReview(review) {
    Object.assign(graph.review, NO_REVIEW, review);
    document.title = `Semilla · ${graph.review.title}`;
  }

  // Use the data of a step. The names come later.
  function setProject(project) {
    graph.project = project;
    graph.marks.open(graph.review.key, project);
    graph.map.open();
    attempt('The names did not load.', async () => {
      await project.loadNames();
      if (graph.project === project && graph.state.name) graph.bars.render();
    });
  }

  async function openStep(step) {
    turn += 1;
    const own = turn;
    await attempt('The data of this step did not load.', async () => {
      const project = await graph.Project.open(step, graph.review.data);
      if (own !== turn) return;
      graph.review.step = step;
      graph.resetState();
      setProject(project);
      graph.focus.close();
      graph.camera.showMap();
      graph.route.read();
    });
  }

  // ---------- the facts that come later ----------
  // Ask again while the server works and while the page is visible.
  function waitForFacts() {
    clearTimeout(timer);
    if (graph.review.facts !== 'working' || document.hidden) return;
    timer = setTimeout(() => attempt('Semilla gave no answer.', askForFacts), WAIT);
  }

  async function askForFacts() {
    try {
      const review = await load('state.json');
      if (review.facts === 'working') return;
      const project = await graph.Project.open(graph.review.step, review.data);
      if (project.step !== graph.review.step) return;
      setReview(review);
      replaceProject(project);
    } finally {
      waitForFacts();
    }
  }

  // The new data has the same numbers. The open card, its text, and the map stay at their places.
  async function replaceProject(project) {
    const { state } = graph;
    const { at } = state;
    Object.assign(state, { showUnchanged: {}, allLinks: {} });
    setProject(project);
    graph.map.render();
    graph.bars.render();
    if (!at) return;
    const place = at.member ? { member: project.members[at.member.id] } : { item: project.items[at.item.id] };
    const before = graph.scroll.cardOf().getBoundingClientRect();
    await graph.focus.show(place, { keep: graph.scroll.bodyOf().scrollTop });
    const after = graph.scroll.cardOf()?.getBoundingClientRect();
    if (after) graph.camera.moveBy(before.left - after.left, before.top - after.top);
  }

  // ---------- the start ----------
  async function start() {
    setReview(await load('state.json'));
    const { steps } = graph.review;
    const asked = Number(location.hash.match(/^#(\d+)\//)?.[1]);
    const { step } = steps.find(other => other.step === asked) || steps[0];
    await openStep(step);
    waitForFacts();
  }

  graph.review = { ...NO_REVIEW, step: null, openStep };
  document.addEventListener('visibilitychange', waitForFacts);
  addEventListener('hashchange', () => {
    if (graph.project) graph.route.read();
  });
  // The keyboard of a phone changes the size of the window.
  addEventListener('resize', () => {
    if (!graph.state.at || document.activeElement === byId('search')) return;
    graph.focus.fit();
    graph.camera.aimAtCard(graph.scroll.cardOf());
  });
  attempt('Semilla gave no answer.', start);
})(SemillaGraph);
