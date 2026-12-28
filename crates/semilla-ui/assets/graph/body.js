// The content of a card: the boxes of a function, the fields of a type, a text, or the exact code.
'use strict';

(graph => {
  const { breakable, plainText, unique, plural } = graph.text;
  const { KIND, Piece, numbersIn, headWords } = graph.rows;
  const { inFlow, showRow } = graph.show;
  const { isNote, notesHtml, buttonFor } = graph.notes;
  const { levelOf, line, rowHtml, rowsHtml } = graph.lines;
  const { hidePunctuation, boxesOf, SIDES_OF_CARD } = graph.brackets;
  const { sizeHtml, check } = graph.icons;
  const VIEW = { read: 0, code: 1, file: 2 };
  const NO_TEXT = '<div class="line note">Semilla has no text for this item.</div>';
  const DATA_FILE = /\.(html|svg|md|txt|tsv|json)$/;
  const PREVIEW_ROWS = 3;
  const FEW_MEMBERS = 9;
  const viewOf = member => graph.state.views[member.id] || VIEW.read;

  // An item with no flow has a text view, when it has a comment or a sign to replace.
  function isReadable(member) {
    const { file, content } = member;
    if (file.isRust) return true;
    return !DATA_FILE.test(file.path) && inFlow(false, () => content.rows.some(isNote));
  }

  const parametersHtml = parameters => !parameters ? '' :
    `<div class="section-title">Type parameters</div><div class="definition">${parameters}</div>`;

  // The text of an item with its comments. The comment of the item goes to the title.
  function readText(member) {
    const { rows } = member.content;
    if (member.file.isRust) hidePunctuation(rows);
    return inFlow(member.isLibrary, () => {
      const code = rows.findIndex(row => !isNote(row));
      const toTitle = !graph.state.notesOpen && member.file.isRust && member.kind !== 'other' && code > 0;
      const docs = toTitle ? rows.slice(0, code) : [];
      const html = `<div class="whole">${rowsHtml(rows, [docs.length, rows.length - 1])}</div>`;
      return { html, doc: docs.length ? buttonFor(docs) : '' };
    });
  }

  // The words of the head of a function, when the title can show them. The code shows them too when
  // one of them has a change.
  function headOf(member) {
    const { rows, flow } = member.content;
    if (!flow || viewOf(member) !== VIEW.read) return null;
    const numbers = numbersIn(flow[0]).map(k => k < rows.length ? k : flow[3][k - rows.length][0]);
    const head = unique(numbers).map(k => rows[k]).filter(row => row.kind !== KIND.note);
    const words = headWords(head);
    if (!words.length) {
      const moved = graph.moves.headOf(member);
      return moved.length ? moved : null;
    }
    if (words.some(([, tag]) => tag)) return words;
    const isTouched = head.some(row => row.marks('p').some(([at]) => row.touched.has(at)));
    graph.signs.nameToTitle(head, rows, { nameInTitle: true, bareArguments: !isTouched });
    return words;
  }

  // A link to the exact code for the changed ends of blocks that have no place in the view.
  function endsHtml(member, ends) {
    return [KIND.added, KIND.removed].map(kind => {
      const rows = ends.filter(row => row.kind === kind);
      if (!rows.length) return '';
      return `<a class="outside line ${rows[0].kindName}" data-act="view" data-view="${VIEW.code}" ` +
        `data-key="${member.id}">${plural(rows.length, 'changed block end')} in the code</a>`;
    }).join('');
  }

  function readShape(member) {
    const shape = graph.shape.shapeOf(member);
    return { ...shape, html: shape.html + endsHtml(member, member.content.rows.filter(row => row.isBlockEnd)) };
  }

  // The boxes of a function. The numbers after the last row are the parts of rows.
  class FunctionBody {
    constructor(member) {
      const { rows, flow: [head, boxes, inner, pieces] } = member.content;
      Object.assign(this, { member, head, boxes });
      const boxOf = boxesOf(boxes, rows.length, pieces);
      inner.forEach(k => { rows[k].innerReturn = true; });
      hidePunctuation(rows, SIDES_OF_CARD, boxOf);
      const inHead = new Set(numbersIn(head));
      this.outside = rows.filter((row, k) => row.isBlockEnd && !boxOf(k) && !inHead.has(k));
      this.rows = rows.concat(pieces.map(([k, from, to]) =>
        new Piece(rows[k], from, to >= rows[k].text.length ? Infinity : to)));
    }

    read() {
      return inFlow(this.member.isLibrary, () => this.readHead());
    }

    readHead() {
      const { rows } = this;
      const entry = numbersIn(this.head);
      const first = entry.findIndex(k => !isNote(rows[k]));
      const docs = entry.slice(0, first).map(k => rows[k]);
      const code = entry.slice(first);
      const move = code.findIndex(k => rows[k].kind === KIND.move);
      const isPlain = move < 0;
      const rangesOf = numbers => numbers.flatMap(k => [k, k]);
      // Moved code below the signature is in the body.
      const boxes = isPlain ? this.boxes : [['b', rangesOf(code.slice(move)), 0], ...this.boxes];
      const signature = rowsHtml(rows, rangesOf(isPlain ? code : code.slice(0, move)));
      const { notesOpen } = graph.state;
      const open = notesOpen && docs.length ? `<div class="box docs">${notesHtml(docs, docs[0].indent)}</div>` : '';
      const doc = !notesOpen && docs.length ? buttonFor(docs) : '';
      const flow = inFlow(false, () => graph.flow.flowHtml(boxes, rows, open));
      return {
        html: `<div class="whole">${flow}<svg class="return-arrows"></svg></div>${endsHtml(this.member, this.outside)}`,
        signature: plainText(signature).trim() || signature.includes('<button') ? signature : '',
        doc,
      };
    }
  }

  // The content of the card of a member:
  //   html        the body
  //   isCode      the body has no boxes around it
  //   signature   the arguments and the result, which stay above the body
  //   doc         the comment of the item, for the title
  function memberBody(member) {
    const { rows, flow } = member.content;
    if (!rows) return { html: NO_TEXT, isCode: true };
    if (viewOf(member) !== VIEW.read || !flow && !isReadable(member)) {
      return { html: rows.map(row => rowHtml(row, 0)).join(''), isCode: true };
    }
    if (graph.shape.isType(member)) {
      const { parameters, html, derives, doc } = readShape(member);
      return { html: parametersHtml(parameters) + html + graph.shape.traitsHtml(member.item, derives), doc };
    }
    return flow ? new FunctionBody(member).read() : { ...readText(member), isCode: true };
  }

  // The first changed lines of an item, below its name.
  function previewHtml(member) {
    const { rows } = member.content;
    if (member.file.isRust) hidePunctuation(rows);
    return inFlow(false, () => {
      const changed = rows.filter(row => row.isChange);
      const show = row => showRow(row, { withName: true });
      const code = changed.filter(row => !isNote(row) && show(row).some);
      const hasNote = changed.some(isNote);
      if (!code.length && !hasNote) return '';
      const first = code.slice(0, PREVIEW_ROWS);
      const base = levelOf(first);
      const lines = first.map(row => line(row, base, show(row).html.replace(/<\/?a[^>]*>/g, '')));
      const more = code.length - PREVIEW_ROWS;
      const rest = more > 0 ? `+ ${more} more ${more > 1 ? 'lines' : 'line'}` : '';
      const note = hasNote ? `${rest ? ', ' : code.length ? '+ ' : ''}a changed comment` : '';
      return `<div class="preview">${lines.join('')}${rest || note ? `<small>${rest}${note}</small>` : ''}</div>`;
    });
  }

  function memberLink(member) {
    const seen = graph.marks.has(member);
    const change = member.changed;
    return `<a class="member${seen ? ' seen' : ''}" data-go="${member.id}"><b>${breakable(member.title)}</b>` +
      `${change ? sizeHtml(member.diff, true) : ''}${seen ? check : ''}${change ? previewHtml(member) : ''}</a>`;
  }

  // The card of an item: its definition, its changed members, and the others.
  class ItemBody {
    constructor(item) {
      this.item = item;
      this.definition = item.definition;
      const others = item.members.filter(member => member !== this.definition);
      this.changed = others.filter(member => member.changed);
      this.others = others.filter(member => !member.changed && !member.trait);
    }

    read() {
      const { item, definition } = this;
      const shape = this.readDefinition();
      const isFirst = Boolean(definition?.changed);
      const block = shape.html ? this.definitionHtml(shape) : '';
      const list = this.changed.map(memberLink).join('');
      const changed = list ? `<div class="section-title">Changed</div>${list}` : '';
      const hasTraits = shape.html && viewOf(definition) === VIEW.read;
      const traits = hasTraits ? graph.shape.traitsHtml(item, shape.derives || '') : '';
      const html = (isFirst ? block + changed : changed + block) + traits + this.othersHtml(shape.shownIds, isFirst);
      return { html, doc: shape.doc };
    }

    readDefinition() {
      const { definition } = this;
      const { rows } = definition?.content || {};
      if (!rows) return {};
      if (viewOf(definition) !== VIEW.read) {
        return { html: `<div class="definition">${rows.map(row => rowHtml(row, 0)).join('')}</div>` };
      }
      if (graph.shape.isType(definition)) return { ...readShape(definition), isShape: true };
      const { html, doc } = readText(definition);
      return { html: `<div class="definition">${html}</div>`, doc };
    }

    definitionHtml({ html, parameters, isShape }) {
      const { item, definition } = this;
      const word = !isShape ? 'Definition' : { enum: 'Variants', trait: 'Methods' }[item.kind] || 'Fields';
      const state = definition.changed || item.isLibrary ? '' : ' <small>no change</small>';
      return `${parametersHtml(parameters)}<div class="section-title">${word}${state}</div>${html}`;
    }

    othersHtml(shownIds, isFirst) {
      const { item } = this;
      const rest = this.others.filter(member => !shownIds?.has(member.id));
      if (!rest.length) return '';
      const isOpen = graph.state.allMembers[item.id] || !this.changed.length && rest.length < FEW_MEMBERS;
      const word = rest.every(member => member.kind === 'fn') ? 'Methods' : 'Items';
      const state = item.isLibrary ? ' <small>the ones that the code uses</small>'
        : this.changed.length || isFirst ? ' <small>no change</small>' : '';
      const list = isOpen ? rest.map(memberLink).join('')
        : `<a class="member" data-act="all-members" data-owner="${item.id}"><b>Show ${rest.length}</b></a>`;
      return `<div class="section-title">${word}${state}</div>${list}`;
    }
  }

  // The full file. Each row has its line number. A removed line has no number.
  function fileHtml(file) {
    let number = 0;
    return graph.project.sources.get(file.id).map(row => {
      const own = row.kind === KIND.removed ? '' : ++number;
      return line(row, 0, showRow(row).html || ' ').replace('<div', `<div data-line="${own}"`);
    }).join('');
  }

  graph.body = {
    VIEW, isReadable, headOf, memberBody, fileHtml,
    itemBody: item => new ItemBody(item).read(),
  };
})(SemillaGraph);
