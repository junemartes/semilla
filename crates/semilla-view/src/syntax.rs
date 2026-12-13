/// A preorder stream permits lazy expansion without nesting the JSON
/// as deeply as the source. A token has a range and no children.
#[derive(serde::Serialize)]
pub struct SyntaxEntry {
    parent: Option<usize>,
    kind: String,
    start: usize,
    end: usize,
    token: bool,
}

impl SyntaxEntry {
    #[must_use]
    pub fn of(text: &str) -> Vec<Self> {
        use semilla_syntax::rs::{Edition, WalkEvent, ast};
        let root = ast::SourceFile::parse(text, Edition::Edition2021).syntax_node();
        let mut path = Vec::new();
        let mut entries = Vec::new();
        root.preorder_with_tokens().for_each(|event| match event {
            WalkEvent::Enter(node) => {
                let parent = path.last().copied();
                path.push(entries.len());
                entries.push(SyntaxEntry {
                    parent,
                    kind: format!("{:?}", node.kind()),
                    start: usize::from(node.text_range().start()),
                    end: usize::from(node.text_range().end()),
                    token: node.as_token().is_some(),
                });
            }
            WalkEvent::Leave(_) => {
                path.pop();
            }
        });
        entries
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn syntax_ranges_recover_all_tokens_including_unicode_and_trivia() {
        let text = "trait Run { fn run(&self); } // café\n";
        let entries = super::SyntaxEntry::of(text);
        assert!(entries[0].parent.is_none());
        assert!(entries.iter().skip(1).all(|entry| entry.parent.is_some()));
        assert!(entries.iter().any(|entry| entry.kind == "TRAIT"));
        assert_eq!(
            entries.iter().filter(|e| e.token).map(|e| &text[e.start..e.end]).collect::<String>(),
            text
        );
    }
}
