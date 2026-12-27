use semilla_syntax::lang::{Lang, marks};
use semilla_syntax::rs::{TextSize, WalkEvent};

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
    /// The tree of `text` in the language of the file `path`; `None` for a file with no syntax
    /// tree. A mark of the layout is not in the text: a range counts the bytes without the
    /// marks, and a token that is only a mark has no entry.
    #[must_use]
    pub fn of(path: &str, text: &str) -> Option<Vec<Self>> {
        let lang = Lang::of_path(path)?;
        let marked = marks::mark(lang, text);
        let after: Vec<usize> = marked
            .char_indices()
            .filter(|(_, c)| marks::is_mark(*c))
            .map(|(at, c)| at + c.len_utf8())
            .collect();
        // Each mark has the same count of bytes.
        let offset = |at: TextSize| {
            let at = usize::from(at);
            at - after.partition_point(|end| *end <= at) * marks::END.len_utf8()
        };
        let mut path = Vec::new();
        let mut entries = Vec::new();
        lang.parse(&marked).root.preorder_with_tokens().for_each(|event| match event {
            WalkEvent::Enter(part) => {
                let parent = path.last().copied();
                path.push(entries.len());
                let entry = SyntaxEntry {
                    parent,
                    kind: lang.kind_name(&part),
                    start: offset(part.text_range().start()),
                    end: offset(part.text_range().end()),
                    token: part.as_token().is_some(),
                };
                entries.extend(Some(entry).filter(|entry| !entry.token || entry.start < entry.end));
            }
            WalkEvent::Leave(_) => {
                path.pop();
            }
        });
        Some(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::SyntaxEntry;

    #[test]
    fn syntax_ranges_recover_all_tokens_including_unicode_and_trivia() {
        let samples = [
            ("a.rs", "trait Run { fn run(&self); } // café\n", "TRAIT"),
            (
                "a.py",
                "class Run(Base):\n    \"\"\"é\"\"\"\n    def run(self):\n        raise Error(f\"{self.é}\")  # café\n\nx = 1\n",
                "CLASS",
            ),
            (
                "a.js",
                "class Run { run() { throw new Error(`é ${this.x}`) } }\nlet a = 1 // café\nrun()\n",
                "CLASS",
            ),
            ("a.ts", "interface Run { run(): void }\nconst é = 1\nlet b: A | B\n", "INTERFACE"),
            ("a.tsx", "const a = <Run é=\"1\">café {x}</Run>\nrun()\n", "ELEMENT"),
        ];
        for (path, text, kind) in samples {
            let entries = SyntaxEntry::of(path, text).unwrap();
            assert!(entries[0].parent.is_none());
            assert!(
                entries.iter().skip(1).all(|entry| entry.parent.is_some_and(|up| !entries[up].token)),
                "{path}"
            );
            assert!(entries.iter().any(|entry| entry.kind == kind), "{path}");
            assert_eq!(
                entries.iter().filter(|e| e.token).map(|e| &text[e.start..e.end]).collect::<String>(),
                text
            );
        }
        assert!(SyntaxEntry::of("a.md", "# Title").is_none());
    }
}
