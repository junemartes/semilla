// Tests of the graph page. Each part runs on its own page, at the same time.
const { chromium, devices } = require('playwright');
const URL = process.argv[2], errors = [], GROUPS = JSON.parse(require('fs').readFileSync(__dirname + '/groups.json'));   // functions with a group after `!` at the end of a row
(async () => {
  const browser = await chromium.launch();
  const open = async (size = { width: 390, height: 700 }, more) => {
    const ctx = await browser.newContext({ ...devices['iPhone 14'], viewport: size, ...more }), page = await ctx.newPage();
    page.on('pageerror', e => errors.push(e.message));
    await page.goto(URL); await page.waitForFunction(() => window.app); await page.addScriptTag({ path: __dirname + '/compare.js' }); await page.waitForTimeout(400);
    return [page, ctx];
  };
  // 1. no text leaves its frame, no change is missing, no neighbour is the member itself
  const frames = async (part, parts, size, code, notes) => {
    const [page] = await open(size);
    return page.evaluate(async ([part, parts, code, groupsAt, notes]) => {
      app.state.notes = !!notes;
      const { D, show, state, layer, changed } = app, bad = [], out = { cards: 0, texts: 0 };
      const hot = D.members.map((m, i) => i).filter(changed), step = Math.floor(D.members.length / 260);
      const all = hot.concat(D.members.map((m, i) => i).filter(i => i % step === 0 && !changed(i)));
      if (part === 0) all.push(...D.members.map((m, i) => i).filter(i => ['with_changed_constants'].includes(D.members[i][2])), ...(groupsAt || []));
      const list = all.map(m => ({ m })).concat(D.nodes.map((n, i) => i).filter(n => D.nodes[n].c).map(n => ({ n }))).filter((x, k) => k % parts === part);
      for (const at of list) {
        if (at.m !== undefined) state.code[at.m] = code;
        await show(at, { keep: 0 });
        layer.getAnimations({ subtree: true }).forEach(a => a.finish());
        const name = at.m !== undefined ? D.members[at.m][2] : D.nodes[at.n].n;
        for (const box of layer.querySelectorAll('.card,.nb,.bx,.grp,.lane,.dec,.way,.mem,.def,.chip,.cap,.mv,.jn,.ring')) {
          const r = box.getBoundingClientRect(); out.cards++;
          for (const el of box.querySelectorAll('*')) {
            if (!el.firstChild || el.firstChild.nodeType !== 3 && el.children.length) continue;
            const g = document.createRange(); g.selectNodeContents(el);
            for (const q of g.getClientRects()) { out.texts++; if (q.width && (q.left < r.left - 1 || q.right > r.right + 1)) { bad.push(`text out of .${box.className} in ${name}: ${el.textContent.slice(0, 40)}`); break; } }
          }
        }
        if (at.m !== undefined) {
          const M = D.members[at.m];
          if (M[5][0] + M[5][1] && !layer.querySelector('.card .c1,.card .c2,.card .mv')) bad.push('no visible change in ' + name);
          if (!M[5].some(x => x) && layer.querySelector('.card .c1,.card .c2')) bad.push('a change with no count in ' + name);
          for (const [k, V] of D.moves.entries()) {   // a move shows both places and links to the other one
            const other = V.f[0] === at.m ? V.t : V.t[0] === at.m ? V.f : 0; if (!other) continue; out.moves = (out.moves || 0) + 1;
            const hint = layer.querySelector(`.card [data-move="${k}"]`), nb = layer.querySelector(`.nb[data-key="m${other[0]}"] .moved`), own = V.f[0] === at.m ? V.f : V.t;
            if (!hint || !nb) { bad.push(`move ${k} has no link in ${name}`); continue; }
            if (hint.parentNode.querySelectorAll('.ln').length !== own[4].length && !(D.members[at.m][1] === 'fn' && [...hint.parentNode.querySelectorAll('.ln')].map(e => e.textContent).join('').match(/\w+/g)?.length > own[4].length)) bad.push('moved code is not in its place in ' + name);
            hint.click(); const pop = document.querySelector('#pop'), plain = h => { const e = document.createElement('i'); e.innerHTML = h; return e.textContent; }, squeeze = s => s.replace(/\s/g, '');
            if (!pop.matches('.on') || !squeeze(pop.querySelector('.peek').textContent).includes(squeeze(other[4].map(r => plain(r[2])).join('')))) bad.push(`the pop-up of move ${k} does not show the code of the other place`);
            if (/…/.test(pop.textContent) || !pop.querySelector(`[data-follow="${k}"][data-to="${other[0]}"]`)) bad.push('cut text or no link in the pop-up of ' + name);
            for (const e of pop.querySelectorAll('.peek .ln,header b,header small')) { const g = document.createRange(); g.selectNodeContents(e); const q = g.getBoundingClientRect(); if (q.right > innerWidth + 1 || q.left < 0) { bad.push('text out of the pop-up in ' + name); break; } }
            pop.querySelector('[data-shut]').click(); if (pop.matches('.on')) bad.push('the pop-up stays open');
          }
          { // names: a tap selects each use of a name, a variable has its definition in the item, and no name is a different word
            const keys = new Map(); for (const a of layer.querySelectorAll('.card .ln a[v],.card .ln a[data-go],.card h2 a[data-go]')) if (a.textContent) { const k = app.keyOf(a); if (!keys.has(k)) keys.set(k, []); keys.get(k).push(a); }
            out.names = (out.names || 0) + keys.size; let n = 0;
            for (const [key, list] of keys) {
              const defs = list.filter(a => a.hasAttribute('d')).length, words = new Set(list.map(a => a.textContent));
              if (key[0] === 'v' && !defs && !list[0].textContent.startsWith("'")) { if (!app.content(at.m)[0].some(r => r[0] === 5)) bad.push(`no definition of ${[...words][0]} in ${name}`); }
              if (key[0] !== 'g' && words.size > 1) bad.push(`one name has the words ${[...words].slice(0, 3)} in ${name}`);
              if (n++ > 5) continue;   // the bar, for some names of each item
              app.choose(key, 0, { scroll: false }); const same = layer.querySelectorAll('a.same').length, bar = document.querySelector('#dock').textContent; out.chosen = (out.chosen || 0) + 1;
              if (same !== list.length || layer.querySelectorAll('a.now').length !== 1 || !bar.includes(`1 of ${list.length}`)) bad.push(`${same} of ${list.length} uses of ${[...words][0]} in ${name}`);
              const code = document.querySelector('#dock code').getBoundingClientRect(), dock = [...document.querySelectorAll('#dock .r>*')].map(e => e.getBoundingClientRect()); if (code.right > innerWidth || dock.some((r, i) => r.right > innerWidth - 6 || i && r.left < dock[i - 1].right)) bad.push('the name bar is too wide in ' + name);
            }
            app.choose(null);
          }
          const rows = app.content(at.m)[0];   // the boxes show each word one time and in the same order, and a decision holds the code of all its ways
if (rows) {
            const text = h => { const e = document.createElement('i'); e.innerHTML = h; return e.textContent; }, lines = [...layer.querySelectorAll('.card .ln')].filter(e => !e.closest('.mv')), flow = !!layer.querySelector('.card .whole'), rust = D.files[D.members[at.m][3]].p.endsWith('.rs');
            const asks = [...layer.querySelectorAll('.card [data-note]')].filter(e => !e.closest('.mv')); for (const [what, more] of compare(at.m, lines, asks, flow, rust, out)) bad.push(`${what} in ${name}: ${more}`);
            for (const b of asks.slice(0, 3)) { b.scrollIntoView({ block: 'nearest' }); b.click(); const T = document.querySelector('#tip'), r = T.getBoundingClientRect(); if (!T.matches('.on') || r.left < 0 || r.right > innerWidth || r.top < 0 || r.bottom > innerHeight || !T.textContent.trim()) bad.push('a comment is not in the view in ' + name); b.click(); if (T.matches('.on')) bad.push('a comment stays open in ' + name); }
            const norm = s => s.replace(/[^\p{L}\p{N}_]/gu, '');
            if (flow && D.files[D.members[at.m][3]].p.endsWith('.rs')) for (const e of lines) { const t = e.textContent.trim(); if (t && !norm(t) && !e.querySelector('ins,del') && !e.closest('.jn,.prose,.pgap') && !(t === ')' && e.previousElementSibling?.matches('.call,.ring')) && /^[\s{}()[\],;]*$/.test(t) && !/^[([]$/.test(t)) bad.push(`a row with only brackets in ${name}: ${t}`); }
            if (flow) for (const e of layer.querySelectorAll('.card .body .prose')) { out.prose = (out.prose || 0) + 1; if (/^\s*(\/\/|\/\*)/.test(e.textContent)) bad.push('a comment with its sign in ' + name); }
            if (flow) { out.into = (out.into || 0) + layer.querySelectorAll('.card .sg').length; out.calls = (out.calls || 0) + layer.querySelectorAll('.card .call').length; for (const c of layer.querySelectorAll('.card .chain')) { const n = c.querySelectorAll(':scope>.call,:scope>.ring>.call').length, m = [...c.querySelectorAll('.cname')].filter(e => e.closest('.chain') === c).length; if (!n || m < n) bad.push(`a call with no name in ${name}: ${n} blocks, ${m} names`); } }
            const marks = h => (h.match(/<(ins|del)>.*?<\/\1>/g) || []).map(x => text(x).trim()).filter(x => x && /^[{}()[\],;\s]+$/.test(x)); const small = rows.filter(r => r[0] !== 5).flatMap(r => norm(text(r[2])) ? marks(r[2]) : []), hid = document.createElement('i'), seen = (hid.innerHTML = asks.map(b => tips[b.dataset.note]).join(''), [...layer.querySelectorAll('.card ins,.card del'), ...hid.querySelectorAll('ins,del')]).map(e => e.textContent.trim()); out.small = (out.small || 0) + small.length;
            for (const s of small) if (!seen.includes(s)) bad.push(`a change of only ${s} is hidden in ${name}`);
            if (rows.filter(r => r[0] === 5).length !== layer.querySelectorAll('.card .mv').length) bad.push('move not shown in ' + name); }
          for (const d of layer.querySelectorAll('.card .dec')) { out.decisions = (out.decisions || 0) + 1; if (d.querySelectorAll(':scope>.way,:scope>.ring>.way').length < 1 || d.querySelector(':scope>.way>.bx,:scope>.way:not(.round,.sub)>.fl')) bad.push('a way out of its decision in ' + name); }
          for (const c of layer.querySelectorAll('.card .way.case')) { const p = c.querySelector(':scope>.pat'); if (p.textContent.trim() && [...p.children].some(e => !e.matches('.prose,.pgap') && !/^#\[/.test(e.textContent))) { out.cases = (out.cases || 0) + 1; if (!p.querySelector('.pt') || /=>/.test([...p.querySelectorAll('.pt')].map(e => e.textContent).join(' ').replace(/"[^"]*"/g, ''))) bad.push('case with no label in ' + name); } }
          if (layer.querySelector('.card .grp,.card .lane')) bad.push('old box in ' + name);
          const left = e => { const w = document.createTreeWalker(e, 4); let x; while ((x = w.nextNode()) && !x.data.trim()); if (!x) return null; const g = document.createRange(), k = x.data.search(/\S/); g.setStart(x, k); g.setEnd(x, k + 1); return g.getBoundingClientRect().left; };
          for (const d of layer.querySelectorAll('.card .dec')) {   // the first code below each label starts at the same place
            const xs = [...d.querySelectorAll(':scope>.way:not(.case,.call,.one)')].map(w => w.querySelector(':scope>.ln,:scope>.jn:not(.prose)>.ln,:scope>.dec>.ask>.ln,:scope>.dec>.ask>.jn:not(.prose)>.ln')).filter(Boolean).map(left).filter(x => x !== null);
            out.aligned = (out.aligned || 0) + 1; if (xs.length && Math.max(...xs) - Math.min(...xs) > 1.2) bad.push(`code does not line up in ${name}: ${xs.map(Math.round)}`);
            if ([...d.querySelectorAll(':scope>.ask>.ln')].pop()?.textContent.trim().match(/(^|\s)else \{$/)) bad.push('else and a label in ' + name);
          }
          { // each `return` that leaves the function or a closure has one arrow, which ends out of its box and in the card
            const svg = layer.querySelector('.card .outs'), k = app.state.s, words = [...layer.querySelectorAll('.card .fl .ln .k,.card .fl .ln .rt')].filter(e => leaves(e) && !e.closest('.mv,[data-in]') && !e.closest('.each,.fn,.local')?.matches('.each'));
            if (svg) { const tips = [...svg.querySelectorAll('polygon')], edge = layer.querySelector('.card').getBoundingClientRect().right; out.returns = (out.returns || 0) + words.length;
              if (tips.length !== words.length) bad.push(`${tips.length} arrows for ${words.length} returns in ${name}`);
              words.forEach((e, i) => { const r = tips[i]?.getBoundingClientRect(), w = e.getBoundingClientRect(), box = (e.closest('.fn,.local') || layer.querySelector('.card .whole')).getBoundingClientRect(); if (!r) return;
                if (Math.abs(r.top + r.height / 2 - w.top - w.height / 2) > 2 * k || r.right < box.right + 3 * k || r.right > edge) bad.push('a return arrow is at a wrong place in ' + name);
                const g = document.createRange(); g.selectNodeContents(e.closest('.jn') || e.closest('.ln')); if ([...g.getClientRects()].some(x => x.width > 1 && x.right > r.left + 1 && x.top < r.bottom - 2 && x.bottom > r.top + 2)) bad.push('a return arrow is over the code in ' + name); }); } }
          for (const l of layer.querySelectorAll('.card .dec.loop')) { if (l.matches('.each')) out.each = (out.each || 0) + 1; out.loops = (out.loops || 0) + 1; if (!l.matches('.ring') && l.querySelectorAll(':scope>.way').length !== 1) bad.push('a loop is not one box in ' + name);
            const after = l.nextElementSibling; if (after && l.parentNode.matches('.fl') && /\bloop$/.test(l.querySelector(':scope>.ask').textContent.trim()) !== after.hasAttribute('data-no')) bad.push('a false arrow after a loop in ' + name);
            // each `continue` and `break` has a line, the last part goes back to the top, and no line goes over the code
            const k = app.state.s, d = l.querySelector(':scope>svg path')?.getAttribute('d') || '', o = l.getBoundingClientRect(), svg = l.querySelector(':scope>svg'), mine = [...l.querySelectorAll('.ln .k,.ln .rt')].filter(e => /^(break|continue)$/.test(e.textContent) && e.closest('.loop') === l && !/(break|continue) '/.test(e.parentNode.textContent) || leaves(e) && l.matches('.each') && e.closest('.each,.fn,.local') === l);
            const starts = (d.match(/M/g) || []).length; out.exits = (out.exits || 0) + mine.length;
            if (starts < mine.length + (l.matches('.leaves') ? 0 : 1)) bad.push('a loop line is missing in ' + name);
            const path = svg.querySelector('path'), len = path ? path.getTotalLength() : 0, texts = [...l.querySelectorAll('.ln')].flatMap(e => { const g = document.createRange(); g.selectNodeContents(e); return [...g.getClientRects()].filter(r => r.width > 1); });
            for (let q = 0; q < len; q += 3) { const s = path.getPointAtLength(q), x = o.left + s.x * k, y = o.top + s.y * k; const hit = texts.find(r => x > r.left + 1 && x < r.right - 1 && y > r.top + 2 && y < r.bottom - 2); if (hit) { bad.push('a loop line goes over the code in ' + name); break; } } }
          if (/moved to |changed on the way|kept inside/.test([...layer.querySelectorAll('.card .ln.c3')].map(e => e.textContent).join(' '))) bad.push('old move note in ' + name);
          if (layer.querySelector(`.nb[data-key="m${at.m}"]`)) bad.push('self neighbour in ' + name);
          if (changed(at.m)) { const rows = [...layer.querySelectorAll('.card .body .c1,.card .body .c2')], b = layer.querySelector('.body').getBoundingClientRect();
            await show(at); const v = [...layer.querySelectorAll('.card .body .c1,.card .body .c2')].some(x => { const r = x.getBoundingClientRect(); return r.top >= b.top - 2 && r.top < b.bottom; });
            if (rows.length && !v) bad.push('the first view shows no change in ' + name); }
        }
      }
      return { ...out, shown: list.length, bad: [...new Set(bad)].slice(0, 12), total: new Set(bad).size };
    }, [part, parts, code, GROUPS, notes]);
  };
  // 2. the map: text in its tile, tiles and crate titles do not overlap
  const mapTest = async (size, more) => {
    const [page] = await open(size);
    if (more) { for (const q of ['[data-every]', '[data-near]', '[data-project]', '[data-crate]']) { const n = await page.locator(q).count(); for (let i = 0; i < n; i++) await page.evaluate(([q, i]) => document.querySelectorAll(q)[i]?.click(), [q, i]); } }
    return page.evaluate(() => {
      const bad = [], R = el => el.getBoundingClientRect(), hit = (a, b) => a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1;
      const boxes = [...document.querySelectorAll('.stop,.team h2,.team>header p,.cta,.ties,.plain a,.plain h4')].map(el => [el, R(el)]);
      boxes.forEach(([a, x], i) => boxes.slice(i + 1).forEach(([b, y]) => { if (hit(x, y)) bad.push(a.textContent.slice(0, 30) + ' / ' + b.textContent.slice(0, 30)); }));
      for (const el of document.querySelectorAll('.stop b,.stop small,.stop .stat,.plain a,.plain h4,.team h2,.team p,.cta,.ties a')) { const g = document.createRange(); g.selectNodeContents(el); const q = g.getBoundingClientRect(), r = R(el.closest('.stop,.plain a,.cta,.ties a,.team')); if (q.right > r.right + 1 || q.left < r.left - 1) bad.push('out: ' + el.textContent.slice(0, 40)); }
      // each line touches its two items and goes through no other item
      let lines = 0; for (const net of document.querySelectorAll('.net')) { const o = R(net), s = app.state.s, tiles = [...net.querySelectorAll('.stop')].map(e => [e, R(e)]);
        for (const path of net.querySelectorAll('.rail')) { lines++; const len = path.getTotalLength(); for (let d = 0; d < len; d += 4) { const q = path.getPointAtLength(d), x = o.left + q.x * s, y = o.top + q.y * s; const over = tiles.find(([, r]) => x > r.left + 2 && x < r.right - 2 && y > r.top + 2 && y < r.bottom - 2); if (over) { bad.push('a line goes through ' + over[0].textContent.slice(0, 30)); break; } } } }
      const T = app.teams, all = T.reduce((n, t) => n + t.crossings, 0);
      return { lines, crossings: all, hidden: T.reduce((n, t) => n + t.hidden, 0), tiles: boxes.length, bad: bad.slice(0, 8), total: bad.length };
    });
  };
  // 3. gestures with real touches
  const touch = async () => {
    const [page, ctx] = await open(), log = {}, cdp = await ctx.newCDPSession(page);
    const send = (type, pts) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: pts.map(([x, y], id) => ({ x, y, id })) });
    const drag = async (x, y, dx, dy, n = 8) => { await send('touchStart', [[x, y]]); for (let i = 1; i <= n; i++) { await send('touchMove', [[x + dx * i / n, y + dy * i / n]]); await page.waitForTimeout(16); } await page.waitForTimeout(90); await send('touchEnd', []); await page.waitForTimeout(80); };
    const get = () => page.evaluate(() => ({ ty: Math.round(app.state.ty), tx: Math.round(app.state.tx), s: +app.state.s.toFixed(2), scroll: Math.round(document.querySelector('.body')?.scrollTop ?? -1), at: location.hash }));
    let a = await get(); await drag(200, 500, 0, -150); let b = await get(); log.mapPan = b.ty - a.ty;
    await send('touchStart', [[150, 400], [250, 400]]); for (let i = 1; i <= 8; i++) await send('touchMove', [[150 - i * 8, 400], [250 + i * 8, 400]]); await send('touchEnd', []); log.pinch = (await get()).s;
    await page.evaluate(() => app.overview()); await page.waitForTimeout(500);
    const tile = await page.evaluate(() => { const r = [...document.querySelectorAll('.stop')].find(e => { const r = e.getBoundingClientRect(); return r.top > 90 && r.bottom < 600; }).getBoundingClientRect(); return [r.left + 40, r.top + 15]; });
    await page.touchscreen.tap(...tile); await page.waitForTimeout(600); log.tapTile = (await get()).at;
    const run = await page.evaluate(() => app.D.members.findIndex(m => m[2] === 'run' && app.D.nodes[m[0]].n === 'IntentAction'));
    await page.evaluate(m => app.go(m), run); await page.waitForTimeout(600);
    a = await get(); await drag(200, 460, 0, -140); b = await get(); log.scrollInside = [b.scroll - a.scroll, b.ty - a.ty];
    await drag(200, 460, -90, 5); let c = await get(); log.sideways = [c.tx - b.tx, c.scroll - b.scroll];
    await page.evaluate(m => app.show({ m }, { aim: true }), run); await page.waitForTimeout(500);
    const link = await page.evaluate(() => { const b = document.querySelector('.body'), e = [...b.querySelectorAll('.ln a')].find(x => x.textContent === 'syntax'); b.scrollTop += (e.getBoundingClientRect().top - b.getBoundingClientRect().top) / app.state.s - 90; const r = [...document.querySelectorAll('.body .ln a')].find(e => e.textContent === 'syntax').getBoundingClientRect(); return [r.left + 8, r.top + 5]; });
    await page.touchscreen.tap(...link); await page.waitForTimeout(600); const see = () => page.evaluate(() => [document.querySelector('.card h2').textContent, app.state.name?.text ?? null, document.querySelectorAll('a.same').length, Math.round(document.querySelector('.body').scrollTop), document.querySelector('#dock code')?.textContent ?? null, (() => { const a = document.querySelector('a.now')?.getBoundingClientRect(), b = document.querySelector('.body').getBoundingClientRect(); return !!a && a.top >= b.top && a.bottom <= b.bottom; })()]);
    log.tapName = await see();
    await page.locator('[data-def]').tap(); await page.waitForTimeout(700); log.toDefinition = await see();
    await page.locator('[data-users]').tap(); await page.waitForTimeout(300); log.users = await page.evaluate(() => [...document.querySelectorAll('#pop [data-user]')].map(e => e.textContent)); await page.locator('#pop [data-user]').first().tap(); await page.waitForTimeout(700); log.toUse = await see();
    await page.goBack(); await page.waitForTimeout(700); await page.goBack(); await page.waitForTimeout(700); log.back = await see();
    const spot = await page.evaluate(() => { const b = document.querySelector('.body'), a = [...b.querySelectorAll('.ln a[v]')].filter(x => x.textContent === 'load')[1]; b.scrollTop += (a.getBoundingClientRect().top - b.getBoundingClientRect().top) / app.state.s - 90; const r = a.getBoundingClientRect(); return [r.left + 4, r.top + 5]; });
    await page.touchscreen.tap(...spot); await page.waitForTimeout(500); log.variable = await see(); await page.locator('[data-use="1"]').tap(); await page.waitForTimeout(400); log.nextUse = await page.evaluate(() => document.querySelector('#dock .mid').textContent);
    await page.locator('[data-def]').tap(); await page.waitForTimeout(500); log.variableHome = [...await see(), await page.evaluate(() => document.querySelector('a.now').closest('.local') !== null)]; await page.locator('[data-unname]').tap(); await page.waitForTimeout(200); log.closed = await page.evaluate(() => document.querySelectorAll('a.same').length + document.querySelector('#dock').textContent);
    await page.locator('[data-jump="1"]').tap(); await page.waitForTimeout(400); log.jump = (await get()).scroll;
    await page.locator('[data-code="1"]').tap(); await page.waitForTimeout(400); log.code = await page.evaluate(() => document.querySelector('.body').className);
    await page.locator('[data-map]').tap(); await page.waitForTimeout(500); log.map = await page.evaluate(() => !document.querySelector('.card'));
    await page.fill('#q', 'flow_owners'); await page.waitForTimeout(100); await page.locator('#results a').first().tap(); await page.waitForTimeout(600); log.search = await page.evaluate(() => document.querySelector('.card h2').textContent);
    return log;
  };
  // 4. a review from step 1 to the end sees each changed line
  const review = async () => {
    const [page] = await open();
    return page.evaluate(async () => {
      let taps = 0; const rest = () => new Promise(r => setTimeout(r, 45));
      document.querySelector('[data-resume]').click(); await rest();
      while (document.querySelector('[data-done]') && taps < 200) { taps++; const was = location.hash; document.querySelector('[data-done]').click(); for (let i = 0; i < 60 && location.hash === was; i++) await rest(); await rest(); for (let i = 0; i < 60 && !document.querySelector('[data-done]'); i++) await rest(); }
      const D = app.D, all = D.members.reduce((s, m) => s + m[5][0] + m[5][1], 0), seen = Object.keys(app.state.seen).reduce((s, m) => s + D.members[m][5][0] + D.members[m][5][1], 0);
      return { taps, seen, all };
    });
  };
  // 5. full screen: the button opens it, it uses the screen, a link stays in it, and the back button closes it
  const full = async () => {
    const [page] = await open(), log = {};
    for (const [o, n] of [['Pairs', 'item_owners'], ['Pairs', 'sites_in'], ['graph-viewport.js', 'changes']]) {
      await page.evaluate(([o, n]) => app.go(app.D.members.findIndex(m => m[2] === n && app.D.nodes[m[0]].n === o)), [o, n]); await page.waitForTimeout(500);
      const small = await page.evaluate(() => document.querySelector('.body').getBoundingClientRect().height);
      await page.locator('[data-full]').tap(); await page.waitForTimeout(500);
      log[n] = await page.evaluate(small => { const r = document.querySelector('.card').getBoundingClientRect(), d = document.querySelector('#dock').getBoundingClientRect(); return [Math.round(small), Math.round(document.querySelector('.body').getBoundingClientRect().height), Math.round(r.top), Math.round(d.top - r.bottom), r.left >= 0 && r.right <= innerWidth]; }, small);
      if (n === 'sites_in') { await page.locator('[data-move]').first().tap(); await page.waitForTimeout(200); await page.locator('[data-follow]').tap(); await page.waitForTimeout(500); log.flash = await page.evaluate(() => document.querySelectorAll('.mv .land').length); log.link = await page.evaluate(() => [document.querySelector('.card h2').textContent, app.state.full]); await page.goBack(); await page.waitForTimeout(500); }
      await page.goBack(); await page.waitForTimeout(500); log.closed = await page.evaluate(() => !app.state.full && !!document.querySelector('.nb'));
    }
    return log;
  };
  // 6. the arrows: forward from the map to the end shows each changed line, and back again to the start
  const arrows = async () => {
    const [page] = await open(undefined, { reducedMotion: 'reduce' }); await page.evaluate(() => { window.__calm = true; });
    return page.evaluate(async () => {
      const rest = ms => new Promise(r => setTimeout(r, ms)), out = { next: 0, back: 0 }, b = dir => document.querySelector(`[data-change="${dir}"]`), seen = new Set(), opened = new Set(), where = [];
      const glance = () => { const m = app.state.at?.m, v = document.querySelector('.body')?.getBoundingClientRect(); if (!v) return; opened.add(m); [...document.querySelectorAll('.body .c1,.body .c2,.body .c4')].forEach((e, k, all) => { const r = e.getBoundingClientRect(); if (r.bottom > v.top && r.top < v.bottom) seen.add(m + ':' + k); }); };
      b(1).click(); await rest(200); glance();
      while (!b(1).disabled && out.next < 900) { out.next++; b(1).click(); await rest(20); glance(); where.push(location.hash); }
      out.items = opened.size; out.all = new Set(app.route().map(x => x.m)).size; out.end = app.state.i === app.route().length - 1;
      while (!b(-1).disabled && out.back < 900) { out.back++; b(-1).click(); await rest(20); }
      out.start = app.state.i === 0 && location.hash === '#m' + app.route()[0].m;
      return out;
    });
  };
  const jobs = { map: mapTest(), mapSmall: mapTest({ width: 360, height: 640 }), mapWide: mapTest({ width: 1280, height: 800 }), mapAll: mapTest(undefined, true), full: full(), arrows: arrows(), touch: touch(), review: review() };
  for (let k = 0; k < 3; k++) jobs['flow' + k] = frames(k, 3, undefined, false);
  jobs.code = frames(0, 2, undefined, true); jobs.small = frames(1, 3, { width: 360, height: 640 }, false); jobs.notes = frames(2, 3, undefined, false, true);
  for (const [name, job] of Object.entries(jobs)) console.log(name, JSON.stringify(await job.catch(e => 'FAILED ' + e.message.slice(0, 300))));
  console.log(errors.length ? [...new Set(errors)] : 'no page errors');
  await browser.close();
})();
