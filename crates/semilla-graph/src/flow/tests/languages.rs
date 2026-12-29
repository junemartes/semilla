//! The boxes of the languages that are not Rust. The rows of a drawing are the rows of the source,
//! so a word of the language stays in the head of its box.

use super::Fixture;
use crate::facts::{Home, Place, Symbol};

#[test]
fn a_branch_of_python_has_the_comment_of_its_line_in_the_head() {
    let fixture = Fixture::at(
        "src/a.py",
        "def a(x):\n    if x:  # why\n        one()\n    elif y:\n        two()\n    else:\n        return 3\n",
    );
    assert_eq!(
        fixture.boxes(),
        [
            "If: if x: # why",
            "  [yes]",
            "    Run: one()",
            "  [else if] elif y:",
            "    Run: two()",
            "  [else] else: -> ends",
            "    Run: return 3 -> Return"
        ]
    );
}

#[test]
fn the_blocks_of_python_after_a_loop_and_a_try_have_lanes() {
    let fixture = Fixture::at(
        "src/a.py",
        "def a(x):\n    for i in x:\n        if i: break\n    else:\n        none()\n    try:\n        one()\n    except E:\n        raise\n    else:\n        two()\n    finally:\n        three()\n    with b as c:\n        four()\n",
    );
    assert_eq!(
        fixture.boxes(),
        [
            "Loop: for i in x:",
            "  []",
            "    Run: if i: break",
            "  [no break]",
            "    Run: none()",
            "Scope: try:",
            "  []",
            "    Run: one()",
            "  [] except E: -> ends",
            "    Run: raise -> Stop",
            "  [no error] else:",
            "    Run: two()",
            "  [] finally:",
            "    Run: three()",
            "Scope: with b as c:",
            "  []",
            "    Run: four()"
        ]
    );
}

#[test]
fn a_closure_in_a_call_of_typescript_keeps_the_other_arguments() {
    let fixture = Fixture::at(
        "src/a.ts",
        "const a = (x) => async (y) => {\n  if (x)\n    one()\n  else\n    two()\n  useEffect(() => {\n    three()\n  }, [y])\n}\n",
    );
    assert_eq!(
        fixture.boxes(),
        [
            "If: if (x)",
            "  [yes]",
            "    Run: one()",
            "  [else] else",
            "    Run: two()",
            "Closure: useEffect(() => {",
            "  [] -> ends",
            "    Run: three()",
            "  tail }, [y])"
        ]
    );
}

/// The old modules of Node write each function to a property.
#[test]
fn a_function_at_a_property_has_boxes() {
    let text = "exports.a = function (x) {\n  if (x) {\n    one()\n  }\n}\nA.prototype.b = (y) => {\n  two()\n}\n";
    let functions = Fixture::at("src/a.js", text).flow().functions;
    assert_eq!(functions.into_keys().collect::<Vec<_>>(), [1, 6]);
}

#[test]
fn a_case_of_javascript_with_no_break_runs_on() {
    let fixture = Fixture::at(
        "src/a.js",
        "function a(x) {\n  switch (x) {\n    case 1:\n      one()\n    case 2: {\n      two()\n      break\n    }\n    case 3:\n      return\n  }\n  do {\n    three()\n  } while (b)\n  return c?.each((d) => {\n    four(d)\n  })\n}\n",
    );
    assert_eq!(
        fixture.boxes(),
        [
            "Match: switch (x) {",
            "  [] case 1: -> next case",
            "    Run: one()",
            "  [] case 2: {",
            "    Run: two() break -> Break",
            "  [] case 3: -> ends",
            "    Run: return -> Return",
            "Loop: do {",
            "  []",
            "    Run: three()",
            "  tail while (b)",
            "Chain: return c -> Leaves",
            "  [fn] ?.each((d) => {",
            "    Run: four(d)"
        ]
    );
}

#[test]
fn a_select_of_go_waits_and_a_switch_does_not_run_on() {
    let fixture = Fixture::at(
        "a.go",
        "package p\nfunc a(x int) {\n\tfor {\n\t\tselect {\n\t\tcase <-b:\n\t\t\treturn\n\t\tcase c <- 1:\n\t\t\tone()\n\t\t}\n\t}\n}\nfunc d(x int) {\n\tswitch x {\n\tcase 1:\n\t\tone()\n\t\tfallthrough\n\tdefault:\n\t\tpanic(\"no\")\n\t}\n\tgo func() {\n\t\ttwo()\n\t}()\n}\n",
    );
    assert_eq!(
        fixture.boxes(),
        [
            "Loop: for { -> Leaves",
            "  []",
            "    Match: select {",
            "      [] case <-b: -> ends",
            "        Run: return -> Return",
            "      [] case c <- 1:",
            "        Run: one()",
            "Match: switch x {",
            "  [] case 1: -> next case -> ends",
            "    Run: one() fallthrough",
            "  [] default: -> ends",
            "    Run: panic(\"no\") -> Stop",
            "Closure: go func() {",
            "  [] -> ends",
            "    Run: two()",
            "  tail }()"
        ]
    );
}

#[test]
fn a_switch_of_java_has_a_value() {
    let fixture = Fixture::at(
        "A.java",
        "class A {\n  int a(int x) {\n    synchronized (this) {\n      one();\n    }\n    int y = switch (x) {\n      case 1 -> 2;\n      default -> {\n        yield 3;\n      }\n    };\n    while (true) {\n      throw e;\n    }\n  }\n}\n",
    );
    assert_eq!(
        fixture.boxes(),
        [
            "Scope: synchronized (this) {",
            "  []",
            "    Run: one();",
            "Match: int y = switch (x) {",
            "  [] case 1 -> 2;",
            "  [] default -> {",
            "    Run: yield 3; -> Break",
            "Loop: while (true) { -> Leaves",
            "  [] -> ends",
            "    Run: throw e; -> Stop"
        ]
    );
}

#[test]
fn a_directive_of_the_preprocessor_is_a_decision() {
    let fixture = Fixture::at(
        "a.cc",
        "int a(int x) {\n#ifdef B\n  if (x)\n  {\n    one();\n  }\n#endif\n  p->each([&](int y) {\n    two(y);\n  });\n  for (;;) {\n    goto end;\n  }\nend:\n  return 1;\n}\n",
    );
    assert_eq!(
        fixture.boxes(),
        [
            "If: #ifdef B",
            "  [yes]",
            "    If: if (x) {",
            "      [yes]",
            "        Run: one();",
            "  tail #endif",
            "Chain: p",
            "  [fn] ->each([&](int y) {",
            "    Run: two(y);",
            "Loop: for (;;) { -> Leaves",
            "  [] -> ends",
            "    Run: goto end; -> Break",
            "Run: end: return 1;"
        ]
    );
}

#[test]
fn a_switch_with_no_default_can_have_no_case() {
    let fixture = Fixture::at(
        "a.c",
        "int a(int x) {\n  switch (x) {\n    case 1:\n      return 1;\n  }\n  return 2;\n}\n",
    );
    let rows = [
        "Match: switch (x) {",
        "  [] case 1: -> ends",
        "    Run: return 1; -> Return",
        "  [no case]",
        "Run: return 2; -> Return",
    ];
    assert_eq!(fixture.boxes(), rows);
}

#[test]
fn a_comment_above_the_first_statement_of_a_case_is_in_its_box() {
    let text = "func a(x int) {\n\tswitch {\n\t// above\n\tcase x > 1: // same\n\t\t// below\n\t\tone()\n\t}\n}\n";
    let rows = ["Match: switch {", "  [] // above case x > 1: // same", "    Run: // below one()"];
    assert_eq!(Fixture::at("a.go", text).boxes(), rows);
}

#[test]
fn a_function_with_no_result_type_of_its_own_stops() {
    let exits = |path: &'static str, text: &'static str, signature: &str| {
        let place = Place {
            path: path.to_string(),
            line: 1,
            column: 0,
        };
        let symbol = Symbol {
            signature: signature.to_string(),
            home: Home::At {
                place,
                name: "fail".to_string(),
            },
            ..Symbol::default()
        };
        Fixture::at(path, text).item("fail", symbol).boxes().len()
    };
    let script = "function a() {\n  fail()\n  b()\n}\n";
    assert_eq!(exits("a.ts", script, "function fail(): never"), 2);
    assert_eq!(exits("a.ts", script, "function fail(): void"), 1);
    let python = "def a():\n    fail()\n    b()\n";
    assert_eq!(exits("a.py", python, "def fail() -> NoReturn"), 2);
    assert_eq!(exits("a.py", python, "def fail() -> None"), 1);
}

#[test]
fn the_title_has_the_words_before_the_name_of_a_function() {
    let signs = |path, text| Fixture::at(path, text).signs("nbry");
    let method = "class A {\n  static async a(b) {\n    return b\n  }\n}\n";
    assert_eq!(signs("a.ts", method), ["n static", "n async", "n a", "b {", "r return"]);
    // The type of the result is before the name, so the head stays whole.
    assert_eq!(signs("a.c", "int a(void) {\n  return 1;\n}\n"), ["b {", "r return"]);
    // An inner function also has its own card.
    let inner = "def a():\n    def b():\n        return 1\n    return b\n";
    assert_eq!(signs("a.py", inner), ["n def", "n a", "n def", "n b", "r return", "r return"]);
}

#[test]
fn the_braces_of_an_object_are_no_layout() {
    let fixture = Fixture::at("a.js", "function a() {\n  const b = {\n    c: 1,\n  }\n  if (b) {\n    c()\n  }\n}\n");
    assert_eq!(fixture.signs("b"), ["b {", "b {"]);
}

#[test]
fn a_return_of_a_method_in_an_object_leaves_only_the_method() {
    let fixture = Fixture::at("a.js", "function a() {\n  return {\n    b() {\n      return 1\n    },\n  }\n}\n");
    let functions = fixture.flow().functions;
    assert_eq!(functions[&1].inner_returns, [4]);
    assert_eq!(functions[&3].inner_returns, [0; 0]);
}

/// The types that the definitions of a file can read without.
fn types(path: &'static str, text: &'static str) -> Vec<String> {
    let types = Fixture::at(path, text).flow().types;
    types.iter().map(|found| format!("{}: {}", found.pattern, found.text)).collect()
}

#[test]
fn a_type_after_a_name_is_an_explicit_type() {
    let script = "class A { size: number = 1 }\nfunction f(a?: number, ...b: string[]) {\n  const c: Map<string, A> = new Map()\n  let d: A\n}\n";
    assert_eq!(types("src/a.ts", script), ["a: number", "...b: string[]", "c: Map<string,A>", "d: A"]);
    // A name alone is no definition in Python, so a variable with no value keeps its type.
    let python = "class A:\n    size: int = 1\ndef f(a: int = 2):\n    b: int\n    c: str = ''\n";
    assert_eq!(types("src/a.py", python), ["a: int", "c: str"]);
    assert_eq!(types("src/A.java", "class A { void f(int a) { String b = c(); } }\n"), [""; 0]);
}

/// The path and the text of a file.
type Source = (&'static str, &'static str);

/// A call `a.run(…)` with a closure, in TypeScript and in Java.
const SCRIPT: Source = ("src/a.ts", "function f(a) {\n  a.run((b) => {\n    if (b) c(b)\n  })\n}\n");
const JAVA: Source = ("src/A.java", "class A { void f() {\n  a.run(b -> {\n    if (b) { c(b); }\n  });\n} }\n");

/// True when the closure of the call runs for each item. `method` is the symbol of `run`, from `file`.
fn is_each((path, text): Source, file: &str, method: &str) -> bool {
    let place = Place {
        path: file.to_string(),
        ..Place::default()
    };
    let name = "run".to_string();
    let symbol = Symbol {
        id: format!("server {file} {method}"),
        home: Home::At { place, name },
        ..Symbol::default()
    };
    let boxes = Fixture::at(path, text).item("run", symbol).boxes();
    boxes.iter().any(|line| line.trim_start().starts_with("[each]"))
}

#[test]
fn a_closure_that_runs_for_each_item_says_it() {
    let script = |method| is_each(SCRIPT, "/typescript/lib/lib.d.ts", method);
    let methods = [
        "Array#map().",
        "ReadonlyArray#some().",
        "Map#forEach().",
        "Array#sort().",
        "Promise#then().",
    ];
    assert_eq!(methods.map(script), [true, true, true, false, false]);
    let java = |method| is_each(JAVA, "/java/java.base/A.java", method);
    let methods = [
        "Stream#filter(Predicate).",
        "Iterable#forEach(Consumer).",
        "Map#replaceAll(BiFunction).",
        "Stream#sorted(Comparator).",
        "Optional#map(Function).",
    ];
    assert_eq!(methods.map(java), [true, true, true, false, false]);
    // A type of the project can have the same name and do a different thing.
    assert!(!is_each(SCRIPT, "src/b.ts", "Array#map()."));
}
