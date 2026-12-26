// Markdown of a code comment. Each line keeps its place, so a changed line keeps its colour.
// `markdown(lines)` gives for each line: { block, hide, style, end }.
//   block = { kind, deep, quote, ... } is the same object for all lines of one block. Kinds: p h code table rule gap def html.
//   hide  = the characters that are only markdown signs.   style = the classes of each character: mb bold, mi italic, mc code, ms struck, ml link.
//   swap  = a character sign of HTML (`&mdash;`) at its first character.
//   gone  = the ranges with a meaning that the text does not show (the target of a link, the language of an example): a changed line shows them.
const TAG = /^<(?:\/?(a|b|br|blockquote|code|dd|del|details|div|dl|dt|em|h[1-6]|hr|i|img|kbd|li|ol|p|pre|s|small|span|strong|sub|summary|sup|table|tbody|td|th|thead|tr|u|ul|var)(?:\s[^<>]*)?\/?|!--[^]*?--)>/i;
const PATH = /^`?(?:\w+@)?[\w:]+(?:::[\w<>]+)*(?:[!()]*)(?:#[\w-]+)?`?$/, PUNCT = /[\p{P}\p{S}]/u;

function markdown(lines) {
  const out = lines.map(() => ({ hide: new Set(), style: [], gone: [], links: [], swap: new Map(), end: false })), blocks = [], defs = new Map();
  const mask = (n, a, b) => { for (let i = a; i < b; i++) out[n].hide.add(i); };
  let lists = [], open = null, fence = null, quote = 0, html = false;
  const start = (kind, more = {}) => { const b = { kind, deep: lists.length, quote, rows: [], ...more }; blocks.push(b); open = kind === 'p' ? b : null; return b; };
  const add = (b, n, a) => { b.rows.push([n, a]); out[n].block = b; out[n].from = a; mask(n, 0, a); };
  const width = s => s.match(/^ */)[0].length;
  const delimiter = s => s !== undefined && /\|/.test(s) && /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/.test(s);
  const quoted = (s, most = 9) => { const m = most ? s.match(new RegExp(`^(?: {0,3}> ?){1,${most}}`)) : null; return m ? [m[0].length, m[0].replace(/[^>]/g, '').length] : [0, 0]; };
  for (let n = 0; n < lines.length; n++) {
    const s = lines[n].replace(/\t/g, ' '); let [at, level] = quoted(s, fence?.block.quote), rest = s.slice(at);
    if (fence) {
      const inside = level === fence.block.quote && (width(rest) >= fence.base || !rest.trim()), m = rest.slice(Math.min(fence.base, width(rest))).match(/^ {0,3}(`{3,}|~{3,})\s*$/);
      if (m && inside && m[1][0] === fence.sign[0] && m[1].length >= fence.sign.length) { add(fence.block, n, s.length); out[n].bar = true; mask(n, 0, s.length); fence = null; continue; }
      if (inside) { add(fence.block, n, at + Math.min(width(rest), fence.base + fence.indent)); continue; }
      fence = null; [at, level] = quoted(s); rest = s.slice(at);
    }
    if (!rest.trim()) { const b = start('gap'); add(b, n, s.length); if (!at) quote = 0; b.quote = quote; open = null; html = false; continue; }
    if (level !== quote && !(open && !level)) { quote = level; lists = []; open = null; }
    // the lines of a list item have the indent of its text; a paragraph can also go on with less indent
    const opens = t => /^ {0,3}([-*+]|\d{1,9}[.)])( |$)|^ {0,3}(#{1,6}(\s|$)|`{3,}[^`]*$|~{3,}|>)/.test(t) || /^ {0,3}([-*_])(\s*\1){2,}\s*$/.test(t);
    let keep = 0; while (keep < lists.length && width(rest) >= lists[keep]) keep++;
    if (keep < lists.length && !(open && !opens(rest.slice(keep ? lists[keep - 1] : 0)))) { lists = lists.slice(0, keep); open = null; }
    let base = at + (keep ? lists[Math.min(keep, lists.length) - 1] || 0 : 0), marks = [];
    for (;;) {
      const t = s.slice(base), pad = width(t); let m;
      if (pad >= 4 && !open && !html) {   // an indented example; an empty line can be in it
        const gap = blocks[blocks.length - 1], last = blocks.findLast(b => b.kind !== 'gap'), same = last?.kind === 'code' && last.indented && last.deep === lists.length && !marks.length;
        const b = same ? last : start('code', { indented: true, lang: '', marks: marks.splice(0) });
        if (same && gap !== last) for (let k = last.rows[last.rows.length - 1][0] + 1; k < n; k++) { blocks.splice(blocks.indexOf(out[k].block), 1); add(last, k, Math.min(lines[k].length, base + 4)); }
        add(b, n, base + 4); break;
      }
      if (m = t.match(/^( {0,3})(`{3,})([^`]*)$|^( {0,3})(~{3,})(.*)$/)) {
        const sign = m[2] || m[5], info = (m[3] ?? m[6]).trim(), b = start('code', { lang: info, marks: marks.splice(0) }); fence = { sign, base: base - at, indent: (m[1] ?? m[4]).length, block: b };
        add(b, n, s.length); out[n].bar = true; mask(n, 0, s.length); if (info) out[n].gone.push([s.lastIndexOf(info), s.lastIndexOf(info) + info.length]); break;
      }
      if (open && open.deep === lists.length && (m = t.match(/^ {0,3}(=+|-+)\s*$/))) { open.kind = 'h'; open.level = m[1][0] === '=' ? 1 : 2; add(open, n, s.length); open = null; break; }
      if (m = t.match(/^ {0,3}(#{1,6})(?:\s+|$)/)) { const b = start('h', { level: m[1].length, marks: marks.splice(0) }); add(b, n, base + m[0].length); const tail = t.slice(m[0].length).match(/(^|\s+)#+\s*$/); if (tail) mask(n, s.length - tail[0].length, s.length); break; }
      if (/^ {0,3}([-*_])(\s*\1){2,}\s*$/.test(t)) { add(start('rule', { marks: marks.splice(0) }), n, s.length); break; }
      if ((m = t.match(/^( {0,3})([-*+]|(\d{1,9})[.)])( +|$)/)) && !(open && (m[3] && m[3] !== '1' && !lists.length || !t.slice(m[0].length).trim()))) {
        const space = m[4].length > 4 || !t.slice(m[0].length) ? 1 : m[4].length, next = base + m[1].length + m[2].length + space;
        lists.push(next - at); open = null; marks.push([base + m[1].length, m[2]]); base = next; if (base >= s.length) { add(start('p', { marks: marks.splice(0) }), n, s.length); break; } continue;
      }
      if (!open && (m = t.match(/^ {0,3}\[((?:\\.|[^\]\\])+)\]:\s*(<[^>]*>|\S+)?(\s+("[^"]*"|'[^']*'|\([^)]*\)))?\s*$/)) && m[1][0] !== '^' && (m[2] || /^\s*\S+\s*$/.test(lines[n + 1] || ''))) {
        const key = m[1].trim().toLowerCase().replace(/\s+/g, ' '), target = m[2] || lines[n + 1].trim(); if (!defs.has(key)) defs.set(key, target);
        const b = start('def'); add(b, n, s.length); out[n].gone.push([base + t.search(/\S/), s.length]); if (!m[2]) { n++; add(b, n, lines[n].length); out[n].gone.push([0, lines[n].length]); } break;
      }
      const cells = r => { const c = []; let i = r.match(/^\s*\|?/)[0].length, from = i, tick = false; for (; i < r.length; i++) { if (r[i] === '\\') i++; else if (r[i] === '`') tick = !tick; else if (r[i] === '|') { c.push([from, i]); from = i + 1; } } if (r.slice(from).trim()) c.push([from, r.length]); return c; };
      if (!open && /\|/.test(t) && delimiter(lines[n + 1]?.slice(base)) && cells(t).length === cells(lines[n + 1].slice(base)).length) {
        const b = start('table', { marks: marks.splice(0) }), put = k => { add(b, k, base); out[k].cells = cells(lines[k].slice(base)).map(([x, y]) => [x + base, y + base]); };
        put(n); n++; add(b, n, lines[n].length); out[n].bar = true;
        while (lines[n + 1]?.trim() && !opens(lines[n + 1].slice(base)) && width(lines[n + 1]) >= base) put(++n); break;
      }
      const tags = t.trim(); if (!open && tags && !(() => { let x = tags, k; while (k = x.match(TAG)) x = x.slice(k[0].length).trim(); return x; })()) { add(start('html'), n, s.length); html = true; if (!/^<!--/.test(tags)) out[n].gone.push([base, s.length]); break; }
      if (!open) start('p', { marks: marks.splice(0) }); add(open, n, base + pad); break;
    }
  }
  for (const b of blocks) if (b.kind === 'p' || b.kind === 'h') inline(b.rows.map(([n, a]) => [n, a, lines[n].length])); else if (b.kind === 'table') for (const [n] of b.rows) (out[n].cells || []).forEach(([x, y]) => inline([[n, x, y]]));
  return out;

  function inline(list) {   // the signs in the text of one block
    let text = ''; const place = [];
    for (const [n, a, b] of list) { if (text) { text += '\n'; place.push(null); } const to = a + lines[n].slice(a, b).trimEnd().length; if (/ {2}$/.test(lines[n].slice(a, b)) && list[list.length - 1][0] !== n) out[n].end = true; text += lines[n].slice(a, to); for (let i = a; i < to; i++) place.push([n, i]); }
    const drop = (a, b) => { for (let i = a; i < b; i++) if (place[i]) out[place[i][0]].hide.add(place[i][1]); };
    const paint = (a, b, c) => { for (let i = a; i < b; i++) if (place[i]) (out[place[i][0]].style[place[i][1]] ||= new Set()).add(c); };
    const lose = (a, b) => { let from = a; for (let i = a; i <= b; i++) if (i === b || !place[i]) { if (i > from) out[place[from][0]].gone.push([place[from][1], place[i - 1][1] + 1]); from = i + 1; } };
    const link = (a, b, to) => { paint(a, b, 'ml'); if (/^<?https?:\/\//.test(to)) for (let i = a; i < b; i++) if (place[i]) out[place[i][0]].links[place[i][1]] = to.replace(/^<|>$/g, ''); };
    const signs = [], brackets = []; let code = null;
    for (let i = 0; i < text.length;) {
      const ch = text[i], rest = text.slice(i); let m;
      if (ch === '\\') { if (text[i + 1] === '\n') { drop(i, i + 1); out[place[i][0]].end = true; i += 2; } else if (/[!-/:-@[-`{-~]/.test(text[i + 1] || '')) { drop(i, i + 1); i += 2; } else i++; continue; }
      if (ch === '`') {
        const run = rest.match(/^`+/)[0].length; let j = i + run, end = -1; for (const x of text.slice(j).matchAll(/`+/g)) if (x[0].length === run) { end = j + x.index; break; }
        if (end < 0) { i += run; continue; }
        const inner = text.slice(j, end), trim = /^[ \n].*[ \n]$/s.test(inner) && inner.trim() ? 1 : 0; drop(i, j + trim); drop(end - trim, end + run); paint(j + trim, end - trim, 'mc'); i = end + run; continue;
      }
      if (ch === '<') {
        if (m = rest.match(/^<([a-z][a-z0-9+.-]{1,31}:[^\s<>]*)>/i)) { drop(i, i + 1); drop(i + m[0].length - 1, i + m[0].length); link(i + 1, i + m[0].length - 1, m[1]); i += m[0].length; continue; }
        if (m = rest.match(TAG)) {
          drop(i, i + m[0].length); const name = (m[1] || '').toLowerCase(); if (name === 'br') out[place[i][0]].end ||= text[i + m[0].length] === '\n';
          if (!/^<\/?(br|p|div|code|b|i|em|strong|sup|sub|span)\s*\/?>$/i.test(m[0])) lose(i, i + m[0].length);
          if (name === 'code') { if (m[0][1] !== '/') code = i + m[0].length; else if (code !== null) { paint(code, i, 'mc'); code = null; } }
          i += m[0].length; continue;
        }
        i++; continue;
      }
      if (ch === '&' && (m = rest.match(/^&(#\d{1,7}|#x[\da-f]{1,6}|[a-z][a-z\d]*);/i))) { out[place[i][0]].swap.set(place[i][1], m[0]); drop(i + 1, i + m[0].length); i += m[0].length; continue; }
      if (ch === '[' || ch === '!' && text[i + 1] === '[') { brackets.push({ i, inner: i + (ch === '!' ? 2 : 1), signs: signs.length, image: ch === '!' }); i += ch === '!' ? 2 : 1; continue; }
      if (ch === ']') {
        const b = brackets.pop(); if (!b) { i++; continue; } if (b.dead) { i++; continue; }
        const label = text.slice(b.inner, i), key = label.trim().toLowerCase().replace(/\s+/g, ' '), after = text.slice(i + 1), free = !/[\w\])]/.test(text[b.i - 1] || ''), ticked = /^`[^`]+`$/.test(label.replace(/\n/g, ' ')); let to = null, end = i + 1, target = null;
        if (m = after.match(/^\(\s*(<[^<>\n]*>|(?:\\.|[^\s()\\]|\((?:\\.|[^\s()\\])*\))*)(\s+("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\((?:\\.|[^()\\])*\)))?\s*\)/)) { to = m[1]; end = i + 1 + m[0].length; target = [i + 2, end - 1]; }
        else if ((m = after.match(/^\[((?:\\.|[^[\]\\])*)\]/)) && (defs.has(m[1].trim().toLowerCase().replace(/\s+/g, ' ')) || !m[1] && (defs.has(key) || ticked) || m[1] && free && PATH.test(m[1]))) { to = defs.get((m[1] || label).trim().toLowerCase().replace(/\s+/g, ' ')) || m[1] || label; end = i + 1 + m[0].length; if (m[1] && !defs.has(m[1].toLowerCase())) target = [i + 2, end - 1]; }
        else if (!m && defs.has(key)) to = defs.get(key); else if (!m && free && (ticked || label.includes('::') && PATH.test(label))) to = label;
        if (to === null) { i++; continue; }
        emphasis(signs, b.signs); drop(b.i, b.inner); drop(i, end); if (target) lose(...target); link(b.inner, i, to); if (!b.image) brackets.forEach(x => { if (!x.image) x.dead = true; }); i = end; continue;
      }
      if (ch === '*' || ch === '_' || ch === '~') {
        const run = rest.match(/^(\*+|_+|~+)/)[0].length, before = text[i - 1] || ' ', next = text[i + run] || ' ', white = c => /\s/.test(c), p = c => PUNCT.test(c);
        const left = !white(next) && (!p(next) || white(before) || p(before)), right = !white(before) && (!p(before) || white(next) || p(next));
        if (ch !== '~' || run === 2) signs.push({ ch, i, n: run, all: run, can: ch !== '_' ? left : left && (!right || p(before)), ends: ch !== '_' ? right : right && (!left || p(next)) }); i += run; continue;
      }
      i++;
    }
    emphasis(signs, 0);
    function emphasis(list, from) {   // the rule of CommonMark for `*` and `_`
      for (let c = from; c < list.length; c++) {
        const y = list[c]; if (!y.ends) continue;
        for (let o = c - 1; o >= from && y.n; o--) {
          const x = list[o]; if (x.ch !== y.ch || !x.can || !x.n || (x.ends || y.can) && (x.all + y.all) % 3 === 0 && !(x.all % 3 === 0 && y.all % 3 === 0)) continue;
          const k = x.n > 1 && y.n > 1 ? 2 : 1, a = x.i + x.n - k; if (x.ch === '~' && k < 2) continue; drop(a, a + k); drop(y.i, y.i + k); paint(a + k, y.i, x.ch === '~' ? 'ms' : k === 2 ? 'mb' : 'mi');
          x.n -= k; y.n -= k; y.i += k; list.splice(o + 1, c - o - 1); c = o + 1; o++;
        }
      }
      list.length = from;
    }
  }
}
if (typeof module !== 'undefined') module.exports = { markdown };
