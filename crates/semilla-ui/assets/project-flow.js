// Browse a pair of project trees by containment. The project and file views
// use the index only. An expanded method owns its own graph and zoom controls.
'use strict';

(function () {
  const labels = { added: '+ Added', removed: '− Removed', changed: 'Δ Changed', moved: '↗ Moved', same: 'Unchanged' };
  const pathOf = (entry) => (entry.new || entry.old).file;
  const lineOf = (entry) => (entry.new || entry.old).line;
  const nameOf = (entry) => entry.old && entry.new && entry.old.name !== entry.new.name
    ? entry.old.name + ' → ' + entry.new.name : (entry.new || entry.old).name;
  const count = (n, item) => n.toLocaleString() + ' ' + item + (n === 1 ? '' : 's');
  const statusOf = (entry) => {
    if (!entry.old) return 'added';
    if (!entry.new) return 'removed';
    if (entry.old.file !== entry.new.file) return 'moved';
    return entry.body ? 'same' : 'changed';
  };
  const total = (files) => files.reduce((n, file) => n + file.methods.length, 0);
  const changes = (files) => files.filter((file) => file.status !== 'same').length;
  const directory = (path) => path.slice(0, path.lastIndexOf('/') + 1);
  const leaf = (path) => path.slice(path.lastIndexOf('/') + 1);

  function index(project, graphs, ids, shown) {
    const files = new Map();
    function file(path, status) {
      if (!files.has(path)) files.set(path, { path, status, methods: [], outgoing: [], statements: new Set(), active: false });
      return files.get(path);
    }
    for (const [path, status] of Object.entries(project?.files || {})) file(path, status);
    const active = (item) => item.statements.some((id) => ids.has(id));
    for (const entry of [...graphs, ...(project?.context || [])]) {
      const status = statusOf(entry);
      const parent = file(pathOf(entry), status);
      const touched = !entry.body && active(entry);
      parent.active ||= touched;
      const method = { entry, status, touched };
      parent.methods.push(method);
      if (status === 'moved') {
        const previous = file(entry.old.file, 'changed');
        previous.active ||= touched;
        previous.outgoing.push({ method, parent });
      }
    }
    for (const statement of shown) {
      for (const row of statement.lines) {
        const owner = files.get(row.file);
        if (!owner) continue;
        owner.statements.add(statement.number);
        owner.active = true;
      }
    }
    for (const item of files.values()) {
      item.methods.sort((a, b) => b.touched - a.touched || (a.status === 'same') - (b.status === 'same') ||
        lineOf(a.entry) - lineOf(b.entry));
    }
    return [...files.values()].sort((a, b) => b.active - a.active ||
      (a.status === 'same') - (b.status === 'same') || a.path.localeCompare(b.path));
  }

  window.projectFlow = function (host, projects, graphs, shown, body, options) {
    const { h, filtered } = options;
    const steps = [...new Set(shown.map((st) => st.step))];
    if (!steps.length) steps.push(...Object.keys(projects).map(Number));
    const action = (cls, text, onclick, title) => h('button', { type: 'button', class: cls, onclick, title }, text);
    const badge = (status) => h('span', { class: 'pf-badge ' + status }, labels[status]);
    const search = h('input', { type: 'search', placeholder: 'Find a file or method…', 'aria-label': 'Search project' });
    const filter = h('select', { 'aria-label': 'Show project files' },
      filtered && h('option', { value: 'step' }, 'This intent step'),
      h('option', { value: 'all' }, 'All files'), h('option', { value: 'edited' }, 'Edited files'));
    const revisions = h('select', { 'aria-label': 'Recorded step' }, steps.map((step) =>
      h('option', { value: step }, 'Step ' + step)));
    const trail = h('nav', { class: 'pf-trail', 'aria-label': 'Graph location' });
    const summary = h('div', { class: 'pf-counts', role: 'status' });
    const contents = h('div', { class: 'pf-content' });
    const frame = h('section', { class: 'project-flow' },
      h('div', { class: 'pf-toolbar' }, trail, steps.length > 1 && revisions, search, filter),
      summary, contents);
    host.append(frame);
    let step, ids, files, folder = '', limit = 24, savedTop = 0, last;
    const expanded = new Set();

    function load() {
      step = Number(revisions.value);
      const selected = shown.filter((stmt) => stmt.step === step);
      ids = new Set(selected.map((stmt) => stmt.number));
      files = index(projects[step], graphs[step] || [], ids, selected);
      folder = '';
      expanded.clear();
      refresh();
    }
    function refresh() {
      limit = 24;
      overview();
    }
    function go(path) {
      folder = path;
      search.value = '';
      refresh();
    }
    function crumbs(path, file) {
      const parts = path.split('/').filter(Boolean);
      const buttons = [action('pf-link', 'Project', () => go(''))];
      parts.forEach((name, i) => {
        const dir = parts.slice(0, i + 1).join('/') + '/';
        buttons.push(' / ', action('pf-link', name, () => go(dir)));
      });
      if (file) buttons.push(' / ', h('strong', {}, leaf(file.path)));
      trail.replaceChildren(...buttons);
    }
    function matches() {
      const query = search.value.trim().toLowerCase();
      return files.filter((file) => {
        if (filter.value === 'edited' && file.status === 'same') return false;
        if (filter.value === 'step' && !file.active) return false;
        if (!query) return file.path.startsWith(folder);
        return file.path.toLowerCase().includes(query) || file.methods.some(({ entry }) => nameOf(entry).toLowerCase().includes(query));
      });
    }
    function folders(items) {
      const groups = new Map();
      for (const item of items) {
        const name = item.path.slice(folder.length).split('/');
        if (name.length === 1) continue;
        if (!groups.has(name[0])) groups.set(name[0], []);
        groups.get(name[0]).push(item);
      }
      const row = h('div', { class: 'pf-folders' });
      for (const [name, list] of groups) {
        const changed = changes(list);
        row.append(action('pf-folder', [h('strong', {}, name + '/'),
          h('span', { class: changed ? 'pf-hot' : '' }, changed + ' / ' + list.length)],
        () => go(folder + name + '/'), count(changed, 'edited file') + ' in ' + name));
      }
      return groups.size ? row : null;
    }
    // Summaries count operations in the checked diff without opening a
    // method or inspecting any of the deferred bodies.
    function counts(entries) {
      const totals = { added: 0, removed: 0, changed: 0 };
      for (const { entry } of entries) {
        for (const node of entry.nodes || []) {
          if (node.status === 'same' || (filtered && !node.statements.some((id) => ids.has(id)))) continue;
          if (!['entry', 'exit'].includes((node.new || node.old).kind)) totals[node.status]++;
        }
      }
      return Object.entries(totals).filter(([, n]) => n).map(([key, n]) =>
        h('span', { class: 'pf-stat ' + key, title: labels[key] + ' operations' }, labels[key][0] + n));
    }
    function methodTitle(method) {
      const { entry, status } = method;
      return [h('span', { class: 'pf-dot ' + status, title: labels[status], 'aria-label': labels[status] },
        { added: '+', removed: '−', changed: 'Δ', moved: '↗', same: '·' }[status]),
      h('code', { title: nameOf(entry) }, nameOf(entry)), h('span', { class: 'pf-line' }, 'L' + lineOf(entry))];
    }
    function card(file, query) {
      const path = file.path;
      const methods = file.methods.filter(({entry}) => !query || path.toLowerCase().includes(query) || nameOf(entry).toLowerCase().includes(query));
      const open = (method) => (event) => {
        savedTop = contents.scrollTop;
        last = event.currentTarget;
        fileView(file, method);
      };
      const edited = file.methods.filter((m) => m.status !== 'same').length;
      const other = file.outgoing.length ? count(file.outgoing.length, 'method') + ' moved out' :
        file.statements.size ? count(file.statements.size, 'intent statement') : 'No Rust methods';
      const caption = file.methods.length ? count(file.methods.length, 'method') + (edited ? ' · ' + edited + ' edited' : '') : other;
      return h('article', { class: 'pf-card ' + file.status, dataset: { file: path } },
        action('pf-open', [h('span', {}, h('small', {}, directory(path) || './'), h('strong', {}, leaf(path))),
          badge(file.status)], open(), 'Open ' + path),
        h('div', { class: 'pf-branches' }, methods.slice(0, 3).map((method) =>
          action('pf-preview', methodTitle(method), open(method), 'Expand ' + nameOf(method.entry)))),
        action('pf-more', [h('span', {}, caption), ...counts(file.methods), h('b', {}, '›')], open(), 'Browse ' + path));
    }
    function overview() {
      const query = search.value.trim().toLowerCase();
      const items = matches();
      crumbs(query ? '' : folder);
      summary.replaceChildren(h('strong', {}, count(items.length, 'file')),
        count(total(items), 'method'), h('span', { class: 'pf-hot' }, count(changes(items), 'edited file')),
        ...['added', 'removed', 'changed'].map((status) => {
          const n = items.filter((item) => item.status === status).length;
          return n && h('span', { class: 'pf-badge ' + status }, labels[status] + ' ' + n);
        }).filter(Boolean), ...(query ? ['Across the project'] : []));
      const grid = h('div', { class: 'pf-grid' });
      const more = action('pf-next', 'Show more files', () => {
        const start = limit;
        limit += 24;
        grid.append(...items.slice(start, limit).map((item) => card(item, query)));
        if (limit >= items.length) more.remove();
      });
      grid.append(...items.slice(0, limit).map((file) => card(file, query)));
      const children = [];
      const dirs = !query && folders(items);
      if (dirs) children.push(dirs);
      if (!items.length) children.push(h('p', { class: 'note' }, 'No files match this selection.'),
        action('', 'Show entire project', () => { filter.value = 'all'; go(''); }));
      children.push(grid);
      if (items.length > limit) children.push(more);
      contents.replaceChildren(...children);
      contents.scrollTop = 0;
    }
    function back(file) {
      overview();
      contents.scrollTop = savedTop;
      const target = [...contents.querySelectorAll('.pf-card')].find((item) => item.dataset.file === file.path);
      target?.querySelector(last?.classList.contains('pf-preview') ? '.pf-preview' : '.pf-open')?.focus({ preventScroll: true });
    }
    function fileView(file, selected) {
      crumbs(directory(file.path), file);
      const methods = h('div', { class: 'pf-methods' });
      const targets = new Map();
      const collapse = action('pf-link', 'Collapse all', () => {
        for (const panel of targets.values()) panel.open = false;
        file.methods.forEach(({entry}) => expanded.delete(entry));
      });
      summary.replaceChildren(action('pf-back', '← Back', () => back(file)), badge(file.status), count(file.methods.length, 'method'),
        ...(file.methods.length ? [collapse] : []));
      const open = (method, slot) => {
        const graph = method.entry.body ? window.contextGraph(method.entry) : method.entry;
        const active = (item) => item.statements.some((id) => ids.has(id));
        window.methodFlow(slot, { graph, ids, step, active }, body, options);
      };
      file.methods.forEach((method) => {
        const { entry, touched } = method;
        const slot = h('div', { class: 'pf-slot' });
        const status = filtered && !touched && !entry.body ? 'Other step' : labels[method.status];
        const header = h('summary', {}, methodTitle(method), counts([method]), h('span', { class: 'pf-status' }, status));
        if (method.status === 'moved') header.title = 'From ' + options.show(entry.old.file) + ':' + entry.old.line;
        const panel = h('details', { class: 'pf-method', open: method === selected || expanded.has(entry) }, header, slot);
        targets.set(method, panel);
        panel.ontoggle = () => {
          if (!panel.open) { expanded.delete(entry); slot.replaceChildren(); return; }
          expanded.add(entry);
          if (!slot.firstChild) open(method, slot);
        };
        methods.append(panel);
      });
      for (const { method, parent } of file.outgoing) {
        methods.append(action('pf-link pf-move', nameOf(method.entry) + ' → ' + parent.path, () => fileView(parent, method)));
      }
      if (!targets.size && !file.outgoing.length) methods.append(h('p', { class: 'note' }, 'This file has no Rust method bodies.'));
      const links = [...file.statements].map((id) => action('pf-link', 'Statement [' + id + '] ↓', () => {
        const target = body.querySelector('[data-statement="' + step + '/' + id + '"]');
        if (target) { target.open = true; target.scrollIntoView({ block: 'center' }); }
      }));
      contents.replaceChildren(methods, h('div', { class: 'pf-links' }, links));
      contents.scrollTop = 0;
      const target = targets.get(selected);
      if (target) {
        target.querySelector('summary').focus({ preventScroll: true });
        contents.scrollTop = target.offsetTop - methods.offsetTop;
      }
    }
    search.oninput = refresh;
    revisions.onchange = load;
    filter.onchange = refresh;
    load();
  };
})();
