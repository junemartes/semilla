// The names in the code. The first tap on a name shows its type and marks each use. A second tap
// goes to its definition.
//
// The key of a name is `v` and the number of a variable, `f` and the number of a part (a field, a
// variant, or an item with no text), or `g` and the number of a member.
'use strict';

(graph => {
  const { breakable, escapeHtml } = graph.text;
  const { KIND } = graph.rows;
  const { byId } = graph.dom;
  const { back, next, close, sizeHtml } = graph.icons;
  const { inFlow } = graph.show;
  const { isNote } = graph.notes;
  const NEAR = 10;    // a finger is larger than a word: a name in this distance gets the tap
  const MOST = 150;   // the most places in the list of the uses
  const NAMES = '.line a[v],.line a[f],.line a[data-go],h2 a[data-go]';
  // A name of a type in a text, and the number of its member.
  const LINK = /(\w+)\x01(\d+)\x02/g;

  function keyOf(name) {
    if (name.hasAttribute('v')) return `v${name.getAttribute('v')}`;
    return name.hasAttribute('f') ? `f${name.getAttribute('f')}` : `g${name.dataset.go}`;
  }

  const isDefinition = name => name.hasAttribute('d');

  // Each use of a name in the open card.
  function usesOf(key) {
    return [...byId('focus').querySelectorAll('.card .line a,.card h2 a')].filter(name => {
      const isName = name.hasAttribute('v') || name.hasAttribute('f') || name.dataset.go !== undefined;
      return isName && name.textContent && keyOf(name) === key;
    });
  }

  const partOf = key => key[0] === 'f' ? graph.project.names.parts[key.slice(1)] : undefined;

  // The member with the definition of a name, or null.
  function homeOf(key) {
    const id = key[0] === 'g' ? key.slice(1) : partOf(key)?.[2];
    return graph.project.members[id ?? -1] || null;
  }

  // The members that use a name, without the open one.
  function usersOf(key) {
    const { project, state } = graph;
    const ids = key[0] === 'g' ? project.usersOf(key.slice(1)) : partOf(key)?.[3] || [];
    return ids.map(id => project.members[id]).filter(member => member !== state.at.member);
  }

  // The distance of a point from a box.
  const distance = (box, x, y) =>
    Math.hypot(Math.max(box.left - x, 0, x - box.right), Math.max(box.top - y, 0, y - box.bottom));

  // The name at a tap, or the nearest name.
  function nameAt({ target, clientX, clientY }) {
    const line = target.closest('.card .line,.card h2');
    if (!line || target.closest('[data-move],.preview')) return null;
    const own = target.closest(NAMES);
    if (own) return own;
    // A file has thousands of names.
    const zones = line.closest('.file') ? [line.previousElementSibling, line, line.nextElementSibling].filter(Boolean)
      : [line.closest('.card')];
    const near = zones
      .flatMap(zone => [...zone.querySelectorAll(`${NAMES},a[v],a[f]`)])
      .flatMap(name => [...name.getClientRects()].filter(box => box.width)
        .map(box => ({ name, space: distance(box, clientX, clientY) })))
      .filter(({ space }) => space < NEAR);
    return near.length ? near.reduce((best, other) => other.space < best.space ? other : best).name : null;
  }

  function mark(uses, k) {
    const marked = byId('focus').querySelectorAll('a.same-name');
    marked.forEach(name => name.classList.remove('same-name', 'current-name'));
    uses.forEach((name, i) => {
      name.classList.add('same-name');
      name.classList.toggle('current-name', i === k);
    });
  }

  // Select the use `k` of a name. A null key selects no name.
  //   fits      the height of the card changes with the lower bar
  //   scrolls   the card shows the use
  function choose(key, k = 0, { fits = false, scrolls = true } = {}) {
    const { state } = graph;
    const uses = key ? usesOf(key) : [];
    const hadName = Boolean(state.name);
    const at = Math.max(0, Math.min(k, uses.length - 1));
    state.name = !uses.length ? null : {
      key,
      k: at,
      count: uses.length,
      card: graph.focus.shown,
      text: uses[0].textContent,
      definition: uses.findIndex(isDefinition),
      path: uses[at].querySelector('.full-path')?.dataset.path,
    };
    mark(uses, at);
    graph.bars.render();
    if (hadName !== Boolean(state.name) || fits) fitCard();
    if (state.name && scrolls && !uses[at].closest('.signature,h2') && scrollTo(uses[at])) return;
    graph.scroll.update();
  }

  // The height of the bar changes the height of the text. The text stays at its place.
  function fitCard() {
    const body = graph.scroll.bodyOf();
    const top = body.scrollTop;
    graph.scroll.fit();
    body.scrollTop = top;
  }

  // Scroll to a use that is near an edge or out of the view.
  function scrollTo(name) {
    const { bodyOf, placeIn, glideTo } = graph.scroll;
    const body = bodyOf();
    const y = placeIn(body, name).top - body.scrollTop;
    if (y >= 40 && y <= body.clientHeight - 60) return false;
    glideTo(body.scrollTop + y - body.clientHeight * 0.38);
    return true;
  }

  function tap(name) {
    const key = keyOf(name);
    const k = usesOf(key).indexOf(name);
    const selected = graph.state.name;
    if (selected?.key === key && selected.k === k) toDefinition();
    else choose(key, k, { scrolls: false });
  }

  function toDefinition() {
    const { name, at } = graph.state;
    const home = homeOf(name.key);
    if (name.definition >= 0) {
      if (name.k === name.definition) choose(null);
      else choose(name.key, name.definition);
    } else if (home && home !== at.member) follow(home, name.key);
  }

  // Open another member with the name selected there. Back comes to this place again.
  function follow(member, key) {
    const { state } = graph;
    state.trail.push({
      card: graph.focus.shown, key: state.name?.key, k: state.name?.k, top: graph.scroll.bodyOf().scrollTop,
    });
    state.wantedName = key;
    graph.dialog.close();
    graph.route.toMember(member);
  }

  // Only a hidden type has this name: select the first variable of that type.
  function chooseVariableOf(id) {
    const { member } = graph.state.at;
    const names = [...graph.scroll.cardOf().querySelectorAll('.line a[v]')];
    const own = names.find(name => name.textContent &&
      (member.content.types[name.getAttribute('v')] || '').includes(`\x01${id}\x02`));
    graph.state.name = null;
    if (own) choose(keyOf(own), usesOf(keyOf(own)).indexOf(own), { fits: true });
  }

  // Select a name in a new card: the name that a link brings, or the name from before.
  function land(isNew) {
    const { state } = graph;
    const wanted = state.wantedName;
    const before = state.trail[state.trail.length - 1];
    const isSame = state.name?.card === graph.focus.shown;
    state.wantedName = null;
    if (wanted) {
      const uses = usesOf(wanted);
      if (!uses.length && wanted[0] === 'g' && state.at.member) return chooseVariableOf(wanted.slice(1));
      state.name = null;
      return choose(wanted, uses.findIndex(isDefinition), { fits: true });
    }
    if (isNew && before?.card === graph.focus.shown) return returnTo(state.trail.pop());
    if (isSame) return choose(state.name.key, state.name.k, { fits: true });
    state.name = null;
    return undefined;
  }

  function returnTo({ key, k, top }) {
    const body = graph.scroll.bodyOf();
    graph.state.name = null;
    body.scrollTop = top;
    if (key) choose(key, k, { scrolls: false, fits: true });
    body.scrollTop = top;
  }

  // The rows of the comment above the definition of a name.
  function commentRows(key, member) {
    const { rows } = member.content;
    const definition = new RegExp(`${key[0] === 'f' ? ' f=' : 'data-go='}${key.slice(1)}( e)? d>`);
    const at = rows.findIndex(row => row.kind !== KIND.removed && definition.test(row.html));
    let comment = [];
    let depth = 0;
    rows.slice(0, Math.max(0, at)).forEach(row => {
      if (isNote(row)) {
        if (!depth && row.kind !== KIND.removed) comment.push(row);
      } else if (depth || graph.lines.isAttribute(row)) depth = graph.lines.bracketsAfter(depth, row);
      else comment = [];
    });
    return comment;
  }

  const rowsOfText = text => graph.rows.read(
    text.split('\n').map(line => [KIND.same, 0, escapeHtml(`/// ${line}`)]), 'note.rs');

  // The question mark with the comment of a name. A method of an `impl` has the comment of its trait.
  function commentHtml(key) {
    const { project, state } = graph;
    const home = homeOf(key);
    const text = project.names.notes[key];
    if (!home && !text || key[0] === 'g' && home === state.at.member) return '';
    if (home && !home.content.rows) {
      if (!project.texts.has(home.file.id)) loadComment(home.file, key);
      return '';
    }
    return inFlow(false, () => {
      const own = home ? commentRows(key, home) : [];
      const rows = own.length || !text ? own : rowsOfText(text);
      return rows.length ? graph.notes.buttonFor(rows) : '';
    });
  }

  function loadComment(file, key) {
    graph.project.loadText(file)
      .then(() => graph.state.name?.key === key && graph.bars.render())
      .catch(() => {});   // the bar shows the name with no comment
  }

  // The text with the type of a name. An item shows only its head.
  function typeText({ key, text }) {
    const { project, state } = graph;
    const { member } = state.at;
    const home = homeOf(key);
    const known = key[0] === 'v' ? member?.content.types[key.slice(1)]
      : key[0] === 'f' ? partOf(key)?.[1] : home && project.names.heads[home.id];
    const line = (known || text)
      .replace(/\s+/g, ' ')
      .replace(/^((?:pub(?:\([^)]*\))? )?(?:struct|enum|union|trait) \w+[^{(]*)[{(].*\/\* … \*\/.*$/, '$1')
      .trim()
      .replace(/([([]) /g, '$1')
      .replace(/,? ([)\]])/g, '$1');
    return escapeHtml(line).replace(LINK, '<a data-act="type" data-member="$2">$1</a>');
  }

  // The place of the definition, when it is not in the open card.
  function homeHtml(key, home) {
    if (key[0] === 'v' || !home || home === graph.state.at.member) return '';
    const region = home.isLibrary ? `${home.file.region} › ` : '';
    const place = key[0] === 'f' ? `in ${breakable(region + home.item.name)}` : breakable(region + home.place);
    return `<small>${place}</small>`;
  }

  function useButton(direction, isOn) {
    return `<button type="button" class="button" data-act="use" data-direction="${direction}" ` +
      `${isOn ? '' : 'disabled'} aria-label="${direction < 0 ? 'Previous' : 'Next'} use">` +
      `${direction < 0 ? back : next}</button>`;
  }

  function definitionButton({ key, k, definition }, home) {
    const isHere = definition >= 0 ? k === definition
      : key[0] === 'v' || !home || home === graph.state.at.member;
    return isHere ? '' : '<button type="button" class="button text" data-act="definition">Definition</button>';
  }

  // The lower bar with the selected name.
  function barHtml() {
    const { name } = graph.state;
    const { key, k, count, path, definition } = name;
    const home = homeOf(key);
    const users = key[0] === 'v' ? null : usersOf(key).length;
    const full = path ? `<small class="written-path">${breakable(path)}</small>` : '';
    const usersButton = users === null ? '' : '<button type="button" class="button text" data-act="users" ' +
      `${users ? '' : 'disabled'}>Uses ${users}</button>`;
    const word = k === definition ? 'definition' : 'use';
    const middle = `<span class="middle">${k + 1} of ${count}<small>${word}</small></span>`;
    return `<div class="name"><code>${typeText(name)}${commentHtml(key)}${full}${homeHtml(key, home)}</code>` +
      `<button type="button" class="button" data-act="unname" aria-label="Close">${close}</button></div>` +
      `<div class="bar">${count > 1 ? useButton(-1, k > 0) : ''}${middle}` +
      `${count > 1 ? useButton(1, k < count - 1) : ''}${definitionButton(name, home)}${usersButton}</div>`;
  }

  // The panel with the other members that use the name, the changed ones first.
  function openUsers() {
    const { name, at } = graph.state;
    const isTest = member => /^tests >|tests\b/.test(`${member.name} ${member.file.path}`);
    const users = usersOf(name.key).sort((a, b) => b.changed - a.changed || isTest(a) - isTest(b));
    const rows = users.slice(0, MOST).map(member =>
      `<a class="member" data-act="user" data-member="${member.id}"><b>${breakable(member.place)}</b>` +
      `${member.changed ? sizeHtml(member.diff, true) : ''}</a>`);
    const rest = users.length > MOST ? `<div class="section-title">+ ${users.length - MOST} more</div>` : '';
    graph.dialog.openPanel({
      color: (homeOf(name.key)?.item || graph.card.itemOf(at)).color,
      above: `Used in ${users.length} other ${users.length === 1 ? 'place' : 'places'}`,
      title: escapeHtml(name.text),
      body: rows.join('') + rest,
    });
  }

  graph.names = {
    nameAt, choose, tap, toDefinition, follow, land, barHtml, openUsers,
  };
})(SemillaGraph);
