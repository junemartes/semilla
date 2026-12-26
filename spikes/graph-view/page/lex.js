// Syntax classes for one row of code. `lex(text, state, lang)` gives [the class of each character, the next state].
// k keyword, t type, f function or macro, s string, n number or constant, a attribute or lifetime, cm comment.
const words = s => new Set(s.split(' '));
const RUST = words('as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type union unsafe use where while');
const RUST_TYPES = words('bool char str u8 u16 u32 u64 u128 usize i8 i16 i32 i64 i128 isize f32 f64');
const JS = words('async await break case catch class const continue default delete do else export extends false finally for from function get if import in instanceof let new null of return set static super switch this throw true try typeof undefined var void while yield');
const PY = words('and as assert async await break class continue def del elif else except False finally for from global if import in is lambda None nonlocal not or pass raise return self True try while with yield');
const INTENT = words('step file add remove replace move copy rename change changed insert before after at end to into with by same');
const LANG = { rs: 'rust', intent: 'intent', tsv: 'text', txt: 'text', js: 'js', cjs: 'js', mjs: 'js', py: 'py', css: 'css', html: 'html', svg: 'html', md: 'md', sh: 'py', toml: 'py', yml: 'py', json: 'js' };
const START = { stack: [], block: 0, end: null, mode: null };

function lex(text, state, lang) {
  const out = new Array(text.length).fill(''), st = { ...START, ...state, stack: (state?.stack || []).slice() };
  let i = 0;
  const extra = lang === 'intent'; if (extra) lang = 'rust';
  const paint = (n, c) => { out.fill(c, i, i + n); i += n; };
  const until = (stop, c, skip = 0) => {   // up to the end mark, or to the end of the row; true when the mark is there
    let at = i + skip;
    while (at < text.length && !text.startsWith(stop, at)) at += c === 's' && stop.length < 4 && !st.raw && text[at] === '\\' ? 2 : 1;
    const found = at < text.length; paint(Math.min(text.length, found ? at + stop.length : at) - i, c); return found;
  };
  if (st.line) { paint(text.length, 'cm'); return [out, st]; }   // the caller keeps `line` only inside one source line
  while (i < text.length) {
    const mode = st.mode || lang, rest = text.slice(i), top = st.stack[st.stack.length - 1]; let m;
    if (st.block) {   // a block comment; Rust lets it nest
      const at = rest.search(/\*\/|\/\*/);
      if (at < 0) { paint(rest.length, 'cm'); break; }
      const open = rest[at] === '/'; st.block += open ? (mode === 'rust' ? 1 : 0) : -1; paint(at + 2, 'cm'); continue;
    }
    if (st.end) { const [stop, c] = st.end; if (until(stop, c)) { st.end = null; st.raw = false; } continue; }
    if (top === '`') {   // a template string of JavaScript, with code in ${ }
      const x = rest.match(/^(?:\\[^]|\$(?!\{)|[^`\\$])+/); if (x) { paint(x[0].length, 's'); continue; }
      if (rest[0] === '`') { st.stack.pop(); paint(1, 's'); } else if (rest.startsWith('${')) { st.stack.push('{'); paint(2, 'a'); } else paint(1, 's'); continue;
    }
    if (/\s/.test(rest[0])) { i++; continue; }
    if (mode === 'text') break;
    if (mode === 'md') {
      if (!i && /^(```|~~~)/.test(rest)) { st.fence = !st.fence; paint(rest.length, 's'); continue; }
      if (st.fence) { paint(rest.length, 's'); continue; }
      if (!i && /^#{1,6} /.test(rest)) { paint(rest.length, 'k'); continue; }
      if (m = rest.match(/^`[^`]*`?|^\*\*[^*]+\*\*|^\[[^\]]*\]\([^)]*\)/)) { paint(m[0].length, m[0][0] === '`' ? 's' : m[0][0] === '*' ? 'k' : 'f'); continue; }
      paint((rest.match(/^[^`*[]+/) || [rest[0]])[0].length, ''); continue;
    }
    if (mode === 'html') {
      if (rest.startsWith('<!--')) { i += 0; if (!until('-->', 'cm', 4)) st.end = ['-->', 'cm']; continue; }
      if (m = rest.match(/^<\/?[\w-]+|^<!\w+/)) { st.tag = m[0].replace(/^<\/?/, '').toLowerCase(); st.close = m[0][1] === '/'; paint(m[0].length, 'k'); continue; }
      if (st.tag) {
        if (m = rest.match(/^\/?>/)) { paint(m[0].length, 'k'); if (!st.close && (st.tag === 'script' || st.tag === 'style')) st.mode = st.tag === 'script' ? 'js' : 'css'; st.tag = null; continue; }
        if (rest[0] === '"' || rest[0] === "'") { if (!until(rest[0], 's', 1)) st.end = [rest[0], 's']; continue; }
        if (m = rest.match(/^[\w:@-]+/)) { paint(m[0].length, 'a'); continue; }
      }
      i++; continue;
    }
    if (st.mode && (m = rest.match(/^<\/(script|style)/))) { st.mode = null; st.tag = m[1]; st.close = true; paint(m[0].length, 'k'); continue; }
    if (mode === 'css') {
      if (rest.startsWith('/*')) { st.block = 1; paint(2, 'cm'); continue; }
      if (rest[0] === '"' || rest[0] === "'") { if (!until(rest[0], 's', 1)) st.end = [rest[0], 's']; continue; }
      if (rest[0] === '{') { st.depth = (st.depth || 0) + 1; st.value = false; i++; continue; }
      if (rest[0] === '}') { st.depth = Math.max(0, (st.depth || 0) - 1); st.value = false; i++; continue; }
      if (rest[0] === ';') { st.value = false; i++; continue; }
      if (rest[0] === ':' && st.depth && st.prop) { st.value = true; st.prop = false; i++; continue; }
      if (m = rest.match(/^@[\w-]+/)) { paint(m[0].length, 'k'); continue; }
      if (st.value) {
        if (m = rest.match(/^#[\da-fA-F]{3,8}\b|^-?(?:\d+\.?\d*|\.\d+)(?:%|[a-z]+)?/)) { paint(m[0].length, 'n'); continue; }
        if (m = rest.match(/^--[\w-]+/)) { paint(m[0].length, 'a'); continue; }
        if (m = rest.match(/^[a-zA-Z][\w-]*(?=\()/)) { paint(m[0].length, 'f'); continue; }
        if (m = rest.match(/^[\w-]+/)) { i += m[0].length; continue; }
        i++; continue;
      }
      if (st.depth && (m = rest.match(/^(?:--)?[a-zA-Z-][\w-]*(?=\s*:(?!:)[^{]*(?:[;}]|$))/))) { paint(m[0].length, 'f'); st.prop = true; continue; }
      if (m = rest.match(/^[.#]?[a-zA-Z_][\w-]*/)) { paint(m[0].length, 't'); continue; }
      i++; continue;
    }
    // rust, js, py
    if (mode !== 'py' && rest.startsWith('//')) { paint(rest.length, 'cm'); st.line = true; continue; }
    if (mode !== 'py' && rest.startsWith('/*')) { st.block = 1; paint(2, 'cm'); continue; }
    if (mode === 'py' && rest[0] === '#') { paint(rest.length, 'cm'); st.line = true; continue; }
    if (mode === 'rust') {
      if (m = rest.match(/^(?:b|c)?r(#*)"/)) { st.raw = true; if (until('"' + m[1], 's', m[0].length)) st.raw = false; else st.end = ['"' + m[1], 's']; continue; }
      if (m = rest.match(/^b?'(?:\\(?:x[\da-fA-F]{2}|u\{[^}]*\}|.)|[^'\\])'/u)) { paint(m[0].length, 's'); continue; }
      if (m = rest.match(/^'\w+/)) { paint(m[0].length, 'a'); continue; }
      if (m = rest.match(/^#!?\[/)) { paint(m[0].length, 'a'); const x = text.slice(i).match(/^[\w:]+/); if (x) paint(x[0].length, 'a'); st.attr = 1; continue; }
      if (st.attr && /[[\]]/.test(rest[0])) { st.attr += rest[0] === '[' ? 1 : -1; paint(1, 'a'); continue; }
      if (m = rest.match(/^[bc]?"/)) { if (!until('"', 's', m[0].length)) st.end = ['"', 's']; continue; }
    } else if (mode === 'py') {
      if (m = rest.match(/^[rbfuRBFU]{0,2}("""|''')/)) { if (!until(m[1], 's', m[0].length)) st.end = [m[1], 's']; continue; }
      if (m = rest.match(/^[rbfuRBFU]{0,2}(["'])/)) { if (!until(m[1], 's', m[0].length)) st.end = [m[1], 's']; continue; }
      if (m = rest.match(/^@[\w.]+/)) { paint(m[0].length, 'a'); continue; }
    } else {
      if (rest[0] === '`') { st.stack.push('`'); paint(1, 's'); continue; }
      if (rest[0] === '{' && st.stack.length) { st.stack.push('{'); i++; continue; }
      if (rest[0] === '}' && top === '{') { st.stack.pop(); paint(1, st.stack[st.stack.length - 1] === '`' ? 'a' : ''); continue; }
      if (rest[0] === '"' || rest[0] === "'") { if (!until(rest[0], 's', 1)) st.end = [rest[0], 's']; continue; }
      if (rest[0] === '/' && /(^|[=(,:[!&|?{};>]|\breturn)\s*$/.test(text.slice(0, i)) && (m = rest.match(/^\/(?:\\.|\[(?:\\.|[^\]\\])*\]|[^/\\[])+\/[a-z]*/))) { paint(m[0].length, 's'); continue; }
    }
    if (m = rest.match(/^\d[\d_]*(?:\.\d[\d_]*)?(?:e[+-]?\d+)?\w*/)) { paint(mode === 'rust' && /\.\s*$/.test(text.slice(0, i)) ? m[0].match(/^\d+/)[0].length : m[0].length, 'n'); continue; }
    if (m = rest.match(/^(?:r#)?[\p{L}_$][\p{L}\p{N}_$]*/u)) {
      const w = m[0], after = rest.slice(w.length), prev = text.slice(0, i), field = /(^|[^.])\.\s*$/.test(prev);
      const key = mode === 'rust' ? RUST : mode === 'js' ? JS : PY;
      const call = mode === 'rust' ? /^\s*(\(|::<)/ : /^\s*\(/;
      let c = '';
      if (extra && INTENT.has(w) && !/^\s*[:(]/.test(after) && !field) c = 'k';
      else if (key.has(w) && !(field && !(mode === 'rust' && w === 'await')) && !(mode === 'js' && /^\s*:(?!:)/.test(after) && !/\?[^:]*$/.test(prev) && w !== 'default')) c = 'k';
      else if (mode === 'rust' && /^!(?!=)/.test(after)) { c = 'f'; }
      else if (mode === 'rust' && RUST_TYPES.has(w) && !field) c = 't';
      else if (/^[A-Z][A-Z\d_]+$/.test(w) && !(mode === 'rust' && /^::/.test(after))) c = 'n';
      else if (/^_*[A-Z]/.test(w)) c = 't';
      else if (call.test(after) || /\b(fn|def|function)\s+$/.test(prev)) c = 'f';
      paint(w.length, c); if (c === 'f' && mode === 'rust' && after[0] === '!') paint(1, 'f'); continue;
    }
    i++;
  }
  return [out, st];
}
if (typeof module !== 'undefined') module.exports = { lex, LANG, START };
