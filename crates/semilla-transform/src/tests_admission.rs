use crate::admission::Admission;
use crate::intent::Parser;

#[test]
fn the_catalog_checks_whole_file_operations_inside_groups() {
    for statement in ["file \"old.md\"\n// reason\nchanged", "file \"old.md\"\n => \"new.md\"\nchanged"] {
        let text = format!("step \"Publish the guide.\" {{\n{statement}\n}}");
        let err = Admission::check(&Parser::parse(&text, semilla_syntax::lang::Lang::Rust), false).unwrap_err();
        assert!(err.contains("intent line 2: explain the changes inside \"old.md\""), "{err}");
    }
}

#[test]
fn each_statement_needs_an_explanation() {
    for stmt in [
        r#"file "a.md" changed "a" => "b""#,
        r#"file "a.md" changed { delete "old" }"#,
        r#"files under "d" ending ".md" changed "a" => "b""#,
        r#"file "a.toml" changed key "package.version""#,
        r#"add file "a.txt""#,
        r#"file "a.rs" { add fn main }"#,
    ] {
        for text in [stmt.to_owned(), format!("step \"   \" {{ {stmt} }}")] {
            let err = Admission::check(&Parser::parse(&text, semilla_syntax::lang::Lang::Rust), false).unwrap_err();
            assert!(err.contains("under a step"), "{err}");
        }
        let explained = format!("step \"Publish the example.\" {{ {stmt} }}");
        assert_eq!(
            Admission::check(&Parser::parse(&explained, semilla_syntax::lang::Lang::Rust), false),
            Ok(())
        );
    }
}

#[test]
fn coordinates_do_not_explain_a_file_edit() {
    let bad = r#"step "Change the command." { file "a" changed hunks "-1 +1" }"#;
    assert!(Admission::check(&Parser::parse(bad, semilla_syntax::lang::Lang::Rust), false).is_err());
}

#[test]
fn a_quoted_or_commented_statement_is_data() {
    let text = r#"
        // file "ignored" changed
        step "Demonstrate the file statement." {
            file "guide.md" changed "file \"old\" changed" => "file \"new\" changed"
            file "old.txt" => "new.txt"
        }
    "#;
    assert_eq!(Admission::check(&Parser::parse(text, semilla_syntax::lang::Lang::Rust), false), Ok(()));
}

#[test]
fn a_review_needs_statements_even_under_nested_scopes() {
    for text in ["", "// empty", r#"step "Publish." {}"#, r#"step "Publish." { file "a.rs" {} }"#] {
        assert!(
            Admission::check(&Parser::parse(text, semilla_syntax::lang::Lang::Rust), false).is_err(),
            "{text}"
        );
    }
}
