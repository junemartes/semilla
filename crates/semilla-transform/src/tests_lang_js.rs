//! Each kind of statement on JavaScript and TypeScript code.

use super::Case;

const CASES: &[Case] = &[
    Case {
        name: "change the text after a value of a template",
        old: "=== a.js\nx(`\n  this._${a}Cache = b(value);\n`)\n",
        new: "=== a.js\nx(`\n  this._${a}Cache = ${c}(value);\n`)\n",
        intent: "text \"Cache = b(\" => \"Cache = ${c}(\"",
    },
    Case {
        name: "a negative number and a difference",
        old: "=== a.ts\nf(-1);\ng(a - 1);\n",
        new: "=== a.ts\nf(null);\ng(a - 1);\n",
        intent: "rewrite { -1 } => { null }",
    },
    Case {
        name: "change the interfaces of a class",
        old: "=== a.ts\nclass A implements B, C {}\ninterface D extends B, C {}\n",
        new: "=== a.ts\nclass A implements B, E {}\ninterface D extends B {}\n",
        intent: "in class A { remove { C } add { E } after { B } } in interface D { remove { C } }",
    },
    Case {
        name: "replace",
        old: "=== a.js\nfunction f(x) {\n  return g(x, 1);\n}\n",
        new: "=== a.js\nfunction f(x) {\n  return g(x, 2);\n}\n",
        intent: "replace { g(x, 1) } => { g(x, 2) }",
    },
    Case {
        name: "rewrite",
        old: "=== a.ts\nfunction f(x: A) {\n  a(x)!.b;\n  return b(x)!.c;\n}\n",
        new: "=== a.ts\nfunction f(x: A) {\n  a(x)?.b;\n  return b(x)?.c;\n}\n",
        intent: "rewrite { $a!.$b } => { $a?.$b }",
    },
    Case {
        name: "add fn",
        old: "=== a.js\nfunction f() {}\n",
        new: "=== a.js\nfunction f() {}\n\n/** Why. */\nexport async function g(a, {b, c} = {}, ...d) {\n  await f();\n}\n",
        intent: "add fn g",
    },
    Case {
        name: "add arrow const",
        old: "=== a.ts\nconst f = (a: number) => a + 1\n",
        new: "=== a.ts\nconst f = (a: number) => a + 1\nexport const g = async (b: string): Promise<void> => {\n  await h(b)\n}\n",
        intent: "add const g",
    },
    Case {
        name: "add function at a property",
        old: "=== a.js\nconst a = 1\n",
        new: "=== a.js\nconst a = 1\n/** Why. */\nexports.run = function (n) {\n  return n\n}\n",
        intent: "add const run",
    },
    Case {
        name: "in function at a property",
        old: "=== a.js\nA.prototype.run = function (n) {\n  return n\n};\nA.prototype.stop = (n) => n * 2;\n",
        new: "=== a.js\nA.prototype.run = function (n) {\n  log(n)\n  return n\n};\nA.prototype.stop = (n) => n * 3;\n",
        intent: "in const run { add { log(n) } } in const stop { replace { 2 } => { 3 } }",
    },
    Case {
        name: "rename function at a property",
        old: "=== a.js\nexports.run = () => 1;\nexports.run();\nb.run = run;\n",
        new: "=== a.js\nexports.go = () => 1;\nexports.go();\nb.go = run;\n",
        intent: "rename field run => go",
    },
    Case {
        name: "replace arrow const",
        old: "=== a.ts\nconst f = (a: number) => {\n  g(a)\n  return a + 1\n}\n",
        new: "=== a.ts\nconst f = (a: number) => {\n  g(a)\n  return a + 2\n}\n",
        intent: "replace { const f = (a: number) => { g(a); return a + 1 } } => { const f = (a: number) => { g(a); return a + 2 } }",
    },
    Case {
        name: "replace const f",
        old: "=== a.ts\nconst f = (a: number) => {\n  g(a)\n  return a + 1\n}\n",
        new: "=== a.ts\nconst f = (a: number) => {\n  g(a)\n  return a > limit ? rest(a, 3) : null\n}\n",
        intent: "replace const f",
    },
    Case {
        name: "add reference comment",
        old: "=== a.ts\nimport a from 'a';\n",
        new: "=== a.ts\n/// <reference types=\"node\" />\nimport a from 'a';\n",
        intent: "add comment \"/// <reference types=\\\"node\\\" />\" before { import a from 'a'; }",
    },
    Case {
        name: "banner comment",
        old: "=== a.js\n/*! v1 */\nx();\n",
        new: "=== a.js\n/*! v2 */\nx();\n",
        intent: "comment \"v1\" => \"/*! v2 */\"",
    },
    Case {
        name: "add class",
        old: "=== a.ts\nimport a from 'a';\n",
        new: "=== a.ts\nimport a from 'a';\n\nexport class A<T> extends B<T> implements C {\n  private readonly x: number = 1;\n  static #y?: string;\n  constructor(private z: T) { super(); }\n  get w() { return this.x; }\n}\n",
        intent: "add class A",
    },
    Case {
        name: "add method",
        old: "=== a.js\nclass A {\n  f() {}\n}\n",
        new: "=== a.js\nclass A {\n  f() {}\n  async *g(a) { yield a }\n}\n",
        intent: "in class A { add fn g }",
    },
    Case {
        name: "add interface",
        old: "=== a.ts\ntype A = string;\n",
        new: "=== a.ts\ntype A = string;\ninterface B<T> extends C { a: string; b?(x: T): void; [k: string]: any }\n",
        intent: "add interface B",
    },
    Case {
        name: "add interface field",
        old: "=== a.ts\ninterface A {\n  a: string;\n  b: number;\n}\n",
        new: "=== a.ts\ninterface A {\n  a: string;\n  c?: boolean;\n  b: number;\n}\n",
        intent: "in interface A { add { c?: boolean; } }",
    },
    Case {
        name: "add enum variant",
        old: "=== a.ts\nenum E { A, B }\n",
        new: "=== a.ts\nenum E { A, C = 'c', B }\n",
        intent: "add { C = 'c' }",
    },
    Case {
        name: "remove enum variant",
        old: "=== a.ts\nenum E { A, C = 'c', B }\n",
        new: "=== a.ts\nenum E { A, B }\n",
        intent: "remove variant C in enum E",
    },
    Case {
        name: "type alias union",
        old: "=== a.ts\ntype A = 'a' | 'b';\n",
        new: "=== a.ts\ntype A = 'a' | 'b' | 'c';\n",
        intent: "replace { 'a' | 'b' } => { 'a' | 'b' | 'c' }",
    },
    Case {
        name: "remove fn",
        old: "=== a.js\nfunction f() {}\nfunction g() {}\n",
        new: "=== a.js\nfunction g() {}\n",
        intent: "remove fn f",
    },
    Case {
        name: "remove statement asi",
        old: "=== a.js\nfunction f() {\n  a()\n  b()\n  c()\n}\n",
        new: "=== a.js\nfunction f() {\n  a()\n  c()\n}\n",
        intent: "remove { b() }",
    },
    Case {
        name: "remove statement",
        old: "=== a.js\nfunction f() {\n  a();\n  b();\n  c();\n}\n",
        new: "=== a.js\nfunction f() {\n  a();\n  c();\n}\n",
        intent: "remove { b(); }",
    },
    Case {
        name: "remove last statement asi",
        old: "=== a.js\nfunction f() {\n  a()\n  b()\n}\n",
        new: "=== a.js\nfunction f() {\n  a()\n}\n",
        intent: "remove { b() }",
    },
    Case {
        name: "add statement asi",
        old: "=== a.js\nfunction f() {\n  a()\n}\n",
        new: "=== a.js\nfunction f() {\n  a()\n  b()\n}\n",
        intent: "add { b() } after { a() }",
    },
    Case {
        name: "add statement",
        old: "=== a.js\nfunction f() {\n  a();\n}\n",
        new: "=== a.js\nfunction f() {\n  a();\n  b();\n}\n",
        intent: "add { b(); } after { a(); }",
    },
    Case {
        name: "replace fn",
        old: "=== a.js\nfunction f() { return 1 }\n",
        new: "=== a.js\nfunction f() {\n  for (const x of y) log(x)\n  throw z\n}\n",
        intent: "replace fn f",
    },
    Case {
        name: "block to statement asi",
        old: "=== a.js\nfunction f() {\n  if (x) {\n    a()\n  }\n  b()\n}\n",
        new: "=== a.js\nfunction f() {\n  c()\n  b()\n}\n",
        intent: "replace { if (x) { a() } } => { c() }",
    },
    Case {
        name: "wrap asi",
        old: "=== a.js\nfunction f() {\n  a()\n  b()\n}\n",
        new: "=== a.js\nfunction f() {\n  if (x) {\n    a()\n  }\n  b()\n}\n",
        intent: "wrap { a() } => { if (x) { … } }",
    },
    Case {
        name: "wrap",
        old: "=== a.js\nfunction f() {\n  a();\n  b();\n}\n",
        new: "=== a.js\nfunction f() {\n  try {\n    a();\n    b();\n  } catch (e) {\n    log(e);\n  }\n}\n",
        intent: "wrap { a(); b(); } => { try { … } catch (e) { log(e); } }",
    },
    Case {
        name: "unwrap",
        old: "=== a.js\nfunction f() {\n  if (x) {\n    a();\n  }\n  b();\n}\n",
        new: "=== a.js\nfunction f() {\n  a();\n  b();\n}\n",
        intent: "replace { if (x) { $..s } } => { $..s }",
    },
    Case {
        name: "change condition",
        old: "=== a.js\nif (x) { a(); b(); }\n",
        new: "=== a.js\nif (!x) { a(); b(); }\n",
        intent: "replace { if (x) { $..s } } => { if (!x) { $..s } }",
    },
    Case {
        name: "change condition only",
        old: "=== a.js\nif (x) { a(); b(); }\n",
        new: "=== a.js\nif (!x) { a(); b(); }\n",
        intent: "replace { x } => { !x }",
    },
    Case {
        name: "add else",
        old: "=== a.js\nif (x) { a(); }\n",
        new: "=== a.js\nif (x) { a(); } else { b(); }\n",
        intent: "replace { if (x) { $..s } } => { if (x) { $..s } else { b(); } }",
    },
    Case {
        name: "move fn",
        old: "=== a.js\nfunction f() {}\nfunction g() {}\n",
        new: "=== a.js\nfunction g() {}\nfunction f() {}\n",
        intent: "move { function f … } to after { function g … }",
    },
    Case {
        name: "move statement asi",
        old: "=== a.js\nfunction f() {\n  a()\n  b()\n  c()\n}\n",
        new: "=== a.js\nfunction f() {\n  b()\n  c()\n  a()\n}\n",
        intent: "move { a() } to after { c() }",
    },
    Case {
        name: "move to file",
        old: "=== a.ts\nexport function f(x: A) { return x; }\nfunction g() {}\n=== b.ts\nimport os from 'os';\n",
        new: "=== a.ts\nfunction g() {}\n=== b.ts\nimport os from 'os';\nexport function f(x: A) { return x; }\n",
        intent: "file \"a.ts\" { move { export function f … } to file \"b.ts\" }",
    },
    Case {
        name: "move to new file",
        old: "=== a.tsx\nexport const F = () => <a/>;\nfunction g() {}\n",
        new: "=== a.tsx\nfunction g() {}\n=== b.tsx\nimport os from 'os';\nexport const F = () => <a/>;\n",
        intent: "file \"a.tsx\" { move { export const F … } to file \"b.tsx\" } add file \"b.tsx\"",
    },
    Case {
        name: "copy",
        old: "=== a.js\nfunction f(x) {\n  a(x);\n  b(x);\n  return 1;\n}\n",
        new: "=== a.js\nfunction f(x) {\n  a(x);\n  b(x);\n  return 1;\n}\nfunction g(x) {\n  a(x);\n  b(x);\n  return 2;\n}\n",
        intent: "copy fn f to g { replace { 1 } => { 2 } }",
    },
    Case {
        name: "extract",
        old: "=== a.js\nfunction f(x) {\n  let s = 0;\n  for (const y of x) s += y;\n  return s;\n}\n",
        new: "=== a.js\nfunction f(x) {\n  return total(x);\n}\nfunction total(x) {\n  let s = 0;\n  for (const y of x) s += y;\n  return s;\n}\n",
        intent: "move { let s = 0; … return s; } => { return total(x); } to fn total",
    },
    Case {
        name: "extract a statement with no end",
        old: "=== a.js\nfunction f(a) {\n  switch (a) {\n    case 1:\n      b()\n  }\n  return a\n}\n",
        new: "=== a.js\nfunction f(a) {\n  g(a)\n  return a\n}\nfunction g(a) {\n  switch (a) {\n    case 1:\n      b()\n  }\n}\n",
        intent: "move { switch (a) { … } } => { g(a) } to fn g",
    },
    Case {
        name: "extract a statement with no end to a file",
        old: "=== a.js\nfunction f(a) {\n  if (a) {\n    b()\n  }\n  return a\n}\n=== c.js\nc()\n",
        new: "=== a.js\nfunction f(a) {\n  g(a)\n  return a\n}\n=== c.js\nc()\nfunction g(a) {\n  if (a) {\n    b()\n  }\n}\n",
        intent: "file \"a.js\" { move { if (a) { … } } => { g(a) } to fn g in file \"c.js\" }",
    },
    Case {
        name: "rename at a spread",
        old: "=== a.js\nconst a = [1];\nf(...a, a);\n",
        new: "=== a.js\nconst b = [1];\nf(...b, b);\n",
        intent: "rename const a => b",
    },
    Case {
        name: "inline fn",
        old: "=== a.js\nfunction f(x) {\n  a(x);\n  b(x);\n}\nfunction g(x) {\n  f(x);\n  c();\n}\n",
        new: "=== a.js\nfunction g(x) {\n  a(x);\n  b(x);\n  c();\n}\n",
        intent: "inline fn f into { f(x); }",
    },
    Case {
        name: "inline let",
        old: "=== a.js\nfunction f(x) {\n  const a = g(x);\n  return h(a);\n}\n",
        new: "=== a.js\nfunction f(x) {\n  return h(g(x));\n}\n",
        intent: "inline let a",
    },
    Case {
        name: "extract let",
        old: "=== a.js\nfunction f(x) {\n  return h(g(x));\n}\n",
        new: "=== a.js\nfunction f(x) {\n  const a = g(x);\n  return h(a);\n}\n",
        intent: "move { g(x) } => { a } to let a",
    },
    Case {
        name: "rename",
        old: "=== a.js\nfunction f(x) { return f(x); }\n",
        new: "=== a.js\nfunction g(x) { return g(x); }\n",
        intent: "rename f => g",
    },
    Case {
        name: "rename dollar",
        old: "=== a.js\nfunction $f(x) { return $f(x); }\n",
        new: "=== a.js\nfunction $g(x) { return $g(x); }\n",
        intent: "rename $f => $g",
    },
    Case {
        name: "rename fn",
        old: "=== a.js\nfunction f(x) { return f(x); }\n",
        new: "=== a.js\nfunction g(x) { return g(x); }\n",
        intent: "rename fn f => g",
    },
    Case {
        name: "rename local",
        old: "=== a.js\nfunction f(x) { const v = 1; return v; }\n",
        new: "=== a.js\nfunction f(x) { const w = 1; return w; }\n",
        intent: "rename local v => w",
    },
    Case {
        name: "rename field",
        old: "=== a.ts\nclass A { n = 1; f() { return this.n; } }\n",
        new: "=== a.ts\nclass A { m = 1; f() { return this.m; } }\n",
        intent: "rename field n => m",
    },
    Case {
        name: "rename interface",
        old: "=== a.ts\ninterface A {}\nlet x: A;\n",
        new: "=== a.ts\ninterface B {}\nlet x: B;\n",
        intent: "rename interface A => B",
    },
    Case {
        name: "text",
        old: "=== a.js\n// It has 20 bits.\nconst x = '20 bits', y = `20 bits ${x}`;\n",
        new: "=== a.js\n// It has 26 bits.\nconst x = '26 bits', y = `26 bits ${x}`;\n",
        intent: "text \"20 bits\" => \"26 bits\"",
    },
    Case {
        name: "comment",
        old: "=== a.js\n// One.\nx();\n",
        new: "=== a.js\n// Two.\nx();\n",
        intent: "comment \"One\" => \"// Two.\"",
    },
    Case {
        name: "add comment",
        old: "=== a.js\nx();\ny();\n",
        new: "=== a.js\nx();\n// Why.\ny();\n",
        intent: "add comment \"// Why.\" before { y(); }",
    },
    Case {
        name: "doc fn",
        old: "=== a.js\n/** One. */\nfunction f() {}\n",
        new: "=== a.js\n/** Two. */\nfunction f() {}\n",
        intent: "doc fn f",
    },
    Case {
        name: "doc method",
        old: "=== a.ts\nclass A {\n  f() {}\n}\n",
        new: "=== a.ts\nclass A {\n  /**\n   * Two.\n   */\n  f() {}\n}\n",
        intent: "doc fn f",
    },
    Case {
        name: "add parameter",
        old: "=== a.ts\nfunction f(a: A) {}\n",
        new: "=== a.ts\nfunction f(a: A, b?: B) {}\n",
        intent: "add { b?: B }",
    },
    Case {
        name: "add argument",
        old: "=== a.js\nf(a, c);\n",
        new: "=== a.js\nf(a, ...b, c);\n",
        intent: "add { ...b } after { a }",
    },
    Case {
        name: "add property",
        old: "=== a.js\nconst x = { a: 1, b };\n",
        new: "=== a.js\nconst x = { a: 1, c: 3, b };\n",
        intent: "add { c: 3 } after { a: 1 }",
    },
    Case {
        name: "add property method",
        old: "=== a.js\nconst x = { a: 1 };\n",
        new: "=== a.js\nconst x = { a: 1, f(y) { return y; } };\n",
        intent: "add fn f",
    },
    Case {
        name: "add element",
        old: "=== a.js\nconst x = [1, 3];\n",
        new: "=== a.js\nconst x = [1, 2, 3];\n",
        intent: "add { 2 } after { 1 }",
    },
    Case {
        name: "add decorator",
        old: "=== a.ts\nclass A {\n  f() {}\n}\n",
        new: "=== a.ts\n@Dec({ a: 1 })\nclass A {\n  f() {}\n}\n",
        intent: "add { @Dec({ a: 1 }) } before { class A … }",
    },
    Case {
        name: "add export",
        old: "=== a.js\nfunction f() {}\n",
        new: "=== a.js\nexport function f() {}\n",
        intent: "add { export } before { function f … }",
    },
    Case {
        name: "remove export",
        old: "=== a.js\nexport function f() {}\n",
        new: "=== a.js\nfunction f() {}\n",
        intent: "in fn f { remove { export } }",
    },
    Case {
        name: "import name",
        old: "=== a.ts\nimport { a, b } from 'x';\n",
        new: "=== a.ts\nimport { a, c as d, b } from 'x';\n",
        intent: "add { c as d } after { a }",
    },
    Case {
        name: "add import",
        old: "=== a.ts\nimport a from 'a';\n\nx();\n",
        new: "=== a.ts\nimport a from 'a';\nimport type { B } from './b';\n\nx();\n",
        intent: "add { import type { B } from './b'; }",
    },
    Case {
        name: "add case",
        old: "=== a.js\nswitch (x) {\n  case 1:\n    a();\n    break;\n  default:\n    b();\n}\n",
        new: "=== a.js\nswitch (x) {\n  case 1:\n    a();\n    break;\n  case 2: {\n    c();\n    break;\n  }\n  default:\n    b();\n}\n",
        intent: "add { case 2: { c(); break; } }",
    },
    Case {
        name: "in arm",
        old: "=== a.js\nswitch (x) {\n  case 1: a(1); break;\n  default: a(1);\n}\n",
        new: "=== a.js\nswitch (x) {\n  case 1: a(2); break;\n  default: a(1);\n}\n",
        intent: "in arm { 1 } { replace { a(1) } => { a(2) } }",
    },
    Case {
        name: "in let",
        old: "=== a.js\nfunction f() {\n  const x = g(1);\n  let y = g(1);\n}\n",
        new: "=== a.js\nfunction f() {\n  const x = g(2);\n  let y = g(1);\n}\n",
        intent: "in let x { replace { 1 } => { 2 } }",
    },
    Case {
        name: "in stmt",
        old: "=== a.js\nfunction f() {\n  x.a(g(1));\n  y.a(g(1));\n}\n",
        new: "=== a.js\nfunction f() {\n  x.a(g(2));\n  y.a(g(1));\n}\n",
        intent: "in stmt { x.a(…) } { replace { 1 } => { 2 } }",
    },
    Case {
        name: "template value",
        old: "=== a.js\nx(`a ${b(1)} c`);\n",
        new: "=== a.js\nx(`a ${b(2)} c`);\n",
        intent: "replace { 1 } => { 2 }",
    },
    Case {
        name: "bare block",
        old: "=== a.js\nfunction f() { { a(); b(); } }\n",
        new: "=== a.js\nfunction f() { { b(); a() } }\n",
        intent: "replace { { a(); b(); } } => { { b(); a(); } }",
    },
    Case {
        name: "arrow body",
        old: "=== a.js\nconst f = (x) => x + 1;\n",
        new: "=== a.js\nconst f = (x) => {\n  log(x);\n  return x + 1;\n};\n",
        intent: "replace { (x) => $e } => { (x) => { log(x); return $e; } }",
    },
    Case {
        name: "move file",
        old: "=== a.js\nx(1);\n",
        new: "=== b.ts\nx(2);\n",
        intent: "file \"a.js\" => \"b.ts\" { replace { 1 } => { 2 } }",
    },
    Case {
        name: "statement before a leading semicolon",
        old: "=== a.js\nfunction f() {}\n;[1].map(g)\n",
        new: "=== a.js\nh()\n;[1].map(g)\n",
        intent: "replace { function f() {} } => { h() }",
    },
    Case {
        name: "add before a leading semicolon",
        old: "=== a.js\na()\n;(b)()\n",
        new: "=== a.js\na()\nc()\n;(b)()\n",
        intent: "add { c() }",
    },
    Case {
        name: "replace overload body",
        old: "=== a.ts\nexport function f(a: A): A\nexport function f(a: A) {\n  return g(a, () => 1)\n}\nexport type B = 1\n",
        new: "=== a.ts\nexport function f(a: A): A\nexport function f(a: A) {\n  return a\n}\nexport type B = 1\n",
        intent: "replace { export function f(a: A) { return g(a, () => 1) } } => { export function f(a: A) { return a } }",
    },
    Case {
        name: "add equal statement",
        old: "=== a.js\nfunction f() {\n  g(1)\n}\n",
        new: "=== a.js\nfunction f() {\n  g(1)\n}\ng(1)\n",
        intent: "add { g(1) }",
    },
    Case {
        name: "add next to code that the grammar does not read",
        old: "=== a.ts\ntype C = {\n  <T, M extends A[] = []>(\n    i: S<T, [], M>,\n  ): Mu<St<T>, M>\n\n  <T>(): <M extends A[] = []>(\n    i: S<T, [], M>,\n  ) => Mu<St<T>, M>\n}\n",
        new: "=== a.ts\ntype A = 1\n\ntype C = {\n  <T, M extends A[] = []>(\n    i: S<T, [], M>,\n  ): Mu<St<T>, M>\n\n  <T>(): <M extends A[] = []>(\n    i: S<T, [], M>,\n  ) => Mu<St<T>, M>\n}\n",
        intent: "add { type A = 1 }",
    },
    Case {
        name: "drop a semicolon after a function",
        old: "=== a.js\na();\nfunction f() {\n  return 1;\n};\n",
        new: "=== a.js\na();\nfunction f() {\n  return 1;\n}\n",
        intent: "",
    },
    Case {
        name: "add semicolons",
        old: "=== a.js\na()\nb()\n",
        new: "=== a.js\na();\nb();\n",
        intent: "",
    },
    Case {
        name: "regex",
        old: "=== a.js\nx.replace(/a\\/[/]b/g, '');\n",
        new: "=== a.js\nx.replace(/a\\/[/]c/g, '');\n",
        intent: "replace { /a\\/[/]b/g } => { /a\\/[/]c/g }",
    },
    Case {
        name: "string quotes in intent",
        old: "=== a.js\nx('it\\'s');\n",
        new: "=== a.js\nx('it is');\n",
        intent: "replace { 'it\\'s' } => { 'it is' }",
    },
];

#[test]
fn the_check_accepts_each_statement_on_javascript() {
    Case::accept(CASES);
}

#[test]
fn no_wrong_file_on_javascript_is_accepted_and_no_answer_shows_a_mark() {
    Case::refuse(CASES);
}

#[test]
fn refine_writes_a_file_that_the_check_accepts_on_javascript() {
    Case::refine(CASES);
}

/// In a statement that the grammar does not read, a line break can end a statement.
#[test]
fn a_line_break_counts_in_code_that_the_grammar_does_not_read() {
    let file = |open: &str| {
        format!(
            "=== a.ts\ntype C = {{\n  <T, M extends A[] = []>(\n    i: S<T, [], M>,\n  ): Mu<St<T>, M>\n\n  <T>(): <M extends A[] = []>({open}i: S<T, [], M>,\n  ) => Mu<St<T>, M>\n}}\n"
        )
    };
    let (accepted, report) = Case::check((&file("\n"), &file("")), "");
    assert!(
        !accepted && report.contains("the grammar does not read a statement of this file"),
        "{report}"
    );
    assert!(Case::check((&file("\n"), &file("\n")), "").0);
}

#[test]
fn a_syntax_error_in_a_new_text_shows_no_mark() {
    let texts = (
        "=== a.ts\ninterface A<\n  B,\n> {}\nf()\n",
        "=== a.ts\ninterface A<\n  B,\n  C,\n> {}\nf()\n",
    );
    let (accepted, report) = Case::check(texts, "replace { B } => { B, C = }");
    assert!(
        !accepted && report.contains("does not parse") && !semilla_syntax::lang::marks::has_mark(&report),
        "{report}"
    );
}
