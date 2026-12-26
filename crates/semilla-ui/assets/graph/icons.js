// The small parts that more than one view uses: the icons, and the size of a change.
'use strict';

(graph => {
  const CELLS = 5;

  const svg = (width, height, content, style = '') =>
    `<svg width="${width}" height="${height}" viewBox="0 0 ${width} ${height}"${style} aria-hidden="true">` +
    `${content}</svg>`;
  const ROUND = 'stroke-linecap="round" stroke-linejoin="round"';
  const CORNERS = 'M1.5 6V1.5H6M10 1.5h4.5V6M14.5 10v4.5H10M6 14.5H1.5V10';
  const CHEVRON = `<path d="M9 2 2 9l7 7" fill="none" stroke="currentColor" stroke-width="2.6" ${ROUND}/>`;

  const icons = {
    full: svg(16, 16, `<path d="${CORNERS}" fill="none" stroke="currentColor" stroke-width="2.2" ${ROUND}/>`),
    close: svg(16, 16, '<path d="m2.5 2.5 11 11m0-11-11 11" stroke="currentColor" stroke-width="2.4" ' +
      'stroke-linecap="round"/>'),
    back: svg(11, 18, CHEVRON),
    next: svg(11, 18, CHEVRON, ' style="transform:scaleX(-1)"'),
    check: svg(18, 18, '<circle cx="9" cy="9" r="9" fill="currentColor"/><path d="m5 9.3 2.8 2.8L13 6.7" ' +
      `fill="none" stroke="var(--card)" stroke-width="2.2" ${ROUND}/>`),
  };

  // A ring that shows the part of the work that is done.
  function ring(part) {
    const circle = 'cx="14" cy="14" r="10.5" fill="none"';
    return svg(28, 28, `<circle ${circle} stroke="var(--line)" stroke-width="5"/>` +
      `<circle ${circle} stroke="var(--ink)" stroke-width="5" stroke-dasharray="${66 * part} 66" ` +
      'transform="rotate(-90 14 14)"/>');
  }

  // The lines of a change: the counts, and a bar with one cell for a line, up to five cells.
  function sizeHtml([added, removed, moved], withBar = false) {
    const all = added + removed + moved;
    if (!all) return '<span class="no-change">no change</span>';
    const cells = Math.min(all, CELLS);
    const parts = [
      { name: 'size-added', count: added, text: `+${added}` },
      { name: 'size-removed', count: removed, text: `−${removed}` },
      { name: 'size-moved', count: moved, text: `${moved} moved` },
    ].filter(part => part.count);
    const words = parts.map(part => `<span class="${part.name}">${part.text}</span>`).join('');
    const bar = parts
      .flatMap(part => Array(Math.max(1, Math.round(part.count / all * cells))).fill(part.name))
      .slice(0, CELLS)
      .map(name => `<u class="${name}"></u>`)
      .join('');
    return `<span class="size">${words}${withBar ? `<i>${bar}</i>` : ''}</span>`;
  }

  graph.icons = { ...icons, ring, sizeHtml };
})(SemillaGraph);
