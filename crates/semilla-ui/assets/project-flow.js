// Review a change by intent, or browse the whole project by file.
// Only expanded methods need a graph and a layout.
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
    return entry.body && !entry.statements?.length ? 'same' : 'changed';
  };
  const total = (files) => files.reduce((n, file) => n + file.methods.length, 0);
  const changes = (files) => files.filter((file) => file.status !== 'same').length;
  const directory = (path) => path.slice(0, path.lastIndexOf('/') + 1);
  const leaf = (path) => path.slice(path.lastIndexOf('/') + 1);

  function paths(project, statement) {
    const files = project?.statement_files?.[statement.number];
    const paths = new Set(files || statement.lines.map((line) => line.file).filter(Boolean));
    for (const place of statement.places || []) {
      for (const site of place.sites) paths.add(site.file);
      for (const line of place.lines) if (line.file) paths.add(line.file);
    }
    return paths;
  }

  // Statement numbers restart in each recorded revision. One statement can
  // span several files, and one method can appear under several statements.
  function byStep(projects, graphs, shown) {
    const groups = new Map(), statements = new Map();
    for (const st of shown) {
      const key = st.step + '/' + (st.intent_step || 0);
      if (!groups.has(key)) groups.set(key, { first: st, rows: [] });
      const members = window.reviewPlaces.members(st);
      const files = new Set(members.flatMap(item => [...paths(projects[st.step], item)]));
      const row = { st, files, methods: [] };
      groups.get(key).rows.push(row);
      if (!statements.has(st.step)) statements.set(st.step, new Map());
      members.forEach(item => statements.get(st.step).set(item.number, row));
    }
    for (const [step, rows] of statements) {
      const resolve = window.flowData.callbacks(projects[step] || {}, graphs[step] || []);
      function attach(target) {
        const entry = resolve.root(target);
        for (const id of target.statements || []) {
          const row = rows.get(id);
          if (!row) continue;
          let method = row.methods.find(method => method.entry === entry);
          if (!method) {
            method = { entry, status: statusOf(entry), touched: true, callbacks: [] };
            row.methods.push(method);
          }
          if (target !== entry && !method.callbacks.includes(target)) method.callbacks.push(target);
          if (entry.old) row.files.add(entry.old.file);
          if (entry.new) row.files.add(entry.new.file);
        }
      }
      (graphs[step] || []).forEach(attach);
      (projects[step]?.context || []).forEach(attach);
    }
    return [...groups.values()];
  }

  function index(project, graphs, ids, shown) {
    const files = new Map();
    function file(path, status) {
      if (!files.has(path)) files.set(path, { path, status, methods: [], outgoing: [], statements: new Set(), active: false });
      return files.get(path);
    }
    for (const [path, status] of Object.entries(project?.files || {})) file(path, status);
    for (const entry of [...graphs, ...(project?.context || [])]) {
      const status = statusOf(entry);
      const parent = file(pathOf(entry), status);
      const selected = (entry.statements || []).filter((id) => ids.has(id));
      const touched = selected.length > 0;
      selected.forEach((id) => parent.statements.add(id));
      parent.active ||= touched;
      const method = { entry, status, touched };
      parent.methods.push(method);
      if (status === 'moved') {
        const previous = file(entry.old.file, 'changed');
        selected.forEach((id) => previous.statements.add(id));
        previous.active ||= touched;
        previous.outgoing.push({ method, parent });
      }
    }
    for (const statement of shown) {
      for (const path of paths(project, statement)) {
        const owner = files.get(path);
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
    const byStatement = options.byStatement !== false && shown.length > 0;
    const available = steps.some((s) => projects[s]?.items?.length);
    const declarations = new Map(steps.map((s) => [s, new Set((projects[s]?.items || []).flatMap((i) => i.statements || []))]));
    const explore = (focus) => available && action('pf-link pf-structure', 'Explore structure ↗', () => options.openStructure(focus));
    if (options.group === 'steps') {
      return window.stepMap(host, body, byStep(projects, graphs, options.sections || shown), { ...options, action, methodPanel, nameOf });
    }
    if (options.structure || options.group === 'project') {
      const select = h('select', { 'aria-label': 'Project revision' }, steps.map((step) =>
        h('option', { value: step, selected: options.focus?.step === step }, 'Step ' + step)));
      const slot = h('div', {});
      if (steps.length > 1) host.append(select);
      host.append(slot);
      const open = (focus) => {
        const revision = Number(select.value);
        const ids = new Set(shown.filter((st) => st.step === revision).map((st) => st.number));
        slot.replaceChildren();
        const render = options.structure ? window.structureFlow : window.projectMap;
        render(slot, projects[revision] || {}, graphs[revision] || [], ids, focus, {
          h, action, badge, filtered, revision, diff: (id) => sourceLink(revision, id),
          method: (entry, open) => methodPanel({ entry, status: statusOf(entry),
            touched: entry.statements?.some((id) => ids.has(id)) }, revision, ids, open)
        });
      };
      select.onchange = () => open();
      open(options.focus);
      return;
    }
    if (byStatement) {
      statementView(byStep(projects, graphs, options.sections || shown));
      return;
    }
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
      h('div', { class: 'pf-toolbar' }, trail, steps.length > 1 && revisions, search, filter, explore()),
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
    function counts(entries, only) {
      const totals = { added: 0, removed: 0, changed: 0 };
      for (const entry of entries.flatMap(method => [method.entry, ...(method.callbacks || [])])) {
        for (const node of entry.nodes || []) {
          if (node.status === 'same' || (only && !node.statements.some((id) => only.has(id)))) continue;
          if (window.flowData.operation(node)) totals[node.status]++;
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
    function sourceLink(revision, id, label = '[' + id + ']', place) {
      return action('pf-link', 'Source diff ' + label + ' ↓', (event) => {
        window.jumpToDiff(event.currentTarget, body, revision, id, h, place);
      });
    }
    function mount(slot, method, revision, selected) {
      const { entry } = method;
      const project = projects[revision] || {}, methods = graphs[revision] || [];
      const active = (item) => item.statements.some((id) => selected.has(id));
      const resolve = window.flowData.callbacks(project, methods);
      const changes = () => (options.sections || shown).filter(st => st.step === revision &&
        window.reviewPlaces.members(st).some(item => selected.has(item.number))).flatMap(window.reviewPlaces.lines);
      window.methodReview(slot, entry, { project, graphs: methods, resolve, changes, show: options.show,
        ids: selected, step: revision, active, callbacks: method.callbacks,
        omitted: (side, file, line) => options.omitted?.(revision, side, file, line) }, body, { ...options, filtered: filtered || byStatement, byStatement });
    }

    function methodPanel(method, revision, selected, open, expanded) {
      const { entry, touched, status } = method;
      const only = filtered || byStatement;
      const path = status === 'moved' ? entry.old.file + ' → ' + entry.new.file : pathOf(entry);
      const header = h('summary', { title: path }, methodTitle(method),
        byStatement && h('span', { class: 'pf-path' }, path),
        h('span', { class: 'pf-flow' }, window.flowData.change(entry)),
        method.callbacks?.length ? h('span', { class: 'pf-nested' }, count(method.callbacks.length, 'callback')) : null,
        counts([method], only ? selected : null),
        h('span', { class: 'pf-status' }, only && !touched && !entry.body ? 'Other step' : labels[status]));
      const slot = h('div', { class: 'pf-slot' });
      const panel = h('details', { class: 'pf-method', open }, header, slot);
      panel.ontoggle = () => {
        if (!panel.open) { expanded?.delete(entry); slot.replaceChildren(); return; }
        if (slot.firstChild || !panel.isConnected) return;
        expanded?.add(entry);
        if (!options.structure && available) slot.append(explore({ step: revision, entry }));
        mount(slot, method, revision, selected);
      };
      return panel;
    }

    function sourceTools(st, files, place) {
      const jump = sourceLink(st.step, st.number, place ? '· Place ' + place.number : window.reviewPlaces.numbers(st), place?.number);
      const paths = !st.places && !st.region && [...files].map(file => h('code', {}, file));
      const links = h('div', { class: 'pf-files' }, jump,
        declarations.get(st.step)?.has(st.number) && explore({ step: st.step, number: st.number }), paths);
      if (!place && st.places?.length > 1) {
        return [links, h('nav', { class: 'pf-places', 'aria-label': 'Source locations for statement ' + st.number },
          st.places.map(place => action('pf-place', [h('b', {}, 'Place ' + place.number),
            h('span', {}, window.reviewPlaces.title(place, h)), '↓'], event =>
            window.jumpToDiff(event.currentTarget, body, st.step, st.number, h, place.number))))];
      }
      if (st.new_file || !st.lines.length) return [links];
      const region = place || st.region;
      const excerpt = region?.lines.some(line => line.kind === 'code');
      return [links, options.preview(place || excerpt ? { ...st, places: [region] } : st)];
    }

    // A statement opens directly onto one graph. Other methods (including
    // unchanged bodies in a moved file) stay unbuilt until selected.
    function reader(st, files, methods, selected) {
      const paired = window.reviewPlaces.pairedMethods(st.places, methods);
      const choices = paired || methods;
      const source = h('div', {});
      const slot = h('div', { class: 'pf-slot' });
      const flow = h('span', { class: 'pf-flow' });
      const toggle = action('pf-link', 'Hide graph', () => {
        slot.hidden = !slot.hidden;
        toggle.textContent = slot.hidden ? 'Show graph' : 'Hide graph';
        toggle.setAttribute('aria-expanded', String(!slot.hidden));
        if (slot.hidden) slot.replaceChildren();
        else mount(slot, current(), st.step, selected);
      });
      toggle.setAttribute('aria-expanded', 'true');
      const picker = choices.length > 1 && h('select', { 'aria-label': 'Affected method', onchange: draw },
        choices.map(({ entry }, index) => h('option', { value: index },
          (index + 1) + '/' + choices.length + ' · ' + nameOf(entry) + ' · ' + pathOf(entry) + ':' + lineOf(entry))));
      const current = () => choices[picker ? Number(picker.value) : 0];
      function draw() {
        const method = current();
        flow.textContent = window.flowData.change(method.entry);
        if (paired) source.replaceChildren(...sourceTools(st, files, st.places[Number(picker.value)]));
        slot.replaceChildren();
        if (!slot.hidden) mount(slot, method, st.step, selected);
      }
      if (!paired) source.append(...sourceTools(st, files));
      const section = h('section', { class: 'pf-method' }, picker, source,
        h('div', { class: 'pf-switch' }, flow, toggle), slot);
      draw();
      return section;
    }

    function statementPanel({ st, methods, files }) {
      const members = window.reviewPlaces.members(st);
      const selected = new Set(members.map(item => item.number));
      const edits = counts(methods, selected);
      const owner = !st.members && methods.length === 1 && methods[0].entry;
      const size = [st.places?.length > 1 && st.places.length + ' places',
        files.size > 1 && count(files.size, 'file'), methods.length > 1 && count(methods.length, 'method')].filter(Boolean);
      const short = !st.members && st.summary && st.head.length > 120;
      const title = h('code', {}, short ? st.summary : st.head || st.summary);
      const summary = h('summary', { title: st.head }, h('span', { class: 'twisty' }),
        h('b', {}, window.reviewPlaces.numbers(st)), h('span', { class: 'pf-description' },
          title,
          h('span', { class: 'pf-meta' },
            !st.members && h('span', { class: 'pf-source' }, window.reviewPlaces.sourceSummary(st)),
            owner && h('span', { class: 'pf-owner', title: nameOf(owner) }, (owner.new || owner.old).name.split(' > ').at(-1)),
            size.length > 0 && h('span', {}, size.join(' · ')),
            h('span', { class: 'pf-operations' }, edits.length ? ['Operations', ...edits] :
              methods.length ? 'No operation edits' : 'Source only'))));
      const slot = h('div', { class: 'pf-affected' });
      const panel = h('details', { class: 'pf-statement', dataset: { intent: st.step + '/' + st.number } }, summary, slot);
      panel.ontoggle = () => {
        if (short) title.textContent = options.show(panel.open ? st.head : st.summary);
        if (!panel.open) { slot.replaceChildren(); return; }
        if (slot.firstChild || !panel.isConnected) return;
        if (st.members) slot.append(window.reviewPlaces.intents(st, h, true));
        if (methods.length) slot.append(reader(st, files, methods, selected));
        else slot.append(...sourceTools(st, files));
      };
      return panel;
    }

    function statementView(groups) {
      const search = h('input', { type: 'search', placeholder: 'Find a statement, file or method…', 'aria-label': 'Search statements' });
      const contents = h('div', { class: 'pf-steps' });
      const status = h('strong', { role: 'status' });
      const collapse = action('pf-link', 'Collapse all', () => {
        contents.querySelectorAll('.pf-statement[open]').forEach((panel) => { panel.open = false; });
      });
      host.append(h('section', { class: 'project-flow' },
        h('div', { class: 'pf-toolbar' }, status, search,
          action('pf-link', 'Step graph', () => options.navigate('steps')),
          action('pf-link', 'Full project', () => options.navigate('project')), explore(), collapse), contents));
      function refresh() {
        const query = search.value.trim().toLowerCase();
        const matches = (text) => text && text.toLowerCase().includes(query);
        const panels = [];
        for (const { first, rows } of groups) {
          const title = (options.standalone ? '' : 'Step ' + first.step + ' · ') + 'Intent step ' + (first.intent_step || 1);
          const items = !query || matches(title) || matches(first.step_text) ? rows : rows.filter(({ st, files, methods }) =>
            window.reviewPlaces.members(st).some(item => matches('[' + item.number + '] ' + item.head) || matches(item.summary)) ||
            [...files].some(matches) ||
            methods.some(({ entry }) => matches(nameOf(entry))));
          if (!items.length) continue;
          const files = new Set(items.flatMap((item) => [...item.files]));
          const methods = new Set(items.flatMap((item) => item.methods.map((method) => method.entry)));
          const size = [count(items.reduce((n, item) => n + window.reviewPlaces.members(item.st).length, 0), 'statement'),
            files.size && count(files.size, 'file'), methods.size && count(methods.size, 'method')].filter(Boolean);
          const heading = h('header', {}, h('h4', {}, title),
            h('strong', {}, first.step_text), h('span', { class: 'pf-size' }, size.join(' · ')),
            action('pf-link', 'Graph this step', () => options.navigate('steps', { statement: first })));
          panels.push(h('section', { class: 'pf-step' }, heading, items.map(statementPanel)));
        }
        status.textContent = count(panels.length, 'intent step');
        contents.replaceChildren(...panels);
        if (!panels.length) contents.append(h('p', { class: 'note' }, 'No statements match this search.'));
      }
      search.oninput = refresh;
      refresh();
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
        action('pf-more', [h('span', {}, caption), ...counts(file.methods, filtered ? ids : null), h('b', {}, '›')], open(), 'Browse ' + path));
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
      file.methods.forEach((method) => {
        const panel = methodPanel(method, step, ids, method === selected || expanded.has(method.entry), expanded);
        targets.set(method, panel);
        methods.append(panel);
      });
      for (const { method, parent } of file.outgoing) {
        methods.append(action('pf-link pf-move', nameOf(method.entry) + ' → ' + parent.path, () => fileView(parent, method)));
      }
      if (!targets.size && !file.outgoing.length) methods.append(h('p', { class: 'note' }, 'This file has no Rust method bodies.'));
      const links = [...file.statements].map((id) => sourceLink(step, id));
      contents.replaceChildren(methods, h('div', { class: 'pf-links' }, links));
      if (/\.rs$/i.test(file.path) && window.syntaxInspector) {
        const side = { file: file.path };
        window.syntaxInspector(contents, { old: file.status !== 'added' && side, new: file.status !== 'removed' && side }, h);
      }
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
