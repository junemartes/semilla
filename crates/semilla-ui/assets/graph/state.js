// What the reviewer opened, and what the reviewer read.
'use strict';

(graph => {
  const NOTES_KEY = 'semilla-graph-notes';
  const MARKS_KEY = 'semilla-graph-seen';

  // The storage of the browser can be off. Then the page works, and it forgets its values.
  function readStored(key) {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  }

  function store(key, value) {
    try {
      localStorage.setItem(key, value);
    } catch {
      // The value stays in the memory of the page.
    }
  }

  // The state of one step. The numbers of the project items stay the same when the facts come.
  const startOfStep = () => ({
    at: null,          // the open card: { member } or { item }
    views: {},         // the view of each text: see `graph.body.VIEW`
    allMembers: {},    // the items that show all their members
    wideSides: {},     // the sides of a card that show all their neighbours
    showUnchanged: {}, // the groups of the map that show the items with no change: 'some' or 'all'
    allLinks: {},      // the groups of the map that show all their links
    openRegions: {},
    showProject: false,
    place: -1,         // the place on the route
    showStep: false,   // the bar shows the text of the step
    atEnd: false,      // the next card opens at its last change
    flashMove: null,   // the move that the next card shows
    name: null,        // the selected name
    wantedName: null,  // the name that the next card selects
    trail: [],         // the places that Back opens again, with their names
  });

  graph.state = {
    ...startOfStep(),
    notesOpen: Boolean(readStored(NOTES_KEY)),
    isFull: false,
    closedSides: {},
  };

  graph.resetState = () => Object.assign(graph.state, startOfStep());

  graph.showNotes = isOpen => {
    graph.state.notesOpen = isOpen;
    store(NOTES_KEY, isOpen ? '1' : '');
  };

  // The marks of the items that the reviewer read. A mark has the path, the kind, the owner, and
  // the name of the item, because a number can change. Two items with the same names get a count.
  class Marks {
    constructor() {
      this.key = '';
      this.names = new Set();
      this.nameOf = new Map();
    }

    open(change, project) {
      this.key = [MARKS_KEY, change, project.step].join('\n');
      this.nameOf = this.readNames(project);
      this.names = new Set(this.stored());
    }

    readNames(project) {
      const counts = {};
      return new Map(project.members.filter(member => member.changed).map(member => {
        const name = JSON.stringify([member.file.path, member.kind, member.item.name, member.name]);
        counts[name] = (counts[name] || 0) + 1;
        return [member, counts[name] > 1 ? `${name} ${counts[name]}` : name];
      }));
    }

    stored() {
      try {
        const names = JSON.parse(readStored(this.key));
        return Array.isArray(names) ? names : [];
      } catch {
        return [];
      }
    }

    has(member) {
      return this.names.has(this.nameOf.get(member));
    }

    set(member, isSeen) {
      if (isSeen) this.names.add(this.nameOf.get(member));
      else this.names.delete(this.nameOf.get(member));
      store(this.key, JSON.stringify([...this.names]));
    }

    hasAll(item) {
      return item.members.filter(member => member.changed).every(member => this.has(member));
    }

    // The count of the changed lines that the reviewer read.
    get lines() {
      return [...this.nameOf.keys()].reduce((sum, member) => sum + (this.has(member) ? member.lines : 0), 0);
    }
  }

  graph.marks = new Marks();
})(SemillaGraph);
