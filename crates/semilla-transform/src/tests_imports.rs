use crate::tests_map::Tree;

// A moved method can import an expression into an added conditional while its loop body
// moves to another method. Intermediate imports are not complete Rust expressions.
#[test]
fn a_nested_import_is_parsed_after_its_expression_arrives() {
    Tree {
        old: &[(
            "lib.rs",
            r"impl S {
    fn run(&self, xs: &[u8]) {
        let start = 1;
        for x in xs.iter().filter(|x| **x > 0) {
            act(x);
        }
    }
}
",
        )],
        new: &[
            ("lib.rs", ""),
            (
                "other.rs",
                r"impl S {
    fn run(&self, xs: &[u8]) {
        let start = 1;
        if let Some(result) = xs.iter().filter(|x| **x > 0).find_map(|x| self.one(x)) {
            return result;
        }
    }
    fn one(&self, x: &u8) -> Option<()> {
        act(x);
        None
    }
}
",
            ),
        ],
        intent: r#"step "Move a method and extract its loop body while carrying the iterator into a new conditional." {
    add file "other.rs"
    file "other.rs" { add impl { S } }
    file "lib.rs" {
        remove impl { S }
        in impl { S } {
            move fn run to impl { S } in file "other.rs" {
                add { if let Some(result) = $iter.find_map(|x| self.one(x)) { return result; } } after { let start … } {
                    move { xs.iter().filter(|x| **x > 0) } to $iter
                }
                move { for x in xs.iter().filter(…) { … } } => { } to fn one in impl { S } in file "other.rs" {
                    replace { for x in xs.iter().filter(…) { $..body } } => { $..body }
                    add { None } after { act(x); }
                }
            }
        }
    }
}
"#,
    }
    .origins_agree();
}

// Removing a loop joins its leading comment and its body's comment into one unit.
#[test]
fn a_comment_joined_by_an_extraction_has_an_origin_and_a_remover() {
    Tree {
        old: &[(
            "lib.rs",
            r"fn run() {
    // Outer.
    for x in xs {
        // Inner.
        act(x);
    }
}
 ",
        )],
        new: &[
            (
                "lib.rs",
                r"fn run() { each(); }
",
            ),
            (
                "other.rs",
                r"impl S {
    fn one() {
        // Outer.
        // Inner.
        act(x);
    }
}
 ",
            ),
        ],
        intent: r#"step "Extract a loop body with its two comments." {
 add file "other.rs"
 file "other.rs" { add impl { S } }
 file "lib.rs" {
  in fn run {
   move { for x in xs { … } } => { each(); } to fn one in impl { S } in file "other.rs" {
    replace { for x in xs { $..body } } => { $..body }
   }
  }
 }
}
"#,
    }
    .origins_agree();
}

impl Tree {
    fn origins_agree(&self) {
        self.equal();
        let files = |items: &[(&str, &str)]| {
            crate::files::Files::from_texts(items.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect())
        };
        let (old, new) = (files(self.old), files(self.new));
        let verdict = crate::Mapping {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .check();
        let properties = verdict.origin_properties().expect("an accepted intent has origins");
        assert!(
            properties.one_answer.is_ok() && properties.two_ways.is_ok() && properties.node_images.is_ok(),
            "{}",
            properties.line()
        );
    }
}
