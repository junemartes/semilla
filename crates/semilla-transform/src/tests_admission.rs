use crate::admission::Admission;
use crate::intent::Parser;

#[test]
fn the_catalog_checks_whole_file_operations_inside_groups() {
    for statement in ["file \"old.md\"\n// reason\nchanged", "file \"old.md\"\n => \"new.md\"\nchanged"] {
        let text = format!("step \"Publish the guide.\" {{\n{statement}\n}}");
        let err = Admission::check(&Parser::parse(&text), false).unwrap_err();
        assert!(err.contains("intent line 2: explain the changes inside \"old.md\""), "{err}");
    }
}

#[test]
fn data_hunks_belong_to_a_step_with_an_explanation() {
    let hunk = r#"file "a.md" changed hunks "-1 +1""#;
    for text in [hunk.to_owned(), format!("step \"   \" {{ {hunk} }}")] {
        let err = Admission::check(&Parser::parse(&text), false).unwrap_err();
        assert!(err.contains("under a step that explains them"), "{err}");
    }
    let explained = format!("step \"Replace the retired command in the example.\" {{ {hunk} }}");
    assert_eq!(Admission::check(&Parser::parse(&explained), false), Ok(()));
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
    assert_eq!(Admission::check(&Parser::parse(text), false), Ok(()));
}
