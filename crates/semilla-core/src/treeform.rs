//! [R138-2] The form of a step with a tree intent file (design 138): the result line of the check
//! of the file and the frame of its review view. Each reader of a stored step prints this form
//! for such a step, and no typed statement, no proposal, and no map of Semilla.

use serde::{Deserialize, Serialize};

/// The line of a result with no compiled level (phase 1, or a check with no build): the
/// statements have no judgment yet.
pub const NOT_CONNECTED: &str = "note: this result has no compiled level (phase 1, or a check with no build): the statements have no judgment yet";

/// The form of a step with a tree intent file, from the check of the stored trees and the
/// stored text of the file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeForm {
    /// The path of the intent file in the repository folder.
    pub path: String,
    /// The result line of the check: `result: EQUAL: …`.
    pub result: String,
    /// The frame of the review view: its head (the counts and the flags) and its contents
    /// (each step of the file with its sentence, each statement with the counts of its lines).
    pub frame: String,
    /// The count of the changed lines of the step. An accepted file states each of them.
    pub changed_lines: usize,
    /// [R140-2] The number of each statement of the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub statements: Vec<usize>,
    /// [R138-6] The judgment of each statement by the compiled level. `None`: the result has
    /// no compiled level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judgment: Option<crate::treejudge::Judgment>,
    /// [R142-4] Each statement of the file with its pairs: the change tree of the step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<TreeStatement>,
    /// [R152-1] The review view of the library after its frame, cut at each statement: the
    /// lines under each statement, in the order of the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub view: Vec<ViewBlock>,
}

/// [R152-1] The part of the review view of one statement, as the library prints it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewBlock {
    pub number: usize,
    /// The lines of the view before the statement: a blank line, the sentence of a step, a
    /// scope (`file "P"`, `in fn f`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<String>,
    /// The head of the statement (its text, also on more lines) and each line under it.
    pub lines: Vec<String>,
}

/// [R142-4] One statement of a tree intent file in the change tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeStatement {
    pub number: usize,
    /// The sentence of the step of the statement.
    pub step: String,
    /// The text of the statement as the file writes it.
    pub text: String,
    /// Each pair that is not kept, as `KIND OLD -> NEW` with the file, the lines, and the label
    /// of each side.
    pub pairs: Vec<TreePairLine>,
}

/// [R142-4] One pair of a statement in the change tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreePairLine {
    /// `added`, `removed`, `changed`, `moved`, `copied`, or `group`.
    pub kind: String,
    pub old: Vec<String>,
    pub new: Vec<String>,
}

impl TreeForm {
    /// The lines of the form in the output of a reader, with no indent.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let head = [
            format!("intent file `{}` (a list of transformations of the old syntax tree):", self.path),
            self.result.clone(),
        ];
        head.into_iter()
            .chain(self.frame.lines().filter(|line| !line.is_empty()).map(str::to_string))
            .chain([self.remaining_line()])
            .chain(
                self.judgment
                    .as_ref()
                    .map_or_else(|| vec![NOT_CONNECTED.to_string()], crate::treejudge::Judgment::lines),
            )
            .collect()
    }

    /// [R152-2] The review of the step: the frame of the view (the head and the contents), then
    /// for each statement its lines from the view of the library and its judgment, then the
    /// line of the map check. No indent.
    #[must_use]
    pub fn review_lines(&self) -> Vec<String> {
        let blocks = self.view.iter().flat_map(|block| {
            let pad = " ".repeat(block.indent());
            let judgment = self.judgment_of(block.number).map_or_default(|judgment| {
                std::iter::once(format!("{pad}judgment: {}", judgment.head()))
                    .chain(judgment.details().into_iter().map(|line| format!("{pad}  {line}")))
                    .collect::<Vec<String>>()
            });
            block.before.iter().chain(&block.lines).cloned().chain(judgment)
        });
        self.frame.lines().map(str::to_string).chain(blocks).chain(self.tail()).collect()
    }

    /// [R152-2] The judgment of the statement `number`; `None` with no compiled level.
    #[must_use]
    pub fn judgment_of(&self, number: usize) -> Option<&crate::treejudge::StatementJudgment> {
        self.judgment
            .iter()
            .flat_map(|judgment| &judgment.statements)
            .find(|statement| statement.number == number)
    }

    /// [R152-2] The lines after the statements: the map check and each difference that is not in
    /// a statement, or the line of a result with no compiled level.
    #[must_use]
    pub fn tail(&self) -> Vec<String> {
        self.judgment
            .as_ref()
            .map_or_else(|| vec![NOT_CONNECTED.to_string()], crate::treejudge::Judgment::tail)
    }

    /// [R138-3] The line of the remaining diff: an accepted file states each changed line, so
    /// no changed line is without a statement.
    #[must_use]
    pub fn remaining_line(&self) -> String {
        format!(
            "remaining diff: 0 hunk(s), 0 of {} changed line(s) with no statement (an accepted tree intent file states each changed line)",
            self.changed_lines
        )
    }
}

impl ViewBlock {
    /// [R152-1] Cuts the review view of the library at each statement. `review` is the text of
    /// the view and `frame` its frame (the head and the contents, with the same lines in each
    /// fold). The contents name the statements in the order of the view; the head line of a
    /// statement is `[N] TEXT` after its indent. The lines between two statements that are
    /// blank, the sentence of a step, or a scope go before the second one. The blocks hold each
    /// line of the view after the frame, in its order.
    #[must_use]
    pub fn cut(review: &str, frame: &str) -> Vec<ViewBlock> {
        let numbers = frame
            .lines()
            .skip_while(|line| *line != "contents:")
            .filter_map(|line| line.trim_start().strip_prefix('[')?.split_once("] ")?.0.parse::<usize>().ok());
        let body: Vec<&str> = review.lines().skip(frame.lines().count()).collect();
        let starts: Vec<(usize, usize)> = numbers
            .scan(0, |from, number| {
                let head = format!("[{number}] ");
                let at = *from + body[*from..].iter().position(|line| line.trim_start().starts_with(&head))?;
                *from = at + 1;
                Some((number, at))
            })
            .collect();
        let first = starts.first().map_or(body.len(), |(_, at)| *at);
        let ends = starts.iter().skip(1).map(|(_, at)| *at).chain([body.len()]);
        let owned = |lines: &[&str]| lines.iter().map(|line| (*line).to_string()).collect::<Vec<String>>();
        let mut before = owned(&body[..first]);
        starts
            .iter()
            .zip(ends)
            .map(|((number, start), end)| {
                let mut lines = owned(&body[*start..end]);
                let tail = if end == body.len() {
                    0
                } else {
                    lines.iter().skip(1).rev().take_while(|line| ViewBlock::frame_line(line)).count()
                };
                let next = lines.split_off(lines.len() - tail);
                ViewBlock {
                    number: *number,
                    before: std::mem::replace(&mut before, next),
                    lines,
                }
            })
            .collect()
    }

    /// True for a line of the view that is no line of a statement: a blank line, the sentence
    /// of a step, or a scope.
    fn frame_line(line: &str) -> bool {
        let line = line.trim_start();
        line.is_empty() || line.starts_with("step \"") || line.starts_with("file \"") || line.starts_with("in ")
    }

    /// The indent of the lines under the statement: the indent of its head and the width of
    /// its number.
    #[must_use]
    pub fn indent(&self) -> usize {
        let head = self.lines.first().map_or("", String::as_str);
        let label = head.trim_start().split_once("] ").map_or(0, |(number, _)| number.len() + 2);
        head.len() - head.trim_start().len() + label
    }

    /// The lines under the head of the statement, with the indent of [`ViewBlock::indent`]
    /// taken off: a place, a line of code with its sign, a note. The lines of a head on more
    /// lines come first.
    #[must_use]
    pub fn under(&self) -> Vec<String> {
        let indent = self.indent();
        self.lines
            .iter()
            .skip(1)
            .map(|line| match (line.get(..indent), line.get(indent..)) {
                (Some(pad), Some(rest)) if pad.trim().is_empty() => rest.to_string(),
                _ => line.trim_start().to_string(),
            })
            .collect()
    }

    /// The text of the head of the statement: its first line with no indent and no number.
    #[must_use]
    pub fn head(&self) -> &str {
        let head = self.lines.first().map_or("", |line| line.trim_start());
        head.split_once("] ").map_or(head, |(_, text)| text)
    }
}

/// [R152-2] The review of the steps of a change set with a tree intent file.
pub struct StepsReview<'s> {
    pub steps: &'s [crate::StepReport],
}

impl StepsReview<'_> {
    /// The terminal text, in the order of the steps: for each step its head line and the lines
    /// of [`TreeForm::review_lines`], each as the library prints it.
    #[must_use]
    pub fn text(&self) -> String {
        self.steps
            .iter()
            .filter_map(|step| Some((step, step.tree.as_ref()?)))
            .fold(String::new(), |mut out, (step, form)| {
                crate::text::put_line(&mut out, &format!("step {}  {}", step.step, crate::text::quoted(&step.intent)));
                form.review_lines()
                    .iter()
                    .for_each(|line| crate::text::put_line(&mut out, &if line.is_empty() { String::new() } else { format!("  {line}") }));
                out.push('\n');
                out
            })
    }
}

/// [R142-4] The change tree of a change set whose steps each have a tree intent file: each step,
/// each statement of its file with its judgment, and each pair of the statement.
pub struct FormTree<'f> {
    /// The forms of the steps, with the number of each step.
    pub forms: Vec<(usize, &'f TreeForm)>,
}

impl FormTree<'_> {
    /// The root node of the change tree.
    #[must_use]
    pub fn tree(&self) -> crate::view::TreeNode {
        let steps = self.forms.iter().map(|(step, form)| form.step_node(*step)).collect();
        FormTree::node("change set".into(), "change set".into(), crate::view::Status::Changed, steps)
    }

    fn node(id: String, label: String, status: crate::view::Status, children: Vec<crate::view::TreeNode>) -> crate::view::TreeNode {
        crate::view::TreeNode {
            id,
            label,
            status,
            category: None,
            compare: None,
            build_code: None,
            claims: Vec::new(),
            diff: None,
            summary: None,
            steps: Vec::new(),
            children,
        }
    }
}

impl TreeForm {
    /// [R142-4] The node of one step: each statement with the head line of its judgment, and each
    /// pair of the statement.
    fn step_node(&self, step: usize) -> crate::view::TreeNode {
        let judged: std::collections::BTreeMap<usize, String> = self
            .judgment
            .iter()
            .flat_map(|judgment| &judgment.statements)
            .map(|statement| (statement.number, statement.head()))
            .collect();
        let statements = self
            .items
            .iter()
            .map(|statement| {
                let pairs = statement
                    .pairs
                    .iter()
                    .enumerate()
                    .map(|(at, pair)| pair.node(&format!("step {step} [{}] pair {at}", statement.number)))
                    .collect();
                let mut node = FormTree::node(
                    format!("step {step} [{}]", statement.number),
                    format!("[{}] {}", statement.number, statement.text),
                    crate::view::Status::Changed,
                    pairs,
                );
                node.summary = judged.get(&statement.number).cloned();
                node
            })
            .collect();
        let title = self.items.first().map_or_default(|statement| statement.step.clone());
        FormTree::node(
            format!("step {step}"),
            format!("step {step} \"{title}\""),
            crate::view::Status::Changed,
            statements,
        )
    }
}

impl TreePairLine {
    /// The node of the pair: its kind gives the marker; the label names its two sides.
    fn node(&self, id: &str) -> crate::view::TreeNode {
        let status = match self.kind.as_str() {
            "added" => crate::view::Status::Added,
            "removed" => crate::view::Status::Removed,
            "moved" | "copied" => crate::view::Status::Moved,
            _ => crate::view::Status::Changed,
        };
        let label = match (self.old.is_empty(), self.new.is_empty()) {
            (true, _) => self.new.join(", "),
            (_, true) => self.old.join(", "),
            _ => format!("{} -> {}", self.old.join(", "), self.new.join(", ")),
        };
        FormTree::node(id.to_string(), format!("{} {label}", self.kind), status, Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_has_the_result_line_the_frame_and_no_proposal() {
        let form = TreeForm {
            path: ".semilla/intent/step.intent".into(),
            result: "result: EQUAL: 1 statements, 0 false; 0 errors of the intent file; 0 files differ".into(),
            frame: "review: 1 files; 1 statements (rewrite 1)\n\ncontents:\nstep \"Raise.\"\n  [1] rewrite { 2 } => { 3 }  (changed -1 +1)\n".into(),
            changed_lines: 2,
            judgment: None,
            statements: vec![1],
            items: vec![TreeStatement {
                number: 1,
                step: "Raise.".into(),
                text: "rewrite { 2 } => { 3 }".into(),
                pairs: vec![TreePairLine {
                    kind: "changed".into(),
                    old: vec!["src/lib.rs:2-2 fn a".into()],
                    new: vec!["src/lib.rs:2-2 fn a".into()],
                }],
            }],
            view: Vec::new(),
        };
        // [R142-4] The change tree is the tree of the file: the step, the statement, the pair.
        let tree = FormTree { forms: vec![(0, &form)] }.tree().render();
        assert!(tree.contains("~ step 0 \"Raise.\""), "{tree}");
        assert!(tree.contains("~ [1] rewrite { 2 } => { 3 }"), "{tree}");
        assert!(tree.contains("~ changed src/lib.rs:2-2 fn a -> src/lib.rs:2-2 fn a"), "{tree}");
        let lines = form.lines();
        assert_eq!(lines[1], form.result);
        assert!(lines.iter().any(|line| line == "  [1] rewrite { 2 } => { 3 }  (changed -1 +1)"));
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("remaining diff: 0 hunk(s), 0 of 2 changed line(s) with no statement"))
        );
        assert_eq!(lines.last().map(String::as_str), Some(NOT_CONNECTED));
        // Negative: the form has no typed statement and no proposal.
        assert!(!lines.iter().any(|line| line.contains("`s.") || line.contains("proposed by Semilla")));
    }

    /// A view of the library with two steps, a scope, and a statement on two lines.
    const VIEW: &str = "review: 1 files; 3 statements\nflags: none\n\ncontents:\nstep \"One.\"\n  [1] rewrite { 2 } => { 3 }  (changed -1 +1)\nstep \"Two.\"\n  [2] replace { a } => {\n  [3] add fn b  (new 1)\n\nstep \"One.\"\n  [1] rewrite { 2 } => { 3 }\n      src/lib.rs:2 -> 2 fn a\n      -    2  x(2)\n      +    2  x(3)\n\nstep \"Two.\"\n  file \"src/lib.rs\"\n    [2] replace { a } => {\n            b\n        }\n        src/lib.rs:4 -> 4 fn c\n        -    4  a\n        +    4  b\n    [3] add fn b\n        + src/lib.rs:6 fn b\n        +    6  fn b() {}\n";

    #[test]
    fn the_view_is_cut_at_each_statement_and_keeps_each_line() {
        let frame = &VIEW[..=VIEW.find("\n\nstep \"One.\"\n  [1] rewrite { 2 } => { 3 }\n      src").unwrap_or(0)];
        let blocks = ViewBlock::cut(VIEW, frame);
        assert_eq!(blocks.iter().map(|block| block.number).collect::<Vec<_>>(), vec![1, 2, 3]);
        // Each line of the view after the frame is in one block, in its order.
        let joined: Vec<&str> = blocks
            .iter()
            .flat_map(|block| block.before.iter().chain(&block.lines))
            .map(String::as_str)
            .collect();
        assert_eq!(joined, VIEW.lines().skip(frame.lines().count()).collect::<Vec<_>>());
        assert_eq!(blocks[1].before, vec!["", "step \"Two.\"", "  file \"src/lib.rs\""]);
        assert_eq!((blocks[1].indent(), blocks[1].head()), (8, "replace { a } => {"));
        assert_eq!(blocks[1].under()[..3], ["    b".to_string(), "}".into(), "src/lib.rs:4 -> 4 fn c".into()]);
        assert_eq!(blocks[2].under(), vec!["+ src/lib.rs:6 fn b", "+    6  fn b() {}"]);
        // The review: each statement with its lines, then its judgment, then the map check.
        let form = TreeForm {
            frame: frame.to_string(),
            view: blocks,
            judgment: Some(crate::treejudge::Judgment {
                statements: vec![crate::treejudge::StatementJudgment {
                    number: 1,
                    code: true,
                    equal: vec!["`a` (src/lib.rs:2): equivalent".into()],
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..TreeForm::default()
        };
        let lines = form.review_lines();
        let at = |text: &str| lines.iter().position(|line| line == text);
        assert!(
            at("      +    2  x(3)") < at("      judgment: 1 body: 1 with equal compiled code, 0 with a compiled difference"),
            "{lines:#?}"
        );
        assert!(at("        equal: `a` (src/lib.rs:2): equivalent").is_some(), "{lines:#?}");
        assert_eq!(lines.first().map(String::as_str), Some("review: 1 files; 3 statements"));
        assert!(
            lines.last().is_some_and(|line| line.starts_with("map check: 0 compiled difference(s)")),
            "{lines:#?}"
        );
        // Negative: a statement with no judgment gets no judgment line.
        assert_eq!(lines.iter().filter(|line| line.contains("judgment:")).count(), 1, "{lines:#?}");
    }
}
