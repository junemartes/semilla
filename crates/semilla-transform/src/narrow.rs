//! The files that a check reads. The result of a check is a function of the files that
//! differ between the two trees, the files that the intent file names, and the files where a
//! statement can have a site. A file that is equal in the two trees and has no site changes
//! no result, so the check does not parse it.
//!
//! A pattern fits only whole tokens of equal text, so a file where a statement has a site
//! holds each name and each literal of the pattern. The keys of an intent file are these
//! tokens, one key for each pattern `{ … }` on the old or the new tree (a site, an anchor, or a
//! header), one for each name after a kind word (with the kind word before it), and one for the text of each `text` and `comment`. A file is read
//! when it differs, when a string of the intent file is its path, or when its text holds
//! each token of one key. A key with no token holds in each file.

use std::collections::{BTreeSet, HashSet};

use semilla_syntax::lang::Lang;

use crate::files::Files;
use crate::lex::{Class, Tokens};
use crate::source::Source;

/// The kind words that stand directly before the name of their item in Rust code: a file
/// with such an item holds the word and the name with only spaces between them. The last three
/// are words of the other languages, where a file with the name is enough.
const KIND_WORDS: [&str; 11] = [
    "fn",
    "struct",
    "enum",
    "union",
    "trait",
    "mod",
    "const",
    "type",
    "class",
    "interface",
    "namespace",
];

/// The words after which the next name is a name that the code holds, at any place.
const NAME_WORDS: [&str; 7] = ["static", "macro", "variant", "field", "let", "rename", "var"];

/// The words before a pattern on the tree: a site, an anchor, or an impl header. A NEW side
/// after `=>` and a list of inner statements are no key: an inner statement has its own.
const PATTERN_WORDS: [&str; 12] = [
    "bind", "add", "remove", "replace", "rewrite", "move", "copy", "wrap", "into", "after", "before", "impl",
];

/// One key: the names and the literal texts that a file must hold.
#[derive(Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    names: BTreeSet<String>,
    texts: BTreeSet<String>,
    /// The runs of adjacent tokens of a pattern with no hole between them: a site holds each
    /// run in order, with only spaces, comments, and a `,` between its tokens.
    runs: BTreeSet<Vec<String>>,
    /// A kind word and a name that follows it.
    item: Option<(String, String)>,
}

/// The two trees and the intent file of a check.
pub(crate) struct Narrow<'a> {
    pub(crate) old: &'a Files,
    pub(crate) new: &'a Files,
    pub(crate) text: &'a str,
}

impl Narrow<'_> {
    /// The two trees with only the files that the check reads. A source file that a statement
    /// on bytes names is data.
    pub(crate) fn files(&self) -> (Files, Files) {
        let lang = self.old.main_lang(self.new);
        let src = crate::regions::Intent::of(self.text, lang).src;
        let keys = Narrow::keys(&src);
        let paths: BTreeSet<String> = src.tokens.toks.iter().filter_map(|tok| Narrow::string(&tok.text)).collect();
        let bulk = src
            .tokens
            .toks
            .windows(2)
            .any(|pair| pair[0].text == "files" && pair[1].text == "under")
            .then(|| crate::bulk::Selector::selected(self.text, self.old, lang));
        // A statement in no `file` entry reads the files of one language, and a `file` entry names
        // its file.
        let searched = |path: &String| Lang::of_path(path).filter(|of| of.is_family(lang));
        let read = |path: &String| {
            let (old, new) = (self.old.texts.get(path), self.new.texts.get(path));
            bulk.as_ref().is_some_and(|paths| paths.contains(path))
                || old != new
                || self.old.mode_differs(self.new, path)
                || paths.contains(path)
                || searched(path)
                    .zip(old)
                    .is_some_and(|(of, text)| Narrow::holds_a_key((of, &text.file()), &keys))
        };
        let data = self.old.data_paths(&crate::intent::Parser::parse(self.text, lang));
        let keep = |files: &Files| {
            let mut kept = files.kept(read);
            kept.read_as_data(&data);
            kept
        };
        (keep(self.old), keep(self.new))
    }

    /// The keys of the tokens of an intent file. The statements in a `file "P" { … }` entry
    /// (also `add file` and a new path) apply only in the files that it names, and inner
    /// statements apply inside the site of their statement or scope, so they give no key.
    fn keys(src: &Source) -> BTreeSet<Key> {
        let tokens = &src.tokens;
        let bindings = crate::conditions::Clause::binding_bodies(src);
        let toks = &tokens.toks;
        let scoped: Vec<(usize, usize)> = (0..toks.len())
            .filter(|i| toks[*i].text == "{" && (Narrow::after_paths(tokens, *i) || (Narrow::inner_list(tokens, *i) && !bindings.contains(i))))
            .map(|i| (i, tokens.tree_end[i]))
            .collect();
        let targets = Narrow::targets(tokens);
        let free = |i: &usize| !scoped.iter().any(|(lo, hi)| lo < i && i < hi) && !targets.iter().any(|(lo, hi)| lo <= i && i < hi);
        // A name after a kind word inside code (`{ let depth = … }`) is code of a pattern.
        let code: Vec<(usize, usize)> = (1..toks.len())
            .filter(|i| toks[*i].text == "{" && (PATTERN_WORDS.contains(&toks[i - 1].text.as_str()) || toks[i - 1].text == ">"))
            .map(|i| (i, tokens.tree_end[i]))
            .collect();
        let outside = |i: &usize| free(i) && !code.iter().any(|(lo, hi)| lo < i && i < hi);
        let groups = (1..toks.len())
            .filter(free)
            .filter(|i| toks[*i].text == "{" && PATTERN_WORDS.contains(&toks[i - 1].text.as_str()))
            .map(|i| Narrow::key(tokens, i + 1..tokens.tree_end[i].saturating_sub(1)));
        let names = (1..toks.len())
            .filter(outside)
            .filter(|i| toks[*i].class == Class::Ident && NAME_WORDS.contains(&toks[i - 1].text.as_str()))
            .map(|i| Narrow::key(tokens, i..i + 1));
        let items = (1..toks.len())
            .filter(outside)
            .filter(|i| toks[*i].class == Class::Ident && KIND_WORDS.contains(&toks[i - 1].text.as_str()))
            .map(|i| Key {
                item: Some((toks[i - 1].text.clone(), toks[i].text.clone())),
                ..Key::default()
            });
        let strings = (1..toks.len())
            .filter(free)
            .filter(|i| matches!(toks[i - 1].text.as_str(), "text" | "comment"))
            .filter_map(|i| Narrow::string(&toks[i].text))
            .map(|text| Key {
                texts: text.split("\\n").filter(|piece| !piece.contains('\\')).map(str::to_string).collect(),
                ..Key::default()
            });
        groups.chain(names).chain(items).chain(strings).collect()
    }

    /// The token ranges of the targets after `to` (`move … to fn p in file "P"`, `copy fn a to
    /// b in impl { S }`): a target is an item of the new tree, so its name is no key of a site.
    fn targets(tokens: &Tokens) -> Vec<(usize, usize)> {
        let toks = &tokens.toks;
        let is = |i: usize, text: &str| toks.get(i).is_some_and(|tok| tok.text == text);
        // One name of a chain: a kind and a name or an impl header, or `file "P"`.
        let name = |i: usize| -> Option<usize> {
            let i = i + usize::from(is(i, "old") || is(i, "new"));
            let tok = toks.get(i)?;
            match tok.text.as_str() {
                "impl" if is(i + 1, "{") => Some(tokens.tree_end[i + 1]),
                "file" => Some(i + 2),
                kind if crate::intent::KINDS.contains(&kind) => Some(i + 2),
                _ => None,
            }
        };
        (0..toks.len())
            .filter(|i| toks[*i].text == "to")
            .filter_map(|i| {
                let first = name(i + 1).or_else(|| (toks.get(i + 1)?.class == Class::Ident).then_some(i + 2))?;
                let end = std::iter::successors(Some(first), |at| is(*at, "in").then(|| name(at + 1)).flatten()).last()?;
                Some((i + 1, end))
            })
            .collect()
    }

    /// True if the `{` at token `i` opens a list of inner statements: of a statement (after its
    /// last `}`) or of an `in` entry (after a name or a header). An inner statement has its
    /// sites inside the site of its statement or scope, whose key covers them.
    fn inner_list(tokens: &Tokens, i: usize) -> bool {
        i > 0 && (tokens.toks[i - 1].text == "}" || tokens.toks[i - 1].class == Class::Ident)
    }

    /// True if the `{` at token `i` opens the body of a `file` entry: the tokens before it
    /// are paths (strings, `,`, `=>`) after the word `file`.
    fn after_paths(tokens: &Tokens, i: usize) -> bool {
        let toks = &tokens.toks;
        let head = (0..i)
            .rev()
            .find(|k| !(toks[*k].text.starts_with('"') || matches!(toks[*k].text.as_str(), "," | "=" | ">")));
        head.is_some_and(|k| toks[k].text == "file" && k + 1 < i)
    }

    /// The key of the tokens in a range: each name that is no hole, and each literal.
    fn key(tokens: &Tokens, range: std::ops::Range<usize>) -> Key {
        let toks = &tokens.toks;
        // A hole name follows `$`, `$..`, or `${`; a hole kind follows `$x:`.
        let before = |i: usize, back: usize| i.checked_sub(back).map(|k| toks[k].text.as_str());
        let hole = |i: usize| {
            before(i, 1) == Some("$")
                || (before(i, 1) == Some(".") && before(i, 2) == Some(".") && before(i, 3) == Some("$"))
                || (before(i, 1) == Some("{") && before(i, 2) == Some("$"))
                || (before(i, 1) == Some(":") && before(i, 3) == Some("$"))
        };
        let names = range
            .clone()
            .filter(|i| toks[*i].class == Class::Ident && !hole(*i))
            .flat_map(|i| Narrow::words(&toks[i].text).map(str::to_string).collect::<Vec<_>>())
            .collect();
        let texts = range
            .clone()
            .filter(|i| toks[*i].class == Class::Word && toks[*i].text != "…" && toks[*i].text.starts_with(|c: char| !c.is_alphabetic() && c != '_'))
            .map(|i| toks[i].text.clone())
            .collect();
        // A run ends at a hole, a `…`, and a doc comment; a `,` is no part of a run, because a
        // pattern and a site may differ by a `,` at the end of a list.
        let holes = Narrow::hole_tokens(tokens, range.clone());
        let stop = |i: &usize| toks[*i].text == "…" || toks[*i].class == Class::Doc || holes.contains(i);
        let runs = range
            .collect::<Vec<usize>>()
            .split(stop)
            .map(|run| {
                run.iter()
                    .filter(|i| toks[**i].text != ",")
                    .map(|i| toks[*i].text.clone())
                    .collect::<Vec<_>>()
            })
            .filter(|run| !run.is_empty())
            .collect();
        Key {
            names,
            texts,
            runs,
            item: None,
        }
    }

    /// The tokens of the holes in a range: `$x`, `$x:kind`, `$..x`, `$..`, `${x}`, and `$$`.
    fn hole_tokens(tokens: &Tokens, range: std::ops::Range<usize>) -> BTreeSet<usize> {
        let toks = &tokens.toks;
        let is = |i: usize, text: &str| toks.get(i).is_some_and(|tok| tok.text == text);
        let ident = |i: usize| toks.get(i).is_some_and(|tok| tok.class != Class::Punct);
        range
            .filter(|i| is(*i, "$"))
            .flat_map(|i| {
                let end = if is(i + 1, "{") {
                    tokens.tree_end[i + 1]
                } else if is(i + 1, ".") && is(i + 2, ".") {
                    i + 3 + usize::from(ident(i + 3))
                } else if ident(i + 1) && is(i + 2, ":") && ident(i + 3) {
                    i + 4
                } else {
                    i + 1 + usize::from(ident(i + 1))
                };
                i..end
            })
            .collect()
    }

    /// True if the text holds the tokens of a run in order, with only spaces, comments, and
    /// `,` between them.
    fn holds_run((lang, text): (Lang, &str), run: &[String]) -> bool {
        // The layout can give the ends of a run, and the text of a page has spaces that a
        // pattern leaves out: only the tokens between them are in the text as they are.
        let layout = |tok: &String| lang.is_lowered() && (matches!(tok.as_str(), ";" | "{" | "}") || tok.contains([' ', '\n']));
        let start = run.iter().position(|tok| !layout(tok)).unwrap_or(run.len());
        let end = run[start..].iter().position(layout).map_or(run.len(), |at| start + at);
        let Some((first, rest)) = run[start..end].split_first() else {
            return true;
        };
        text.match_indices(first.as_str()).any(|(at, _)| {
            rest.iter()
                .try_fold(at + first.len(), |end, tok| {
                    let next = Narrow::skip((lang, text), end);
                    text[next..].starts_with(tok.as_str()).then(|| next + tok.len())
                })
                .is_some()
        })
    }

    /// The first byte at or after `at` that is no space, no comment, and no `,`.
    fn skip((lang, text): (Lang, &str), at: usize) -> usize {
        std::iter::successors(Some(at), |at| {
            let rest = &text[*at..];
            let comments = lang.comments();
            let gap = if rest.starts_with(comments.line) {
                rest.find('\n').unwrap_or(rest.len())
            } else if comments.block && rest.starts_with("/*") {
                rest.find("*/").map_or(rest.len(), |end| end + 2)
            } else {
                rest.chars().next().filter(|c| c.is_whitespace() || *c == ',').map_or(0, char::len_utf8)
            };
            (gap > 0).then_some(at + gap)
        })
        .last()
        .unwrap_or(at)
    }

    /// The text of a string token, with no quotes, or `None`.
    fn string(text: &str) -> Option<String> {
        text.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')).map(str::to_string)
    }

    /// The words of a text: the runs of letters, digits, and `_`.
    fn words(text: &str) -> impl Iterator<Item = &str> {
        text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|word| !word.is_empty())
    }

    /// True if the text holds each token of one key.
    fn holds_a_key((lang, text): (Lang, &str), keys: &BTreeSet<Key>) -> bool {
        let words: HashSet<&str> = Narrow::words(text).collect();
        keys.iter().any(|key| {
            key.names.iter().all(|name| words.contains(name.as_str()))
                // The indent of a text over more than one line is layout in some languages.
                && key.texts.iter().filter(|piece| !lang.is_lowered() || !piece.contains('\n')).all(|piece| text.contains(piece.as_str()))
                && key.runs.iter().all(|run| Narrow::holds_run((lang, text), run))
                && key
                    .item
                    .as_ref()
                    .is_none_or(|(kind, name)| words.contains(name.as_str()) && (lang.is_lowered() || Narrow::has_item(text, kind, name)))
        })
    }

    /// True if the text has the name as a whole word with the kind word before it, with only
    /// spaces between them.
    fn has_item(text: &str, kind: &str, name: &str) -> bool {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        text.match_indices(name).any(|(at, _)| {
            let whole = !text[at + name.len()..].starts_with(word) && !text[..at].ends_with(word);
            let before = text[..at].trim_end();
            whole && before.ends_with(kind) && !before[..before.len() - kind.len()].ends_with(word)
        })
    }
}
