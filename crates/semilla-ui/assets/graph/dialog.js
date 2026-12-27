// The parts over the page: a panel or a list over the full page, a comment in a bubble, and a message.
'use strict';

(graph => {
  const { byId, fill } = graph.dom;
  const { close: closeIcon } = graph.icons;
  const PAGE = ['view', 'top', 'results', 'dock'];
  const DIALOGS = ['panel', 'menu'];
  let opener = null;   // the element that gets the focus again

  const isOpen = id => byId(id).classList.contains('on');

  // The page below a dialog takes no focus and no tap.
  function setPage(isInert) {
    PAGE.forEach(id => { byId(id).inert = isInert; });
  }

  function open(id, html, label) {
    if (!isOpen(id)) opener = document.activeElement;
    fill(byId(id), `<div role="dialog" aria-modal="true" aria-label="${label}" tabindex="-1">${html}</div>`);
    byId(id).classList.add('on');
    setPage(true);
    byId(id).firstElementChild.focus({ preventScroll: true });
  }

  // Close all dialogs. The result is false when none is open.
  function close() {
    if (!DIALOGS.some(isOpen)) return false;
    DIALOGS.forEach(id => byId(id).classList.remove('on'));
    setPage(false);
    if (opener?.isConnected) opener.focus({ preventScroll: true });
    return true;
  }

  // A panel with a colored head. The texts of the head are HTML.
  function openPanel({ color, above, title, below = '', body, end = '' }) {
    open('panel', `<header><div><small>${above}</small><b>${title}</b>${below && `<small>${below}</small>`}</div>` +
      `<a class="tool" data-act="close" aria-label="Close">${closeIcon}</a></header>` +
      `<div class="panel-body">${body}</div>${end}`, 'Details');
    byId('panel').firstElementChild.style.setProperty('--c', color);
  }

  graph.dialog = { open, openPanel, close };

  // ---------- a comment in a bubble at its question mark ----------
  const bubble = byId('bubble');
  let button = null;   // the question mark of the open bubble

  function hide() {
    bubble.classList.remove('on');
    button?.classList.remove('on');
    button?.setAttribute('aria-expanded', 'false');
    button = null;
  }

  // The bubble is below its question mark, or above it when there is no space.
  function place(at) {
    const width = Math.min(350, innerWidth - 20);
    const middle = at.left + at.width / 2;
    const left = Math.max(10, Math.min(middle - width / 2, innerWidth - width - 10));
    bubble.style.width = `${width}px`;
    bubble.style.left = `${left}px`;
    const height = bubble.offsetHeight;
    const low = innerHeight - byId('dock').offsetHeight - 8;
    const isAbove = at.bottom + height + 9 > low && at.top - height - 9 > 6;
    const top = isAbove ? at.top - height - 9 : Math.min(at.bottom + 9, low - height);
    bubble.style.top = `${Math.max(6, top)}px`;
    bubble.classList.toggle('above', isAbove);
    bubble.lastElementChild.style.left = `${middle - left}px`;
  }

  // A second tap closes the bubble.
  function toggle(target) {
    const isAgain = button === target;
    hide();
    if (isAgain) return;
    bubble.innerHTML = `<div>${graph.notes.textOf(target.dataset.note)}</div><i></i>`;
    button = target;
    button.classList.add('on');
    button.setAttribute('aria-expanded', 'true');
    bubble.classList.add('on');
    place(button.getBoundingClientRect());
  }

  document.addEventListener('scroll', event => {
    if (!bubble.contains(event.target)) hide();
  }, true);

  graph.bubble = { hide, toggle };

  // ---------- a message about a request that has no answer ----------
  let again = null;

  // Show a short text with a button that does the work again.
  function show(text, retry) {
    again = retry;
    fill(byId('message'), `<p role="alert">${text}</p>` +
      '<button type="button" class="button primary" data-act="retry">Try again</button>');
    byId('message').classList.add('on');
  }

  function hideMessage() {
    byId('message').classList.remove('on');
  }

  graph.message = {
    show,
    hide: hideMessage,
    retry() {
      hideMessage();
      again?.();
    },
  };
})(SemillaGraph);
