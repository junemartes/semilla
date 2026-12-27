// The groups of the map: the changed items that work together, in the order of the steps.
'use strict';

(graph => {
  const sumOf = (list, valueOf) => list.reduce((sum, value) => sum + valueOf(value), 0);

  class Group {
    constructor(project, ids) {
      this.project = project;
      this.ids = ids;
      this.items = ids.map(id => project.items[id]);
      this.setPlan(false);
      this.paint();
      this.hub = this.byCount(item => this.usedBy(item) + this.usersOf(item))[0];
      const size = sumOf(this.items, item => item.size);
      this.when = sumOf(this.items, ({ size: own, steps }) => own * sumOf(steps, step => step) / steps.length) / size;
      this.unchanged = this.readUnchanged();
      this.counts = new Map();   // the count of the links to each other group
      this.ties = [];            // the other groups with links to this one, the strongest first
    }

    // `showAll`: no line is hidden behind a longer path.
    setPlan(showAll) {
      this.plan = graph.plan(this.ids, this.project, showAll);
    }

    usedBy(item) {
      return this.ids.filter(id => this.project.links[item.id]?.[id]).length;
    }

    usersOf(item) {
      return this.ids.filter(id => this.project.links[id]?.[item.id]).length;
    }

    byCount(countOf) {
      return [...this.items].sort((a, b) => countOf(b) - countOf(a) || b.size - a.size);
    }

    // Each item with a line has a hue, and its line has the same one.
    paint() {
      this.project.paint(this.byCount(item => this.usedBy(item)).filter(item => this.usedBy(item)));
    }

    // The items with no change that work with this group, the ones with the most uses first.
    readUnchanged() {
      const { project } = this;
      const counts = {};
      this.items.flatMap(item => item.members).forEach(({ id, calls, uses }) => {
        const others = [calls, uses, project.callers[id] || [], project.users[id] || []].flat();
        others.map(other => project.members[other].item).filter(item => !item.size).forEach(item => {
          counts[item.id] = (counts[item.id] || 0) + 1;
        });
      });
      return Object.keys(counts).map(id => project.items[id]).sort((a, b) => counts[b.id] - counts[a.id]);
    }

    tieTo(other) {
      if (!this.counts.has(other)) this.counts.set(other, this.countLinks(other));
      return this.counts.get(other);
    }

    countLinks({ ids }) {
      const { links } = this.project;
      return sumOf(this.ids, a => sumOf(ids, b => (links[a]?.[b] ? 1 : 0) + (links[b]?.[a] ? 1 : 0)));
    }
  }

  // Groups that work together are near each other, and the first steps are at the top.
  function costOf(groups) {
    return sumOf(groups.map((group, k) =>
      sumOf(groups.slice(k + 1).map((other, j) => group.tieTo(other) * (j + 1)), cost => cost) -
      group.when * k * 0.05), cost => cost);
  }

  // Change the places of two groups while the cost goes down.
  function arrange(groups) {
    let best = groups;
    for (let isBetter = true; isBetter;) {
      isBetter = false;
      for (let a = 0; a < best.length; a++) {
        for (let b = a + 1; b < best.length; b++) {
          const other = [...best];
          [other[a], other[b]] = [other[b], other[a]];
          if (costOf(other) >= costOf(best) - 1e-9) continue;
          best = other;
          isBetter = true;
        }
      }
    }
    return best;
  }

  function read(project) {
    const groups = arrange(project.groups.map(ids => new Group(project, ids)).sort((a, b) => a.when - b.when));
    groups.forEach(group => {
      group.ties = groups
        .map((other, k) => ({ place: k, group: other, count: other === group ? 0 : group.tieTo(other) }))
        .filter(({ count }) => count)
        .sort((a, b) => b.count - a.count);
    });
    return groups;
  }

  graph.groups = { read };
})(SemillaGraph);
