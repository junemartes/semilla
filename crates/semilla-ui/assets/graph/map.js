// The map: one board for each group, the items with no change, and the lines between the items.
'use strict';

(graph => {
  const { breakable, addTo, unique } = graph.text;
  const { byId, fill } = graph.dom;
  const { sizeHtml } = graph.icons;
  const COLUMN = 400;     // the width of a column with its gap
  const MOST_COLUMNS = 3;
  const SOME = 24;        // the count of the items with no change at the first tap
  const LANE = 9;
  const PORT = 12;
  const map = byId('map');
  let groups = [];

  function tileHtml(item, { row, column }) {
    const seen = graph.marks.hasAll(item) ? ' seen' : '';
    const style = `--c:${item.color};grid-row:${row + 1};grid-column:${column + 1}`;
    return `<a class="tile${seen}" id="item-${item.id}" data-item="${item.id}" style="${style}">` +
      `<small>${graph.regionName(item)}</small><b>${breakable(item.name)}</b>${sizeHtml(item.diff, true)}</a>`;
  }

  const chipsHtml = items => items
    .map(item => `<a id="item-${item.id}" data-item="${item.id}">${breakable(item.name)}</a>`).join('');

  const buttonHtml = (attributes, html) => `<a class="wide-button" ${attributes}>${html}</a>`;

  function headHtml(group) {
    const { items, hub } = group;
    const diff = items.reduce((sum, item) => item.diff.map((count, k) => count + sum[k]), [0, 0, 0, 0]);
    const steps = unique(items.flatMap(item => item.steps)).sort((a, b) => a - b);
    const more = items.length > 1 ? ` and ${items.length - 1} related` : '';
    return `<header><h2>${breakable(hub.name)}${more}</h2><p>${sizeHtml(diff)}` +
      `<span>step${steps.length > 1 ? 's' : ''} ${steps.join(', ')}</span></p></header>`;
  }

  function linksButton({ plan }, k) {
    if (graph.state.allLinks[k]) return buttonHtml(`data-act="all-links" data-group="${k}"`, 'Show fewer links');
    const word = plan.hidden > 1 ? 'links' : 'link';
    return !plan.hidden ? ''
      : buttonHtml(`data-act="all-links" data-group="${k}"`, `<span>Show <b>${plan.hidden}</b> more ${word}</span>`);
  }

  function unchangedButton({ unchanged }, k) {
    const isOpen = graph.state.showUnchanged[k];
    const word = isOpen ? 'Hide items with no change'
      : `<span>Show <b>${unchanged.length}</b> items with no change</span>`;
    return unchanged.length ? buttonHtml(`data-act="unchanged" data-group="${k}"`, word) : '';
  }

  function unchangedHtml({ unchanged }, k) {
    const shown = graph.state.showUnchanged[k];
    if (!shown) return '';
    const part = shown === 'all' ? unchanged : unchanged.slice(0, SOME);
    const all = buttonHtml(`data-act="unchanged" data-group="${k}" data-all="1"`,
      `<span>Show all <b>${unchanged.length}</b></span>`);
    return `<div class="chips">${chipsHtml(part)}</div>${part.length < unchanged.length ? all : ''}`;
  }

  function groupHtml(group, k) {
    const { plan, ties } = group;
    const gutter = plan.lanes ? 24 + plan.lanes * LANE : 14;
    const tiles = plan.order.map(id => tileHtml(graph.project.items[id], plan.places[id])).join('');
    const tieLinks = ties.map(({ place, group: other }) =>
      `<a data-act="group" data-group="${place}">${breakable(other.hub.name)}</a>`).join('');
    return `<section class="group" data-number="${k}">${headHtml(group)}` +
      `<div class="board" style="--gutter:${gutter}px"><svg aria-hidden="true"></svg>${tiles}</div>` +
      `${tieLinks ? `<div class="group-links"><span>Also linked to</span>${tieLinks}</div>` : ''}` +
      `<div class="wide-buttons">${linksButton(group, k)}${unchangedButton(group, k)}</div>` +
      `${unchangedHtml(group, k)}</section>`;
  }

  // The items with no change of one crate, by file.
  function regionHtml({ name, items }, k) {
    const files = {};
    items.filter(item => !item.size).forEach(item => addTo(files, item.file.path, item));
    const lists = Object.values(files);
    if (!lists.length) return '';
    const isOpen = graph.state.openRegions[k];
    const word = isOpen ? 'hide' : `${lists.flat().length} items`;
    const button = `<a class="wide-button region" data-act="region" data-region="${k}"><b>${breakable(name)}</b>` +
      `<span>${word}</span></a>`;
    const listHtml = list => `<h4>${breakable(list[0].file.shortPath)}</h4>${chipsHtml(list)}`;
    return button + (isOpen ? `<div class="chips">${lists.map(listHtml).join('')}</div>` : '');
  }

  function projectHtml() {
    const { items, regions } = graph.project;
    const act = 'data-act="project"';
    if (!graph.state.showProject) {
      const count = items.filter(item => !item.size).length;
      const word = `<span>Show the full project, <b>${count}</b> items with no change</span>`;
      return `<section class="group"><a class="wide-button alone" ${act}>${word}</a></section>`;
    }
    return '<section class="group"><header><h2>Full project</h2><p>Items with no change, by crate</p></header>' +
      `${regions.map(regionHtml).join('')}${buttonHtml(act, 'Hide the full project')}</section>`;
  }

  // Each group goes to the column that is the shortest one.
  function columnsHtml() {
    const count = Math.max(1, Math.min(MOST_COLUMNS, Math.floor(innerWidth / COLUMN)));
    const columns = Array.from({ length: count }, () => ({ height: 0, html: '' }));
    const shortest = () => columns.reduce((best, column) => column.height < best.height - 1 ? column : best);
    groups.forEach((group, k) => {
      const column = shortest();
      column.html += groupHtml(group, k);
      column.height += 140 + Math.ceil(group.items.length / 2) * 80;
    });
    shortest().html += projectHtml();
    return columns.map(column => `<div class="column">${column.html}</div>`).join('');
  }

  function render() {
    fill(map, columnsHtml());
    map.querySelectorAll('.board').forEach(board => {
      new Lines(board, groups[board.parentNode.dataset.number].plan).draw();
    });
  }

  // A line starts with a dot at its item, and has an arrow at each item that it uses.
  class Lines {
    constructor(board, plan) {
      Object.assign(this, { board, plan });
      this.lines = '';
      this.marks = '';
    }

    draw() {
      const { ports, places, order, lines, direct } = this.plan;
      Object.keys(ports).forEach(id => { this.tile(id).style.minHeight = `${22 + ports[id].length * PORT}px`; });
      const left = order.filter(id => !places[id].column).map(id => this.box(id).right);
      this.gutter = left.length ? Math.max(...left) : 0;
      lines.forEach(line => this.drawLine(line));
      direct.forEach(([from, to]) => this.drawDirect(from, to));
      this.board.querySelector('svg').innerHTML = this.lines + this.marks;
    }

    tile(id) {
      return byId(`item-${id}`);
    }

    box(id) {
      const { offsetLeft: left, offsetTop: top, offsetWidth: width, offsetHeight: height } = this.tile(id);
      return { left, right: left + width, top, height };
    }

    port(id, line) {
      const { left, right, top, height } = this.box(id);
      const ports = this.plan.ports[id];
      const y = top + height / 2 + (ports.indexOf(line) - (ports.length - 1) / 2) * PORT;
      return { x: this.plan.places[id].column ? left : right, y };
    }

    add(id, path, marks) {
      const { hue } = graph.project.items[id];
      const style = `style="--l:light-dark(${hue},color-mix(in srgb,${hue} 68%,white))"`;
      this.lines += `<g ${style}><path class="wire-edge" d="${path}"/><path class="wire" d="${path}"/></g>`;
      this.marks += `<g ${style}>${marks}</g>`;
    }

    drawLine(line) {
      const start = this.port(line.from, line);
      const lane = this.gutter + 16 + line.lane * LANE;
      const turn = (from, to) => from + Math.sign(to - from) * 5;
      const parts = line.to.map(id => {
        const end = this.port(id, line);
        const side = end.x < lane ? -1 : 1;
        const stop = end.x - side * 7;
        const first = `M${start.x} ${start.y}H${turn(lane, start.x)}`;
        const isLevel = Math.abs(end.y - start.y) < 11;
        const middle = isLevel ? '' : `L${lane} ${turn(start.y, end.y)}V${turn(end.y, start.y)}`;
        const back = end.x - side * 9;
        return {
          path: `${first}${middle}L${turn(lane, end.x)} ${end.y}H${stop}`,
          mark: `<polygon points="${end.x},${end.y} ${back},${end.y - 6} ${back},${end.y + 6}"/>`,
        };
      });
      const dot = `<circle cx="${start.x}" cy="${start.y}" r="5"/>`;
      this.add(line.from, parts.map(part => part.path).join(''), dot + parts.map(part => part.mark).join(''));
    }

    drawDirect(from, to) {
      const [start, end] = [this.box(from), this.box(to)];
      const down = end.top > start.top ? 1 : -1;
      const hasReverse = this.plan.direct.some(([a, b]) => a === to && b === from);
      const x = (start.left + start.right) / 2 + (hasReverse ? down * 14 : 0);
      const first = down > 0 ? start.top + start.height : start.top;
      const last = down > 0 ? end.top : end.top + end.height;
      const back = last - down * 9;
      this.add(from, `M${x} ${first}V${last - down * 7}`,
        `<circle cx="${x}" cy="${first}" r="5"/><polygon points="${x},${last} ${x - 6},${back} ${x + 6},${back}"/>`);
    }
  }

  // Read the groups of the open project.
  function open() {
    groups = graph.groups.read(graph.project);
  }

  function toggleLinks(k) {
    const { allLinks } = graph.state;
    allLinks[k] = !allLinks[k];
    groups[k].setPlan(allLinks[k]);
    render();
  }

  graph.map = { open, render, toggleLinks };
})(SemillaGraph);
