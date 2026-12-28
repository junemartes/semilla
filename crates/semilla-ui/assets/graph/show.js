// What one row shows in the view that is open.
'use strict';

(graph => {
  const { span, units } = graph.text;
  const { color } = graph.rows;
  const { signsOf, titled } = graph.signs;

  // `flow`: the view shows the boxes and the signs, not the exact text.
  // `library`: the code is of a library, so its attributes say nothing about its use.
  graph.mode = { flow: false, library: false };

  // Do some work in the flow view.
  function inFlow(library, work) {
    const before = graph.mode;
    graph.mode = { flow: true, library };
    try {
      return work();
    } finally {
      graph.mode = before;
    }
  }

  // The name of a call has a space on each side.
  const NAME_END = new RegExp('(<span class="call-name">[^<]*(?:<i class="full-path"[^>]*></i>)?</span>' +
    '(?:</\\w+>)*)(?=[^\\s<]|<\\w)', 'g');
  const NAME_START = /([\w)\]?"])((?:<\/\w+>)*)(<span class="call-name">|<a [^>]*><span class="call-name">)/g;

  // Open comments have their markdown. A list or a heading after the code stays as it is.
  function openNote(row, start, from) {
    const [note] = graph.markdown.read([row.text.slice(from)]);
    const hide = span(start, from - start);
    if (note.block.kind !== 'p' || note.block.marks.length) return { hide, paint: [] };
    note.hide.forEach(i => row.touched.has(from + i) || hide.push(from + i));
    const paint = units(row.text).map((_, i) => [i, note.style[i - from]])
      .filter(([, names]) => names)
      .map(([i, names]) => [i, ['comment', ...names].join(' ')]);
    return { hide, paint };
  }

  // The comment after the code of a row: it is open, or it is behind a question mark.
  function noteAfter(part) {
    const none = { hide: [], paint: [], button: '' };
    const { source: row, from, to } = part;
    const end = row.classes.length - 1;
    if (row.classes[end] !== 'comment' || to !== Infinity) return none;
    const at = row.classes.findLastIndex(name => name !== 'comment') + 1;
    if (at <= from || !row.text.slice(0, at).trim()) return none;
    const start = at + row.text.slice(at).search(/\S/);
    const textStart = start + row.text.slice(start).match(graph.notes.NOTE_SIGN)[0].length;
    if (graph.state.notesOpen) return { ...none, ...openNote(row, start, textStart) };
    return { ...none, hide: span(at, end - at + 1), button: graph.notes.buttonAfter(row, start, textStart) };
  }

  // The characters outside of the part, and the spaces at its ends.
  function trim(text, { from, to }, hide) {
    const isHidden = i => hide.has(i) || text[i] === ' ';
    units(text).forEach((_, i) => (i < from || i >= to) && hide.add(i));
    for (let i = 0; i < text.length && isHidden(i); i++) hide.add(i);
    for (let i = text.length - 1; graph.mode.flow && i >= 0 && isHidden(i); i--) hide.add(i);
  }

  // The words that a label of the box replaces.
  function hideElse(text, { elseIf, letElse }, hide) {
    const words = elseIf && text.match(/^(\} ?)?(else |el(?=if\b))/) || letElse && text.match(/(^|\s)else \{$/);
    if (words) span(words.index, words[0].length).forEach(i => hide.add(i));
  }

  // The closing brackets of the rows below. The title has the brackets of the arguments.
  const closingOf = ({ closing }, { withName }) =>
    closing.filter(({ row, at }) => withName || !titled(row).includes(at)).map(({ row, at }) => row.text[at]).join('');

  const mapOf = (...lists) => new Map(lists.flatMap(list => list ? [...list] : []));

  // The HTML of a row, and whether the row has something to show.
  //   elseIf, letElse   a label of the box shows the word `else`
  //   hide, swap        more characters to hide or to replace
  //   withName          the row shows the name of its item, which the title of the card has
  function showRow(part, how = {}) {
    const { source: row, from, to } = part;
    const { flow } = graph.mode;
    const signs = flow ? signsOf(row) : null;
    const hide = new Set([...(flow && row.punctuation || []), ...(how.hide || [])]);
    if (flow && !how.withName) titled(row).forEach(i => hide.add(i));
    hideElse(row.text, how, hide);
    how.swap?.forEach((_, i) => hide.delete(i));
    trim(row.text, part, hide);
    const note = flow ? noteAfter(part) : { hide: [], paint: [], button: '' };
    note.hide.forEach(i => hide.add(i));
    const inPart = ([at]) => at >= from && at < to;
    const html = color(row, {
      hide,
      swap: mapOf(signs?.swap, how.swap),
      paint: mapOf(signs?.paint, note.paint),
      before: mapOf([...(signs?.before || [])].filter(inPart)),
    }).replace(NAME_END, '$1 ').replace(NAME_START, '$1$2 $3');
    const closing = flow && to === Infinity ? closingOf(row, how) : '';
    return { html: html + closing + note.button, some: units(row.text).some((sign, i) => sign.trim() && !hide.has(i)) };
  }

  graph.show = { inFlow, showRow };
})(SemillaGraph);
