// What a row shows in place of some of its characters, from the signs of the syntax tree.
'use strict';

(graph => {
  const { escapeHtml, span, units } = graph.text;
  const { color } = graph.rows;
  const SIGNS = {
    '=': '<b class="sign">:=</b>',
    ':': '<b class="sign"> →</b>',
    '>': '<b class="sign">→</b>',
    y: '<b class="sign">λ</b>',
    x: '<i class="fork"></i>',
    r: '<i class="return-sign"></i>',
    R: '<i class="return-sign bare"></i>',
  };
  // `shorten` has the work for some of these signs. The others say something about the row.
  const NO_WORK = 'joBGPwqWuKnpb';
  // A change of only this word or sign stays as it is.
  const SMALL_CHANGE = /^(let|=|:|match|return|fn|->)?$/;

  const someTouched = (row, at, size) => span(at, size).some(i => row.touched.has(i));

  // A changed row always shows. This is true for a row that has only quiet calls and a comment.
  function onlyQuiet(row) {
    if (!row.isChange) return false;
    const quiet = new Set(row.marks('u').flatMap(([at, size]) => span(at, size)));
    return !units(row.text).some((sign, i) => /[\w"]/.test(sign) && !quiet.has(i) && row.classes[i] !== 'comment');
  }

  function wordFor(text, at, word) {
    const space = /[\w)\]"]/.test(text[at - 1] || ' ') ? ' ' : '';
    return `${space}<b class="logic-word">${escapeHtml(word)}</b>${word === 'not' ? ' ' : ''}`;
  }

  function closureSign(text, at, word) {
    if (/^\w/.test(word)) return `<i class="small-word">${escapeHtml(word)}</i> `;
    if (word === '(') return word;
    if (word === '→' && text[at + 1] === '|') return SIGNS['>'];
    return escapeHtml(word).replace('→', SIGNS[':']).replace(') <b', ')<b');
  }

  // The words for the operators, and the parts of a path that do not show.
  function shorten(row) {
    const { text } = row;
    const parts = { hide: [], swap: new Map(), before: new Map() };
    const drop = (at, size) => parts.hide.push(...span(at, size));
    const spaceAt = at => text[at] === ' ' ? 1 : 0;
    const longPath = row.marks('q').some(([at, size]) => someTouched(row, at, size));
    const showQuiet = onlyQuiet(row);
    const work = {
      w(at, size, word) {
        parts.swap.set(at, wordFor(text, at, word));
        drop(at + 1, size - 1);
      },
      W(at, size, word) {
        if (word) parts.swap.set(at, closureSign(text, at, word));
        else drop(at, size + (/\w/.test(text[at]) ? spaceAt(at + size) : 0));
      },
      u(at, size) {
        if (showQuiet || someTouched(row, at, size)) return;
        drop(at, size + ((text[at - 1] || ' ') === ' ' ? spaceAt(at + size) : 0));
      },
      K(at, size, type) {
        parts.swap.set(at, ` <i class="small-word">as</i> <span class="type">${escapeHtml(type)}</span>`);
      },
      P(at, size, path) {
        if (!longPath) parts.before.set(at, `<i class="full-path" data-path="${escapeHtml(path)}"></i>`);
      },
      q(at, size) {
        if (longPath) return;
        drop(at, size + spaceAt(at + size));
        if (text.slice(at, at + size) === 'as' && spaceAt(at - 1)) drop(at - 1, 1);
      },
    };
    row.signs.forEach(([at, size, sign, more]) => work[sign]?.(at, size, more));
    return parts;
  }

  // The code of an argument, for its place in the format string.
  function argument(row, pieces) {
    const texts = pieces.map(([k, from, to]) => {
      const source = row.list[k];
      const { hide, swap } = shorten(source);
      const outside = span(0, source.text.length).filter(i => i < from || i >= to);
      return color(source, { hide: new Set([...hide, ...outside]), swap }).replace(/<(\w+)[^>]*><\/\1>/g, '');
    });
    return `<span class="argument">${graph.lines.flowing(texts)}</span>`;
  }

  function read(row) {
    const { hide, swap, before } = shorten(row);
    const paint = new Map();
    const drop = (at, size) => hide.push(...span(at, size));
    const smallChange = at => row.touched.has(at) && SMALL_CHANGE.test(row.touched.get(at));
    const isLet = sign => sign === 'l' || sign === '=';
    const keepLet = row.signs.some(([at, , sign]) => isLet(sign) && smallChange(at));
    row.signs.forEach(([at, size, sign, pieces]) => {
      // The word `return` shows when it leaves an inner function with no box.
      const isInner = sign === 'r' && row.innerReturn;
      if (NO_WORK.includes(sign) || isInner || smallChange(at) || keepLet && isLet(sign)) return;
      const space = row.text[at + size] === ' ' && 'lr'.includes(sign) ? 1 : 0;
      if (sign === 'm') span(at, size).forEach(i => paint.set(i, 'call-name'));
      else if (sign === 's') span(at, size).forEach(i => paint.set(i, 'case-end'));
      else if (sign === '=' || sign === ':') swap.set(at, SIGNS[sign]);
      else if (SIGNS[sign]) {
        swap.set(at, SIGNS[sign]);
        drop(at + 1, size - 1 + space);
      } else if (sign === 'f') {
        before.set(at, argument(row, pieces));
        drop(at, size);
      } else drop(at, size + space);
    });
    return { hide, swap, paint, before };
  }

  // The parts of a row stay the same after the first call.
  function signsOf(row) {
    row.parts ||= read(row);
    return row.parts;
  }

  // The characters of a row that do not show because the title has the name.
  function titled(row) {
    const names = row.nameInTitle ? row.marks('n') : [];
    const brackets = row.bareArguments ? row.marks('p') : [];
    return [...names, ...brackets].flatMap(([at, size]) => span(at, size));
  }

  // Let the title show the name in place of the head rows. The head stays in the text when it has the
  // only change of the item, because the name in the title has no color.
  function nameToTitle(head, rows, names) {
    head.forEach(row => Object.assign(row, names));
    const isSaid = row => {
      const name = new Set(titled(row));
      return row.isChange && units(row.text).some((sign, i) => /[\w"']/.test(sign) && !name.has(i));
    };
    if (!head.some(row => row.isChange) || rows.some(isSaid)) return;
    head.forEach(row => Object.assign(row, { nameInTitle: false, bareArguments: false }));
  }

  graph.signs = { signsOf, titled, nameToTitle };
})(SemillaGraph);
