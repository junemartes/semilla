//! The refined intent file: each coarse statement with a finer form that the check accepts is
//! replaced by that form, at its place. Each other byte of the file stays.

/// The text of an intent file.
pub(crate) struct Refine<'a> {
    pub(crate) text: &'a str,
    /// The language of the code of the text outside its `file` entries.
    pub(crate) lang: semilla_syntax::lang::Lang,
}

impl Refine<'_> {
    /// The text with each form of `edits` in place of the bytes of its statement. The first
    /// line of a form takes the place of the first byte of the statement; each other line of
    /// the form gets the indent of the line of the statement, and one step of the indent of
    /// the file for each 8 spaces at its start. A line of a language other than Rust keeps its
    /// own spaces after that indent.
    pub(crate) fn apply(&self, edits: &[((usize, usize), String)]) -> String {
        let mut edits = edits.to_vec();
        edits.sort_by_key(|((lo, _), _)| std::cmp::Reverse(*lo));
        let step = self.step();
        let all = crate::regions::Intent::of(self.text, self.lang);
        edits.iter().fold(self.text.to_string(), |text, ((lo, hi), form)| {
            let indent = self.indent(*lo);
            let layout = all.list_lang(*lo) != semilla_syntax::lang::Lang::Rust;
            let lines: Vec<String> = form
                .trim_end()
                .lines()
                .enumerate()
                .map(|(k, line)| {
                    let body = line.trim_start_matches(' ');
                    let depth = (line.len() - body.len()) / 8;
                    if k == 0 || body.is_empty() {
                        body.to_string()
                    } else if layout {
                        // The spaces at the start of a line are a part of the code.
                        format!("{indent}{line}")
                    } else {
                        format!("{indent}{}{body}", step.repeat(depth))
                    }
                })
                .collect();
            format!("{}{}{}", &text[..*lo], lines.join("\n"), &text[*hi..])
        })
    }

    /// One step of the indent of the file: the white space at the start of the first line
    /// that has some, else 4 spaces.
    pub(crate) fn step(&self) -> &str {
        self.text
            .lines()
            .map(|line| &line[..line.len() - line.trim_start().len()])
            .find(|head| !head.is_empty())
            .unwrap_or("    ")
    }

    /// The white space before byte `at` on its line, or nothing when the line has other text
    /// before it.
    pub(crate) fn indent(&self, at: usize) -> &str {
        let start = self.text[..at].rfind('\n').map_or(0, |k| k + 1);
        let head = &self.text[start..at];
        if head.chars().all(char::is_whitespace) { head } else { "" }
    }
}
