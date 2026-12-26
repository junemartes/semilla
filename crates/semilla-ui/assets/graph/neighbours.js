// The items around the open card: the callers above it, and the called functions below it.
'use strict';

(graph => {
  const { breakable, unique } = graph.text;
  const { sizeHtml } = graph.icons;
  const FEW = 6;
  const MANY = 60;

  // The changed ones first, then the ones that are not tests, then the ones of the same item.
  const rank = (other, member) =>
    (other.changed ? 0 : 4) + (other.isTest ? 2 : 0) + (other.item === member.item ? 0 : 1);

  // The other place of each move: the old place is above, the new place is below.
  function addMoves(member, near) {
    graph.project.moves.forEach(({ from, to }) => {
      if (from.member !== member && to.member !== member) return;
      const [other, list, word] = from.member === member
        ? [to.member, near.down, 'moved to here'] : [from.member, near.up, 'moved from here'];
      const known = [...near.up, ...near.down].find(place => place.member === other);
      if (known) known.moved = word;
      else list.unshift({ member: other, moved: word });
    });
  }

  function aroundMember(member) {
    const { project } = graph;
    const isFunction = member.kind === 'fn';
    const users = (isFunction ? project.callers : project.users)[member.id] || [];
    // The names of a library stay in the code.
    const used = (isFunction ? member.calls : member.uses)
      .filter(id => member.isLibrary || !project.members[id].isLibrary);
    const listOf = (ids, isNew) => unique(ids)
      .filter(id => id !== member.id)
      .map(id => project.members[id])
      .sort((a, b) => rank(a, member) - rank(b, member))
      .map(other => ({ member: other, isNew: isNew(other) }));
    const near = {
      up: listOf(users, other => other.newCalls.includes(member.id)),
      down: listOf(used, other => member.newCalls.includes(other.id)),
      recursive: member.calls.includes(member.id),
    };
    addMoves(member, near);
    return near;
  }

  function aroundItem(item) {
    const { project } = graph;
    const [up, down] = [{}, {}];
    const add = (counts, id) => {
      const other = project.members[id].item;
      if (other === item || other.isLibrary && !item.isLibrary) return;
      counts[other.id] = (counts[other.id] || 0) + 1;
    };
    item.members.forEach(({ id, calls, uses }) => {
      calls.concat(uses).forEach(used => add(down, used));
      (project.callers[id] || []).concat(project.users[id] || []).forEach(user => add(up, user));
    });
    const listOf = counts => Object.keys(counts)
      .map(id => project.items[id])
      .sort((a, b) => Boolean(b.size) - Boolean(a.size) || counts[b.id] - counts[a.id])
      .map(other => ({ item: other }));
    return { up: listOf(up), down: listOf(down) };
  }

  const around = at => at.member ? aroundMember(at.member) : aroundItem(at.item);

  function smallText({ member, item }, home) {
    const owner = member ? member.item : item;
    const word = !member ? owner.word : owner === home ? `same ${owner.word}` : owner.name;
    return breakable(word) + (owner.region === home.region ? '' : ` · ${breakable(owner.region)}`);
  }

  function neighbourHtml(place, k, home) {
    const { member, item, isNew, moved } = place;
    const owner = member ? member.item : item;
    const target = member ? `data-go="${member.id}"` : `data-item="${item.id}"`;
    const name = member && member.kind !== 'def' ? member.name : owner.name;
    return `<a class="neighbour${k % 2 ? ' right' : ''}" data-place="${graph.card.keyOf(place)}" ${target} ` +
      `style="--c:${owner.color}"><small>${smallText(place, home)}</small><b>${breakable(name)}</b>` +
      `${isNew ? '<span class="new-call">new call</span>' : ''}` +
      `${moved ? `<span class="move-badge">${moved}</span>` : ''}${sizeHtml((member || owner).diff, true)}</a>`;
  }

  // One side of the card. The changed neighbours are next to the card, thus the upper side goes
  // from far to near.
  function sideHtml(list, direction, word, at) {
    if (!list.length) return '';
    const { closedSides, wideSides } = graph.state;
    const home = graph.card.itemOf(at);
    const side = graph.card.keyOf(at) + direction;
    const isUp = direction === 'up';
    const isClosed = closedSides[direction];
    const part = list.slice(0, wideSides[side] ? MANY : FEW);
    const caption = `<a class="caption" data-act="side" data-direction="${direction}" aria-expanded="${!isClosed}">` +
      `${word} ${list.length}${isClosed ? ' · show' : ''}</a>`;
    if (isClosed) return `<div class="neighbours ${direction} closed">${caption}</div>`;
    const rest = list.length - part.length;
    const more = rest && !wideSides[side]
      ? `<a class="caption" data-act="wide" data-side="${side}">+ ${rest} more</a>` : '';
    const isOdd = isUp && part.length % 2;
    const places = (isUp ? [...part].reverse() : part).map((place, k) => neighbourHtml(place, k + isOdd, home));
    const content = isUp ? more + (isOdd ? '<span></span>' : '') + places.join('') : places.join('') + more;
    return `<div class="neighbours ${direction}">${caption}${content}</div>`;
  }

  // The HTML above and below the card.
  function sidesHtml(near, at) {
    const words = at.member?.kind === 'fn' ? ['Called by', 'Calls'] : ['Used by', 'Uses'];
    return [sideHtml(near.up, 'up', words[0], at), sideHtml(near.down, 'down', words[1], at)];
  }

  graph.neighbours = { around, sidesHtml };
})(SemillaGraph);
