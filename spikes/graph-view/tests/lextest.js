// Compare the lexer with the tokens of the Semilla syntax tree. Usage: node lextest.js TREE SEMILLA < list of files
const { lex } = require('../page/lex.js'), fs = require('fs'), { execFile } = require('child_process');
const [, , tree, semilla] = process.argv, files = fs.readFileSync(0, 'utf8').trim().split('\n');
const syntax = src => new Promise((ok, no) => { const p = execFile(semilla, ['intent', 'syntax'], { maxBuffer: 1 << 29 }, (e, out) => e ? no(e) : ok(JSON.parse(out))); p.stdin.end(src); });
const miss = {}, hit = {}; const note = (c, good, x) => { (good ? hit : miss)[c] = ((good ? hit : miss)[c] || 0) + 1; if (!good && (note.s[c] ||= []).length < 7) note.s[c].push(x); }; note.s = {};
async function one(f) {
  const buf = fs.readFileSync(`${tree}/${f}`), src = buf.toString(), els = await syntax(src);
  let st = {}, cls = []; for (const line of src.split('\n')) { const [c, next] = lex(line, st, 'rust'); cls.push(...c, ''); st = { ...next, line: false }; }
  const at = new Uint32Array(buf.length + 1); { let b = 0, k = 0; for (const ch of src) { at[b] = k; b += Buffer.byteLength(ch); k += ch.length; } at[b] = k; }
  for (const e of els) if (e.token) {
    const a = at[e.start], text = src.slice(a, at[e.end]), got = cls[a], up = els[e.parent], up2 = els[up.parent] || {}, up3 = els[up2.parent] || {}, up4 = els[up3.parent] || {}; let want;
    if (els[e.parent].kind === 'TOKEN_TREE') { if (/^(COMMENT|STRING|INT_NUMBER|FLOAT_NUMBER)$/.test(e.kind)) want = { C: 'cm', S: 's', I: 'n', F: 'n' }[e.kind[0]]; else continue; }
    else if (e.kind === 'COMMENT') want = 'cm'; else if (/^(BYTE_|C_)?STRING$|^CHAR$|^BYTE$/.test(e.kind)) want = 's'; else if (/_NUMBER$/.test(e.kind)) want = 'n'; else if (/_KW$/.test(e.kind)) want = 'k'; else if (e.kind === 'LIFETIME_IDENT') want = 'a';
    else if (e.kind === 'IDENT' && up.kind === 'NAME') want = up2.kind === 'FN' ? 'f' : /^(STRUCT|ENUM|TRAIT|TYPE_ALIAS|VARIANT|TYPE_PARAM)$/.test(up2.kind) ? 't' : /^(CONST|STATIC)$/.test(up2.kind) ? 'n' : up2.kind === 'IDENT_PAT' && /^[a-z]/.test(text) ? '' : undefined;
    else if (e.kind === 'IDENT' && up.kind === 'NAME_REF') want = up2.kind === 'METHOD_CALL_EXPR' ? 'f' : up2.kind === 'FIELD_EXPR' ? '' : up2.kind === 'PATH_SEGMENT' && up3.kind === 'PATH' && up4.kind === 'PATH_TYPE' && /^[A-Z]|^(u|i|f)\d+$/.test(text) ? 't' : up4.kind === 'MACRO_CALL' ? 'f' : undefined;
    if (want !== undefined) note(want || 'plain name', got === want, `${f.split('/').pop()}:${src.slice(0, a).split('\n').length} ${text.slice(0, 30)} is '${got}'`);
  }
}
(async () => { await Promise.all([0, 1, 2, 3].map(async k => { for (let i = k; i < files.length; i += 4) await one(files[i]); })); for (const c of Object.keys({ ...hit, ...miss })) console.log(c.padEnd(10), 'same', hit[c] || 0, 'different', miss[c] || 0, note.s[c] || ''); })();
