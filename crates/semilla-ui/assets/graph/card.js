// The open card: its title, its buttons, and its content.
//
// The place `at` is { member } or { item }. `at.recursive` is true for a function that calls itself.
'use strict';

(graph => {
  const { breakable } = graph.text;
  const { VIEW, isReadable, headOf, memberBody, itemBody, fileHtml } = graph.body;
  const { visibility } = graph.shape;
  const { full, close } = graph.icons;
  const SELF = '<small class="self" role="img" aria-label="It calls itself">↻</small>';

  const itemOf = at => at.member ? at.member.item : at.item;
  // The member that has the text of the card.
  const textOwner = at => at.member || at.item.definition || null;
  const viewKey = at => textOwner(at)?.id ?? `item-${at.item.id}`;
  const viewAt = at => graph.state.views[viewKey(at)] || VIEW.read;
  const fileOf = at => textOwner(at)?.file || at.item.file;
  // The name of the card for the animation, for the notes of the state, and for the names.
  const keyOf = at => at.member ? `m${at.member.id}` : `n${at.item.id}`;

  function contentOf(at) {
    if (viewAt(at) === VIEW.file) return { html: fileHtml(fileOf(at)), isCode: true, isFile: true };
    return at.member ? memberBody(at.member) : itemBody(at.item);
  }

  // The words of the buttons that change the view, by the number of the view.
  function viewWords(at) {
    const owner = textOwner(at);
    if (!owner) return ['Items', '', 'File'];
    if (at.member?.content.flow) return ['Flow', 'Code', 'File'];
    return owner.content.rows && isReadable(owner) ? ['Text', 'Code', 'File'] : ['Code', '', 'File'];
  }

  function toolsHtml(at, hasNotes) {
    const { state } = graph;
    const view = viewAt(at);
    const views = viewWords(at).map((word, k) => !word ? '' :
      `<a class="${view === k ? 'on' : ''}" aria-pressed="${view === k}" data-act="view" data-view="${k}" ` +
      `data-key="${viewKey(at)}">${word}</a>`);
    const notes = !hasNotes ? '' :
      `<a class="tool notes-tool${state.notesOpen ? ' on' : ''}" data-act="notes" aria-pressed="${state.notesOpen}" ` +
      `aria-label="${state.notesOpen ? 'Hide' : 'Show'} all comments">?</a>`;
    return `<span class="tools">${notes}<span class="views">${views.join('')}</span><a class="tool" data-act="full" ` +
      `aria-label="${state.isFull ? 'Close full screen' : 'Full screen'}">${state.isFull ? close : full}</a></span>`;
  }

  function chipsHtml(at) {
    const item = itemOf(at);
    const [added, removed, movedHere, movedAway] = (at.member || item).diff;
    const { steps } = at.member || item;
    const isSame = !added && !removed && !movedHere && !movedAway;
    const words = [
      added && `+${added}`,
      removed && `−${removed}`,
      movedHere && `${movedHere} moved`,
      isSame && item.isLibrary && 'library',
      steps.length && `step ${steps.join(', ')}`,
    ];
    return words.filter(Boolean).map(word => `<span class="chip">${word}</span>`).join('');
  }

  // The words of a head with the marks of their changes.
  const marked = (words, space) =>
    words.map(([word, tag]) => tag ? `<${tag}>${breakable(word)}</${tag}>` : breakable(word)).join(space);

  // The head of a type: who can use it, its kind, its name, and its type parameters.
  function typeHead(at) {
    const owner = textOwner(at);
    if (owner?.kind !== 'def' || viewAt(at) !== VIEW.read) return null;
    const head = graph.shape.headOf(owner);
    if (!head) return null;
    const { before, after } = head;
    const size = after.findIndex(([, tag]) => tag !== 'del') + 1;
    return `<small>${marked(before, ' ')}</small> <a data-go="${owner.id}" d>${marked(after.slice(0, size), ' ')}</a>` +
      `<small>${marked(after.slice(size), '')}</small>`;
  }

  const FUNCTION_WORD = /^(fn|function\*?|def|func)$/;

  // The name of a function is in the title, so its definition is there too.
  function functionHead({ id, title }, words) {
    const nameAt = words.findIndex(([word]) => word === 'fn') + 1 || words.length - 1;
    const before = words.slice(0, nameAt).filter(([word]) => !FUNCTION_WORD.test(word))
      .map(([word, tag]) => [word.startsWith('pub') ? visibility(word) : word, tag]);
    const names = words.slice(nameAt).filter(([, tag]) => tag);
    const link = name => `<a data-go="${id}" d>${names.length ? marked(names, ' ') : name}</a>`;
    const name = breakable(title).replace(/^(fn (?:.*&gt; <wbr>)?)(.*)$/, (_, start, end) => start + link(end));
    return `${before.length ? `<small>${marked(before, ' ')}</small> ` : ''}${name}`;
  }

  function titleOf(at) {
    const { member } = at;
    const words = member && headOf(member);
    if (words) return functionHead(member, words);
    const { name, word } = itemOf(at);
    return typeHead(at) ||
      (member?.kind === 'def' ? `<small>${word}</small> ${breakable(name)}` : breakable(member?.title ?? name));
  }

  function pathHtml(at) {
    const item = itemOf(at);
    const file = at.member ? at.member.file : item.file;
    const name = breakable(item.name);
    const home = !at.member ? `<b>${item.kind === 'mod' ? 'file · ' : ''}${breakable(item.region)}</b>`
      : `<a data-item="${item.id}">${at.member.kind === 'def' ? 'All of ' : ''}${name}</a>`;
    return `<div class="path">${home}<span>${breakable(file.shortPath)}</span></div>`;
  }

  // With no label, a short title is next to the buttons.
  function headHtml(chips, tools, title) {
    if (chips) return `<div class="title-row">${chips}${tools}</div>${title}`;
    return `<div class="title-row with-title">${title}${tools}</div>`;
  }

  function cardHtml(at) {
    graph.notes.reset();
    // The title reads the head of the item first: the name in the title does not show in the content.
    const title = titleOf(at);
    const { html, isCode, isFile, signature, doc } = contentOf(at);
    const hasNotes = graph.notes.count > 0 || html.includes('class="joined prose');
    const heading = `<h2>${title}${at.recursive ? SELF : ''}${doc || ''}</h2>`;
    return `<article class="card" tabindex="-1" data-place="${keyOf(at)}" ` +
      `style="--c:${itemOf(at).color}"><header>${pathHtml(at)}` +
      `${headHtml(chipsHtml(at), toolsHtml(at, hasNotes), heading)}</header>` +
      `${signature ? `<div class="signature">${signature}</div>` : ''}` +
      '<div class="edge top idle" data-act="jump" data-direction="-1"></div><div class="frame">' +
      `<div class="body${isCode ? ' code' : ''}${isFile ? ' file' : ''}">${html}</div>` +
      '<div class="overview"></div></div>' +
      '<div class="edge bottom idle" data-act="jump" data-direction="1"></div></article>';
  }

  graph.card = { cardHtml, itemOf, textOwner, viewAt, fileOf, keyOf };
})(SemillaGraph);
