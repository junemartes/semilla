//! The lowered trees keep each byte, and the marks give the layout its tokens.

use super::{Lang, Layout, marks};
use crate::rs::{SyntaxKind, SyntaxNode};

fn tree(lang: Lang, text: &str) -> SyntaxNode {
    let marked = marks::mark(lang, text);
    assert_eq!(marks::strip(&marked), text);
    let parsed = lang.parse(&marked);
    assert_eq!(parsed.errors, Vec::new(), "{text}");
    assert_eq!(parsed.root.text().to_string(), marked, "each byte is in one token");
    parsed.root
}

fn shown(lang: Lang, text: &str) -> String {
    marks::mark(lang, text)
        .replace(marks::END, "¶")
        .replace(marks::OPEN, "⇥")
        .replace(marks::CLOSE, "⇤")
}

#[test]
fn a_python_block_has_marks_at_its_edges() {
    let text = "def f(a):\n    if a:\n        return 1  # one\n    # inside\n    return 2\n# after\nx = [\n  1,\n]\n";
    let want = "def f(a):⇥\n    if a:⇥\n        return 1¶  # one⇤\n    # inside\n    return 2¶⇤\n# after\nx = [\n  1,\n]¶\n";
    assert_eq!(shown(Lang::Python, text), want);
}

#[test]
fn a_joined_line_is_one_line() {
    assert_eq!(shown(Lang::Python, "if a and \\\n    b:\n  c()\n"), "if a and \\\n    b:⇥\n  c()¶⇤\n");
}

#[test]
fn a_changed_indent_changes_the_marked_tokens() {
    let shape = |text: &str| shown(Lang::Python, text).split_whitespace().collect::<Vec<_>>().join(" ");
    assert_ne!(shape("if a:\n  b()\n  c()\n"), shape("if a:\n  b()\nc()\n"));
    assert_eq!(shape("if a:\n  b()\n"), shape("if a:\n        b()\n"));
}

#[test]
fn a_dedent_to_no_open_column_is_an_error() {
    let marked = marks::mark(Lang::Python, "if a:\n        b()\n    c()\n");
    assert_eq!(Lang::Python.parse(&marked).errors.len(), 1);
}

#[test]
fn an_automatic_semicolon_has_a_mark() {
    assert_eq!(
        shown(Lang::JavaScript, "function f() {\n  return\n  a\n}\n"),
        "function f() {\n  return¶\n  a¶\n}\n"
    );
    assert_eq!(shown(Lang::JavaScript, "let a = b\n(c)\nd()\n"), "let a = b\n(c)¶\nd()¶\n");
    assert_eq!(
        shown(Lang::TypeScript, "interface A {\n  a: string\n  b(): void;\n}\n"),
        "interface A {\n  a: string¶\n  b(): void;\n}\n"
    );
}

#[test]
fn a_part_with_holes_has_no_mark_after_its_last_statement() {
    let part = |lang, text| {
        marks::mark_part(lang, text)
            .replace(marks::END, "¶")
            .replace(marks::OPEN, "⇥")
            .replace(marks::CLOSE, "⇤")
    };
    assert_eq!(part(Lang::JavaScript, " a($x)\n $..b "), " a($x)¶\n $..b ");
    assert_eq!(part(Lang::JavaScript, " return "), " return ");
    assert_eq!(part(Lang::Python, " return $x "), " return $x ");
    assert_eq!(part(Lang::Python, " def f($..p): $..b "), " def f($..p):⇥ $..b⇤ ");
    assert_eq!(part(Lang::Python, " if a:\n    b()\n  c() "), " if a:⇥\n    b()¶⇤\n  c() ");
    assert_eq!(part(Lang::Python, " if a:\n    b() "), " if a:⇥\n    b()¶⇤ ");
}

#[test]
fn a_body_on_the_line_of_its_head_is_a_block() {
    assert_eq!(shown(Lang::Python, "if a: b(); c()\nelse: d()\n"), "if a:⇥ b(); c()¶⇤\nelse:⇥ d()¶⇤\n");
    assert_eq!(
        shown(Lang::Python, "x: int = 1\nmatch: int = 2\nif f(lambda: 1): y\nif z := 1: w\n"),
        "x: int = 1¶\nmatch: int = 2¶\nif f(lambda: 1):⇥ y¶⇤\nif z := 1:⇥ w¶⇤\n"
    );
}

/// A `…` is no hole of a tree: a part of a source can hold one, as code or in a statement side.
#[test]
fn a_part_with_the_sign_of_a_run_keeps_its_text() {
    for (lang, text) in [(Lang::Cpp, "class A { … };"), (Lang::JavaScript, "f(…)"), (Lang::Go, "x = …")] {
        let part = marks::mark_part(lang, text);
        assert_eq!(super::part::parse(lang, &part).root.text().to_string(), part);
    }
}

#[test]
fn a_part_keeps_its_text_and_its_holes() {
    let kinds = |lang: Lang, text: &str| {
        let part = marks::mark_part(lang, text);
        let parsed = super::part::parse(lang, &part);
        assert_eq!(parsed.root.text().to_string(), part);
        assert_eq!(parsed.errors, Vec::new(), "{text}");
        parsed.root.children().map(|node| node.kind()).collect::<Vec<_>>()
    };
    assert_eq!(kinds(Lang::TypeScript, "private $x: string"), [SyntaxKind::RECORD_FIELD]);
    assert_eq!(kinds(Lang::TypeScript, "m($..p): $t { $..b }"), [SyntaxKind::FN]);
    assert_eq!(
        kinds(Lang::JavaScript, "a: $x, b: ${y}_z"),
        [SyntaxKind::RECORD_EXPR_FIELD, SyntaxKind::RECORD_EXPR_FIELD]
    );
    assert_eq!(kinds(Lang::JavaScript, "case $x: $..b"), [SyntaxKind::MATCH_ARM]);
    assert_eq!(kinds(Lang::JavaScript, "`a ${$x} b`"), [SyntaxKind::EXPR_STMT]);
    assert_eq!(kinds(Lang::JavaScript, "else { $..b }"), [SyntaxKind::BLOCK_EXPR]);
    assert_eq!(kinds(Lang::Python, "except $e as e:\n  $..b"), [SyntaxKind::MATCH_ARM]);
    assert_eq!(kinds(Lang::Python, "*$y, **$z"), [SyntaxKind::PREFIX_EXPR, SyntaxKind::PREFIX_EXPR]);
    assert_eq!(
        kinds(Lang::Python, "self, *, k: int = 1"),
        [SyntaxKind::PARAM, SyntaxKind::PARAM, SyntaxKind::PARAM]
    );
    assert_eq!(
        kinds(Lang::Python, "case $p:\n  $..b\ncase _: $..c"),
        [SyntaxKind::MATCH_ARM, SyntaxKind::MATCH_ARM]
    );
}

#[test]
fn an_end_with_no_statement_is_a_space() {
    let marked = "if a:\u{EFFFE}\n  b()\u{10FFFE}\u{EFFFF}\u{10FFFE}\nc()\u{10FFFE}\n";
    let parsed = Lang::Python.parse(marked);
    let ends = parsed
        .root
        .descendants_with_tokens()
        .filter(|e| e.kind() == SyntaxKind::SEMICOLON)
        .count();
    assert_eq!((ends, parsed.errors), (2, Vec::new()));
}

#[test]
fn render_gives_each_block_its_indent() {
    let marked = "if a:\u{EFFFE}b()\u{10FFFE}\n c()\u{10FFFE}\u{EFFFF}\nd()\u{10FFFE}\n";
    assert_eq!(marks::render(Lang::Python, marked), "if a:b()\n    c()\nd()\n");
}

const PYTHON: &str = r#"#!/usr/bin/env python
"""Module doc."""
from __future__ import annotations
import os.path as p, sys
from .a.b import (c, d as e,)
from x import *

LIMIT: int = 3
a, (b, *c) = 1, (2, 3)

@app.route("/x", methods=["GET"])
@other
async def f(self, a, b: int = 1, *args, k=2, **kw) -> dict[str, int]:
    """Doc."""
    global g
    x = y = 1; z = 2
    x += 1
    self.a, o[1:2, ...] = 1, 2
    if x and not y or z:
        return x if y else z
    elif x is not None:
        raise ValueError(f"bad {x!r:>{w}} {o['a']:#x}") from e
    else:
        pass
    for i, j in enumerate(a), 2:
        if i: continue
        break
    else:
        yield i
    while (n := await g()) > 0:
        del n
    try:
        assert x, "m"
    except (A, B) as e:
        print(e)
    except C:
        ...
    else:
        pass
    finally:
        done()
    async with open(a) as h, lock:
        h.read()
    match x:
        case 1 | 2 if a:
            pass
        case Point(x=0, y=yy) as q:
            pass
        case [a, *rest]:
            pass
        case {"k": v}:
            pass
        case _:
            pass
    t = [q for q in a if q for r in q], {**a, "b": 1}, {1, 2}, (1,), lambda: 0, lambda a, *b: a
    return f(q for q in a) \
        + 1

class A(B, metaclass=M):
    x: int
    y = 1

    @property
    def p(self): return 1

if __name__ == "__main__":
    main()
"#;

#[test]
fn python_code_is_lowered_with_no_loss() {
    let root = tree(Lang::Python, PYTHON);
    let count = |kind| root.descendants().filter(|node| node.kind() == kind).count();
    assert_eq!(count(SyntaxKind::FN), 2);
    assert_eq!(count(SyntaxKind::TRAIT), 1);
    assert_eq!(count(SyntaxKind::RECORD_FIELD), 2);
    assert_eq!(count(SyntaxKind::MATCH_ARM), 7);
    assert_eq!(count(SyntaxKind::ERROR), 0);
}

const JS: &str = r#"#!/usr/bin/env node
'use strict'
import a, { b, c as d } from "x"
import * as ns from 'y';
export { a, d as default } from './z'
export * from "w"
/** Doc. */
export default async function* f(a, { b, c: [d], ...r } = {}, ...rest) {
  let x = 1, y
  const { p, q: z = 2 } = a
  if (a && !b || c ?? d) return x
  else if (y) { throw new Error(`bad ${x + `in ${y}`} end`) } else y++
  outer: for (let i = 0; i < 3; i++) { if (i) continue outer; else break }
  for (const [k, v] of Object.entries(a)) k.m?.(v)
  for (k in a);
  while (x--) { x }
  do { x() } while (x)
  switch (a) { case 1: case 'b': f(); break; default: g() }
  try { x } catch ({ m }) { m } finally { z }
  const g = (a) => a ? /[/]x/g.test(a) : { a, b: 1, [c]: 2, m() { return this.#p }, get h() { return 1 }, ...o }
  const h = async a => { await a; }, k = function n() {}
  a?.b[c] = typeof d === 'x', delete a.b
  yield* a
  debugger
}
export const T = 1
class A extends B {
  #p = 1
  static s
  static { init() }
  constructor(a) { super(a) }
  async *g() {}
}
module.exports = { A }
"#;

#[test]
fn javascript_code_is_lowered_with_no_loss() {
    let root = tree(Lang::JavaScript, JS);
    let count = |kind| root.descendants().filter(|node| node.kind() == kind).count();
    assert_eq!(count(SyntaxKind::FN), 5);
    assert_eq!(count(SyntaxKind::USE), 4);
    assert_eq!(count(SyntaxKind::ERROR), 0);
}

const TS: &str = r#"
declare module "m" { export function g(a: string): void }
declare const D: number
export abstract class A<T extends object = {}> extends B<T> implements C, D {
  @Input() private readonly x?: string = "a"
  static #y: Map<string, number[]>;
  abstract run(a?: number): Promise<void>
  constructor(private a: string, public b = 1) { super() }
  get z(): T | undefined { return this.a as unknown as T }
  [k: string]: unknown
}
export interface I extends J { a: string; b?(x: number): void, readonly c: [a: 1, b?: 2]; new (x: 1): I; (y: 2): void }
type U<T> = T extends (infer R)[] ? { [K in keyof T]?: T[K] } : `a${string}` | typeof x | (() => void)
export enum E { A, B = "b", C = 1 << 2 }
const enum F { X }
namespace N.M { export const x = 1 }
export type { U }
import type { V } from "v"
function over(a: string): string
function over(a: any): asserts a is string { return a! satisfies string }
let v = <any>w
export = v
"#;

#[test]
fn typescript_code_is_lowered_with_no_loss() {
    let root = tree(Lang::TypeScript, TS);
    let count = |kind| root.descendants().filter(|node| node.kind() == kind).count();
    assert_eq!(count(SyntaxKind::ENUM), 2);
    assert_eq!(count(SyntaxKind::ERROR), 0);
}

/// An import can have no list of names.
#[test]
fn an_import_with_an_equals_sign_gives_a_name() {
    let names = |text: &str| -> Vec<String> {
        let root = tree(Lang::TypeScript, text);
        assert!(root.descendants().all(|node| node.kind() != SyntaxKind::ERROR), "{text}");
        let new = root.descendants().filter(|node| node.kind() == SyntaxKind::RENAME);
        new.map(|name| name.text().to_string()).collect()
    };
    assert_eq!(names("import fs = require(\"fs\");\n"), ["fs"]);
    assert_eq!(names("import Cell = Model.Inner.Cell;\n"), ["Cell"]);
    assert_eq!(names("export import Cell = Model.Cell;\n"), ["Cell"]);
}

/// The old modules of Node have no `export`: they write each function to a property.
#[test]
fn a_function_at_a_property_is_an_item() {
    let names = |text: &str| -> Vec<String> {
        let root = tree(Lang::JavaScript, text);
        let items = root.children().filter(|node| node.kind() == SyntaxKind::CONST);
        let names = items.filter_map(|item| item.children().find(|node| node.kind() == SyntaxKind::NAME));
        names.map(|name| name.text().to_string()).collect()
    };
    let text = "exports.a = function () {\n  b()\n}\nA.prototype.c = async (d) => d;\nmodule.exports.E = class { }\n";
    assert_eq!(names(text), ["a", "c", "E"]);
    let others = "exports.a = 1\na = function () { }\nexports[a] = () => 1\nexports.b += () => 1\nfunction f() { this.g = () => 1 }\n";
    assert_eq!(names(others), [""; 0]);
}

#[test]
fn a_format_can_have_a_value() {
    let root = tree(Lang::Python, "f\"{n:>{width}.{len(m)}f}, {k!r:{w}} {j:>3}\"\n");
    let names = root.descendants().filter(|node| node.kind() == SyntaxKind::NAME_REF);
    assert_eq!(
        names.map(|name| name.text().to_string()).collect::<Vec<_>>(),
        ["n", "width", "len", "m", "k", "w", "j"]
    );
}

#[test]
fn jsx_text_is_a_token_and_its_line_breaks_are_layout() {
    let text = "const a = (\n  <div className=\"x\" {...p}>\n    Hello <b>{name}</b> !\n    <Br/>\n  </div>\n)\n";
    let root = tree(Lang::Tsx, text);
    let texts: Vec<String> = root
        .descendants_with_tokens()
        .filter(|e| e.kind() == super::JSX_TEXT)
        .map(|e| e.to_string().trim().to_string())
        .collect();
    assert_eq!(texts, ["Hello", "!"]);
}

/// The code of an unsaved edit can have no name for an item: each name node has the token that a
/// reader of the tree asks for, and each error has a place between two characters.
#[test]
fn a_missing_name_is_an_error_with_no_node() {
    let cases = [
        (Lang::JavaScript, "function a() {\n  b()\n"),
        (Lang::JavaScript, "class A { () { b() } }\n"),
        (Lang::JavaScript, "import { a as } from 'b'\n"),
        (Lang::TypeScript, "enum A { B, C  1 }\n"),
        (Lang::TypeScript, "namespace A { export const = 1 }\nfunction (a: B): void {}\n"),
        (Lang::Python, "class A:\n    def b(self, c=1, , **d):\n        pass\n"),
    ];
    for (lang, text) in cases {
        let marked = marks::mark(lang, text);
        let parsed = lang.parse(&marked);
        assert!(!parsed.errors.is_empty(), "{text}");
        assert!(parsed.errors.iter().all(|(at, _)| marked.is_char_boundary(*at)), "{text}");
        assert_eq!(parsed.root.text().to_string(), marked);
        let mut names = parsed
            .root
            .descendants()
            .filter(|node| matches!(node.kind(), SyntaxKind::NAME | SyntaxKind::NAME_REF));
        let empty = names.find(|name| name.first_child_or_token().is_none_or(|first| first.as_token().is_none()));
        assert_eq!(empty, None, "{text}");
    }
}

/// The rules that hold for each language: a new one is in the list, its files are its own, and its
/// grammar fits the library.
#[test]
fn each_language_is_complete() {
    let last = Lang::ALL.iter().map(|lang| *lang as usize).max();
    assert_eq!(last, Some(Lang::ALL.len() - 1), "a language is not in the list");
    for lang in Lang::ALL {
        let own = |end: &&&str| Lang::of_path(&format!("a.{end}")) != Some(*lang);
        assert_eq!(
            lang.extensions().iter().find(own),
            None,
            "{lang:?} has an extension of a different language"
        );
        assert_eq!(lang.parse("").errors, Vec::new(), "{lang:?}");
        assert!(lang.is_comment(lang.comments().line), "{lang:?}");
        // A line break ends a statement, or only a directive of the preprocessor.
        assert_eq!(
            marks::has_mark(&marks::mark(*lang, "a\nb\n#c\n")),
            lang.layout() != Layout::Free,
            "{lang:?}"
        );
    }
}

#[test]
fn a_comment_and_an_attribute_belong_to_the_item_below_them() {
    let above = [
        (Lang::Rust, "    #[test]"),
        (Lang::TypeScript, "@Component({})"),
        (Lang::Java, "     * A box. */"),
        (Lang::Python, "# A box."),
        (Lang::Go, "// A box."),
        (Lang::Cpp, "template <typename T>"),
    ];
    let wrong = above.iter().find(|(lang, line)| !lang.is_above_item(line));
    assert_eq!(wrong, None);
    let other = [
        (Lang::Rust, "*a = 1;"),
        (Lang::Python, "a = 1"),
        (Lang::Go, "@"),
        (Lang::C, ""),
        (Lang::Java, "}"),
    ];
    let wrong = other.iter().find(|(lang, line)| lang.is_above_item(line));
    assert_eq!(wrong, None);
}

#[test]
fn a_family_has_one_syntax() {
    let family = |lang: Lang| Lang::ALL.iter().filter(|other| lang.is_family(**other)).count();
    assert_eq!([Lang::Rust, Lang::JavaScript, Lang::Python].map(family), [1, 3, 1]);
}
