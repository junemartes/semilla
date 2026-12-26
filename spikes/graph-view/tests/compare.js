// Runs in the page. Compares the rows of an item with all that its card shows: the title, the signature, the body and the hidden comments.
// `lines` = the shown rows, `asks` = the question marks. Returns the list of the problems.
// The text that a comment shows, from `markdown` in md.js, which mdref.js compares with another reader: row -> text.
window.shownNotes = rows => {
  const out = new Map(), plain = r => plainText(r[2]), sign = r => (plain(r).match(/^\s*(\/\/[/!]?)[ \t]?/) || [])[1];
  const text = (r, from, m, first) => {   // the characters that stay in one row
    const s = plain(r).slice(from), own = touched(r), now = r[0] === 1 || r[0] === 2, near = ([p, q]) => [...own.keys()].some(i => i - from >= p && i - from < q), rust = m.block.kind === 'code' && !m.bar && /^((rust|no_run|ignore.*|should_panic|compile_fail|test_harness|custom|edition\d+|standalone\w*|E\d{4}|\{.*)([\s,]+|$))*$/.test(m.block.lang);
    if (rust && first !== undefined && !now && /^\s*#(\s|$)/.test(s.slice(m.from))) return '';
    let t = ''; for (let i = 0; i < s.length; i++) if (!m.hide.has(i) || own.has(from + i) || now && m.gone.some(g => i >= g[0] && i < g[1] && (!own.size || near(g)))) t += m.swap.has(i) ? new DOMParser().parseFromString(m.swap.get(i), 'text/html').body.textContent : s[i];
    if (rust && first !== undefined) t = t.replace(/^(\s*#)#/, '$1');
    const lead = first && m.block.marks?.map(x => x[1]).filter(x => /\d/.test(x)).join(' '); return (lead && !(now && m.block.marks.some(x => own.has(from + x[0]))) ? lead + ' ' : '') + t;
  };
  let run = []; const end = () => {
    for (const old of [false, true]) { const side = run.filter(r => r[0] !== (old ? 1 : 2)), sets = []; let last = null; for (const r of side) { const s = sign(r); let g = s === '//' ? last?.s === s && last : sets.find(x => x.s === s); if (!g) sets.push(g = { s, rows: [] }); g.rows.push(r); last = g; }
      for (const { s, rows } of sets) { const from = r => plain(r).match(/^\s*\/\/[/!]?[ \t]?/)[0].length, seen = new Set(); markdown(rows.map(r => plain(r).slice(from(r)))).forEach((m, n) => { const first = !seen.has(m.block); seen.add(m.block); if ((rows[n][0] === 2) === old) out.set(rows[n], text(rows[n], from(rows[n]), m, s === '//' ? (first && !/code/.test(m.block.kind) ? true : undefined) : first)); }); } } run = []; };
  for (const r of rows) { if (r[0] !== 3 && r[0] !== 5 && starts.has(r) && sign(r) && lex(plain(r), ...starts.get(r))[0][plain(r).search(/\S/)] === 'cm') { run.push(r); continue; } end();
    if (r[0] === 3 || r[0] === 5 || !starts.has(r)) continue; const s = plain(r), cls = lex(s, ...starts.get(r))[0]; if (cls[cls.length - 1] !== 'cm') continue;   // a comment after the code
    const at = cls.findLastIndex(c => c !== 'cm' && c !== undefined) + 1, start = at + s.slice(at).search(/\S/), from = start + (s.slice(start).match(/^\/\/[/!]?[ \t]?/) || [''])[0].length; if (from === start || !s.slice(0, at).trim()) continue;
    const m = markdown([s.slice(from)])[0]; out.set(r, { from, text: text(r, from, m, m.block.marks?.length ? true : undefined) }); }
  end(); return out;
};
window.compare = (m, lines, asks, read, rust, out) => {
  lines = [...lines].sort((a, b) => !!b.closest('.docs') - !!a.closest('.docs'));   // the comment of the function is above its signature in the code
  const bad = [], t = document.createElement('i'), plain = h => { t.innerHTML = h; return t.textContent; }, tick = s => s.replace(/`/g, '');
  const words = s => (s.match(/[\p{L}\p{N}_]+/gu) || []).filter(w => !read || !/^(let|else|match|return|fn|λ)$/.test(w));
  const without = (e, sel) => { if (!e.querySelector(sel)) return e.textContent; const c = e.cloneNode(true); c.querySelectorAll(sel).forEach(x => x.remove()); return c.textContent; };
  const fresh = r => [...r[2].matchAll(/<(ins|del)>(.*?)<\/\1>/g)].flatMap(x => { const a = plain(r[2].slice(0, x.index)).length; return [...plain(x[2])].map((_, i) => a + i); });
  const drop = (r, signs, end) => { let s = plain(r[2]).slice(0, end); if (!read) return s; const list = [...(r[3] || [])].sort((a, b) => b[0] - a[0]), now = list.some(x => 'qu'.includes(x[2])) ? fresh(r) : [], calm = new Set(list.flatMap(([at, n, sign]) => sign === 'u' ? [...Array(n).keys()].map(i => at + i) : [])), alone = (r[0] === 1 || r[0] === 2) && ![...plain(r[2])].some((c, i) => /[\w"]/.test(c) && !calm.has(i)), full = list.some(([at, n, sign]) => sign === 'q' && now.some(i => i >= at && i < at + n)); if (full) out.paths = (out.paths || 0) + 1;
    for (const [at, n, sign, word] of list) if (sign === 'w' || sign === 'W') { if (at < s.length) { s = s.slice(0, at) + ' ' + word + ' ' + s.slice(at + n); out.logic = (out.logic || 0) + 1; } } else if (sign === 'K') { if (at < s.length) s = s.slice(0, at) + ' as ' + word + ' ' + s.slice(at + n); } else if (sign === 'u') { if (at < s.length && !alone && !now.some(i => i >= at && i < at + n)) { s = s.slice(0, at) + ' '.repeat(n) + s.slice(at + n); out.calm = (out.calm || 0) + 1; } } else if (sign === 'q' && full) continue; else if (at < s.length && signs.includes(sign)) s = s.slice(0, at) + ' '.repeat(n) + s.slice(at + n); return s; };
  const all = app.content(m)[0], shape = read && shaped(m, all); let depth = 0, lead = true;   // the attributes above a library item are only in the Code view
  const rows = all.filter(r => { if (r[0] === 5) return false; if ((r[3] || []).some(x => x[2] === 'D')) return true; if (!read || !far(m) || !shape && !lead || /^\s*\/\//.test(plain(r[2]))) return true; if (!depth && !/^\s*#!?\[/.test(plain(r[2])) || !shape && !app.D.members[m][1].match(/fn|def|const|static|type|macro/)) { lead = false; return true; } depth = open_(depth, r); return !depth && /\]\s*\w/.test(plain(r[2])); }).filter((r, i, l) => !shape || !/\btrait\b/.test(all.filter(r => (r[3] || []).some(x => x[2] === 'n')).map(r => plain(r[2]))[0] || '') || listed(l).includes(r)), own = r => read ? (titled.has(r) ? 'n' : '') + 'taDvq' : '', old = r => r[0] === 2;
  if (read) { const kinds = typesOf(m); let last = null;   // a hidden type has a name before it that shows the type with a tap
    for (const r of rows) { const names = [...r[2].matchAll(/<a v=(\d+) d>/g)].map(x => [plain(r[2].slice(0, x.index)).length, x[1]]);
      for (const [at, n, sign] of (r[3] || []).filter(x => x[2] === 't')) { out.types = (out.types || 0) + 1; const own = names.filter(x => x[0] < at).pop() || last; if (r[0] !== 2 && !(own && /: *\S/.test(kinds[own[1]] || ''))) bad.push(['hidden type with no name', plain(r[2]).slice(at, at + n)]); if (/<(ins|del)>/.test(r[2]) && [...r[2].matchAll(/<(ins|del)>(.*?)<\/\1>/g)].some(x => { const a = plain(r[2].slice(0, x.index)).length, b = a + plain(x[2]).length; return a < at + n && at < b; })) bad.push(['hidden change of a type', plain(r[2])]); }
      last = names.pop() || last; } }
  const tips_ = asks.map(b => { t.innerHTML = tips[b.dataset.note]; return [...t.querySelectorAll('.ln,.jn')].filter(e => !e.parentNode.closest('.ln,.jn')).map(e => e.textContent).join('\n'); });
  const notes = read && rust ? shownNotes(all) : new Map(), said = (r, signs) => { const n = notes.get(r); return n === undefined ? drop(r, signs) : typeof n === 'string' ? n : drop(r, signs, n.from) + n.text; };
  const code = rows.map(r => tick(said(r, own(r)))), shown = [...lines.map(e => tick(e.textContent)), ...tips_.map(tick)];
  // all the words and the signs, in any order
  const bag = list => { const o = new Map(); for (const w of list) o.set(w, (o.get(w) || 0) + 1); return o; }, a = bag(code.flatMap(words)), b = bag(shown.flatMap(words));
  out.words = (out.words || 0) + [...a.values()].reduce((x, y) => x + y, 0);
  const wrong = [...new Set([...a.keys(), ...b.keys()])].filter(w => a.get(w) !== b.get(w)); if (wrong.length) bad.push(['words', wrong.slice(0, 4).map(w => `${w} ${a.get(w) || 0}/${b.get(w) || 0}`).join(', ')]);
  const count = (list, c) => list.reduce((n, s) => n + s.replace(/\/\/!/g, '//').split(c).length - 1, 0);
  for (const c of ['&', '+', '%', '^', '@', '?', ...(rust ? ['#', '!'] : [])]) if (count(code, c) !== count(shown, c)) bad.push(['sign ' + c, `${count(code, c)} ${count(shown, c)}`]);
  const not = list => list.reduce((n, s) => n + (s.match(/(^|\W)!\(/g) || []).length, 0); if (rust && not(code) !== not(shown)) bad.push(['group after !', `${not(code)} ${not(shown)}`]);
  if (read && rust) {   // each `match` and `return` is a word or a sign
    const word = (list, w) => list.reduce((n, s) => n + (s.match(new RegExp(`\\b${w}\\b`, 'g')) || []).length, 0);
    for (const [w, sel] of [['match', '.fork'], ['return', '.rt']]) { const signs = lines.reduce((n, e) => n + e.querySelectorAll(sel).length, 0); out[w] = (out[w] || 0) + signs; if (word(code, w) !== word(shown, w) + signs) bad.push([w, `${word(code, w)} words, ${word(shown, w)} shown, ${signs} signs`]); }
  }
  // the words in their order, without the arguments that go into a format string; hidden comments have no place in this order
  if (shape) { const f = rows.filter(r => (r[3] || []).some(x => x[2] === 'F') && (r[3] || []).some(x => 'vo'.includes(x[2]))).length, tags = lines.length && [...lines[0].getRootNode().querySelectorAll('.fd:has(.ty) .vs')].length; out.fields = (out.fields || 0) + f; if (f !== tags) bad.push(['visibility', `${f} fields, ${tags} labels`]); }
  if (!asks.length && !shape) for (const side of [false, true]) {
    const x = rows.filter(r => old(r) === side).flatMap(r => words(tick(said(r, own(r) + 'g')))), y = lines.filter(e => e.classList.contains('c2') === side).flatMap(e => words(tick(without(e, '.ex')))), i = x.findIndex((w, i) => w !== y[i]);
    out.ordered = (out.ordered || 0) + x.length; if (i >= 0 || x.length !== y.length) bad.push(['order', `${x.slice(Math.max(0, i - 2), i + 4).join(' ')} / ${y.slice(Math.max(0, i - 2), i + 4).join(' ')}`]);
  }
  out.moved = (out.moved || 0) + lines.reduce((n, e) => n + e.querySelectorAll('.ex').length, 0); out.asks = (out.asks || 0) + asks.length;
  return bad;
};
