// The syntax classes of one row of code: keyword, type, function, string, number, attribute, comment.
// The state goes from row to row, so a long string or a long comment has one color.
'use strict';

(graph => {
  const words = text => new Set(text.split(' '));
  const KEYWORDS = {
    rust: words('as async await break const continue crate dyn else enum extern false fn for if impl in let loop ' +
      'match mod move mut pub ref return self Self static struct super trait true type union unsafe use where while'),
    js: words('async await break case catch class const continue default delete do else export extends false ' +
      'finally for from function get if import in instanceof let new null of return set static super switch this ' +
      'throw true try typeof undefined var void while yield'),
    py: words('and as assert async await break class continue def del elif else except False finally for from ' +
      'global if import in is lambda None nonlocal not or pass raise return self True try while with yield'),
    go: words('break case chan const continue default defer else fallthrough false for func go goto if import ' +
      'interface iota map nil package range return select struct switch true type var'),
    java: words('abstract assert break case catch class const continue default do else enum extends false final ' +
      'finally for goto if implements import instanceof interface native new null package permits private ' +
      'protected public record return sealed static strictfp super switch synchronized this throw throws ' +
      'transient true try var volatile while yield'),
    c: words('alignas alignof asm auto break case catch class concept const consteval constexpr constinit ' +
      'const_cast continue co_await co_return co_yield decltype default delete do dynamic_cast else enum ' +
      'explicit export extern false final for friend goto if inline mutable namespace new noexcept nullptr ' +
      'NULL operator override private protected public register reinterpret_cast requires restrict return ' +
      'sizeof static static_assert static_cast struct switch template this throw true try typedef typeid ' +
      'typename union using virtual volatile while'),
    intent: words('step file add remove replace move copy rename change changed insert before after at end to ' +
      'into with by same'),
  };
  const TYPES = {
    rust: words('bool char str u8 u16 u32 u64 u128 usize i8 i16 i32 i64 i128 isize f32 f64'),
    go: words('any bool byte comparable complex64 complex128 error float32 float64 int int8 int16 int32 int64 ' +
      'rune string uint uint8 uint16 uint32 uint64 uintptr'),
    java: words('boolean byte char double float int long short void'),
    c: words('bool char char8_t char16_t char32_t double float int int8_t int16_t int32_t int64_t intptr_t long ' +
      'ptrdiff_t short signed size_t ssize_t uint8_t uint16_t uint32_t uint64_t uintptr_t unsigned void wchar_t'),
  };
  // These words are a name in a different place: `type Id = string` and `item.type`.
  const TYPESCRIPT = words('abstract as asserts declare enum implements infer interface is keyof namespace override ' +
    'private protected public readonly satisfies type');
  const TYPESCRIPT_TYPES = words('any bigint boolean never number object string symbol unknown');
  const LANGUAGES = {
    rs: 'rust', intent: 'intent', tsv: 'text', txt: 'text', js: 'js', cjs: 'js', mjs: 'js', jsx: 'js', css: 'css',
    ts: 'ts', cts: 'ts', mts: 'ts', tsx: 'ts', py: 'py', pyi: 'py', go: 'go', java: 'java',
    c: 'c', h: 'c', cc: 'c', cpp: 'c', cxx: 'c', hh: 'c', hpp: 'c', hxx: 'c',
    html: 'html', svg: 'html', md: 'md', sh: 'py', toml: 'py', yml: 'py', json: 'js',
  };
  const START = { stack: [], block: 0, end: null, mode: null };
  // The text goes into the page of an offline report, so it does not have this sign in one piece.
  const HTML_COMMENT = '<' + '!--';
  const last = list => list[list.length - 1];

  class Lexer {
    constructor(text, state, language) {
      this.text = text;
      this.at = 0;
      this.rest = text;
      this.classes = new Array(text.length).fill('');
      this.state = { ...START, ...state, stack: [...(state?.stack || [])] };
      this.intent = language === 'intent';
      this.language = this.intent ? 'rust' : language;
    }

    run() {
      if (this.state.line) this.paint(this.text.length, 'comment');
      while (this.at < this.text.length) {
        this.rest = this.text.slice(this.at);
        this.step(this.state.mode || this.language);
      }
      return [this.classes, this.state];
    }

    get before() {
      return this.text.slice(0, this.at);
    }

    skip(count) {
      this.at += count;
    }

    paint(count, name) {
      this.classes.fill(name, this.at, this.at + count);
      this.at += count;
    }

    // Paint the text of a pattern. The result is null when the pattern does not match here.
    take(pattern, name) {
      const match = this.rest.match(pattern);
      if (match) this.paint(match[0].length, name);
      return match;
    }

    // Paint up to the end mark, or to the end of the row. The result is true when the mark is there.
    paintUntil(stop, name, skip = 0) {
      const escapes = name === 'string' && stop.length < 4 && !this.state.raw;
      let at = this.at + skip;
      while (at < this.text.length && !this.text.startsWith(stop, at)) at += escapes && this.text[at] === '\\' ? 2 : 1;
      const found = at < this.text.length;
      this.paint(Math.min(this.text.length, found ? at + stop.length : at) - this.at, name);
      return found;
    }

    // A text that can go on in the next row.
    open(stop, name, skip) {
      if (!this.paintUntil(stop, name, skip)) this.state.end = [stop, name];
    }

    // A string with no escapes.
    openRaw(stop, skip) {
      this.state.raw = true;
      this.open(stop, 'string', skip);
      if (!this.state.end) this.state.raw = false;
    }

    quoted() {
      if (this.rest[0] !== '"' && this.rest[0] !== "'") return false;
      this.open(this.rest[0], 'string', 1);
      return true;
    }

    step(mode) {
      if (this.state.block) return this.blockComment(mode);
      if (this.state.end) return this.openText();
      if (last(this.state.stack) === '`') return this.template();
      if (/\s/.test(this.rest[0])) return this.skip(1);
      if (mode === 'text') return this.skip(this.rest.length);
      if (mode === 'md') return this.markdown();
      if (mode === 'html') return this.html();
      if (this.state.mode && this.endOfEmbedded()) return undefined;
      return mode === 'css' ? this.css() : this.code(mode);
    }

    // Rust lets a block comment nest.
    blockComment(mode) {
      const at = this.rest.search(/\*\/|\/\*/);
      if (at < 0) return this.paint(this.rest.length, 'comment');
      const opens = this.rest[at] === '/';
      if (!opens) this.state.block -= 1;
      else if (mode === 'rust') this.state.block += 1;
      return this.paint(at + 2, 'comment');
    }

    openText() {
      const [stop, name] = this.state.end;
      if (!this.paintUntil(stop, name)) return;
      this.state.end = null;
      this.state.raw = false;
    }

    // A template string of JavaScript has code in `${ }`.
    template() {
      if (this.take(/^(?:\\[^]|\$(?!\{)|[^`\\$])+/, 'string')) return;
      if (this.rest.startsWith('${')) {
        this.state.stack.push('{');
        this.paint(2, 'attribute');
        return;
      }
      if (this.rest[0] === '`') this.state.stack.pop();
      this.paint(1, 'string');
    }

    markdown() {
      if (!this.at && /^(```|~~~)/.test(this.rest)) {
        this.state.fence = !this.state.fence;
        return this.paint(this.rest.length, 'string');
      }
      if (this.state.fence) return this.paint(this.rest.length, 'string');
      if (!this.at && /^#{1,6} /.test(this.rest)) return this.paint(this.rest.length, 'keyword');
      const styled = this.take(/^`[^`]*`?/, 'string') || this.take(/^\*\*[^*]+\*\*/, 'keyword') ||
        this.take(/^\[[^\]]*\]\([^)]*\)/, 'function') || this.take(/^[^`*[]+/, '');
      return styled || this.skip(1);
    }

    html() {
      if (this.rest.startsWith(HTML_COMMENT)) return this.open('-->', 'comment', 4);
      const tag = this.take(/^<\/?[\w-]+|^<!\w+/, 'keyword');
      if (tag) {
        this.state.tag = tag[0].replace(/^<\/?/, '').toLowerCase();
        this.state.close = tag[0][1] === '/';
        return undefined;
      }
      return this.state.tag && this.insideTag() ? undefined : this.skip(1);
    }

    insideTag() {
      const { state } = this;
      if (this.take(/^\/?>/, 'keyword')) {
        if (!state.close && state.tag === 'script') state.mode = 'js';
        if (!state.close && state.tag === 'style') state.mode = 'css';
        state.tag = null;
        return true;
      }
      return this.quoted() || Boolean(this.take(/^[\w:@-]+/, 'attribute'));
    }

    // The end of a script or of a style sheet in an HTML text.
    endOfEmbedded() {
      const end = this.take(/^<\/(script|style)/, 'keyword');
      if (!end) return false;
      this.state.mode = null;
      this.state.tag = end[1];
      this.state.close = true;
      return true;
    }

    css() {
      if (this.rest.startsWith('/*')) return this.startBlock();
      if (this.quoted() || this.cssSign() || this.take(/^@[\w-]+/, 'keyword')) return undefined;
      if (this.state.value) return this.cssValue();
      if (this.state.depth && this.take(/^(?:--)?[a-zA-Z-][\w-]*(?=\s*:(?!:)[^{]*(?:[;}]|$))/, 'function')) {
        this.state.prop = true;
        return undefined;
      }
      return this.take(/^[.#]?[a-zA-Z_][\w-]*/, 'type') || this.skip(1);
    }

    cssSign() {
      const { state } = this;
      const sign = this.rest[0];
      const starts = sign === ':' && state.depth && state.prop;
      if (!starts && !'{};'.includes(sign)) return false;
      if (sign === '{') state.depth = (state.depth || 0) + 1;
      if (sign === '}') state.depth = Math.max(0, (state.depth || 0) - 1);
      if (starts) state.prop = false;
      state.value = Boolean(starts);
      this.skip(1);
      return true;
    }

    cssValue() {
      return this.take(/^#[\da-fA-F]{3,8}\b|^-?(?:\d+\.?\d*|\.\d+)(?:%|[a-z]+)?/, 'number') ||
        this.take(/^--[\w-]+/, 'attribute') || this.take(/^[a-zA-Z][\w-]*(?=\()/, 'function') ||
        this.take(/^[\w-]+/, '') || this.skip(1);
    }

    startBlock() {
      this.state.block = 1;
      this.paint(2, 'comment');
    }

    code(mode) {
      if (this.rest.startsWith(mode === 'py' ? '#' : '//')) {
        this.state.line = true;
        return this.paint(this.rest.length, 'comment');
      }
      if (mode !== 'py' && this.rest.startsWith('/*')) return this.startBlock();
      const signs = { rust: this.rust, py: this.python, go: this.go, java: this.java, c: this.c }[mode] || this.script;
      return signs.call(this) || this.number(mode) || this.word(mode) || this.skip(1);
    }

    // The signs of one language. The result is true when there is one here.
    rust() {
      const raw = this.rest.match(/^(?:b|c)?r(#*)"/);
      if (raw) {
        this.openRaw(`"${raw[1]}`, raw[0].length);
        return true;
      }
      if (this.take(/^b?'(?:\\(?:x[\da-fA-F]{2}|u\{[^}]*\}|.)|[^'\\])'/u, 'string')) return true;
      if (this.take(/^'\w+/, 'attribute')) return true;
      if (this.rustAttribute()) return true;
      const text = this.rest.match(/^[bc]?"/);
      if (text) this.open('"', 'string', text[0].length);
      return Boolean(text);
    }

    rustAttribute() {
      if (this.take(/^#!?\[/, 'attribute')) {
        const name = this.text.slice(this.at).match(/^[\w:]+/);
        if (name) this.paint(name[0].length, 'attribute');
        this.state.attribute = 1;
        return true;
      }
      if (!this.state.attribute || !/[[\]]/.test(this.rest[0])) return false;
      this.state.attribute += this.rest[0] === '[' ? 1 : -1;
      this.paint(1, 'attribute');
      return true;
    }

    python() {
      const text = this.rest.match(/^[rbfuRBFU]{0,2}("""|'''|["'])/);
      if (text) this.open(text[1], 'string', text[0].length);
      return Boolean(text || this.take(/^@[\w.]+/, 'attribute'));
    }

    // A raw string of Go can go on in the next row.
    go() {
      if (this.rest[0] === '`') this.openRaw('`', 1);
      else return this.quoted();
      return true;
    }

    java() {
      if (this.rest.startsWith('"""')) this.open('"""', 'string', 3);
      else return this.quoted() || Boolean(this.take(/^@(?!interface\b)[\w.]+/, 'attribute'));
      return true;
    }

    // A directive of the preprocessor, and the signs of a string.
    c() {
      if (!this.before.trim() && this.take(/^#\s*include\s*<[^>]*>|^#\s*\w+/, 'attribute')) return true;
      const raw = this.rest.match(/^(?:u8|[uUL])?R"([^(\s]*)\(/);
      if (raw) this.openRaw(`)${raw[1]}"`, raw[0].length);
      else return Boolean(this.take(/^\[\[[^\]]*\]\]/, 'attribute')) || this.quoted();
      return true;
    }

    script() {
      const { stack } = this.state;
      const sign = this.rest[0];
      if (sign === '`') {
        stack.push('`');
        this.paint(1, 'string');
        return true;
      }
      if (sign === '{' && stack.length) {
        stack.push('{');
        this.skip(1);
        return true;
      }
      if (sign === '}' && last(stack) === '{') {
        stack.pop();
        this.paint(1, last(stack) === '`' ? 'attribute' : '');
        return true;
      }
      const pattern = sign === '/' && /(^|[=(,:[!&|?{};>]|\breturn)\s*$/.test(this.before);
      return this.quoted() ||
        Boolean(pattern && this.take(/^\/(?:\\.|\[(?:\\.|[^\]\\])*\]|[^/\\[])+\/[a-z]*/, 'string'));
    }

    // The `0` of `pair.0.1` is one number in Rust.
    number(mode) {
      const number = this.rest.match(/^\d[\d_]*(?:\.\d[\d_]*)?(?:e[+-]?\d+)?\w*/);
      if (!number) return false;
      const field = mode === 'rust' && /\.\s*$/.test(this.before);
      this.paint(field ? number[0].match(/^\d+/)[0].length : number[0].length, 'number');
      return true;
    }

    word(mode) {
      const word = this.rest.match(/^(?:r#)?[\p{L}_$][\p{L}\p{N}_$]*/u)?.[0];
      if (!word) return false;
      const after = this.rest.slice(word.length);
      const name = this.classOf(mode, word, after);
      const macro = name === 'function' && mode === 'rust' && after[0] === '!';
      this.paint(word.length + (macro ? 1 : 0), name);
      return true;
    }

    classOf(mode, word, after) {
      const rust = mode === 'rust';
      const field = /(^|[^.])\.\s*$/.test(this.before);
      if (this.intent && KEYWORDS.intent.has(word) && !/^\s*[:(]/.test(after) && !field) return 'keyword';
      if (this.isKeyword(mode, word, after, field)) return 'keyword';
      if (rust && /^!(?!=)/.test(after)) return 'function';
      if (TYPES[mode]?.has(word) && !field) return 'type';
      if (mode === 'ts' && !field && this.isTypeWord(word, after)) return 'type';
      if (/^[A-Z][A-Z\d_]+$/.test(word) && !(rust && /^::/.test(after))) return 'number';
      if (/^_*[A-Z]/.test(word)) return 'type';
      const called = (rust ? /^\s*(\(|::<)/ : /^\s*\(/).test(after);
      return called || /\b(fn|def|function|func)\s+$/.test(this.before) ? 'function' : '';
    }

    // The name of a built-in type of TypeScript, after a `:` or in a list of types.
    isTypeWord(word, after) {
      return TYPESCRIPT_TYPES.has(word) && !this.isKey(after) && !/^\s*[.(=]/.test(after);
    }

    isKeyword(mode, word, after, field) {
      if (mode === 'ts' && TYPESCRIPT.has(word)) return !field && /^\s+[\p{L}_$"'`{[(]/u.test(after);
      const script = mode === 'js' || mode === 'ts';
      if (!(KEYWORDS[script ? 'js' : mode] || KEYWORDS.py).has(word)) return false;
      if (field && !(mode === 'rust' && word === 'await')) return false;
      return !(script && this.isKey(after)) || word === 'default';
    }

    // The name before a `:` in an object. The `:` of `a ? b : c` is no such sign.
    isKey(after) {
      return /^\s*:(?!:)/.test(after) && !/\?[^:]*$/.test(this.before);
    }
  }

  // The class of each character of a row, and the state for the next row.
  const lex = (text, state, language) => new Lexer(text, state, language).run();
  const languageOf = name => LANGUAGES[name] || 'text';

  graph.lexer = { lex, languageOf };
})(SemillaGraph);
