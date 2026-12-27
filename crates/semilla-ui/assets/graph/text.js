// The base of the page: the global object, and the functions for texts and elements.
'use strict';
globalThis.SemillaGraph = {};

(graph => {
  const ENTITIES = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' };

  const escapeHtml = text => String(text).replace(/[&<>"]/g, sign => ENTITIES[sign]);

  // A long name can break after `_`, `::`, `/`, and `>`, and before a capital letter.
  const breakable = text => escapeHtml(text)
    .replace(/_|::|\/|&gt; /g, '$&<wbr>')
    .replace(/([a-z])([A-Z])/g, '$1<wbr>$2');

  const plainText = html => String(html)
    .replace(/<[^>]+>/g, '')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, '&');

  const unique = list => [...new Set(list)];

  // The numbers from `start`, `count` of them.
  const span = (start, count) => Array.from({ length: count }, (_, k) => start + k);

  // The characters of a text. Each position and each size in the data counts UTF-16 units, so an
  // emoji is two characters.
  const units = text => text.split('');

  const plural = (count, word) => `${count} ${word}${count === 1 ? '' : 's'}`;

  // The keys can hold a list. A missing key gets an empty list.
  function addTo(lists, key, value) {
    (lists[key] ||= []).push(value);
  }

  graph.text = { escapeHtml, breakable, plainText, unique, span, units, plural, addTo };

  // Each element with one of these attributes does something at a tap. `route.js` has the work.
  const ACTIONS = '[data-act],[data-note],[data-go],[data-item],a[v],a[f]';

  const byId = id => document.getElementById(id);

  // The keyboard and a screen reader reach each action as a button. A link that lost its text to a
  // sign or to the title of the card is not a button.
  function makeButtons(root) {
    root.querySelectorAll(ACTIONS).forEach(element => {
      const hasName = element.textContent.trim() || element.getAttribute('aria-label');
      if (element.matches('button') || !hasName) return;
      element.setAttribute('role', 'button');
      element.setAttribute('tabindex', '0');
    });
  }

  const describe = element => [element.tagName, ...Object.values(element.dataset)].join('\n');

  // Replace the content of an element. The focus stays on the same action.
  function fill(element, html) {
    const active = document.activeElement;
    const focused = element.contains(active) && active !== element ? describe(active) : null;
    element.innerHTML = html;
    makeButtons(element);
    if (focused === null) return;
    const again = [...element.querySelectorAll('[tabindex],button')].find(other => describe(other) === focused);
    again?.focus({ preventScroll: true });
  }

  graph.dom = { byId, fill };
})(SemillaGraph);
