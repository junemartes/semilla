// The rows and the characters of the flow view of each project function: node size.js URL
const { chromium } = require('playwright');
(async () => { const b = await chromium.launch(), N = 4; const parts = await Promise.all([...Array(N).keys()].map(async w => { const p = await b.newPage(); await p.goto(process.argv[2]); await p.waitForFunction(() => window.app);
  return p.evaluate(async ([w, N]) => { const D = app.D, o = { functions: 0, rows: 0, chars: 0, blocks: 0 }, box = document.createElement('div'), by = {}; D.members.forEach((m, i) => { if (m[1] === 'fn' && !far(i) && m[3] % N === w) (by[m[3]] ||= []).push(i); });
    for (const f in by) { try { text[f] = await (await fetch(`graph/f${f}.json`)).json(); } catch (e) { continue; } for (const m of by[f]) { const c = content(m); if (!c[0] || !c[1]) continue; tips = []; tipIds = new Map(); box.innerHTML = memberBody(m)[0]; o.functions++; o.chars += box.textContent.replace(/\s/g, '').length; o.blocks += box.querySelectorAll('.call').length; o.rows += [...box.querySelectorAll('.ln,.jn')].filter(e => !e.parentNode.closest('.ln,.jn') && e.textContent.trim()).length; } delete text[f]; }
    return o; }, [w, N]); }));
  const t = {}; for (const o of parts) for (const k in o) t[k] = (t[k] || 0) + o[k]; console.log(process.argv[2], JSON.stringify(t)); await b.close(); })();
