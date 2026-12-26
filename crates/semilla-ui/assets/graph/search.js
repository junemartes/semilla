// The search for a type, a file, or a function by its name.
'use strict';

(graph => {
  const { breakable } = graph.text;
  const { byId, fill } = graph.dom;
  const { sizeHtml } = graph.icons;
  const MOST = 40;
  const LEAST_LETTERS = 2;
  const results = byId('results');
  const input = byId('search');

  // A small rank is a good result: the same name, then the same start, then a change.
  function rankOf(name, words, { isChanged, isLibrary }) {
    const match = name === words ? 0 : name.startsWith(words) ? 2 : 4;
    return match + (isChanged ? 0 : 1) + (isLibrary ? 6 : 0);
  }

  function itemHits(words) {
    return graph.project.items.filter(({ name }) => name.toLowerCase().includes(words)).map(item => ({
      item,
      rank: rankOf(item.name.toLowerCase(), words, { isChanged: item.size, isLibrary: item.isLibrary }),
    }));
  }

  // An item comes before a member with the same rank.
  function memberHits(words) {
    const hasName = ({ kind, name }) => kind !== 'def' && kind !== 'other' && name.toLowerCase().includes(words);
    return graph.project.members.filter(hasName).map(member => ({
      member,
      rank: rankOf(member.name.toLowerCase(), words, { isChanged: member.changed, isLibrary: member.isLibrary }) + 0.5,
    }));
  }

  function hitHtml({ item, member }) {
    const { color, name } = item || member.item;
    const isChanged = item ? item.size : member.changed;
    const target = item ? `data-item="${item.id}"` : `data-go="${member.id}"`;
    const { path } = (item || member).file;
    return `<a ${target} style="--c:${color}"><i></i><b>${breakable(item ? name : member.title)}</b>` +
      `${isChanged ? sizeHtml((item || member).diff) : '<span></span>'}` +
      `<small>${item ? item.word : breakable(name)} · ${breakable(path)}</small></a>`;
  }

  const messageHtml = text => `<div><i></i><small>${text}</small></div>`;

  function show() {
    const words = input.value.trim().toLowerCase().replace(/^fn /, '');
    if (words.length < LEAST_LETTERS) {
      hide();
      return;
    }
    const hits = [...itemHits(words), ...memberHits(words)].sort((a, b) => a.rank - b.rank);
    const more = hits.length - MOST;
    const end = more > 0 ? messageHtml(`${more} more results. Type more letters.`)
      : hits.length ? '' : messageHtml('No type or method has this name.');
    fill(results, hits.slice(0, MOST).map(hitHtml).join('') + end);
    results.classList.add('on');
    results.scrollTop = 0;
  }

  function hide() {
    results.classList.remove('on');
  }

  // A card is open: the search starts again.
  function leave() {
    hide();
    input.value = '';
    input.blur();
  }

  input.addEventListener('input', show);
  input.addEventListener('focus', show);

  // The keys of the search: Enter opens the first result, and the arrows go through the list.
  function onKey(event) {
    const links = [...results.querySelectorAll('[tabindex]')];
    if (!links.length || !graph.search.isOpen) return false;
    const at = links.indexOf(document.activeElement);
    if (event.key === 'Enter' && event.target === input) links[0].click();
    else if (event.key === 'ArrowDown') (links[at + 1] || links[at]).focus();
    else if (event.key === 'ArrowUp' && at >= 0) (links[at - 1] || input).focus();
    else return false;
    return true;
  }

  graph.search = {
    hide, leave, onKey,
    get isOpen() { return results.classList.contains('on'); },
  };
})(SemillaGraph);
