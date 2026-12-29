// The project of one step: its files, its items, and the members of each item.
//
// An item is a type, an `impl`, a trait, a module, or a file. A member is a function, a constant,
// or the definition of its item. The data names each one by its number.
'use strict';

(graph => {
  const { breakable, unique, addTo } = graph.text;
  const { load } = graph.data;
  const HUES = ['#5b3fd9', '#c24a0c', '#0a7184', '#b0186f', '#7d6200', '#2f5d9e', '#7a4a2c'];
  const NO_TEXT = { rows: null, flow: null, types: {} };
  const TESTS = /tests/;

  // The path after the folder of the crate.
  function shorten(path, region) {
    const at = `/${path}`.indexOf(`/${region}/`);
    return at < 0 ? path : path.slice(at + region.length + 1);
  }

  class SourceFile {
    constructor(id, { p: path, r: region, n: items, c: size, x: library }) {
      Object.assign(this, { id, path, region, items, size, library: Boolean(library) });
      this.isRust = path.endsWith('.rs');
    }

    get shortPath() {
      return this.library ? this.path : shorten(this.path, this.region);
    }
  }

  class Item {
    constructor(project, id, { f: file, k: kind, n: name, m: members, c: size, st: steps }) {
      Object.assign(this, { project, id, kind, name, size, steps });
      this.file = project.files[file];
      this.memberIds = members;
      this.hue = null;
    }

    get members() {
      return this.memberIds.map(id => this.project.members[id]);
    }

    get definition() {
      return this.members.find(member => member.kind === 'def');
    }

    // The counts of the added, removed, and moved lines: [added, removed, moved to here, moved away].
    get diff() {
      this.sum ||= this.members.reduce((sum, member) => member.diff.map((count, k) => count + sum[k]), [0, 0, 0, 0]);
      return this.sum;
    }

    get isLibrary() {
      return this.file.library;
    }

    get region() {
      return this.file.region;
    }

    get word() {
      return this.kind === 'mod' ? 'file' : this.kind;
    }

    // An item has one color in the map and in each card.
    get color() {
      return this.hue || (this.size ? 'var(--slate)' : 'var(--grey)');
    }
  }

  class Member {
    constructor(project, id, fields) {
      const [item, kind, name, file, line, diff, steps, calls, uses, newCalls, rows, flow, , types, trait] = fields;
      Object.assign(this, { project, id, kind, name, line, diff, steps, calls, uses, newCalls, trait });
      this.item = project.items[item];
      this.file = project.files[file];
      this.changed = Boolean(rows);
      this.lines = diff[0] + diff[1];
      this.raw = rows && [rows, flow, types];
      this.text = null;
    }

    get title() {
      if (this.kind === 'def') return 'definition';
      if (this.kind === 'fn') return `fn ${this.name}`;
      return this.kind === 'other' && !this.file.isRust ? this.item.name : this.name;
    }

    // The title with the name of its type.
    get place() {
      return (this.kind === 'fn' || this.kind === 'def' ? `${this.item.name} › ` : '') + this.title;
    }

    get isLibrary() {
      return this.file.library;
    }

    get isTest() {
      return /^tests >/.test(this.name) || TESTS.test(this.file.path);
    }

    // The rows, the boxes, and the types of the variables. A member with no change has its text in
    // the file of its source file: `project.loadText` must read it first.
    get content() {
      if (this.text) return this.text;
      const raw = this.raw || this.project.texts.get(this.file.id)?.[this.id];
      if (!raw) return NO_TEXT;
      const [rows, flow, types] = raw;
      this.text = { rows: graph.rows.read(rows, this.file.path), flow, types: types || {} };
      return this.text;
    }
  }

  class MoveEnd {
    constructor(project, [member, path, first, last, rows]) {
      Object.assign(this, { path, first, last });
      this.member = project.members[member];
      this.rows = graph.rows.read(rows, path);
    }

    get lineText() {
      return this.first === this.last ? `line ${this.first}` : `lines ${this.first} to ${this.last}`;
    }

    get shortPath() {
      return shorten(this.path, this.member.file.region);
    }
  }

  class Move {
    constructor(project, id, { f: from, t: to }) {
      this.id = id;
      this.from = new MoveEnd(project, from);
      this.to = new MoveEnd(project, to);
    }

    // The end in a member, and the other end.
    endsFor(member) {
      return this.to.member === member ? [this.to, this.from] : [this.from, this.to];
    }
  }

  const NO_NAMES = { heads: {}, parts: [], notes: {} };

  // A step of the intent file. A substep is a step in it: it says what one part of the step does.
  class Step {
    constructor({ n: number, t: text, m: members, p: substeps = [] }) {
      Object.assign(this, { number, text, members });
      this.substeps = substeps.map(({ n: numbers, t, m }) =>
        ({ label: [number, ...numbers].join('.'), text: t, members: m }));
    }

    substepsOf(member) {
      return this.substeps.filter(({ members }) => members.includes(member));
    }
  }

  class Project {
    constructor(step, folder, index) {
      Object.assign(this, { step, folder });
      this.names = NO_NAMES;
      this.texts = new Map();     // the members with no change, by file
      this.sources = new Map();   // the rows of a full file
      this.files = index.files.map((fields, id) => new SourceFile(id, fields));
      this.items = index.nodes.map((fields, id) => new Item(this, id, fields));
      this.members = index.members.map((fields, id) => new Member(this, id, fields));
      this.moves = index.moves.map((fields, id) => new Move(this, id, fields));
      this.groups = index.groups;
      this.steps = index.steps.map(fields => new Step(fields));
      // The route has each change in the order of the steps.
      this.route = this.steps.flatMap(step => step.members.map(member =>
        ({ step: step.number, member, substeps: step.substepsOf(member) })));
      this.total = this.members.reduce((sum, member) => sum + member.lines, 0);
      this.readUsers();
      this.readLinks();
      this.readRegions();
    }

    // Read a step. The names come later, because the page does not need them to start.
    static async open(step, folder) {
      return new Project(step, folder, await load(`${step}/index.json`, folder));
    }

    async loadNames() {
      this.names = { ...NO_NAMES, ...await load(`${this.step}/names.json`, this.folder) };
    }

    // The members that call or use each member.
    readUsers() {
      this.callers = {};
      this.users = {};
      this.members.forEach(member => {
        member.calls.forEach(id => addTo(this.callers, id, member.id));
        member.uses.forEach(id => addTo(this.users, id, member.id));
      });
    }

    // `links[a][b]` is how often the changed item `a` uses the changed item `b`.
    readLinks() {
      this.links = {};
      const add = (user, used) => {
        if (user === used || !used.size) return;
        const counts = this.links[user.id] ||= {};
        counts[used.id] = (counts[used.id] || 0) + 1;
      };
      this.members.filter(member => member.item.size).forEach(({ item, calls, uses }) => {
        calls.concat(uses).forEach(id => add(item, this.members[id].item));
      });
    }

    // The crates and the folders of the project, the ones with the most changes first.
    readRegions() {
      const regions = {};
      this.files.filter(file => !file.library).forEach(file => {
        const region = regions[file.region] ||= { name: file.region, items: [], size: 0 };
        region.items.push(...file.items.map(id => this.items[id]));
        region.size += file.size;
      });
      this.regions = Object.values(regions)
        .filter(region => region.items.length)
        .sort((a, b) => b.size - a.size || b.items.length - a.items.length);
    }

    // The text of the members of a file. A file with only changed members has all its text in the index.
    async loadText(file) {
      if (this.texts.has(file.id)) return;
      const missing = this.members.some(member => member.file === file && !member.changed);
      const text = missing ? await this.optional(`f${file.id}.json`) : {};
      this.texts.set(file.id, text);
    }

    // A file with no text of its members is not in the data.
    async optional(name) {
      return load(`${this.step}/${name}`, this.folder).catch(error => {
        if (error.status === 404) return {};
        throw error;
      });
    }

    async loadSource(file) {
      if (this.sources.has(file.id)) return;
      const rows = await load(`${this.step}/s${file.id}.json`, this.folder);
      this.sources.set(file.id, graph.rows.read(rows, file.path));
    }

    usersOf(id) {
      return unique((this.callers[id] || []).concat(this.users[id] || []));
    }

    // The hues go to the items of a group that use the most other items.
    paint(items) {
      items.forEach((item, k) => { item.hue = HUES[k % HUES.length]; });
    }
  }

  graph.project = null;   // the open project
  graph.Project = Project;
  graph.regionName = item => breakable(item.region === '(root)' ? 'repository root' : item.region);
})(SemillaGraph);
