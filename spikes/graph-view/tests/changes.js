// A change must show in the flow view: the old rows and the new rows of one place never read the same. node changes.js URL
const { chromium } = require('playwright');
(async () => {
  const b = await chromium.launch(), p = await b.newPage(); p.on('pageerror', e => console.log('ERR', e.message)); await p.goto(process.argv[2]); await p.waitForFunction(() => window.app);
  console.log(JSON.stringify(await p.evaluate(async () => {
    const D = app.D, out = { items: 0, groups: 0, marks: 0, hidden: [], same: [] }, box = document.createElement('div'), t = document.createElement('i'), plain = h => { t.innerHTML = h; return t.textContent; };
    const list = D.members.map((m, i) => i).filter(i => { const d = D.members[i][5]; return !far(i) && d && d.some(x => x); });
    for (const m of list) {
      const f = D.members[m][3]; if (!text[f]) try { text[f] = await (await fetch(`graph/f${f}.json`)).json(); } catch (e) { text[f] = {}; }
      const [rows] = content(m); if (!rows) continue; out.items++; state.notes = true; tips = []; tipIds = new Map();
      const [html, , sig, doc] = memberBody(m); box.innerHTML = (doc || '') + (sig || '') + html; const name = `${m} ${D.members[m][2]}`;
      // each changed range of the code has a changed range on the page with the same words
      const words = s => s.match(/[\p{L}\p{N}_]+/gu) || [], shown = [...box.querySelectorAll('ins,del')].flatMap(e => words(e.textContent));
      for (const r of rows) for (const [, k, x] of r[2].matchAll(/<(ins|del)>(.*?)<\/\1>/g)) for (const w of words(plain(x))) { out.marks++; if (!shown.includes(w) && !['match', 'return', 'let', 'fn', 'else'].includes(w)) out.hidden.push(`${name}: ${k} ${w}`); }
      // the deleted rows and the added rows of one place
      const lines = [...box.querySelectorAll('.ln')].filter(e => !e.closest('.mv,.pv')); let old = [], now = [];
      const end = () => { if (old.length && now.length) { out.groups++; const a = old.join(' ').replace(/\s+/g, ''), c = now.join(' ').replace(/\s+/g, ''); if (a === c) out.same.push(`${name}: ${old.join(' ').slice(0, 90)}`); } old = []; now = []; };
      for (const e of lines) { if (e.classList.contains('c2')) { if (now.length) end(); old.push(e.textContent); } else if (e.classList.contains('c1')) now.push(e.textContent); else end(); } end();
    }
    out.hidden = [...new Set(out.hidden)]; return out;
  }), null, 1)); await b.close();
})();
