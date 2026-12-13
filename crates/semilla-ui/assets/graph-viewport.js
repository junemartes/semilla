// Panning uses the scroll position so keyboard and pointer navigation agree.
// One finger scrolls natively, including momentum and handoff to the page at an edge.
'use strict';
// A revision can replace the diagram inside the same canvas. Read its current
// handler on the next frame because changing columns can also change the height.
const graphResizes = new WeakMap();
const graphObserver = window.ResizeObserver && new ResizeObserver(entries => {
  requestAnimationFrame(() => {
    for (const { target } of entries) {
      if (target.isConnected && target.clientWidth && target.clientHeight) graphResizes.get(target)();
    }
  });
});

window.graphViewport = function (canvas, root, layout, resize, arrange, minimum = 0) {
  const hint = 'Drag to pan. Pinch or use Ctrl + scroll to zoom. Press + or − to zoom and 0 to fit.';
  canvas.setAttribute('aria-description', hint);
  canvas.title = hint;
  let factor = 1, dragging = false, automatic;
  const pointers = new Map();
  const widthScale = () => Math.min(1, (canvas.clientWidth - 4) / layout.width);
  const fitted = () => Math.min(widthScale(), (canvas.clientHeight - 4) / layout.height);
  function size(scale) {
    automatic = null;
    factor = Math.min(4, Math.max(minimum, fitted() / 2, scale));
    resize(factor);
  }
  function zoom(ratio, at, to) {
    const view = canvas.getBoundingClientRect();
    const center = at || { x: view.left + view.width / 2, y: view.top + view.height / 2 };
    const before = root.getBoundingClientRect();
    const x = (center.x - before.left) / factor, y = (center.y - before.top) / factor;
    size(factor * ratio);
    const rect = root.getBoundingClientRect();
    canvas.scrollBy(rect.left + x * factor - (to || center).x, rect.top + y * factor - (to || center).y);
  }
  function center(point) {
    const rect = point.getBoundingClientRect(), view = canvas.getBoundingClientRect();
    canvas.scrollBy(rect.left - view.left + (rect.width - view.width) / 2, rect.top - view.top + (rect.height - view.height) / 2);
  }
  const pos = (e) => ({ x: e.clientX, y: e.clientY });
  const span = (a, b) => Math.hypot(a.x - b.x, a.y - b.y);
  const mid = (a, b) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
  canvas.onpointerdown = (event) => {
    if (event.button !== 0 || pointers.size >= 2) return;
    if (!pointers.size) dragging = false;
    pointers.set(event.pointerId, pos(event));
  };
  canvas.onpointermove = (event) => {
    const from = pointers.get(event.pointerId);
    if (!from) return;
    const to = pos(event);
    if (!dragging && pointers.size < 2 && span(from, to) < 5) return;
    if (event.pointerType === 'touch' && pointers.size === 1) {
      // A swipe across a fitted diagram scrolls the page. Keep fitting on rotation.
      if (canvas.scrollWidth > canvas.clientWidth || canvas.scrollHeight > canvas.clientHeight) automatic = null;
      return;
    }
    automatic = null;
    dragging = true;
    canvas.classList.add('panning');
    canvas.setPointerCapture(event.pointerId);
    const other = [...pointers.values()].find((p) => p !== from);
    if (other) zoom(span(to, other) / Math.max(1, span(from, other)), mid(from, other), mid(to, other));
    else canvas.scrollBy(from.x - to.x, from.y - to.y);
    pointers.set(event.pointerId, to);
  };
  // Taking capture for a pinch releases the original node. Its event
  // bubbles to the canvas while both fingers are still down.
  canvas.onlostpointercapture = (e) => {
    if (e.target === canvas) canvas.onpointerup(e);
  };
  canvas.onpointerup = canvas.onpointercancel = (e) => {
    pointers.delete(e.pointerId);
    if (!pointers.size) canvas.classList.remove('panning');
  };
  canvas.onpointerleave = (e) => {
    if (!canvas.hasPointerCapture(e.pointerId)) canvas.onpointerup(e);
  };
  canvas.onwheel = (event) => {
    if (!event.ctrlKey && !event.metaKey) return;
    event.preventDefault();
    zoom(Math.exp(-event.deltaY * .006), pos(event));
  };
  // Fit tracks changes to the available space until the reader pans or zooms.
  function follow(position) {
    position();
    automatic = position;
  }
  const fit = () => follow(() => { size(fitted()); canvas.scrollTo(0, 0); });
  graphResizes.set(canvas, () => {
    arrange?.();
    if (automatic) follow(automatic);
    else resize(factor);
  });
  graphObserver?.observe(canvas);
  canvas.onkeydown = (event) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === '+' || event.key === '=') zoom(1.25);
    else if (event.key === '-') zoom(.8);
    else if (event.key === '0') fit();
    else return;
    event.preventDefault();
  };
  return { zoom, fit, fitted, widthScale, center, size, follow, scale: () => factor };
};

// Keep the diagram and its current zoom intact while reading the source.
window.jumpToDiff = function (origin, body, revision, number, h) {
  const target = body.querySelector('[data-statement="' + revision + '/' + number + '"]');
  if (!target) return;
  origin.closest('.gf-full')?.querySelector('.gf-toggle').click();
  body.querySelector('.pf-return')?.remove();
  const back = h('button', { type: 'button', class: 'pf-link pf-return', onclick: () => {
    origin.scrollIntoView({ block: 'center' });
    origin.focus({ preventScroll: true });
    back.remove();
  } }, '↑ Back to graph');
  target.open = true;
  target.querySelector('summary').after(back);
  target.querySelector('.new-file')?.setAttribute('open', '');
  target.scrollIntoView({ block: 'start' });
  back.focus({ preventScroll: true });
};

// A fixed viewport also works in phone browsers without a Fullscreen API.
window.graphScreen = function (panel, h) {
  function toggle() {
    const full = panel.classList.toggle('gf-full');
    label();
    if (!full) panel.scrollIntoView({ block: 'nearest' });
    button.focus({ preventScroll: true });
  }
  function label() {
    const full = !!panel.classList.contains?.('gf-full');
    button.setAttribute('aria-pressed', full);
    button.textContent = full ? 'Restore' : 'Full screen';
  }
  const button = h('button', { type: 'button', class: 'gf-toggle', onclick: toggle });
  label();
  panel.onkeydown = event => {
    if (event.key === 'Escape' && panel.classList.contains('gf-full') && !event.defaultPrevented) toggle();
  };
  return button;
};
