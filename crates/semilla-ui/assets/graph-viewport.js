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
  let factor = 1, dragging = false, automatic, pinch;
  const pointers = new Map();
  const widthScale = () => Math.min(1, (canvas.clientWidth - 4) / layout.width);
  const fitted = () => Math.min(widthScale(), (canvas.clientHeight - 4) / layout.height);
  const limit = scale => Math.min(4, Math.max(minimum, fitted() / 2, scale));
  function size(scale) {
    automatic = null;
    root.style.margin = '';
    factor = limit(scale);
    resize(factor);
  }
  function place(left, top) {
    // Scroll offsets stop at the edges. Supply just the missing space so
    // the point stays under the fingers even when the graph fits.
    const right = canvas.clientWidth - left - layout.width * factor;
    const bottom = canvas.clientHeight - top - layout.height * factor;
    root.style.margin = [top, right, bottom, left].map(n => Math.max(0, n) + 'px').join(' ');
    // Large maps draw only visible rows. Give them the new position before scrolling.
    resize(factor, -top);
    canvas.scrollTo(-left, -top);
  }
  // Keep the original graph point for the whole gesture. Reading it back from
  // rounded scroll positions on each pointer move makes long pinches drift.
  function zoomFrom(at) {
    const start = factor, graph = root.getBoundingClientRect();
    // If the gesture starts in empty space, zoom about the nearest edge.
    const px = Math.min(graph.right, Math.max(graph.left, at.x));
    const py = Math.min(graph.bottom, Math.max(graph.top, at.y));
    const x = (px - graph.left) / start, y = (py - graph.top) / start;
    return (ratio, to) => {
      factor = limit(start * ratio);
      const view = canvas.getBoundingClientRect();
      // Keep the point in the same part of the screen when the phone rotates.
      const u = (px + (to.x - at.x) - view.left - canvas.clientLeft) / canvas.clientWidth;
      const v = (py + (to.y - at.y) - view.top - canvas.clientTop) / canvas.clientHeight;
      follow(() => place(u * canvas.clientWidth - x * factor, v * canvas.clientHeight - y * factor));
    };
  }
  function zoom(ratio, at) {
    const view = canvas.getBoundingClientRect();
    const point = at || { x: view.left + view.width / 2, y: view.top + view.height / 2 };
    zoomFrom(point)(ratio, point);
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
    if (pointers.size === 2) {
      const [a, b] = pointers.values();
      const distance = Math.max(1, span(a, b)), apply = zoomFrom(mid(a, b));
      pinch = (p, q) => apply(span(p, q) / distance, mid(p, q));
    }
  };
  function releaseOnPan() {
    // Scrolling the page across a fitted diagram should preserve the fit.
    if (canvas.scrollWidth > canvas.clientWidth || canvas.scrollHeight > canvas.clientHeight) automatic = null;
  }
  canvas.onpointermove = (event) => {
    const from = pointers.get(event.pointerId);
    if (!from) return;
    const to = pos(event);
    if (event.pointerType === 'touch' && !pinch) {
      pointers.set(event.pointerId, to);
      return releaseOnPan();
    }
    if (!dragging && !pinch && span(from, to) < 5) return;
    automatic = null;
    dragging = true;
    canvas.classList.add('panning');
    canvas.setPointerCapture(event.pointerId);
    pointers.set(event.pointerId, to);
    if (pinch) pinch(...pointers.values());
    else canvas.scrollBy(from.x - to.x, from.y - to.y);
  };
  // Taking capture for a pinch releases the original node. Its event
  // bubbles to the canvas while both fingers are still down.
  canvas.onlostpointercapture = (e) => {
    if (e.target === canvas) canvas.onpointerup(e);
  };
  canvas.onpointerup = canvas.onpointercancel = (e) => {
    if (pointers.delete(e.pointerId)) pinch = null;
    if (!pointers.size) canvas.classList.remove('panning');
  };
  canvas.onpointerleave = (e) => {
    if (!canvas.hasPointerCapture(e.pointerId)) canvas.onpointerup(e);
  };
  canvas.onwheel = (event) => {
    if (!event.ctrlKey && !event.metaKey) return releaseOnPan();
    event.preventDefault();
    zoom(Math.exp(-event.deltaY * .006), pos(event));
  };
  // Track the fit or zoom point until the reader pans.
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
window.jumpToDiff = function (origin, body, revision, number, h, place) {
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
  target.querySelector('.new-file')?.setAttribute('open', '');
  const location = place && target.querySelector('[data-place="' + place + '"]');
  if (location) location.before(back);
  else target.querySelector('summary').after(back);
  (location ? back : target).scrollIntoView({ block: 'start' });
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
