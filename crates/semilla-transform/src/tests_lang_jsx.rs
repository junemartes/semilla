//! Statements on the elements of JSX: a space between two children is text that the page shows.

use super::Case;

const CASES: &[Case] = &[
    Case {
        name: "jsx attribute",
        old: "=== a.tsx\nconst A = () => <a b=\"1\" c={d}>x</a>;\n",
        new: "=== a.tsx\nconst A = () => <a b=\"1\" e={f} c={d}>x</a>;\n",
        intent: "add { e={f} } after { b=\"1\" }",
    },
    Case {
        name: "jsx child",
        old: "=== a.jsx\nconst A = () => <a>\n  <b/>\n</a>;\n",
        new: "=== a.jsx\nconst A = () => <a>\n  <b/>\n  <c d={e}/>\n</a>;\n",
        intent: "add { <c d={e}/> } after { <b/> }",
    },
    Case {
        name: "jsx text",
        old: "=== a.jsx\nconst A = () => <a>One thing</a>;\n",
        new: "=== a.jsx\nconst A = () => <a>Two things</a>;\n",
        intent: "text \"One thing\" => \"Two things\"",
    },
    Case {
        name: "jsx element",
        old: "=== a.jsx\nconst A = () => <a>One</a>;\n",
        new: "=== a.jsx\nconst A = () => <b>One</b>;\n",
        intent: "replace { <a>One</a> } => { <b>One</b> }",
    },
    Case {
        name: "jsx first child",
        old: "=== a.jsx\nconst A = () => <a><b/></a>;\n",
        new: "=== a.jsx\nconst A = () => <a><c/><b/></a>;\n",
        intent: "add { <c/> } before { <b/> }",
    },
    Case {
        name: "jsx text words",
        old: "=== a.jsx\nconst A = () => <p>It's {n} item, don't worry</p>;\n",
        new: "=== a.jsx\nconst A = () => <p>It's {n} items, don't worry</p>;\n",
        intent: "text \"item,\" => \"items,\"",
    },
    Case {
        name: "jsx value",
        old: "=== a.jsx\nconst A = () => <p a={() => { b(1) }}>{c && <d/>}</p>;\n",
        new: "=== a.jsx\nconst A = () => <p a={() => { b(2) }}>{c && <d/>}</p>;\n",
        intent: "replace { b(1) } => { b(2) }",
    },
    Case {
        name: "jsx value to value",
        old: "=== a.jsx\nconst A = () => <a>{n}</a>;\n",
        new: "=== a.jsx\nconst A = () => <a>{f(n)}</a>;\n",
        intent: "replace { {n} } => { {f(n)} }",
    },
    Case {
        name: "jsx add value",
        old: "=== a.jsx\nconst A = () => <a><b/></a>;\n",
        new: "=== a.jsx\nconst A = () => <a><b/>{n}</a>;\n",
        intent: "add { {n} } after { <b/> }",
    },
    Case {
        name: "jsx wrap",
        old: "=== a.jsx\nconst A = () => <a>\n  <b/>\n</a>;\n",
        new: "=== a.jsx\nconst A = () => <a>\n  {c && <b/>}\n</a>;\n",
        intent: "replace { <b/> } => { {c && <b/>} }",
    },
];

#[test]
fn the_check_accepts_each_statement_on_jsx() {
    Case::accept(CASES);
}

#[test]
fn no_wrong_file_with_jsx_is_accepted_and_no_answer_shows_a_mark() {
    Case::refuse(CASES);
}

#[test]
fn refine_writes_a_file_that_the_check_accepts_on_jsx() {
    Case::refine(CASES);
}
