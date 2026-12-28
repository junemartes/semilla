// The checks that hold for the data of each change. They run in the page, and each one gives a
// list of problems. They read the rows of the data, not the parts that the page makes from them.
'use strict';

globalThis.GraphChecks = (graph => {
  const { KIND } = graph.rows;
  const { VIEW } = graph.body;
  // The words that the page can show as a sign.
  const SIGN_WORDS = /^(let|else|match|switch|select|return|fn|function|def|func|λ)$/;
  // The signs of the syntax tree with a text that the reader does not see.
  const HIDDEN_SIGNS = 'taDvgf';
  const card = () => document.querySelector('.card');
  const all = (root, selector) => [...root.querySelectorAll(selector)];
  const wordsOf = text => text.match(/[\p{L}\p{N}_]+/gu) || [];
  // The view shows `elif` as `if`, with the word `no` before it.
  const codeWords = text => wordsOf(text).filter(word => !SIGN_WORDS.test(word)).map(word => word === 'elif' ? 'if' : word);
  const COLORS = ['same', 'added', 'removed', 'moved'];
  const colorOf = element => COLORS.find(name => element.closest(`.line.${name}`)) || 'same';

  function parse(html) {
    const box = document.createElement('div');
    box.innerHTML = html;
    return box;
  }

  // The first place where two lists differ, or null. Two words with no space between them are equal
  // to one word: a hidden point can leave no space.
  function difference(expected, shown) {
    if (expected.join('') === shown.join('')) return null;
    const at = expected.findIndex((word, k) => word !== shown[k]);
    const from = Math.max(0, (at < 0 ? expected.length : at) - 2);
    return `${expected.slice(from, from + 6).join(' ')} / ${shown.slice(from, from + 6).join(' ')}`;
  }

  // The first words that a list does not have, or null. The definition of a type has its own order.
  function without(expected, shown) {
    const rest = [...shown];
    const lost = expected.filter(word => !rest.includes(word) || !rest.splice(rest.indexOf(word), 1));
    return lost.length ? lost.slice(0, 6).join(' ') : null;
  }

  // The part of a text from the first letter that the other text does not have at its place, or null.
  function missing(letters, other) {
    let at = 0;
    const place = [...letters].findIndex(letter => {
      at = other.indexOf(letter, at) + 1;
      return !at;
    });
    return place < 0 ? null : letters.slice(Math.max(0, place - 10), place + 20);
  }

  // ---------- the text that a card must show ----------
  const isComment = (row, k) => row.classes[k] === 'comment';

  // The positions of a row with a change.
  function changed(row) {
    const places = new Set();
    let at = 0;
    row.html.split(/(<ins>.*?<\/ins>|<del>.*?<\/del>)/).forEach(part => {
      const size = graph.text.plainText(part).length;
      if (/^<(ins|del)>/.test(part)) graph.text.span(at, size).forEach(k => places.add(k));
      at += size;
    });
    return places;
  }

  // The code of a row with the words that the signs of the syntax tree put into it.
  function codeOf(row) {
    const touched = changed(row);
    const { signs } = row;
    const quiet = signs.filter(([, , sign]) => sign === 'u').flatMap(([at, size]) => graph.text.span(at, size));
    const isLoud = (letter, k) => /[\w"]/.test(letter) && !quiet.includes(k) && !isComment(row, k);
    const onlyQuiet = row.isChange && !graph.text.units(row.text).some(isLoud);
    const isTouched = (at, size) => graph.text.span(at, size).some(k => touched.has(k));
    const fullPath = signs.some(([at, size, sign]) => sign === 'q' && isTouched(at, size));
    const isHidden = ([at, size, sign]) => HIDDEN_SIGNS.includes(sign) || sign === 'n' && row.nameInTitle ||
      sign === 'q' && !fullPath || sign === 'u' && !onlyQuiet && !isTouched(at, size);
    const text = graph.text.units(row.text).map((letter, k) => isComment(row, k) ? ' ' : letter);
    const put = (at, size, word) => graph.text.span(at, size).forEach(k => { text[k] = k === at ? ` ${word} ` : ''; });
    signs.filter(([, , sign]) => /[wW]/.test(sign)).forEach(([at, size, , word]) => put(at, size, word));
    signs.filter(([, , sign]) => sign === 'K').forEach(([at, size, , word]) => put(at, size, `as ${word}`));
    signs.filter(isHidden).forEach(([at, size]) => put(at, size, ''));
    return text.join('');
  }

  const commentOf = row => graph.text.units(row.text).filter((sign, k) => isComment(row, k)).join('')
    .replace(/^\s*(\/\/[/!]?|\/\*[*!]?|\*(?!\/)|#)/, '');

  const lettersOf = text => (text.match(/[\p{L}\p{N}]+/gu) || []).join('');

  const isAfterBracket = row => /^\s*[)\]}]+[;,]?\s*\/\//.test(row.text);

  // The letters of a comment. `quiet` leaves out the parts that the text can hide: the target of a
  // link, a tag, a sign of HTML, the language of an example, a hidden line of an example, and a
  // comment after a closing bracket.
  function noteLetters(rows, quiet) {
    let text = rows.filter(row => !quiet || !isAfterBracket(row)).map(commentOf).join('\n');
    if (quiet) {
      text = text
        .replace(/^\s*(`{3,}|~{3,}).*$/gm, '')
        .replace(/^\s*#( .*)?$/gm, line => /^\s*# [A-Z]/.test(line) ? line : '')
        .replace(/^\s*\[[^\]]+\]:.*$/gm, '')
        .replace(/\]\((?:[^()]|\([^)]*\))*\)|\]\[[^\]]*\]/g, ']')
        .replace(/<\/?[a-z][^>]*>|&#?\w+;/gi, '');
    }
    return lettersOf(text);
  }

  // The text of a row, without the arguments that go into a format string. The layout separates
  // the name of a call and the target of a link from the text before it.
  function lineText(line) {
    const copy = line.cloneNode(true);
    all(copy, '.argument,.comment').forEach(part => part.remove());
    all(copy, '.call-name,.md-target').forEach(part => part.before(' '));
    return copy.textContent;
  }

  // The comments of a card: the open ones, the ones in the code, and the ones behind a question mark.
  // The open comment of a function is above its arguments in the code.
  function shownNotes(root) {
    const isLater = element => !element.closest('.docs');
    return all(root, '.prose .line,.note-gap .line,.line .comment,[data-note]')
      .filter(element => !element.closest('.move,.preview'))
      .sort((a, b) => isLater(a) - isLater(b))
      .filter(element => !element.matches('.comment') || !element.closest('.prose,.note-gap'))
      .flatMap(element => element.dataset.note === undefined ? [element]
        : all(parse(graph.notes.textOf(element.dataset.note)), '.line'));
  }

  // Each word of the code shows one time, in the same order, and with the color of its row.
  function checkWords(member) {
    const { rows, flow } = member.content;
    if (!rows || !flow && !graph.body.isReadable(member) || member.isLibrary) return [];
    const root = card();
    const isType = graph.shape.isType(member);
    const lines = all(root, '.line').filter(line => !line.closest('.move,.prose,.note-gap,.note,.outside'));
    const moves = movesOf(member).filter(({ box }) => box).flatMap(({ box, rows }) =>
      compareWords(rows, all(box, '.line'), all(box, '.line .comment'), COLORS, difference));
    // The text of a trait leaves out the bodies with no change.
    return [...moves, ...compareWords(rows.filter(row => row.isCode), lines, shownNotes(root),
      isType ? COLORS.slice(1) : COLORS, isType ? without : difference)];
  }

  // The moves of a card: the part of the card, and the rows that it has.
  function movesOf(member) {
    return member.content.rows.filter(row => row.kind === KIND.move).map(({ move }) => ({
      move,
      box: card().querySelector(`.move [data-move="${move}"]`)?.closest('.move'),
      rows: graph.project.moves[move].endsFor(member)[0].rows,
    }));
  }

  // The words of the rows of each color are the words of the lines and of the comments that show.
  function compareWords(rows, lines, notes, colors, compare) {
    return colors.flatMap(color => {
      const side = rows.filter(row => row.kindName === color);
      const code = compare(side.flatMap(row => codeWords(codeOf(row))),
        lines.filter(line => colorOf(line) === color).flatMap(line => codeWords(lineText(line))));
      const said = notes.filter(note => colorOf(note) === color).map(note => lettersOf(note.textContent)).join('');
      const lost = missing(noteLetters(side, true), said);
      const extra = missing(said, noteLetters(side, false));
      return [
        code && `the ${color} code differs: ${code}`,
        lost && `the ${color} comment loses ${lost}`,
        extra && `the ${color} comment gets ${extra}`,
      ].filter(Boolean);
    });
  }

  // The pairs of brackets of one side: the rows of the start and of the end, and the text before.
  function pairsOf(rows) {
    const pairs = [];
    let open = [];
    let before = '';
    rows.forEach(row => {
      graph.text.units(row.text).forEach((sign, k) => {
        if (row.classes[k]) return;
        if ('([{'.includes(sign)) open.push({ sign, start: row, before });
        if (!')]}'.includes(sign)) return;
        const top = open.pop();
        if (top && '([{'.indexOf(top.sign) === ')]}'.indexOf(sign)) pairs.push({ ...top, end: row });
        else open = [];
      });
      before = row.text.trim() || before;
    });
    return pairs;
  }

  // A changed row with only brackets is a change of the block when the other end has no change, or
  // when the block has no word at its start. Then the flow view shows one of the brackets.
  function checkBlocks(member) {
    const { rows, flow } = member.content;
    if (!flow && !graph.shape.isType(member) || member.isLibrary) return [];
    const isBare = row => row.isChange && !changed(row).size && !/[\p{L}\p{N}_"']/u.test(row.text);
    const isMoved = ({ sign, start, end, before }) => sign === '{' &&
      (isBare(end) && start.kind !== end.kind || isBare(start) && /(^|[;{}])$/.test(before));
    const code = rows.filter(row => row.isCode);
    const sides = ['added', 'removed'].map(name => code.filter(row => row.kindName !== name));
    const moved = sides.flatMap(pairsOf).filter(isMoved);
    const lines = all(card(), '.line.added,.line.removed');
    const shown = lines.some(line => line.matches('.outside') || /[)\]}]/.test(line.textContent));
    return moved.length && !shown ? [`a block has another end, and nothing shows it: ${moved[0].end.text}`] : [];
  }

  // The view of the code shows each row as it is.
  function checkCode(member) {
    const { rows } = member.content;
    if (!rows) return [];
    const shown = all(card(), '.body .line').map(line => `${line.classList[1]} ${line.textContent.trimEnd()}`);
    const moves = movesOf(member);
    const written = rows.flatMap(row => row.kind === KIND.move ? moves.shift().rows : [row])
      .map(row => `${row.kindName} ${parse(row.html).textContent.trimEnd()}`);
    const problem = difference(written, shown);
    return problem ? [`the rows of the code differ: ${problem}`] : [];
  }

  // Each change shows: its words, the color of its rows, and its moves.
  function checkChanges(member) {
    const { rows } = member.content;
    if (!member.changed) return [];
    const problems = [];
    const root = card();
    const parts = [root, ...all(root, '[data-note]').map(({ dataset }) => parse(graph.notes.textOf(dataset.note)))];
    const marked = parts.flatMap(part => all(part, 'ins,del')).flatMap(part => wordsOf(part.textContent));
    rows.filter(row => row.isCode).forEach(row => {
      const words = all(parse(row.html), 'ins,del').flatMap(part => codeWords(part.textContent));
      const hidden = words.find(word => !marked.includes(word) && !(word === 'pub' && marked.includes('public')));
      if (hidden) problems.push(`the change of ${hidden} is hidden`);
    });
    const isSaid = rows.some(row => row.isChange && wordsOf(row.text).length);
    if (isSaid && !root.querySelector('.added,.removed')) problems.push('no change shows');
    movesOf(member).filter(({ box }) => !box).forEach(({ move }) => problems.push(`the move ${move} does not show`));
    return [...problems, ...checkPairs(root)];
  }

  // The removed rows and the added rows of one place never read the same.
  function checkPairs(root) {
    const lines = all(root, '.line').filter(line => !line.closest('.move,.preview'));
    const problems = [];
    let old = '';
    let now = '';
    const end = () => {
      if (old && old === now) problems.push(`a change reads the same: ${old.slice(0, 60)}`);
      old = '';
      now = '';
    };
    lines.forEach(line => {
      const text = line.textContent.replace(/\s/g, '');
      if (line.matches('.removed')) {
        if (now) end();
        old += text;
      } else if (line.matches('.added')) now += text;
      else end();
    });
    end();
    return problems;
  }

  // ---------- the layout ----------
  // The place of a point of a picture. WebKit leaves the scale of the camera out of `getScreenCTM`.
  function onScreen(picture, { x, y }) {
    const { left, top } = picture.getBoundingClientRect();
    const { scale } = graph.camera.camera;
    return { x: left + x * scale, y: top + y * scale };
  }
  const FRAMES = '.card,.neighbour,.box,.decision,.way,.member,.definition,.chip,.caption,.move,.joined,.ring';

  function textBoxes(element) {
    const range = document.createRange();
    range.selectNodeContents(element);
    return [...range.getClientRects()].filter(box => box.width > 1);
  }

  // No text goes out of its box, and no box goes out of the screen.
  function checkFrames() {
    const problems = [];
    const layer = document.querySelector('#focus');
    all(layer, FRAMES).forEach(frame => {
      const { left, right } = frame.getBoundingClientRect();
      if (left < -1 || right > innerWidth + 1) problems.push(`.${frame.className} is out of the screen`);
      const isOut = box => box.left < left - 1 || box.right > right + 1;
      const texts = all(frame, '*').filter(element => element.firstChild?.nodeType === Node.TEXT_NODE);
      const out = texts.find(element => textBoxes(element).some(isOut));
      if (out) problems.push(`a text is out of .${frame.className}: ${out.textContent.slice(0, 40)}`);
    });
    return problems;
  }

  const middle = box => box.top + box.height / 2;
  const leavesFunction = word => {
    const closure = word.closest('.each,.closure,.local');
    return graph.arrows.isReturn(word) && !word.closest('.move,[data-inner]') && !closure?.matches('.each');
  };

  // Each `return` has one arrow, which starts at its line and ends out of its box.
  function checkReturns(scale) {
    const picture = card().querySelector('.return-arrows');
    if (!picture) return [];
    const words = all(card(), '.flow .line .keyword,.flow .line .return-sign').filter(leavesFunction);
    const heads = all(picture, 'polygon');
    if (heads.length !== words.length) return [`${heads.length} arrows for ${words.length} returns`];
    return words.filter((word, k) => {
      const head = heads[k].getBoundingClientRect();
      const frame = word.closest('.closure,.local') || card().querySelector('.whole');
      return Math.abs(middle(head) - middle(word.getBoundingClientRect())) > 2 * scale ||
        head.right < frame.getBoundingClientRect().right + 3 * scale ||
        head.right > card().getBoundingClientRect().right;
    }).map(word => `the arrow of a return is at a wrong place: ${word.closest('.line').textContent}`);
  }

  // The ends of the arrows of a picture, on the screen.
  const headsOf = picture => all(picture, 'polygon').map(({ points }) => onScreen(picture, points[0]));

  // An arrow goes back to the head of the loop, and an arrow for `break` goes to the box after it.
  function checkHeads(loop, exits, scale) {
    const heads = headsOf(loop.querySelector(':scope>svg'));
    const box = loop.getBoundingClientRect();
    const next = loop.parentNode.matches('.flow') && loop.nextElementSibling;
    const end = next ? next.getBoundingClientRect().top : box.bottom;
    const isAt = y => heads.some(head => Math.abs(head.y - y) < 2 * scale);
    const goesOut = exits.some(word => word.textContent === 'break');
    const top = loop.querySelector(':scope>.head,:scope .call-name').getBoundingClientRect();
    const comesBack = loop.matches('.leaves') || isAt(loop.matches('.ring') ? middle(top) : top.bottom);
    return [
      goesOut && !isAt(end) && 'the arrow of a break does not end at the next box',
      !comesBack && 'no arrow goes back to the head of a loop',
    ].filter(Boolean);
  }

  // The lines of a loop: one for each `break` and `continue`, and one back to the top.
  function checkLoop(loop, scale) {
    const picture = loop.querySelector(':scope>svg');
    const path = picture.querySelector('path');
    const isExit = word => /^(break|continue)$/.test(word.textContent) && word.closest('.loop') === loop;
    const hasLabel = word => /(break|continue) +['\w$]/.test(word.parentNode.textContent);
    const exits = all(loop, '.line .keyword').filter(word => isExit(word) && !hasLabel(word));
    const starts = (path?.getAttribute('d').match(/M/g) || []).length;
    const problems = [];
    if (starts < exits.length + (loop.matches('.leaves') ? 0 : 1)) problems.push('a line of a loop is missing');
    const box = loop.getBoundingClientRect();
    const texts = all(loop, '.line,.way-label').flatMap(textBoxes);
    const steps = path ? graph.text.span(0, Math.floor(path.getTotalLength() / 4)) : [];
    const isOnText = steps.map(k => path.getPointAtLength(k * 4)).some(point => {
      const [x, y] = [box.left + point.x * scale, box.top + point.y * scale];
      return texts.some(text => x > text.left + 1 && x < text.right - 1 && y > text.top + 3 && y < text.bottom - 3);
    });
    if (isOnText) problems.push('a line of a loop goes over the code');
    return [...problems, ...checkHeads(loop, exits, scale)];
  }

  function checkArrows() {
    const scale = card().getBoundingClientRect().width / card().offsetWidth;
    return [...checkReturns(scale), ...all(card(), '.loop').flatMap(loop => checkLoop(loop, scale))];
  }

  // ---------- the map ----------
  const isOver = (a, b) => a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1;
  const holds = (box, { x, y }, room) =>
    x > box.left - room && x < box.right + room && y > box.top - room && y < box.bottom + room;

  // The boxes of the map do not cover each other, and each text is in its box.
  function checkTiles() {
    const boxes = all(document, '.tile,.group h2,.wide-button,.chips a').map(element => ({
      text: element.textContent.slice(0, 40), box: element.getBoundingClientRect(), texts: textBoxes(element),
    }));
    const covered = boxes.filter((one, k) => boxes.slice(k + 1).some(other => isOver(one.box, other.box)));
    const isOut = (box, { left, right }) => left < box.left - 1 || right > box.right + 1;
    const wide = boxes.filter(({ box, texts }) => texts.some(text => isOut(box, text)));
    return [
      ...covered.map(({ text }) => `a box covers ${text}`),
      ...wide.map(({ text }) => `a text is too wide: ${text}`),
    ];
  }

  // Each line starts and ends at an item, and it goes through no item.
  function checkWires(board) {
    const picture = board.querySelector('svg');
    const place = point => onScreen(picture, point);
    const tiles = all(board, '.tile').map(tile => tile.getBoundingClientRect());
    const isAtEdge = point => tiles.some(box => holds(box, point, 1.5) && !holds(box, point, -1.5));
    const ends = [
      ...all(picture, 'circle').map(({ cx, cy }) => ({ x: cx.baseVal.value, y: cy.baseVal.value })),
      ...all(picture, 'polygon').map(({ points }) => points[0]),
    ];
    const isInside = path => graph.text.span(0, Math.floor(path.getTotalLength() / 4))
      .map(k => place(path.getPointAtLength(k * 4))).some(point => tiles.some(box => holds(box, point, -2)));
    return [
      ...ends.filter(point => !isAtEdge(place(point))).map(({ x, y }) => `a line ends at no item: ${x}, ${y}`),
      ...all(picture, '.wire').filter(isInside).map(() => 'a line goes through an item'),
    ];
  }

  const lookAtMap = () => [...checkTiles(), ...all(document, '.board').flatMap(checkWires)];

  // The map at the start, and with all its links and items.
  function checkMap() {
    const problems = lookAtMap();
    graph.project.regions.forEach((region, k) => { graph.state.openRegions[k] = true; });
    graph.state.showProject = true;
    all(document, '.board').forEach((board, k) => {
      graph.state.showUnchanged[k] = 'all';
      graph.map.toggleLinks(k);
    });
    return { count: all(document, '.tile').length, problems: [...problems, ...lookAtMap()] };
  }

  // ---------- the run ----------
  const settled = () => new Promise(done => requestAnimationFrame(() => setTimeout(done)));

  // Open a card and wait for it.
  async function open(at) {
    await graph.focus.show(at, { keep: 0 });
    await settled();
  }

  const nameOf = ({ id, name, file }) => `${name} (${id}, ${file.path})`;

  // Run the checks of the text on a card with all its views. No layout is necessary.
  async function checkMember(member) {
    const problems = [];
    const { state } = graph;
    for (const [view, notesOpen] of [[VIEW.read, false], [VIEW.read, true], [VIEW.code, false]]) {
      state.views[member.id] = view;
      state.notesOpen = notesOpen;
      await open({ member });
      const found = view === VIEW.code ? checkCode(member) : [...checkWords(member), ...checkBlocks(member)];
      problems.push(...found, ...checkChanges(member));
      if (view === VIEW.read && !notesOpen) problems.push(...checkFrames(), ...checkArrows());
    }
    delete state.views[member.id];
    state.notesOpen = false;
    return [...new Set(problems)].map(problem => `${nameOf(member)}: ${problem}`);
  }

  // Run the checks on the members that `chosen` accepts.
  async function checkMembers(chosen) {
    const problems = [];
    const members = graph.project.members.filter(chosen);
    for (const member of members) problems.push(...await checkMember(member));
    return { count: members.length, problems };
  }

  // Open each item. The card must show its name.
  async function checkItems(chosen) {
    const problems = [];
    const items = graph.project.items.filter(chosen);
    for (const item of items) {
      await open({ item });
      const title = card().querySelector('h2').textContent;
      if (!title.includes(item.name)) problems.push(`${item.name}: the title is ${title}`);
      problems.push(...checkFrames().map(problem => `${item.name}: ${problem}`));
    }
    return { count: items.length, problems };
  }

  // The member that gets hand-made rows: a function for rows with boxes, a type for rows with no box.
  const baseOf = flow =>
    graph.project.members.find(one => flow ? one.name === 'trim' : one.changed && one.kind === 'def');

  // Show hand-made rows as the card of a function with these boxes, or of a type when there is no box.
  // The result is the problems that the checks find.
  async function showRows(fields, flow = null) {
    const member = baseOf(flow);
    member.changed = true;
    member.text = { rows: graph.rows.read(fields, 'a.rs'), flow, types: {} };
    const problems = await checkMember(member);
    await open({ member });
    return problems;
  }

  // Show a card with only a move. `from` and `to` are the rows of its two places.
  function showMove(from, to, flow) {
    const [move] = graph.project.moves;
    [move.from.rows, move.to.rows] = [from, to].map(rows => graph.rows.read(rows, 'a.rs'));
    move.to.member = baseOf(flow);
    return showRows([[KIND.move, 0, move.id]], flow);
  }

  // The lines of some rows in the flow view, with their comments open. `part` is the start and the
  // end of the part of the last row that shows. `library` is true for the code of a library.
  function linesOf(fields, { part, library = false }) {
    const rows = graph.brackets.hidePunctuation(graph.rows.read(fields, 'a.rs'));
    if (part) rows.push(new graph.rows.Piece(rows.pop(), part[0], part[1] ?? Infinity));
    graph.state.notesOpen = true;
    return parse(graph.show.inFlow(library, () => graph.lines.rowsHtml(rows, [0, rows.length - 1])));
  }

  // The texts of the elements that a selector finds in these lines.
  function textsOf(fields, how, selector) {
    return all(linesOf(fields, how), selector).map(element => element.textContent);
  }

  return { checkMembers, checkItems, checkMap, showRows, showMove, textsOf };
})(SemillaGraph);
