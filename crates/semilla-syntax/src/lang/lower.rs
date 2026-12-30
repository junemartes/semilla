//! The builder of a lowered tree: it walks the tree of a grammar and writes the nodes and the
//! tokens of the tree of `ra_ap_syntax`, with each byte of the text in one token.

use std::marker::PhantomData;

use tree_sitter::Node;

use super::part::Nodes;
use super::scan::{Piece, Scan};
use super::spec::{Docs, Grammar};
use super::{Lang, OTHER_TYPE, Parsed, TEMPLATE, marks};
use crate::rs::{SyntaxKind, SyntaxTreeBuilder};

/// The places of a text that a grammar reads, in the marked text: the start in the one, the start
/// in the other, and the length of each run of equal bytes.
#[derive(Debug, Default)]
pub(super) struct Places(pub(super) Vec<(usize, usize, usize)>);

impl Places {
    /// The byte of the marked text of byte `at`, which starts a token.
    fn start(&self, at: usize) -> usize {
        let k = self.0.partition_point(|(own, _, len)| own + len <= at);
        self.0
            .get(k)
            .map_or_else(|| self.end(at), |(own, start, _)| start + at.saturating_sub(*own))
    }

    /// The byte of the marked text of byte `at`, which ends a token.
    fn end(&self, at: usize) -> usize {
        let k = self.0.partition_point(|(own, _, _)| *own < at);
        k.checked_sub(1).map_or(0, |k| {
            let (own, start, len) = self.0[k];
            start + (at - own).min(len)
        })
    }
}

/// The builder for the syntax `L`, whose methods write its nodes. `text` is the marked text. The
/// bytes of the grammar tree go to its bytes through `places`; with none, they are equal.
pub(super) struct Lower<'a, L> {
    pub(super) lang: Lang,
    pub(super) text: &'a str,
    places: Option<&'a Places>,
    out: SyntaxTreeBuilder,
    /// The end of the text that the tokens so far hold.
    pub(super) at: usize,
    /// True when no node of the grammar holds the last token of code.
    unread: bool,
    errors: Vec<(usize, String)>,
    syntax: PhantomData<L>,
}

/// The kinds that own the plain comments directly above them, as in the tree of Rust.
const OWNERS: &[SyntaxKind] = &[
    SyntaxKind::FN,
    SyntaxKind::TRAIT,
    SyntaxKind::ENUM,
    SyntaxKind::MODULE,
    SyntaxKind::CONST,
    SyntaxKind::STATIC,
    SyntaxKind::MACRO_RULES,
    SyntaxKind::TYPE_ALIAS,
    SyntaxKind::USE,
    SyntaxKind::RECORD_FIELD,
    SyntaxKind::VARIANT,
];

impl<'a, L> Lower<'a, L> {
    pub(super) fn new(lang: Lang, text: &'a str, places: Option<&'a Places>) -> Self {
        Self {
            lang,
            text,
            places,
            out: SyntaxTreeBuilder::default(),
            at: 0,
            unread: false,
            errors: Vec::new(),
            syntax: PhantomData,
        }
    }

    pub(super) fn start(&self, node: Node<'_>) -> usize {
        let start = self.places.map_or(node.start_byte(), |places| places.start(node.start_byte()));
        // A token that the grammar misses can be inside the text for a mark.
        self.text.floor_char_boundary(start)
    }

    pub(super) fn end(&self, node: Node<'_>) -> usize {
        // The `;` of the grammar is the first byte of a mark.
        let end = self.places.map_or(node.end_byte(), |places| places.end(node.end_byte()));
        self.text.ceil_char_boundary(end)
    }

    pub(super) fn source(&self, node: Node<'_>) -> &'a str {
        self.text.get(self.start(node)..self.end(node)).unwrap_or_default()
    }

    pub(super) fn error(&mut self, at: usize, message: String) {
        self.errors.push((at, message));
    }

    /// Notes a token that the grammar misses, or an error node with the first line of its text, as
    /// the file has it. An error node at the end of a statement can hold no text of the file.
    fn note(&mut self, node: Node<'_>) {
        if node.is_missing() {
            self.error(self.start(node), format!("`{}` is missing", node.kind()));
        } else if node.is_error() {
            let line = marks::strip(self.source(node).lines().next().unwrap_or_default());
            let message = match line.trim() {
                "" => "syntax error: the statement is not complete".to_string(),
                line => format!("syntax error at `{line}`"),
            };
            self.error(self.start(node), message);
        }
    }

    /// Writes the text up to byte `to`: the spaces, the comments, and the marks.
    pub(super) fn gap(&mut self, to: usize) {
        while self.at < to {
            self.trivia(to);
        }
    }

    /// Writes one piece of the gap up to byte `to`.
    fn trivia(&mut self, to: usize) {
        let rest = &self.text[self.at..to];
        let Some(first) = rest.chars().next() else { return };
        let mark = marks::token(first);
        let space = |c: char| (c.is_whitespace() || c == '\\') && !marks::is_mark(c);
        let code = mark.is_none() && !space(first) && !self.lang.is_comment(rest);
        let (len, kind) = if first == marks::END && !self.unread {
            // The end of no statement: an edit put a block in the place of the statement.
            (first.len_utf8(), SyntaxKind::WHITESPACE)
        } else if let Some(text) = mark {
            (first.len_utf8(), Self::kind_of(text))
        } else if space(first) {
            (rest.find(|c| !space(c)).unwrap_or(rest.len()), SyntaxKind::WHITESPACE)
        } else if rest.starts_with("/*") {
            (rest.find("*/").map_or(rest.len(), |end| end + 2), SyntaxKind::COMMENT)
        } else if rest.starts_with(self.lang.comments().line) {
            let end = rest.find(|c| c == '\n' || marks::is_mark(c)).unwrap_or(rest.len());
            (end, SyntaxKind::COMMENT)
        } else {
            self.unread(rest)
        };
        self.out.token(kind, &rest[..len]);
        self.unread = code || (self.unread && mark.is_none());
        self.at += len;
    }

    /// The length and the kind of the first token of a text that the grammar does not read.
    fn unread(&self, rest: &str) -> (usize, SyntaxKind) {
        let mut scan = Scan::new(self.lang, rest, 0);
        match scan.step().map(|(_, piece)| piece) {
            Some(Piece::Word) => (scan.at, SyntaxKind::IDENT),
            Some(Piece::Literal) => (scan.at, SyntaxKind::STRING),
            // The grammars read the sign and the word of a directive as one token.
            _ if rest.starts_with('#') => {
                let word = rest[1..].trim_start_matches([' ', '\t']);
                let end = rest.len() - word.trim_start_matches(char::is_alphabetic).len();
                (end, Self::kind_of(&rest[..end]))
            }
            _ => (scan.at, Self::kind_of(&rest[..scan.at])),
        }
    }

    /// Opens a node whose first token is at byte `at`. The doc comments directly above it go
    /// into it, and the plain comments above an item too.
    pub(super) fn open(&mut self, kind: SyntaxKind, at: usize) {
        let lead = self.lead(kind, at);
        self.gap(lead);
        self.out.start_node(kind);
        while self.at < at && lead < at {
            let text = &self.text[self.at..at];
            let plain = self.lang.comments().docs == Docs::Plain && OWNERS.contains(&kind);
            let doc = self.lang.is_doc(text) || (plain && self.lang.is_comment(text));
            if doc {
                self.out.start_node(SyntaxKind::DOC_COMMENT);
            }
            self.trivia(at);
            if doc {
                self.out.finish_node();
            }
        }
        self.gap(at);
    }

    /// The byte where the comments start that belong to a node at byte `at`.
    fn lead(&self, kind: SyntaxKind, at: usize) -> usize {
        let formed = matches!(self.lang.comments().docs, Docs::Block | Docs::Doxygen);
        if !formed && !OWNERS.contains(&kind) || self.at >= at {
            return at;
        }
        let gap = &self.text[self.at..at];
        let comments = Self::comments(self.lang, gap);
        let first_line = self.at == 0 || gap.trim_start_matches([' ', '\t']).starts_with('\n');
        let own_line = |start: usize| first_line || gap[..start].contains('\n');
        let mut next = gap.len();
        let mut lead = gap.len();
        for (start, end) in comments.into_iter().rev() {
            let near = gap[end..next].matches('\n').count() <= 1 && !gap[end..next].contains(marks::is_mark);
            let doc = self.lang.is_doc(&gap[start..]);
            if !near || !own_line(start) && !doc {
                break;
            }
            next = start;
            if doc || OWNERS.contains(&kind) {
                lead = start;
            }
        }
        self.at + lead
    }

    pub(super) fn close(&mut self) {
        self.out.finish_node();
    }

    /// A node of one kind around what `inner` writes.
    pub(super) fn wrap(&mut self, kind: SyntaxKind, at: usize, inner: impl FnOnce(&mut Self)) {
        self.open(kind, at);
        inner(self);
        self.close();
    }

    /// Writes the text of `node` as one token.
    pub(super) fn token(&mut self, kind: SyntaxKind, node: Node<'_>) {
        let (start, end) = (self.start(node), self.end(node));
        self.gap(start);
        if end <= self.at {
            return;
        }
        // A `;` that the grammar reads in place of a mark.
        let end = match self.text[start..].chars().next() {
            Some(c) if marks::is_mark(c) => start + c.len_utf8(),
            _ => end,
        };
        self.out.token(kind, &self.text[start..end]);
        self.unread = false;
        self.at = end;
    }

    /// Writes a token of the grammar with the kind of its text.
    pub(super) fn leaf(&mut self, node: Node<'_>) {
        self.token(Self::kind_of(node.kind()), node);
    }

    /// Writes the text up to byte `to` as one token, with the spaces in it.
    pub(super) fn raw(&mut self, kind: SyntaxKind, to: usize) {
        if self.at < to {
            self.out.token(kind, &self.text[self.at..to]);
            self.unread = false;
            self.at = to;
        }
    }

    /// Writes the text up to byte `to` as a part of a literal: a space in it is no gap.
    pub(super) fn literal_gap(&mut self, to: usize) {
        self.raw(SyntaxKind::STRING, to);
    }

    /// Writes the next mark if it is `mark`: only spaces come before it.
    pub(super) fn mark(&mut self, mark: char) {
        let rest = &self.text[self.at..];
        let space = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
        if rest[space..].starts_with(mark) {
            self.gap(self.at + space);
            self.raw(marks::token(mark).map_or(SyntaxKind::ERROR, Self::kind_of), self.at + mark.len_utf8());
        }
    }

    /// Writes the end of a statement if it is next: a `;`, or a mark in its place.
    pub(super) fn semicolon(&mut self) {
        let rest = &self.text[self.at..];
        let space = rest.find(|c: char| !matches!(c, ' ' | '\t')).unwrap_or(rest.len());
        if let Some(end) = rest[space..].chars().next().filter(|c| matches!(*c, ';' | marks::END)) {
            self.gap(self.at + space);
            self.raw(SyntaxKind::SEMICOLON, self.at + end.len_utf8());
        }
    }

    /// Writes the comments and spaces up to the next mark if it is `mark`, then the mark.
    pub(super) fn close_mark(&mut self, mark: char) {
        if let Some(at) = self.text[self.at..]
            .find(marks::is_mark)
            .filter(|at| self.text[self.at + at..].starts_with(mark))
        {
            self.gap(self.at + at + mark.len_utf8());
        }
    }

    /// The name of a value: `PATH_EXPR` or another path node around one segment.
    pub(super) fn path(&mut self, outer: SyntaxKind, node: Node<'_>, kind: SyntaxKind) {
        let at = self.start(node);
        self.wrap(outer, at, |me| {
            me.path_of(node, kind);
        });
    }

    /// A path with one segment, whose token has the kind `kind`.
    pub(super) fn path_of(&mut self, node: Node<'_>, kind: SyntaxKind) {
        let at = self.start(node);
        self.wrap(SyntaxKind::PATH, at, |me| {
            me.wrap(SyntaxKind::PATH_SEGMENT, at, |me| me.name(SyntaxKind::NAME_REF, node, kind));
        });
    }

    /// A literal of one token.
    pub(super) fn literal(&mut self, node: Node<'_>, kind: SyntaxKind) {
        self.name(SyntaxKind::LITERAL, node, kind);
    }

    /// One name node around one token. The grammar adds a name with no text to code that does not
    /// have the name yet: that is an error with no node.
    pub(super) fn name(&mut self, outer: SyntaxKind, node: Node<'_>, kind: SyntaxKind) {
        if self.end(node) <= self.at.max(self.start(node)) {
            return self.token(kind, node);
        }
        self.wrap(outer, self.start(node), |me| me.token(kind, node));
    }

    /// A binding: `IDENT_PAT` with its name.
    pub(super) fn binding(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::IDENT_PAT, self.start(node), |me| {
            me.name(SyntaxKind::NAME, node, SyntaxKind::IDENT);
        });
    }

    /// Calls `visit` for each child of a node, with the name of its field.
    pub(super) fn each<'t>(&mut self, node: Node<'t>, mut visit: impl FnMut(&mut Self, Option<&'t str>, Node<'t>)) {
        for (field, child) in Self::children(node) {
            visit(self, field, child);
        }
    }

    /// Calls `visit` for each named child of a node, and writes each other child as a token.
    pub(super) fn named<'t>(&mut self, node: Node<'t>, mut visit: impl FnMut(&mut Self, Node<'t>)) {
        self.each(node, |me, _, child| me.child(child, &mut visit));
    }

    /// Writes one child of a node: `visit` writes a named one, and each other one is a token.
    pub(super) fn child<'t>(&mut self, node: Node<'t>, visit: impl FnOnce(&mut Self, Node<'t>)) {
        if node.is_named() { visit(self, node) } else { self.leaf(node) }
    }

    /// The children of a node, with the field name of each one. The comments are no children:
    /// [`Lower::gap`] writes them.
    pub(super) fn children(node: Node<'_>) -> Vec<(Option<&str>, Node<'_>)> {
        let mut cursor = node.walk();
        let mut all = Vec::new();
        let mut more = cursor.goto_first_child();
        while more {
            let child = cursor.node();
            // A line break that a grammar reads is a space here: a mark gives its meaning.
            let layout =
                matches!(child.kind(), "line_continuation" | "preproc_include_token2") || (!child.is_named() && child.kind().trim().is_empty());
            if !child.kind().ends_with("comment") && !layout {
                all.push((cursor.field_name(), child));
            }
            more = cursor.goto_next_sibling();
        }
        all
    }

    /// The byte range of each comment of a gap.
    fn comments(lang: Lang, gap: &str) -> Vec<(usize, usize)> {
        let mut scan = super::scan::Scan::new(lang, gap, 0);
        std::iter::from_fn(|| scan.step().map(|(start, piece)| (start, scan.at, piece)))
            .filter(|(_, _, piece)| *piece == super::scan::Piece::Comment)
            .map(|(start, end, _)| (start, end))
            .collect()
    }

    /// The kind of a token by its text. An operator or a keyword that Rust does not have gets the
    /// kind of the nearest one: a reader that needs more reads the text.
    pub(super) fn kind_of(text: &str) -> SyntaxKind {
        match text {
            "{" | "${" | "{|" => SyntaxKind::L_CURLY,
            "}" | "|}" => SyntaxKind::R_CURLY,
            "(" => SyntaxKind::L_PAREN,
            ")" => SyntaxKind::R_PAREN,
            "[" => SyntaxKind::L_BRACK,
            "]" => SyntaxKind::R_BRACK,
            ";" => SyntaxKind::SEMICOLON,
            "," => SyntaxKind::COMMA,
            "." | "?." | ".*" => SyntaxKind::DOT,
            ":" => SyntaxKind::COLON,
            "::" => SyntaxKind::COLON2,
            "=" | ":=" => SyntaxKind::EQ,
            "=>" => SyntaxKind::FAT_ARROW,
            "->" => SyntaxKind::THIN_ARROW,
            "==" | "===" => SyntaxKind::EQ2,
            "!=" | "!==" | "<>" => SyntaxKind::NEQ,
            "<" => SyntaxKind::L_ANGLE,
            ">" => SyntaxKind::R_ANGLE,
            "<=" => SyntaxKind::LTEQ,
            ">=" => SyntaxKind::GTEQ,
            "&&" | "and" => SyntaxKind::AMP2,
            "||" | "or" => SyntaxKind::PIPE2,
            "!" | "not" => SyntaxKind::BANG,
            "?" => SyntaxKind::QUESTION,
            "|" => SyntaxKind::PIPE,
            "&" => SyntaxKind::AMP,
            "^" => SyntaxKind::CARET,
            "~" => SyntaxKind::TILDE,
            "@" => SyntaxKind::AT,
            "+" | "++" => SyntaxKind::PLUS,
            "-" | "--" => SyntaxKind::MINUS,
            "*" | "**" => SyntaxKind::STAR,
            "/" | "//" => SyntaxKind::SLASH,
            "%" => SyntaxKind::PERCENT,
            "<<" => SyntaxKind::SHL,
            ">>" | ">>>" => SyntaxKind::SHR,
            "..." => SyntaxKind::DOT3,
            "function" | "def" | "func" => SyntaxKind::FN_KW,
            "class" | "struct" => SyntaxKind::STRUCT_KW,
            "interface" => SyntaxKind::TRAIT_KW,
            "enum" => SyntaxKind::ENUM_KW,
            "namespace" | "module" => SyntaxKind::MOD_KW,
            "const" => SyntaxKind::CONST_KW,
            "let" | "var" => SyntaxKind::LET_KW,
            "import" | "using" | "#include" => SyntaxKind::USE_KW,
            "export" => SyntaxKind::PUB_KW,
            "default" => SyntaxKind::DEFAULT_KW,
            "from" => SyntaxKind::CRATE_KW,
            "as" => SyntaxKind::AS_KW,
            "in" | "of" => SyntaxKind::IN_KW,
            "if" | "elif" | "#if" | "#ifdef" | "#ifndef" | "#elif" | "#elifdef" | "#elifndef" => SyntaxKind::IF_KW,
            "else" | "#else" => SyntaxKind::ELSE_KW,
            "for" => SyntaxKind::FOR_KW,
            "while" => SyntaxKind::WHILE_KW,
            "do" => SyntaxKind::LOOP_KW,
            "with" => SyntaxKind::DO_KW,
            "switch" | "match" | "select" => SyntaxKind::MATCH_KW,
            "break" => SyntaxKind::BREAK_KW,
            "continue" => SyntaxKind::CONTINUE_KW,
            "return" => SyntaxKind::RETURN_KW,
            "throw" | "raise" => SyntaxKind::YEET_KW,
            "try" => SyntaxKind::TRY_KW,
            "yield" => SyntaxKind::YIELD_KW,
            "await" => SyntaxKind::AWAIT_KW,
            "async" => SyntaxKind::ASYNC_KW,
            "static" => SyntaxKind::STATIC_KW,
            "type" | "typedef" => SyntaxKind::TYPE_KW,
            "_" => SyntaxKind::UNDERSCORE,
            "this" | "self" => SyntaxKind::SELF_KW,
            "super" => SyntaxKind::SUPER_KW,
            "true" | "True" => SyntaxKind::TRUE_KW,
            "false" | "False" => SyntaxKind::FALSE_KW,
            "null" | "undefined" | "None" | "none" | "nullptr" => SyntaxKind::NULL_KW,
            // A word, or the sign and the word of a directive.
            word if word.trim_start_matches(['#', ' ', '\t']).starts_with(|c: char| c.is_alphabetic()) => SyntaxKind::BUILTIN_KW,
            op if op.len() > 1 && op.ends_with('=') => SyntaxKind::PLUSEQ,
            _ => SyntaxKind::QUESTION,
        }
    }
}

impl<L: Grammar> Lower<'_, L> {
    /// The lowered tree, with each error of the tree of the grammar, whose root is `root`: a part
    /// that leaves out a node does not leave out its error.
    pub(super) fn finish(mut self, root: Node<'_>) -> Parsed {
        let broken = Some(root).filter(Node::has_error).into_iter().collect();
        Nodes(broken).filter(|node| !L::allows(*node)).for_each(|node| self.note(node));
        Parsed {
            root: self.out.finish().syntax_node(),
            errors: self.errors,
        }
    }

    /// Writes an expression, a type, or another part by its own kind.
    pub(super) fn any(&mut self, node: Node<'_>) {
        let at = self.start(node);
        if node.is_error() {
            // The text that is in no part of the error is one error token.
            self.wrap(SyntaxKind::ERROR, at, |me| {
                me.each(node, |me, _, child| {
                    if child.kind() == "\"" {
                        me.cut_string(me.start(child), me.end(node));
                    }
                    me.any(child);
                });
                me.gap(me.end(node));
            });
        } else if !node.is_named() || node.is_missing() {
            if node.child_count() == 0 { self.leaf(node) } else { self.inside(node) }
        } else if let Some(kind) = L::kind(node.kind()) {
            self.wrap(kind, at, |me| me.inside(node));
        } else {
            L::node(self, node);
        }
    }

    /// Writes the string at byte `at` of an error node that ends at byte `to`. The grammar can give
    /// the quote and the text of a string there as two tokens.
    fn cut_string(&mut self, at: usize, to: usize) {
        let mut scan = Scan::new(self.lang, &self.text[..to], at);
        if self.at <= at && scan.step().is_some_and(|(_, piece)| piece == Piece::Literal) {
            self.gap(at);
            self.raw(SyntaxKind::STRING, scan.at);
        }
    }

    /// A call. The call of a member is the call of a method: its callee has the kind `member`, its
    /// arguments have the kind `list`, and `write` writes the parts of the callee.
    pub(super) fn call(&mut self, node: Node<'_>, (member, list): (&str, &str), write: impl FnOnce(&mut Self, Node<'_>)) {
        let at = self.start(node);
        let part = |field: &str, kind: &str| node.child_by_field_name(field).filter(|part| part.kind() == kind);
        let Some(callee) = part("function", member).filter(|_| part("arguments", list).is_some()) else {
            return self.wrap(SyntaxKind::CALL_EXPR, at, |me| me.inside(node));
        };
        self.wrap(SyntaxKind::METHOD_CALL_EXPR, at, |me| {
            write(me, callee);
            let rest = Self::children(node).into_iter().filter(|(field, _)| *field != Some("function"));
            rest.for_each(|(_, child)| me.any(child));
        });
    }

    /// Writes a clause with a list that has no brackets: its first word, such as `implements` or
    /// `:`, and then the elements between two `,` as one list. An element of more than one node,
    /// such as `public B`, is one type in the list.
    pub(super) fn clause(&mut self, node: Node<'_>) {
        let all = Self::children(node);
        let Some(((_, word), elements)) = all.split_first() else { return };
        self.any(*word);
        let Some((_, first)) = elements.first() else { return };
        self.wrap(SyntaxKind::TYPE_BOUND_LIST, self.start(*first), |me| {
            elements
                .split_inclusive(|(_, child)| child.kind() == ",")
                .for_each(|part| me.part_of_list(part));
        });
    }

    /// Writes the nodes of one element of a list, with the `,` after it.
    fn part_of_list(&mut self, part: &[(Option<&str>, Node<'_>)]) {
        let (comma, nodes): (Vec<_>, Vec<_>) = part.iter().map(|(_, node)| *node).partition(|node| node.kind() == ",");
        match nodes.as_slice() {
            [] => {}
            [node] => self.any(*node),
            [first, ..] => self.wrap(OTHER_TYPE, self.start(*first), |me| nodes.iter().for_each(|node| me.any(*node))),
        }
        for node in comma {
            self.leaf(node);
        }
    }

    /// The children of a node with no node around them.
    pub(super) fn inside(&mut self, node: Node<'_>) {
        if node.child_count() == 0 {
            return self.leaf_word(node);
        }
        self.each(node, |me, _, child| me.any(child));
    }

    /// Writes a named node with no children: a word that is no keyword is a name.
    pub(super) fn leaf_word(&mut self, node: Node<'_>) {
        let text = self.source(node);
        let kind = Self::kind_of(text);
        let word = text.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '#'));
        let name = word && kind == SyntaxKind::BUILTIN_KW;
        self.token(if name { SyntaxKind::IDENT } else { kind }, node);
    }

    /// A string with values: a token for each run of text, and what `value` writes for each node of
    /// the kind `hole`. A string with no value is one literal, that `plain` writes.
    pub(super) fn template(&mut self, node: Node<'_>, hole: &str, (plain, value): (impl FnOnce(&mut Self), impl Fn(&mut Self, Node<'_>))) {
        let holes: Vec<Node<'_>> = Self::children(node)
            .into_iter()
            .map(|(_, child)| child)
            .filter(|child| child.kind() == hole)
            .collect();
        if holes.is_empty() {
            return plain(self);
        }
        let end = self.end(node);
        self.wrap(TEMPLATE, self.start(node), |me| {
            for hole in holes {
                me.literal_gap(me.start(hole));
                value(me, hole);
            }
            me.literal_gap(end);
        });
    }
}
