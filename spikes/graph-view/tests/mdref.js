// Compares md.js with markdown-it (an independent reader) on each comment of the graph: the shown text, the style of each character and the kind of each block.
// node mdref.js GRAPH_DIR [examples]
const fs = require('fs'), { markdown } = require('../page/md.js'), It = require('markdown-it');
const TAG = /^<\/?(a|b|br|blockquote|code|dd|del|details|div|dl|dt|em|h[1-6]|hr|i|img|kbd|li|ol|p|pre|s|small|span|strong|sub|summary|sup|table|tbody|td|th|thead|tr|u|ul|var)(\s[^<>]*)?\/?>$|^<!--/i, PATH = /^`?(?:\w+@)?[\w:]+(?:::[\w<>]+)*(?:[!()]*)(?:#[\w-]+)?`?$/;
const plain = h => h.replace(/<[^>]+>/g, '').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&amp;/g, '&');
const { decodeHTML } = require('entities'), md = new It({ html: true }), runs = new Map(); md.validateLink = () => true;   // `File::open` is not the scheme `file:`
for (const f of fs.readdirSync(process.argv[2]).filter(f => /^f\d+\.json$/.test(f))) for (const [rows] of Object.values(JSON.parse(fs.readFileSync(process.argv[2] + '/' + f)))) {
  let run = []; const end = () => { if (run.length) runs.set(run.join('\n'), run); run = []; };
  for (const r of rows || []) { if (r[0] === 2) continue; const m = plain(String(r[2])).match(/^\s*(\/\/[/!]?)[ \t]?(.*)$/); if (m && r[0] !== 5) run.push(m[2]); else end(); } end();
}
function reference(lines) {   // [character, styles, kind] for each character that is not a space
  const text = lines.join('\n'), references = {}, env = { references };
  for (const m of text.matchAll(/(^|[^\w\])])\[((?:`[^`]+`)|[^[\]]*)\](?:\[([^\]]*)\])?/gs)) { const ref = m[3] || m[2], ticked = /^`[^`]+`$/.test(m[2].replace(/\n/g, ' ')); if (m[3] ? PATH.test(m[3]) : ticked || m[3] === undefined && m[2].includes('::') && PATH.test(m[2])) references[It.prototype.normalizeReference ? '' : md.utils.normalizeReference(ref)] ??= { href: 'x', title: '' }; }
  const out = [], bad = { html: false }, put = (s, st, k) => { for (const c of s.split('')) if (c.trim()) out.push([c, st, k]); };
  let kind = [];
  for (const t of md.parse(text, env)) {
    if (/_open$/.test(t.type)) kind.push(t.type.replace('_open', '')); else if (/_close$/.test(t.type)) kind.pop();
    const k = kind.includes('heading') ? 'h' : kind.includes('table') ? 'table' : 'p';
    if (t.type === 'fence' || t.type === 'code_block') put(t.content, '', 'code'); else if (t.type === 'html_block') { bad.html = true; put(t.content.replace(/<!--[^]*?-->|<\/?\w+[^<>]*>/g, ''), '', 'p'); }
    else if (t.type === 'inline') { const on = { b: 0, i: 0, s: 0, c: 0 }; const st = c => (on.b ? 'b' : '') + (on.i ? 'i' : '') + (on.s ? 's' : '') + (c || on.c ? 'c' : '');
      const walk = l => l.forEach(x => { const m = { strong_open: ['b', 1], strong_close: ['b', -1], em_open: ['i', 1], em_close: ['i', -1], s_open: ['s', 1], s_close: ['s', -1] }[x.type]; if (m) on[m[0]] += m[1]; else if (x.type === 'text') put(x.content, st(), k); else if (x.type === 'text_special') put(x.content, st(), k); else if (x.type === 'code_inline') put(x.content, st(true), k); else if (x.type === 'image') walk(x.children); else if (x.type === 'html_inline') { if (!TAG.test(x.content)) put(x.content, st(), k); else if (/^<code/i.test(x.content)) on.c++; else if (/^<\/code/i.test(x.content)) on.c--; } });
      walk(t.children); }
  }
  return [out, bad.html];
}
function mine(lines) {
  const out = []; markdown(lines).forEach((r, n) => { [...Array(lines[n].length).keys()].forEach(i => { const c = lines[n][i]; if (!c.trim() || r.hide.has(i)) return; if (r.cells && !r.cells.some(([a, b]) => i >= a && i < b)) return; const s = r.style[i]; out.push([r.swap.has(i) ? decodeHTML(r.swap.get(i)) : c, ['mb', 'mi', 'ms', 'mc'].filter(x => s?.has(x)).map(x => ({ mb: 'b', mi: 'i', ms: 's', mc: 'c' })[x]).join(''), { li: 'p' }[r.block.kind] || r.block.kind]); }); }); return out;
}
const total = { comments: 0, chars: 0, styled: 0, html: 0, same: 0 }, bad = []; const t0 = Date.now(); let own = 0;
for (const lines of runs.values()) { const t = process.hrtime.bigint(), a = mine(lines); own += Number(process.hrtime.bigint() - t) / 1e6; const [b, html] = reference(lines); total.comments++; total.chars += b.length; total.styled += b.filter(x => x[1]).length;
  if (html) { total.html++; if (a.map(x => x[0]).join('').replace(/[*_`\\]/g, '') === b.map(x => x[0]).join('').replace(/[*_`\\]/g, '')) { total.same++; continue; } }
  const i = Math.max(0, b.findIndex((x, i) => !a[i] || x.join() !== a[i].join())), ok = a.length === b.length && a.every((x, i) => x.join() === b[i].join()); if (ok) total.same++; else { const j = a.length > b.length && b.every((x, k) => x.join() === a[k].join()) ? b.length : i, what = !a[j] || !b[j] || a[j][0] !== b[j][0] ? 'text' : a[j][1] !== b[j][1] ? 'style' : `kind ${b[j][2]}/${a[j][2]}`; const show = l => l.slice(Math.max(0, j - 12), j + 26).map(x => x[0]).join('') + ` {${l[j]?.[1]} ${l[j]?.[2]}}`; bad.push([what, show(b), show(a), lines.length]); } }
console.log(JSON.stringify(total), 'own ms', Math.round(own), 'all ms', Date.now() - t0); const kinds = {}; bad.forEach(x => (kinds[x[0]] ||= []).push(x));
for (const [k, l] of Object.entries(kinds)) { console.log(`${k}: ${l.length}`); l.slice(0, Number(process.argv[3] || 8)).forEach(x => console.log('  ref ', x[1], '\n  own ', x[2])); }
