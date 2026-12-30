//! Statements on the text of comments and docs in JavaScript, TypeScript, and Python. A line break
//! of a text is the end of a comment line and the start of the next one.

use super::Case;

const CASES: &[Case] = &[
    Case {
        name: "the lines of a comment `//`",
        old: "=== a.js\nfunction f() {\n  // The first line\n  // goes to the end.\n  a()\n}\n",
        new: "=== a.js\nfunction f() {\n  // The first row\n  // goes to an end.\n  a()\n}\n",
        intent: "file \"a.js\" { text \"line\\ngoes to the\" => \"row\\ngoes to an\" }\n",
    },
    Case {
        name: "the lines of a doc comment with their marker",
        old: "=== a.js\n/**\n * The first line\n * goes to the end.\n */\nfunction f() {}\n",
        new: "=== a.js\n/**\n * The first row\n * goes to an end.\n */\nfunction f() {}\n",
        intent: "file \"a.js\" { text \"line\\n * goes to the\" => \"row\\n * goes to an\" }\n",
    },
    Case {
        name: "a new line and an empty line in a doc comment",
        old: "=== a.ts\nclass A {\n  /**\n   * The first line\n   *\n   * and the end.\n   */\n  f() {}\n}\n",
        new: "=== a.ts\nclass A {\n  /**\n   * The first row\n   * has more\n   *\n   * or an end.\n   */\n  f() {}\n}\n",
        intent: "file \"a.ts\" { text \"line\\n\\nand the\" => \"row\\nhas more\\n\\nor an\" }\n",
    },
    Case {
        name: "a doc comment on one line gets a second line",
        old: "=== a.js\nclass A {\n  /** The first line. */\n  f() {}\n}\n",
        new: "=== a.js\nclass A {\n  /** The first line\n   * has more. */\n  f() {}\n}\n",
        intent: "file \"a.js\" { text \"line.\" => \"line\\nhas more.\" }\n",
    },
    Case {
        name: "a comment `/* … */` whose lines have no marker",
        old: "=== a.js\nfunction f() {\n  /* The first line\n     goes to the end. */\n  a()\n}\n",
        new: "=== a.js\nfunction f() {\n  /* The first row\n     goes to an end. */\n  a()\n}\n",
        intent: "file \"a.js\" { text \"line\\ngoes to the\" => \"row\\ngoes to an\" }\n",
    },
    Case {
        name: "the lines of a comment of Python",
        old: "=== a.py\ndef f():\n    # The first line\n    # goes to the end.\n    a()\n",
        new: "=== a.py\ndef f():\n    # The first row\n    # goes to an end.\n    a()\n",
        intent: "file \"a.py\" { text \"line\\ngoes to the\" => \"row\\ngoes to an\" }\n",
    },
    Case {
        name: "a comment of Python gets a second line",
        old: "=== a.py\n# The first line\na()\n",
        new: "=== a.py\n# The first line\n# has more\na()\n",
        intent: "file \"a.py\" { text \"line\" => \"line\\nhas more\" }\n",
    },
    Case {
        name: "the lines of a docstring with no indent in the text",
        old: "=== a.py\nclass A:\n    \"\"\"The first line.\n\n    More goes to the end.\n    \"\"\"\n",
        new: "=== a.py\nclass A:\n    \"\"\"The first row.\n\n    Less goes to the end.\n    \"\"\"\n",
        intent: "file \"a.py\" { text \"line.\\n\\nMore\" => \"row.\\n\\nLess\" }\n",
    },
    Case {
        name: "the lines of a docstring as they are in the file",
        old: "=== a.py\ndef f():\n    \"\"\"The first line\n    goes to the end.\n    \"\"\"\n    a()\n",
        new: "=== a.py\ndef f():\n    \"\"\"The first row\n    goes to an end.\n    \"\"\"\n    a()\n",
        intent: "file \"a.py\" { text \"line\\n    goes to the\" => \"row\\n    goes to an\" }\n",
    },
    Case {
        name: "the docstring of a module has no indent",
        old: "=== a.py\n\"\"\"The first line\ngoes to the end.\"\"\"\na()\n",
        new: "=== a.py\n\"\"\"The first row\ngoes to an end.\"\"\"\na()\n",
        intent: "file \"a.py\" { text \"line\\ngoes to the\" => \"row\\ngoes to an\" }\n",
    },
    Case {
        name: "a doc comment goes to a different function",
        old: "=== a.js\n/** The doc of f. */\nfunction f() {}\n\nfunction g() {}\n",
        new: "=== a.js\nfunction f() {}\n\n/** The doc of f. */\nfunction g() {}\n",
        intent: "file \"a.js\" { move comment \"doc of f\" to before { function g() {} } }\n",
    },
];

#[test]
fn the_check_accepts_each_statement_on_a_comment() {
    Case::accept(CASES);
}

#[test]
fn no_wrong_file_is_accepted_and_no_answer_shows_a_mark() {
    Case::refuse(CASES);
}

#[test]
fn refine_writes_a_file_that_the_check_accepts() {
    Case::refine(CASES);
}

/// A line with its marker fits only the comment line as it is in the file.
#[test]
fn a_marker_of_a_text_is_the_marker_of_the_file() {
    for (path, old, from) in [
        ("a.js", "/**\n * One\n * two.\n */\nf()\n", "One\n *  two"),
        ("a.py", "# One\n# two.\nf()\n", "One\n#  two"),
        ("a.py", "f()\n# One\n## two.\ng()\n", "One\ntwo"),
        ("a.py", "f()\n# One\n\n# two.\ng()\n", "One\ntwo"),
    ] {
        let file = format!("=== {path}\n{old}");
        let (_, report) = Case::check((&file, &file), &format!("file \"{path}\" {{ text {from:?} => \"x\" }}"));
        assert!(report.contains("holds the text"), "{from:?}\n{report}");
    }
}

/// An empty line of a doc comment ends at its marker in Rust too.
#[test]
fn an_empty_line_of_a_text_is_a_marker_with_no_space() {
    let (old, new) = (
        "=== a.rs\n/// One\n///\n/// two.\nfn f() {}\n",
        "=== a.rs\n/// Three\n///\n/// four\n///\n/// five.\nfn f() {}\n",
    );
    let (accepted, report) = Case::check((old, new), "text \"One\\n\\ntwo\" => \"Three\\n\\nfour\\n\\nfive\"");
    assert!(accepted, "{report}");
}

/// Each line of a comment is a line of the review: the lines after the first one too.
#[test]
fn the_review_of_a_new_file_shows_each_line_of_its_comments() {
    let new_file = Case {
        name: "a new file with a comment of three lines",
        old: "=== b.py\nx = 1\n",
        new: "=== b.py\nx = 1\n=== a.py\nimport b\n\n# ---\n# SAFE\n# ---\n\nf()\n",
        intent: "add file \"a.py\"",
    };
    let (report, accepted, view) = new_file.run();
    assert!(accepted, "{report}");
    assert!(view.contains("+    4  # SAFE\n"), "{view}");
}

/// A line of a changed comment that is equal in the two files is no changed line.
#[test]
fn the_review_of_a_text_statement_shows_only_the_changed_lines_of_its_comment() {
    let text = Case {
        name: "a new line in a comment",
        old: "=== a.js\nfunction f() {\n  // The first line\n  // goes to the end.\n  a()\n}\n",
        new: "=== a.js\nfunction f() {\n  // The first line\n  // has more and\n  // goes to the end.\n  a()\n}\n",
        intent: "text \"line\\ngoes\" => \"line\\nhas more and\\ngoes\"",
    };
    let (report, accepted, view) = text.run();
    assert!(accepted, "{report}");
    assert!(view.contains("+    3  // has more and\n"), "{view}");
    assert!(view.contains("lines: new 0, removed 0, changed -0 +1,"), "{view}");
}
