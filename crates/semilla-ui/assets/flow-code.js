// Lay out source as code. Colors belong to checked byte ranges, including
// when a single statement stretches over many physical lines.
'use strict';
(function () {
  const value = pieces => pieces.map(p => p.text).join('');
  const marked = line => line.some(p => p.edit);

  function lines(label, show) {
    const rows = [[]];
    for (const piece of window.flowData.fragments(label, show)) {
      piece.text.split('\n').forEach((text, i) => {
        if (i) rows.push([]);
        if (text) rows.at(-1).push({ text, edit: piece.edit });
      });
    }
    return rows;
  }

  // With a pure insertion or deletion the longer version already contains
  // all the context. For a replacement, align identical context on both
  // sides and keep the two changed lines next to each other.
  function unified(before, after) {
    const residual = rows => rows.flat().filter(p => !p.edit).map(p => p.text).join('').replace(/\s/g, '');
    const added = after.some(marked), removed = before.some(marked);
    const project = (rows, side) => rows.map(pieces => ({ pieces, side: marked(pieces) ? side : '' }));
    if (added !== removed && residual(before) === residual(after)) {
      return added ? project(after, 'new') : project(before, 'old');
    }
    const result = [];
    let left = 0, right = 0;
    while (left < before.length || right < after.length) {
      const a = before[left], b = after[right];
      if (a && b && value(a) === value(b)) {
        result.push({ pieces: [{ text: value(b) }], side: '' });
        left++;
        right++;
      } else if (a && (!b || marked(a) || !marked(b) && before.length - left > after.length - right)) {
        result.push({ pieces: a, side: 'old' });
        left++;
      } else {
        result.push({ pieces: b, side: 'new' });
        right++;
      }
    }
    return result;
  }

  // Wrap at a token boundary. Reserve space for the gutter and preserve
  // the indentation of the original lines after trimming their common margin.
  function wrap({ pieces, side }, margin) {
    const chars = pieces.flatMap(p => Array.from(p.text, text => ({ text, edit: p.edit }))).slice(margin);
    const edit = chars.findIndex(ch => ch.edit);
    if (edit > 80) {
      const start = edit - 32;
      const boundary = chars.slice(start, edit).findIndex(c => /[\s.(,]/.test(c.text));
      chars.splice(0, start + boundary + 1, { text: '…' });
    }
    const indent = Math.max(0, chars.findIndex(ch => ch.text !== ' '));
    const output = [];
    let prefix = side === 'old' ? '− ' : side === 'new' ? '+ ' : '  ';
    while (chars.length) {
      const limit = 42 - prefix.length;
      let length = Math.min(chars.length, limit);
      if (length < chars.length) {
        const part = chars.slice(0, length);
        const boundary = part.findLastIndex(c => /[\s.(,]/.test(c.text));
        if (boundary > 8) length = boundary + 1;
        if (chars[length - 1].edit && chars[length].edit) {
          const start = part.slice(0, length).findLastIndex(c => !c.edit) + 1;
          if (start) length = start;
        }
      }
      const parts = [{ text: prefix, sign: !!side && !output.length }];
      for (const ch of chars.splice(0, length)) {
        if (parts.at(-1).edit === ch.edit && !parts.at(-1).sign) parts.at(-1).text += ch.text;
        else parts.push(ch);
      }
      output.push({ pieces: parts, text: value(parts), side });
      if (output.length >= 5 && chars.length) {
        output.push({ text: '  …', side: 'mf-gap' });
        break;
      }
      prefix = ' '.repeat(Math.min(14, 6 + indent));
    }
    return output;
  }

  function preview(node, mode, show) {
    const side = mode === 'old' || !node.new ? 'old' : 'new';
    const pair = mode === 'diff' && node.status === 'changed';
    const rows = pair ? unified(lines(node.old, show), lines(node.new, show)) :
      lines(node[side], show).map(pieces => ({ pieces, side: marked(pieces) ? side : '' }));
    const first = rows.findIndex(row => row.side);
    const start = Math.max(0, first - 1);
    const windowRows = rows.slice(start, start + (first < 0 ? 4 : 6));
    const margin = Math.min(...windowRows.map(r => value(r.pieces).search(/\S/)).filter(n => n >= 0), 32);
    const result = windowRows.flatMap(row => wrap(row, margin));
    const focus = result.findIndex(row => row.pieces?.some(p => p.edit));
    const from = Math.max(0, focus - 2);
    const visible = result.slice(from, from + (first < 0 ? 4 : 8));
    const gap = () => ({ text: '  …', side: 'mf-gap' });
    if (start + windowRows.length < rows.length || from + visible.length < result.length) visible.push(gap());
    if (start || from) visible.unshift(gap());
    return visible;
  }

  // Retain the library's printed gutter (line number and statement marks).
  // Decode the doubled quote characters in literal source text.
  function source(line, h) {
    if (!line.changed?.length) return line.print;
    const pieces = [];
    let edit = false;
    for (const text of line.print.split(/(««|»»|«|»)/)) {
      if (text === '«' || text === '»') edit = text === '«';
      else if (text) {
        const literal = text === '««' || text === '»»' ? text[0] : text;
        pieces.push(edit ? h('mark', {}, literal) : literal);
      }
    }
    return pieces;
  }
  window.flowCode = { preview, source };
})();
