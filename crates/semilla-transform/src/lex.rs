//! The flat tokens of a source text.
//!
//! The tokens come from the lossless tree of `ra_ap_syntax`, so a text with a parse error
//! still has all its tokens. The rules:
//! - Spaces and plain comments are not tokens. A plain comment goes to a separate list.
//! - A doc comment is one token with its full text.
//! - Each character of an operator is one token, so `::` and `: :` give the same tokens. A
//!   token knows if it is joined to the next character of the same operator.
//! - A word, a literal, and a lifetime are one token each.
//! - A mark of the layout (see [`semilla_syntax::lang::marks`]) is the token that it stands
//!   for: `;`, `{`, or `}`.

use semilla_syntax::lang::scan::{Piece, Scan};
use semilla_syntax::lang::{JSX_TEXT, Lang, marks, part};
use semilla_syntax::rs::{NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken};

/// The class of a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// A name that is not a keyword (`IDENT`).
    Ident,
    /// A keyword, a literal, or a lifetime.
    Word,
    /// One character of an operator or a delimiter.
    Punct,
    /// A doc comment.
    Doc,
}

/// One token: its text, its class, and its byte range in the text.
#[derive(Clone, Debug)]
pub(crate) struct Tok {
    pub(crate) text: String,
    pub(crate) class: Class,
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// True when the token and the next one are characters of one operator of the tree
    /// (`&&`, `->`, `::`, `..=`). The `>>` that ends two generic lists is two tokens of the
    /// tree, so it is not joined.
    pub(crate) joined: bool,
}

/// A plain comment: its text and its byte range.
#[derive(Clone, Debug)]
pub(crate) struct Comment {
    pub(crate) text: String,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// The tokens and the plain comments of a text, with the pairs of the delimiters.
#[derive(Clone, Debug)]
pub(crate) struct Tokens {
    pub(crate) lang: Lang,
    pub(crate) text: String,
    pub(crate) toks: Vec<Tok>,
    pub(crate) comments: Vec<Comment>,
    /// For each token: the index after its token tree (after the close delimiter for an open
    /// delimiter, `i + 1` for each other token). A close delimiter with no open one has `i`.
    pub(crate) tree_end: Vec<usize>,
    line_starts: Vec<usize>,
    /// The byte of each mark of the layout (see [`marks`]).
    marks: Vec<usize>,
}

impl Tokens {
    /// The tokens of the lossless tree `root` of `text`.
    pub(crate) fn lex(text: &str, lang: Lang, root: &SyntaxNode) -> Tokens {
        let raw: Vec<SyntaxToken> = root.descendants_with_tokens().filter_map(NodeOrToken::into_token).collect();
        let comments = raw.iter().filter_map(|token| Comment::plain(token, lang)).collect();
        let mut toks: Vec<Tok> = raw.iter().flat_map(|token| Tok::split(token, lang)).collect();
        if lang.is_lowered() {
            raw.iter().filter(|token| Tok::is_doc_text(token)).for_each(|token| {
                let at = usize::from(token.text_range().start());
                let first = toks.partition_point(|tok| tok.start < at);
                toks[first..].iter_mut().take(1).for_each(|tok| tok.text = Tok::undented(&tok.text));
            });
        }
        let loose: Vec<bool> = raw.iter().flat_map(|token| Tok::loose(token, lang)).collect();
        Tok::join_loose(&mut toks, &loose);
        let tree_end = Tokens::tree_ends(&toks);
        let line_starts = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
        Tokens {
            lang,
            text: text.to_string(),
            toks,
            comments,
            tree_end,
            line_starts,
            marks: text.match_indices(marks::is_mark).map(|(at, _)| at).collect(),
        }
    }

    /// Puts the tokens of code of other languages into the tokens of an intent file `text`: each
    /// region is a byte range and its language, and `self` has only its placeholders.
    pub(crate) fn graft(&mut self, text: &str, regions: &[(std::ops::Range<usize>, Lang)]) {
        let inside = |start: usize| regions.iter().any(|(range, _)| range.contains(&start));
        self.toks.retain(|tok| !inside(tok.start));
        for (range, lang) in regions {
            let (toks, comments) = Tokens::scan(&text[..range.end], range.start, *lang);
            self.toks.extend(toks);
            self.comments.extend(comments);
        }
        self.toks.sort_by_key(|tok| tok.start);
        self.comments.sort_by_key(|comment| comment.start);
        self.tree_end = Tokens::tree_ends(&self.toks);
        self.text = text.to_string();
    }

    /// The tokens and the comments of a text from byte `at`, with no tree.
    fn scan(text: &str, at: usize, lang: Lang) -> (Vec<Tok>, Vec<Comment>) {
        let mut scan = Scan::new(lang, text, at);
        let (mut toks, mut comments) = (Vec::new(), Vec::new());
        while let Some((start, piece)) = scan.step() {
            if let Some(len) = part::hole_len(&text[start..]).filter(|_| piece != Piece::Literal) {
                scan.at = start + len;
                toks.extend(Tok::hole(&text[start..scan.at], start));
                continue;
            }
            let own = &text[start..scan.at];
            match piece {
                Piece::Space => {}
                Piece::Comment => comments.push(Comment {
                    text: own.trim_end().to_string(),
                    start,
                    end: scan.at,
                }),
                Piece::Word if !own.starts_with(|c: char| c.is_ascii_digit()) => toks.push(Tok::new(own, Class::Ident, start)),
                Piece::Word | Piece::Literal => toks.push(Tok::new(own, Class::Word, start)),
                Piece::Mark | Piece::Punct => toks.push(Tok::new(own, Class::Punct, start)),
            }
        }
        (toks, comments)
    }

    fn tree_ends(toks: &[Tok]) -> Vec<usize> {
        let mut ends: Vec<usize> = (1..=toks.len()).collect();
        let mut open: Vec<usize> = Vec::new();
        toks.iter().enumerate().for_each(|(i, tok)| match tok.text.as_str() {
            "(" | "[" | "{" if tok.class == Class::Punct => open.push(i),
            ")" | "]" | "}" if tok.class == Class::Punct => Tokens::close(&mut ends, open.pop(), i),
            _ => {}
        });
        ends
    }

    fn close(ends: &mut [usize], open: Option<usize>, at: usize) {
        match open {
            Some(start) => ends[start] = at + 1,
            None => ends[at] = at,
        }
    }

    /// Makes each clause `WORD { … }: "…"` one token tree: the `{` after `word` pairs with the
    /// first `}` that a `:` and a string follow, and a delimiter between them pairs with no
    /// token outside the clause. So a clause whose brackets do not pair leaves the trees of the
    /// rest of the text as they are.
    pub(crate) fn seal(&mut self, word: &str) {
        let toks = &self.toks;
        let punct = |at: usize, text: &str| toks.get(at).is_some_and(|tok| tok.class == Class::Punct && tok.text == text);
        let string = |at: usize| toks.get(at).is_some_and(|tok| semilla_syntax::rs::string_value(&tok.text).is_some());
        let closes: Vec<usize> = (0..toks.len())
            .filter(|at| punct(*at, "}") && punct(at + 1, ":") && string(at + 2))
            .collect();
        let clauses: Vec<(usize, usize)> = (1..toks.len())
            .filter(|at| toks[at - 1].text == word && punct(*at, "{"))
            .filter_map(|open| Some((open, *closes.get(closes.partition_point(|close| *close <= open))?)))
            .collect();
        let inside: std::collections::BTreeSet<usize> = clauses.iter().flat_map(|(open, close)| open + 1..*close).collect();
        // The trees of the tokens outside each clause, with the clause tokens left out; a token
        // inside a clause is a tree of one token.
        let index: Vec<usize> = (0..toks.len()).filter(|at| !inside.contains(at)).collect();
        let outside: Vec<Tok> = index.iter().map(|at| toks[*at].clone()).collect();
        let mut ends: Vec<usize> = (1..=toks.len()).collect();
        Tokens::tree_ends(&outside).into_iter().enumerate().for_each(|(k, end)| {
            ends[index[k]] = if end == k { index[k] } else { index[end - 1] + 1 };
        });
        self.tree_end = ends;
    }

    /// True when each bracket of a run of tokens pairs with a bracket of its kind in the run.
    pub(crate) fn balanced(toks: &[Tok]) -> bool {
        let pair = |close: &str| match close {
            ")" => "(",
            "]" => "[",
            _ => "{",
        };
        let open = toks
            .iter()
            .filter(|tok| tok.class == Class::Punct)
            .try_fold(Vec::new(), |mut open: Vec<&str>, tok| {
                match tok.text.as_str() {
                    text @ ("(" | "[" | "{") => open.push(text),
                    text @ (")" | "]" | "}") => (open.pop() == Some(pair(text))).then_some(())?,
                    _ => {}
                }
                Some(open)
            });
        open.is_some_and(|open| open.is_empty())
    }

    /// The byte range of each comment unit: a plain comment, or a run of line comments on
    /// lines that follow each other, each on its own line.
    pub(crate) fn comment_units(&self) -> Vec<(usize, usize)> {
        self.comments.iter().fold(Vec::new(), |mut units: Vec<(usize, usize)>, comment| {
            let joins = units.last().is_some_and(|(_, end)| {
                let gap = &self.text[*end..comment.start];
                Comment::is_line(&comment.text) && gap.trim().is_empty() && gap.matches('\n').count() == 1
            });
            match units.last_mut() {
                Some(unit) if joins => unit.1 = comment.end,
                _ => units.push((comment.start, comment.end)),
            }
            units
        })
    }

    /// The line (from 1) of a byte offset.
    pub(crate) fn line(&self, offset: usize) -> usize {
        self.line_starts.partition_point(|start| *start <= offset)
    }

    /// The byte of an offset in the text of its line, from 0. The line has no mark.
    pub(crate) fn column(&self, offset: usize) -> usize {
        self.file_offset(offset) - self.file_offset(self.line_starts[self.line(offset) - 1])
    }

    /// The byte in the file of a byte of the marked text.
    pub(crate) fn file_offset(&self, offset: usize) -> usize {
        offset - marks::END.len_utf8() * self.marks.partition_point(|at| *at < offset)
    }

    /// True if token `i` is a mark of the layout: it is on no line of the file.
    pub(crate) fn is_mark(&self, i: usize) -> bool {
        self.toks.get(i).is_some_and(|tok| self.marks.binary_search(&tok.start).is_ok())
    }

    /// The tokens that start on a line (from 1).
    pub(crate) fn line_toks(&self, line: usize) -> std::ops::Range<usize> {
        let start = |line: usize| self.line_starts.get(line.wrapping_sub(1)).copied().unwrap_or(self.text.len());
        self.index_at(start(line))..self.index_at(start(line + 1))
    }

    /// The tokens that start on a line (from 1) and that its text shows. A mark of the layout is
    /// no text: the end of a Python block is on the line of its last statement or of a comment
    /// after it, and a line where only a mark changes does not change.
    pub(crate) fn line_code(&self, line: usize) -> impl Iterator<Item = usize> + '_ {
        self.line_toks(line).filter(|k| !self.is_mark(*k))
    }

    /// The index of the first token that starts at or after a byte offset.
    pub(crate) fn index_at(&self, offset: usize) -> usize {
        self.toks.partition_point(|tok| tok.start < offset)
    }

    /// The token range of a byte range.
    pub(crate) fn range_of(&self, start: usize, end: usize) -> (usize, usize) {
        (self.index_at(start), self.index_at(end))
    }

    /// The byte range of a token range. An empty range is at the start of its next token.
    pub(crate) fn bytes(&self, lo: usize, hi: usize) -> (usize, usize) {
        let at = |i: usize| self.toks.get(i).map_or(self.text.len(), |tok| tok.start);
        match hi.checked_sub(1).filter(|last| *last >= lo) {
            Some(last) => (self.toks[lo].start, self.toks[last].end),
            None => (at(lo), at(lo)),
        }
    }

    /// The token texts of a range, joined by one space.
    pub(crate) fn show(&self, lo: usize, hi: usize) -> String {
        self.toks[lo..hi].iter().map(|tok| tok.text.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// The token texts of the whole text, joined by one space.
    pub(crate) fn show_all(&self) -> String {
        self.show(0, self.toks.len())
    }

    /// True if a range that starts or ends at token `i` cuts an operator of the tree in two
    /// (`&` `&` of `&&`): a pattern token or a hole fits only whole tokens of the tree.
    pub(crate) fn cuts(&self, i: usize) -> bool {
        i.checked_sub(1).and_then(|last| self.toks.get(last)).is_some_and(|tok| tok.joined)
    }

    /// True if token `i` is a close delimiter.
    pub(crate) fn is_close(&self, i: usize) -> bool {
        self.toks
            .get(i)
            .is_some_and(|tok| tok.class == Class::Punct && matches!(tok.text.as_str(), ")" | "]" | "}"))
    }

    /// The source text of a token range with no marks: the layout of its lines gives them back.
    pub(crate) fn code(&self, lo: usize, hi: usize) -> String {
        let (start, end) = self.bytes(lo, hi);
        marks::render(self.lang, &self.text[start..end])
    }

    /// The token texts of a range with one space where the text has a space or a comment
    /// between two tokens, as the source writes them.
    pub(crate) fn pretty(&self, lo: usize, hi: usize) -> String {
        self.toks[lo..hi]
            .iter()
            .enumerate()
            // A mark is no character of the file.
            .filter(|(_, tok)| !self.text[tok.start..].starts_with(marks::is_mark))
            .map(|(k, tok)| {
                let gap = k > 0 && self.toks[lo + k - 1].end < tok.start;
                let text = Tokens::cut(&tok.text);
                if gap { format!(" {text}") } else { text }
            })
            .collect()
    }

    /// A short form of a token range for a message: at most `max` tokens.
    pub(crate) fn short(&self, lo: usize, hi: usize, max: usize) -> String {
        let cut = hi.min(lo + max);
        let more = if cut < hi { " …" } else { "" };
        format!("{}{more}", self.pretty(lo, cut))
    }

    /// The text of a token for a message, or "the end".
    pub(crate) fn tok_or_end(&self, i: usize) -> String {
        self.toks.get(i).map_or_else(
            || "the end".to_string(),
            |tok| format!("`{}` (line {})", Tokens::cut(&tok.text), self.line(tok.start)),
        )
    }

    /// A token text for a message: its first line, at most 60 characters, with `…` when cut.
    pub(crate) fn cut(text: &str) -> String {
        let first = text.lines().next().unwrap_or_default();
        let short: String = first.chars().take(60).collect();
        if short.len() < text.len() { format!("{short} …") } else { short }
    }
}

impl Tok {
    /// True for a Python docstring and for a doc comment of JavaScript over more than one line.
    fn is_doc_text(token: &SyntaxToken) -> bool {
        let text = token.text();
        let alone = || {
            let stmt = token
                .parent()
                .filter(|node| node.kind() == SyntaxKind::LITERAL)
                .and_then(|node| node.parent());
            stmt.is_some_and(|stmt| stmt.kind() == SyntaxKind::EXPR_STMT && stmt.children().count() == 1)
        };
        text.contains('\n') && (text.starts_with("/**") || (token.kind() == SyntaxKind::STRING && alone()))
    }

    /// A text over more than one line with no common indent of the lines after the first one, as
    /// Python reads a docstring: code that moves into an other block keeps its text.
    fn undented(text: &str) -> String {
        let indent = |line: &&str| line.len() - line.trim_start_matches([' ', '\t']).len();
        let common = text
            .lines()
            .skip(1)
            .filter(|line| !line.trim().is_empty())
            .map(|line| indent(&line))
            .min()
            .unwrap_or(0);
        let lines = text.split('\n').enumerate();
        let lines = lines.map(|(k, line)| {
            if k == 0 {
                line
            } else {
                line.get(common.min(indent(&line))..).unwrap_or_default()
            }
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    /// True for a comment that is a doc by its form or by its place in the tree.
    fn is_doc(token: &SyntaxToken, lang: Lang) -> bool {
        let owned = || token.parent().is_some_and(|node| node.kind() == SyntaxKind::DOC_COMMENT);
        token.kind() == SyntaxKind::COMMENT && (lang.is_doc(token.text()) || owned())
    }

    fn split(token: &SyntaxToken, lang: Lang) -> Vec<Tok> {
        let kind = token.kind();
        let text = token.text();
        let start = usize::from(token.text_range().start());
        match kind {
            SyntaxKind::COMMENT if Tok::is_doc(token, lang) => vec![Tok::new(text, Class::Doc, start)],
            SyntaxKind::OUTER_DOC_COMMENT | SyntaxKind::INNER_DOC_COMMENT => vec![Tok::new(text, Class::Doc, start)],
            SyntaxKind::WHITESPACE | SyntaxKind::COMMENT => Vec::new(),
            _ if kind == JSX_TEXT => vec![Tok {
                text: Tok::shown_text(text),
                ..Tok::new(text, Class::Word, start)
            }],
            // `and` is an operator and a word; the `${` of a template opens a group.
            _ if kind.is_punct() && text.starts_with(char::is_alphabetic) => vec![Tok::new(text, Class::Word, start)],
            SyntaxKind::L_CURLY if text == "${" => vec![Tok {
                text: "{".to_string(),
                ..Tok::new(text, Class::Punct, start)
            }],
            _ if text.starts_with(marks::is_mark) => {
                let read = text.chars().next().and_then(marks::token).unwrap_or_default();
                vec![Tok {
                    text: read.to_string(),
                    ..Tok::new(text, Class::Punct, start)
                }]
            }
            _ if kind.is_punct() => text
                .char_indices()
                .map(|(at, c)| Tok {
                    joined: at + c.len_utf8() < text.len(),
                    ..Tok::new(&c.to_string(), Class::Punct, start + at)
                })
                .collect(),
            SyntaxKind::IDENT => vec![Tok::new(text, Class::Ident, start)],
            _ => vec![Tok::new(text, Class::Word, start)],
        }
    }

    /// The tokens of the text of a hole (`$x:expr`): each sign and each word is one token.
    fn hole(text: &str, start: usize) -> Vec<Tok> {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let starts = text
            .char_indices()
            .zip(std::iter::once(' ').chain(text.chars()))
            .filter(|((_, c), last)| !word(*c) || !word(*last));
        let starts: Vec<usize> = starts.map(|((at, _), _)| at).collect();
        let ends = starts.iter().skip(1).copied().chain([text.len()]);
        starts
            .iter()
            .zip(ends)
            .map(|(lo, hi)| {
                let class = if text[*lo..].starts_with(word) { Class::Ident } else { Class::Punct };
                Tok::new(&text[*lo..hi], class, start + lo)
            })
            .collect()
    }

    /// The text of a JSX element as the page shows it: a line break and the spaces around it are
    /// one space between two lines with text, and nothing at the edges.
    fn shown_text(text: &str) -> String {
        let last = text.matches('\n').count();
        let lines = text.split('\n').enumerate().map(|(i, line)| {
            let line = if i > 0 { line.trim_start() } else { line };
            if i < last { line.trim_end() } else { line }
        });
        lines.filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ")
    }

    /// For each token of `split`: true for a character of an operator inside a macro input,
    /// where the tree keeps each character as a token of its own.
    fn loose(token: &SyntaxToken, lang: Lang) -> std::iter::RepeatN<bool> {
        let tree = token.kind().is_punct() && token.parent().is_some_and(|parent| parent.kind() == SyntaxKind::TOKEN_TREE);
        let count = Tok::split(token, lang).len();
        std::iter::repeat_n(tree, count)
    }

    /// Joins the characters of one operator of a macro input: the longest run of loose
    /// characters with no space between them that is an operator of Rust. `>>` is not joined
    /// there, so a generic type fits in a macro input as in code.
    fn join_loose(toks: &mut [Tok], loose: &[bool]) {
        const OPS: [&str; 23] = [
            "..=", "...", "<<=", ">>=", "&&", "||", "::", "->", "=>", "..", "==", "!=", "<=", ">=", "<<", "+=", "-=", "*=", "/=", "%=", "^=", "&=",
            "|=",
        ];
        let op = |toks: &[Tok], at: usize, len: usize| {
            let run = toks.get(at..at + len).filter(|_| loose[at..at + len].iter().all(|l| *l));
            run.is_some_and(|run| {
                let text: String = run.iter().map(|tok| tok.text.as_str()).collect();
                run.windows(2).all(|pair| pair[0].end == pair[1].start) && OPS.contains(&text.as_str())
            })
        };
        let mut at = 0;
        while at < toks.len() {
            let len = [3, 2].into_iter().find(|len| op(toks, at, *len)).unwrap_or(1);
            toks[at..at + len - 1].iter_mut().for_each(|tok| tok.joined = true);
            at += len;
        }
    }

    fn new(text: &str, class: Class, start: usize) -> Tok {
        Tok {
            text: text.trim_end().to_string(),
            class,
            start,
            end: start + text.len(),
            joined: false,
        }
    }
}

impl Comment {
    fn plain(token: &SyntaxToken, lang: Lang) -> Option<Comment> {
        let text = token.text();
        let start = usize::from(token.text_range().start());
        (token.kind() == SyntaxKind::COMMENT && !Tok::is_doc(token, lang)).then(|| Comment {
            text: text.trim_end().to_string(),
            start,
            end: start + text.len(),
        })
    }

    /// True for a comment that ends at the line end.
    pub(crate) fn is_line(text: &str) -> bool {
        text.starts_with("//") || text.starts_with('#')
    }
}
