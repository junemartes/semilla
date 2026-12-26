// The board of a group of the map. It has two columns of items. Each item that uses other items
// has one line in a lane between the columns. An item directly below its user gets a short line
// of its own. A search moves the items and the lanes until the cost is low: first the crossings,
// then the lines that go up, then the length.
'use strict';

(graph => {
  const { addTo } = graph.text;
  const ROUNDS = 5;
  const TRIES = 1500;
  const PORT = 0.1;   // the space between two lines at one item, as a part of a row
  const HOLE = -1;

  const rowOf = slot => slot >> 1;
  const columnOf = slot => slot & 1;

  // One order of the items and of the lines, with its cost.
  class Trial {
    constructor(slots, lineOrder, uses) {
      Object.assign(this, { slots, lineOrder, uses });
      this.lines = [];    // { from, to, lane, low, high, top, end }
      this.direct = [];   // [user, used] of each short line
      this.ports = {};    // the lines of each item, from the top
      lineOrder.forEach(id => this.addLine(id));
      this.setLanes();
      this.setPorts();
      this.lines.forEach(line => this.measure(line));
      this.crossings = this.countCrossings();
      this.cost = this.readCost();
    }

    row(id) {
      return rowOf(this.slots[id]);
    }

    column(id) {
      return columnOf(this.slots[id]);
    }

    isBelow(from, to) {
      return this.column(from) === this.column(to) && Math.abs(this.row(from) - this.row(to)) === 1;
    }

    addLine(from) {
      const to = [];
      for (const id of this.uses[from]) {
        if (this.isBelow(from, id)) this.direct.push([from, id]);
        else to.push(id);
      }
      if (!to.length) return;
      const rows = [from, ...to].map(id => this.row(id));
      this.lines.push({ from, to, ends: [from, ...to], low: Math.min(...rows), high: Math.max(...rows) });
    }

    setLanes() {
      const lanes = [];
      this.lines.forEach(line => {
        const free = lanes.findIndex(lane => lane.every(other => other.high < line.low || other.low > line.high));
        line.lane = free < 0 ? lanes.push([]) - 1 : free;
        lanes[line.lane].push(line);
      });
      this.lanes = lanes.length;
    }

    // Lines to the rows above get the top ports, the nearest lane first. Below it is the reverse.
    setPorts() {
      this.lines.forEach(line => line.ends.forEach(id => addTo(this.ports, id, line)));
      Object.keys(this.ports).forEach(id => {
        const row = this.row(id);
        const distance = line => this.column(id) ? this.lanes - line.lane : line.lane;
        const part = line => line.low < row && line.high === row ? 0 : line.high > row && line.low === row ? 2 : 1;
        this.ports[id].sort((a, b) => part(a) - part(b) ||
          (part(a) === 2 ? distance(b) - distance(a) : distance(a) - distance(b)));
      });
    }

    height(id, line) {
      const ports = this.ports[id];
      return this.row(id) + 0.5 + (ports.indexOf(line) - (ports.length - 1) / 2) * PORT;
    }

    measure(line) {
      line.heights = line.ends.map(id => this.height(id, line));
      line.top = Math.min(...line.heights);
      line.end = Math.max(...line.heights);
    }

    countCrossings() {
      let count = 0;
      for (const line of this.lines) {
        for (let k = 0; k < line.ends.length; k++) {
          const isRight = this.column(line.ends[k]);
          const at = line.heights[k];
          for (const other of this.lines) {
            const isBetween = isRight ? other.lane > line.lane : other.lane < line.lane;
            if (other !== line && isBetween && other.top < at - 0.01 && other.end > at + 0.01) count++;
          }
        }
      }
      return count;
    }

    readCost() {
      const up = this.lineOrder.reduce((count, from) =>
        count + this.uses[from].filter(id => this.row(id) < this.row(from)).length, 0);
      const length = this.lines.reduce((sum, line) => sum + (line.end - line.top) * 0.6, 0);
      return this.crossings * 12 + up * 2.5 + length + this.lanes * 1.6 - this.direct.length * 0.6;
    }
  }

  // The same numbers for each page, so the map is always the same.
  class Chance {
    constructor() {
      this.seed = 7;
    }

    below(limit) {
      this.seed = (this.seed * 48271) % 2147483647;
      return this.seed % limit;
    }
  }

  // The slot of each item from a list of the items by slot.
  function slotsOf(list) {
    const slots = {};
    list.forEach((id, slot) => {
      if (id !== HOLE) slots[id] = slot;
    });
    return slots;
  }

  class Search {
    constructor(list, lineOrder, uses) {
      this.uses = uses;
      this.chance = new Chance();
      this.best = this.make(list, lineOrder);
      this.firstOrder = lineOrder;
    }

    make(list, lineOrder) {
      return { list, lineOrder, trial: new Trial(slotsOf(list), lineOrder, this.uses) };
    }

    run() {
      for (let round = 0; round < ROUNDS; round++) this.round();
      return this.best;
    }

    // The heat goes down, so a worse order is less and less probable.
    round() {
      let now = this.best;
      for (let k = 0; k < TRIES; k++) {
        const next = this.change(now);
        if (!next) continue;
        const heat = 5 * (1 - k / TRIES) + 0.05;
        const gain = now.trial.cost - next.trial.cost;
        if (gain > 0 || this.chance.below(1000) / 1000 < Math.exp(gain / heat)) now = next;
        if (now.trial.cost < this.best.trial.cost - 1e-9) this.best = now;
      }
    }

    // Change the places of two items or of two lines.
    change({ list, lineOrder }) {
      const next = { list: [...list], lineOrder: [...lineOrder] };
      const isItems = this.chance.below(4) !== 0 || lineOrder.length < 2;
      const order = isItems ? next.list : next.lineOrder;
      const a = this.chance.below(order.length);
      const b = this.chance.below(order.length);
      if (a === b) return null;
      [order[a], order[b]] = [order[b], order[a]];
      return this.make(next.list, next.lineOrder);
    }
  }

  // The items that each item uses, in one group. A longer path hides a line, unless `showAll` is true.
  function usesIn(ids, links, showAll) {
    const inGroup = new Set(ids);
    const uses = {};
    ids.forEach(id => { uses[id] = Object.keys(links[id] || {}).map(Number).filter(used => inGroup.has(used)); });
    if (showAll) return { uses, hidden: 0 };
    let hidden = 0;
    ids.flatMap(from => uses[from].map(to => [from, to]))
      .sort((a, b) => links[a[0]][a[1]] - links[b[0]][b[1]])
      .forEach(([from, to]) => {
        uses[from] = uses[from].filter(id => id !== to);
        if (reaches(uses, from, to)) hidden++;
        else uses[from].push(to);
      });
    return { uses, hidden };
  }

  function reaches(uses, from, to) {
    const seen = new Set([from]);
    const open = [from];
    while (open.length) {
      const next = uses[open.pop()];
      if (next.includes(to)) return true;
      next.filter(id => !seen.has(id)).forEach(id => {
        seen.add(id);
        open.push(id);
      });
    }
    return false;
  }

  // The first order: an item goes below the items that use it.
  function orderByUse(ids, uses, users, sizeOf) {
    const left = new Set(ids);
    const order = [];
    const waiting = id => (users[id] || []).filter(user => left.has(user)).length;
    while (left.size) {
      const [next] = [...left].sort((a, b) =>
        waiting(a) - waiting(b) || uses[b].length - uses[a].length || sizeOf(b) - sizeOf(a));
      left.delete(next);
      order.push(next);
    }
    return order;
  }

  // The items with no line go to the free slot, and then below the others.
  function placesOf(list, linked, alone) {
    const slots = slotsOf(list);
    const places = {};
    const put = (id, slot) => { places[id] = { row: rowOf(slot), column: columnOf(slot) }; };
    linked.forEach(id => put(id, slots[id]));
    const hole = list.indexOf(HOLE);
    const free = hole < 0 ? alone : alone.slice(1);
    if (hole >= 0 && alone.length) put(alone[0], hole);
    free.forEach((id, k) => put(id, list.length + k));
    return places;
  }

  // The plan of one group: the places of its items, and its lines.
  function plan(ids, project, showAll) {
    const { uses, hidden } = usesIn(ids, project.links, showAll);
    const users = {};
    const sizeOf = id => project.items[id].size;
    ids.forEach(from => uses[from].forEach(to => addTo(users, to, from)));
    const isLinked = id => uses[id].length > 0 || Boolean(users[id]);
    const linked = ids.filter(isLinked);
    const alone = ids.filter(id => !isLinked(id)).sort((a, b) => sizeOf(b) - sizeOf(a));
    const order = orderByUse(linked, uses, users, sizeOf);
    const list = order.length % 2 ? [...order, HOLE] : order;
    const search = new Search(list, order.filter(id => uses[id].length), uses);
    const best = linked.length > 2 ? search.run() : search.best;
    const places = placesOf(best.list, linked, alone);
    const { lines, direct, ports, lanes, crossings } = best.trial;
    const byPlace = (a, b) => places[a].row - places[b].row || places[a].column - places[b].column;
    return { ids, places, lines, direct, ports, lanes, crossings, hidden, order: [...ids].sort(byPlace) };
  }

  graph.plan = plan;
})(SemillaGraph);
