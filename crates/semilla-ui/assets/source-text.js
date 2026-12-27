// The text of a source line, with a mark on each checked edit.
'use strict';
(function () {
  // The edits are byte ranges of the UTF-8 text. Two edits with only spaces between them show as one.
  function fragments(label, show) {
    if (!label.edits?.length) return [{ text: show(label.text) }];
    const bytes = new TextEncoder().encode(label.text);
    const decoder = new TextDecoder();
    const text = (start, end) => show(decoder.decode(bytes.subarray(start, end)));
    let cursor = 0;
    const parts = [];
    for (const [start, end] of label.edits) {
      const gap = text(cursor, start);
      if (parts.length && !gap.trim()) parts.at(-1).text += gap + text(start, end);
      else {
        if (gap) parts.push({ text: gap });
        parts.push({ text: text(start, end), edit: true });
      }
      cursor = end;
    }
    if (cursor < bytes.length) parts.push({ text: text(cursor) });
    return parts;
  }

  // Retain the library's printed gutter (line number and statement marks).
  // Decode the doubled quote characters in literal source text.
  function printed(line, h) {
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
  window.sourceText = { fragments, printed };
})();
