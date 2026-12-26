// Each item of the project: the flow view shows each word of the code one time and in the same order. No layout, thus it is fast.
const { chromium } = require('playwright');
(async () => {
  const b = await chromium.launch(), N = 5;
  const parts = await Promise.all([...Array(N).keys()].map(async k => {
    const p = await b.newPage(); p.on('pageerror', e => console.log('ERR', e.message)); await p.goto(process.argv[2]); await p.waitForFunction(() => window.app); await p.addScriptTag({ path: __dirname + '/compare.js' });
    return p.evaluate(async ([k, N]) => {
      const D = app.D, out = { items: 0, flows: 0, chains: 0, calls: 0, rings: 0, into: 0, lets: 0, goes: 0, prose: 0, patterns: 0, empty: 0 }, bad = {}, box = document.createElement('div'), t = document.createElement('i');
      const say = (what, m, more) => { (bad[(far(m) ? 'LIBRARY ' : '') + what] ||= []).push(`${m} ${D.members[m][2]}: ${more}`); };
      const plain = h => { t.innerHTML = h; return t.textContent; }, words = (list, flow) => list.flatMap(s => s.match(/[\p{L}\p{N}_]+/gu) || []).filter(w => !flow || w !== 'let' && w !== 'else');
      const count = (list, c) => list.reduce((n, s) => n + s.split(c).length - 1, 0);
      const files = D.files.map((f, i) => i).filter(i => i % N === k), by = {}; D.members.forEach((m, i) => { (by[m[3]] ||= []).push(i); });
      for (const f of files) {
        try { text[f] = await (await fetch(`graph/f${f}.json`)).json(); } catch (e) { text[f] = {}; }
        for (const m of by[f] || []) {
          const [rows, flow] = content(m); if (!rows) continue; out.items++;
          const rust = D.files[f].p.endsWith('.rs'); let read, lines; if (flow) out.flows++;
          for (const notes of [false, true]) {   // the comments behind their question marks, then all comments open
            state.notes = notes; tips = []; tipIds = new Map(); let html, before, signature, doc;
            try { before = named(m); [html, , signature, doc] = memberBody(m); } catch (e) { say('error', m, e.message); break; }
            box.innerHTML = (doc || '') + (signature || '') + html; read = !!box.querySelector('.whole'); lines = [...box.querySelectorAll('.ln')].filter(e => !e.closest('.mv'));
            for (const [what, more] of compare(m, lines, [...box.querySelectorAll('[data-note]')].filter(e => !e.closest('.mv')), read, rust, out)) say(what, m, (notes ? 'open ' : 'closed ') + more);
            if (rows.some(r => titled.has(r)) && flow) { out.titles = (out.titles || 0) + 1; if (!rows.filter(r => titled.has(r)).some(r => (r[3] || []).some(([at, n, sign]) => sign === 'n' && plain(r[2]).slice(at, at + n) === D.members[m][2].split(' > ').pop()))) say('name in the title', m, before); }
            if (before && /\/\/|\(/.test(before.replace(/pub\([^)]*\)/, ''))) say('words before the name', m, before);
          }
          if (!lines) continue;
          if (!read || !rust) continue;
          const all = c => [...box.querySelectorAll(c)]; out.chains += all('.chain').length; out.calls += all('.call').length; out.rings += all('.ring').length; out.prose += all('.prose').length; out.patterns += all('.pj').length;
          const sg = all('.sg').map(e => e.textContent); out.into += sg.filter(s => s === ':=').length; out.goes += sg.filter(s => s.includes('→')).length;
          out.lets += lines.filter(e => !e.closest('.prose')).reduce((n, e) => n + [...e.querySelectorAll('.k')].filter(w => w.textContent === 'let').length, 0);
          for (const c of all('.chain')) { const n = c.querySelectorAll(':scope>.call,:scope>.ring>.call').length, w = [...c.querySelectorAll('.cname')].filter(e => e.closest('.chain') === c).length; if (!n || w < n - c.querySelectorAll(':scope>.call>.mv,:scope>.ring>.call>.mv').length) say('call with no name', m, `${n} ${w}`); }
          if (!far(m)) for (const e of all('.prose')) if (/^\s*(\/\/|\/\*)/.test(e.textContent)) say('sign of a comment', m, e.textContent.slice(0, 40));
          for (const e of lines) { const s = e.textContent.trim(); if (s && /^[\s{}()[\],;]+$/.test(s) && !/^[([]$/.test(s) && !e.querySelector('ins,del') && !e.closest('.jn,.pgap') && !(s === ')' && e.previousElementSibling?.matches('.call,.ring'))) say('only brackets', m, s); }
          for (const e of all('.bx,.ask,.pat')) if (!e.textContent.trim()) { out.empty++; if (!e.matches('.pat')) say('empty box', m, e.className + ' ' + (e.nextElementSibling?.textContent || '').slice(0, 40)); }
        }
        delete text[f];
      }
      return [out, bad];
    }, [k, N]);
  }));
  const total = {}, bad = {}; for (const [o, x] of parts) { for (const k in o) total[k] = (total[k] || 0) + o[k]; for (const k in x) (bad[k] ||= []).push(...x[k]); }
  console.log(JSON.stringify(total)); const kinds = l => Object.entries(l.reduce((o, x) => { const c = x.split(': ').pop(); (o[c] ||= []).push(x); return o; }, {})).sort((a, b) => b[1].length - a[1].length).slice(0, 12).map(([c, l]) => l.length + ' x ' + l.slice(0, 3).join(' ; ')); for (const k in bad) console.log(k, bad[k].length, k.endsWith('only brackets') ? kinds(bad[k]) : bad[k].slice(0, 5)); if (!Object.keys(bad).length) console.log('all correct'); await b.close();
})();
