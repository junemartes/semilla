//! The directives of the preprocessor: their ends, and their lowering.
//!
//! A line break ends a directive, so each directive has a mark at its end. A `#if` around
//! statements is a choice of the build: an `IF_EXPR` with a block for each branch. A `#if` around
//! declarations, members, or cases stands between them: each line of it is a statement of its own.

use tree_sitter::Node;

use super::super::Lang;
use super::super::lower::Lower;
use super::super::marks::{self, CLOSE, END, OPEN};
use super::super::scan::{Piece, Scan};
use super::CFamily;
use super::declarations::Place;
use crate::rs::SyntaxKind;

/// The search for the ends of the directives of a text.
#[derive(Default)]
struct Directives {
    marks: Vec<(usize, char)>,
    /// The end of the last token of the open directive.
    last: Option<usize>,
    /// The count of the tokens of the open directive, and true after a `#define`.
    count: usize,
    define: bool,
    /// True when the value of a macro starts with a bracket after a space (`#define A (1)`).
    value: bool,
    /// True when no token is on the line so far.
    fresh: bool,
    /// The last piece of the text so far.
    before: Option<Piece>,
}

/// A child of a directive with the name of its field.
type Part<'t> = (Option<&'t str>, Node<'t>);

impl Directives {
    /// True for a space with the end of a line. The line break after a `\\` ends none.
    fn ends_line(space: &str) -> bool {
        let rest = space
            .strip_prefix('\\')
            .map_or(space, |joined| joined.split_once('\n').map_or("", |(_, rest)| rest));
        rest.contains('\n')
    }

    /// Reads the piece `text` that starts at byte `at`.
    fn read(&mut self, (at, piece, text): (usize, Piece, &str)) {
        match piece {
            Piece::Space if Directives::ends_line(text) => {
                self.close();
                self.fresh = true;
            }
            Piece::Space | Piece::Comment => {}
            _ if self.last.is_some() => {
                self.count += 1;
                self.define |= self.count == 2 && text == "define";
                // `#define A(x) 1` takes an argument, and `#define A (x)` does not: only the space
                // tells it, so the value gets marks around it.
                if self.define && self.count == 4 && text == "(" && matches!(self.before, Some(Piece::Space | Piece::Comment)) {
                    self.marks.push((at, OPEN));
                    self.value = true;
                }
                self.last = Some(at + text.len());
            }
            _ => {
                if self.fresh && text == "#" {
                    (self.last, self.count, self.define, self.value) = (Some(at + 1), 1, false, false);
                }
                self.fresh = false;
            }
        }
        self.before = Some(piece);
    }

    fn close(&mut self) {
        if let Some(end) = self.last.take() {
            self.marks.extend(self.value.then_some((end, CLOSE)));
            self.marks.push((end, END));
        }
    }
}

impl CFamily {
    /// The place of each mark of the directives of a text.
    pub(super) fn directives(lang: Lang, text: &str) -> Vec<(usize, char)> {
        let mut found = Directives {
            fresh: true,
            ..Directives::default()
        };
        let mut scan = Scan::new(lang, text, 0);
        while let Some((start, piece)) = scan.step() {
            found.read((start, piece, &text[start..scan.at]));
        }
        found.close();
        found.marks
    }
}

impl Lower<'_, CFamily> {
    /// Writes a directive. `visit` writes each node between the lines of a `#if`.
    pub(super) fn directive(&mut self, node: Node<'_>, place: Place, visit: impl Fn(&mut Self, Node<'_>) + Copy) {
        let at = self.start(node);
        match node.kind() {
            "preproc_include" => self.wrap(SyntaxKind::USE, at, |me| {
                me.each(node, |me, field, child| match field {
                    Some("path") => me.wrap(SyntaxKind::USE_TREE, me.start(child), |me| me.path_of(child, SyntaxKind::STRING)),
                    _ => me.leaf(child),
                });
                me.mark(END);
            }),
            "preproc_def" | "preproc_function_def" => self.wrap(SyntaxKind::MACRO_RULES, at, |me| {
                me.each(node, |me, field, child| match field {
                    Some("name") => me.name(SyntaxKind::NAME, child, SyntaxKind::IDENT),
                    Some("parameters") => me.wrap(SyntaxKind::TOKEN_TREE, me.start(child), |me| me.inside(child)),
                    _ => me.leaf(child),
                });
                me.macro_text();
                me.mark(END);
            }),
            "preproc_call" => self.wrap(SyntaxKind::EXPR_STMT, at, |me| {
                me.each(node, |me, field, child| match field {
                    Some("argument") => me.macro_text(),
                    _ => me.token(SyntaxKind::BUILTIN_KW, child),
                });
                me.mark(END);
            }),
            _ if place == Place::Body => self.wrap(SyntaxKind::EXPR_STMT, at, |me| {
                me.choice(node, visit);
                me.mark(END);
            }),
            _ => self.lines(node, visit),
        }
    }

    /// The children of a `#if` in its two parts: the line of its head, and what is after it.
    fn split(node: Node<'_>) -> (Vec<Part<'_>>, Vec<Part<'_>>) {
        let mut head = Self::children(node);
        let value = head.iter().position(|(field, _)| matches!(field, Some("condition" | "name")));
        let rest = head.split_off(head.len().min(value.unwrap_or(0) + 1));
        (head, rest)
    }

    /// The first line of a `#if`. The grammar gets a number in the place of the condition, because
    /// only the preprocessor reads it.
    fn head(&mut self, head: Vec<Part<'_>>) {
        for part in head {
            self.head_part(part);
        }
        self.mark(END);
    }

    fn head_part(&mut self, (field, node): Part<'_>) {
        if field != Some("condition") {
            return self.any(node);
        }
        self.wrap(SyntaxKind::MACRO_EXPR, self.start(node), |me| {
            me.wrap(SyntaxKind::MACRO_CALL, me.at, Lower::macro_text);
        });
    }

    /// Each line of a `#if` as a statement, with the nodes between the lines as they are.
    fn lines(&mut self, node: Node<'_>, visit: impl Fn(&mut Self, Node<'_>) + Copy) {
        let (head, rest) = Self::split(node);
        self.wrap(SyntaxKind::EXPR_STMT, self.start(node), |me| {
            me.head(head);
        });
        for part in rest {
            self.line(part, visit);
        }
    }

    /// The next line of a `#if`, or a node between two lines.
    fn line(&mut self, (field, node): Part<'_>, visit: impl Fn(&mut Self, Node<'_>) + Copy) {
        match (field, node.kind()) {
            (Some("alternative"), _) => self.lines(node, visit),
            (_, "#endif") => self.wrap(SyntaxKind::EXPR_STMT, self.start(node), |me| {
                me.leaf(node);
                me.mark(END);
            }),
            _ => visit(self, node),
        }
    }

    /// A `#if` around statements: a choice with a block for each branch.
    fn choice(&mut self, node: Node<'_>, visit: impl Fn(&mut Self, Node<'_>) + Copy) {
        let (head, rest) = Self::split(node);
        self.wrap(SyntaxKind::IF_EXPR, self.start(node), |me| {
            me.head(head);
            me.branch(&rest, visit);
        });
    }

    /// The statements of a branch, and the lines after them.
    fn branch(&mut self, rest: &[Part<'_>], visit: impl Fn(&mut Self, Node<'_>) + Copy) {
        let line = |(field, child): &Part<'_>| *field == Some("alternative") || child.kind() == "#endif";
        let end = rest.iter().position(line).unwrap_or(rest.len());
        let at = rest[..end].first().map_or(self.at, |(_, first)| self.start(*first));
        self.wrap(SyntaxKind::BLOCK_EXPR, at, |me| {
            me.wrap(SyntaxKind::STMT_LIST, at, |me| {
                rest[..end].iter().for_each(|(_, child)| visit(me, *child));
            });
        });
        rest[end..].iter().for_each(|(_, child)| match child.kind() {
            "#endif" => self.leaf(*child),
            "preproc_else" => {
                let (word, rest) = Self::split(*child);
                self.head(word);
                self.branch(&rest, visit);
            }
            _ => self.choice(*child, visit),
        });
    }

    /// The rest of a directive as a tree of tokens.
    fn macro_text(&mut self) {
        let rest = &self.text[self.at..];
        let end = rest.find(END).unwrap_or(rest.len());
        let Some(first) = rest[..end].find(|c: char| !c.is_whitespace() && c != '\\') else {
            return;
        };
        self.wrap(SyntaxKind::TOKEN_TREE, self.at + first, |me| {
            let mut scan = Scan::new(me.lang, &me.text[..me.at - first + end], me.at);
            while let Some((start, piece)) = scan.step() {
                me.piece(&me.text[start..scan.at], piece);
            }
        });
    }

    /// Writes a piece of a text that no grammar reads.
    fn piece(&mut self, text: &str, piece: Piece) {
        let kind = match piece {
            Piece::Space | Piece::Comment | Piece::Mark => return self.gap(self.at + text.len()),
            Piece::Literal => SyntaxKind::STRING,
            Piece::Word if text.starts_with(|c: char| c.is_ascii_digit()) => SyntaxKind::INT_NUMBER,
            Piece::Word => SyntaxKind::IDENT,
            Piece::Punct => Self::kind_of(marks::strip(text).as_ref()),
        };
        self.raw(kind, self.at + text.len());
    }
}
