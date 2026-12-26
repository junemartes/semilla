// Each comment of each text item has a hint or is open, and a click on the hint shows its text: node hints.js URL
const { chromium } = require('playwright');
(async () => { const b = await chromium.launch(); const N = 4, ctx = await b.newContext({ viewport: { width: 393, height: 852 } });
  const out = await Promise.all([...Array(N)].map(async (_, w) => { const p = await ctx.newPage(); p.on('pageerror', e => console.log('ERR', e.message)); await p.goto(process.argv[2]); await p.waitForFunction('window.app'); await p.addScriptTag({ path: __dirname + '/compare.js' });
    return p.evaluate(async ([w, N]) => { const bad = [], kinds = {}; let hints = 0, items = 0, open = 0;
      const ids = app.D.members.map((m, i) => i).filter(i => !['fn'].includes(app.D.members[i][1]) && app.D.files[app.D.members[i][3]].p.endsWith('.rs')).filter((_, k) => k % N === w);
      for (const m of ids) { const M = app.D.members[m]; if (!text[M[3]]) text[M[3]] = await (await fetch(`graph/f${M[3]}.json`)).json().catch(() => ({}));
        const rows = content(m)[0]; if (!rows) continue; items++; state.at = { m, self: false };
        layer.innerHTML = cardHtml(state.at); const card = layer.querySelector('.card'); const body = card.querySelector('.body');
        const norm = t => t.replace(/[`|\s]|\/\*|\*\//g, ''), want = [...shownNotes(rows).values()].map(x => norm(typeof x === 'string' ? x : x.text)).filter(Boolean);
        let got = card.textContent.replace(/[`|\s]|\/\*|\*\//g, '');
        for (const q of card.querySelectorAll('.q')) { hints++; q.click(); const T = document.querySelector('#tip.on'); if (!T) bad.push([m, 'no tip']); else got += T.textContent.replace(/[`|\s]|\/\*|\*\//g, ''); }
        open += card.querySelectorAll('.prose').length; const miss = want.filter(t => !got.includes(t)); if (miss.length) bad.push([m, M[1], miss.length, miss[0].slice(0, 60)]);
        kinds[M[1]] = (kinds[M[1]] || 0) + 1; }
      return { bad, hints, items, open, kinds }; }, [w, N]); }));
  console.log(JSON.stringify(out.map(({ bad, ...x }) => x))); const bad = out.flatMap(x => x.bad); console.log('bad', bad.length, bad.slice(0, 12)); await b.close(); })();
