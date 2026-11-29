//! [R106.17-1] The sites of a pair of code in pass A (design 106): the two closures of a
//! statement `#[rewrite]` fit the old code and the new code of a site by their syntax, with
//! each parameter as a hole. Pass A needs no compiled code. Pass B compares the compiled code
//! of each site; it changes no site.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Anchor, IntentFile};
use semilla_syntax::tt::{Delimiter, Spacing, TokenStream, TokenTree};
use semilla_syntax::{Edit, Workspace};

use super::syntax::SyntaxClaims;

/// The longest text of a node that a fit reads: a longer node is no site of a pair of code
/// (the search of the holes would read too many splits of its tokens).
const MAX_TEXT: usize = 2000;

/// The text that each hole binds to, by the name of its parameter.
type Binds = BTreeMap<String, String>;

/// The place of a site on one side: the item and the path of the node in the item.
type Key = (String, String);

/// One token of a syntax fit: a word (a name, a mark, a literal), a path, a group with its
/// delimiter, or a hole (a parameter of a closure).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tok {
    Word(String),
    Path(Vec<String>),
    Group(char, Vec<Tok>),
    Hole(String),
}

impl Tok {
    /// The tokens of a text: the marks of one operator are one word, and a name with `::`
    /// parts is one path. A name in `holes` is a hole, except after a `.` (a field or a method).
    pub(super) fn list(text: &str, holes: &BTreeSet<String>) -> Option<Vec<Tok>> {
        let stream: TokenStream = text.parse().ok()?;
        Some(Self::of(stream, holes))
    }

    fn of(stream: TokenStream, holes: &BTreeSet<String>) -> Vec<Tok> {
        let mut out: Vec<Tok> = Vec::new();
        let mut mark = String::new();
        for tree in stream {
            if let TokenTree::Punct(punct) = &tree {
                mark.push(punct.as_char());
                if punct.spacing() == Spacing::Alone {
                    out.push(Tok::Word(std::mem::take(&mut mark)));
                }
                continue;
            }
            if !mark.is_empty() {
                out.push(Tok::Word(std::mem::take(&mut mark)));
            }
            let next = match tree {
                TokenTree::Group(group) => Tok::Group(Self::delimiter(group.delimiter()), Self::of(group.stream(), holes)),
                TokenTree::Ident(ident) => Tok::Word(ident.to_string()),
                other => Tok::Word(other.to_string()),
            };
            out.push(next);
        }
        if !mark.is_empty() {
            out.push(Tok::Word(mark));
        }
        // A last comma of a group is no part of the code (the token text of a node drops it).
        if matches!(out.last(), Some(Tok::Word(mark)) if mark == ",") {
            out.pop();
        }
        Self::paths(out, holes)
    }

    fn delimiter(delimiter: Delimiter) -> char {
        match delimiter {
            Delimiter::Parenthesis => '(',
            Delimiter::Brace => '{',
            Delimiter::Bracket => '[',
            Delimiter::None => ' ',
        }
    }

    /// Folds `NAME :: NAME …` into one path, and makes the holes.
    fn paths(tokens: Vec<Tok>, holes: &BTreeSet<String>) -> Vec<Tok> {
        let mut out: Vec<Tok> = Vec::new();
        for token in tokens {
            let joins = matches!(out.as_slice(), [.., Tok::Path(_) | Tok::Word(_), Tok::Word(mark)] if mark == "::");
            match (token, joins) {
                (Tok::Word(name), true) if Self::is_name(&name) => {
                    out.pop();
                    let head = match out.pop() {
                        Some(Tok::Path(segments)) => segments,
                        Some(Tok::Word(first)) => vec![first],
                        _ => Vec::new(),
                    };
                    out.push(Tok::Path(head.into_iter().chain(std::iter::once(name)).collect()));
                }
                (Tok::Word(name), _) if holes.contains(&name) && !matches!(out.last(), Some(Tok::Word(mark)) if mark == ".") => {
                    out.push(Tok::Hole(name));
                }
                (token, _) => out.push(token),
            }
        }
        out
    }

    fn is_name(text: &str) -> bool {
        text.chars().next().is_some_and(|first| first.is_alphabetic() || first == '_')
    }

    /// The text of a list of tokens, to compare two bindings.
    pub(super) fn text(tokens: &[Tok]) -> String {
        tokens
            .iter()
            .map(|token| match token {
                Tok::Word(word) | Tok::Hole(word) => word.clone(),
                Tok::Path(segments) => segments.join("::"),
                Tok::Group(open, inner) => format!("{open}{}", Self::text(inner)),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// True for a token that ends a value: a hole never binds over it.
    pub(super) fn separates(&self) -> bool {
        matches!(self, Tok::Word(word) if matches!(word.as_str(), "," | ";" | "=>"))
    }

    /// True when a token of the pattern names the token of the code. A path of the pattern
    /// (with the version) names a path of the code whose parts end it, after `crate`, `self`,
    /// `super`, or `Self`; pass B gives the definitions.
    fn names(&self, code: &Tok) -> bool {
        let own = |segments: &[String]| -> Vec<String> {
            let mut rest: Vec<String> = segments.to_vec();
            if rest.first().is_some_and(|first| matches!(first.as_str(), "before" | "after")) {
                rest.remove(0);
            }
            rest
        };
        match (self, code) {
            (Tok::Path(pattern), Tok::Path(segments)) => {
                let code_part: Vec<String> = segments
                    .iter()
                    .skip_while(|segment| matches!(segment.as_str(), "crate" | "self" | "super" | "Self"))
                    .cloned()
                    .collect();
                !code_part.is_empty() && own(pattern).ends_with(&code_part)
            }
            (Tok::Path(pattern), Tok::Word(word)) => own(pattern).last() == Some(word),
            (Tok::Word(a), Tok::Word(b)) => a == b,
            _ => false,
        }
    }

    /// The tokens inside an `unsafe` block at the start of a list, with the rest of the list.
    fn unsafe_block(tokens: &[Tok]) -> Option<Vec<Tok>> {
        match tokens {
            [Tok::Word(word), Tok::Group('{', inner), rest @ ..] if word == "unsafe" => Some(inner.iter().chain(rest).cloned().collect()),
            _ => None,
        }
    }

    /// [R106.18-1] True when the pattern fits a run of tokens of the code, at any depth of its
    /// groups.
    pub(super) fn fits_in(pattern: &[Tok], code: &[Tok]) -> bool {
        let here = (0..code.len()).any(|start| (start + 1..=code.len()).any(|end| Self::fit(pattern, &code[start..end], Binds::new()).is_some()));
        here || code
            .iter()
            .any(|token| matches!(token, Tok::Group(_, inner) if Self::fits_in(pattern, inner)))
    }

    /// [R106.17-1] The bindings of the holes when the pattern fits the code, with `binds` given.
    /// An `unsafe` block on one side only does not change the fit (as for the compiled code,
    /// R107.7-1).
    fn fit(pattern: &[Tok], code: &[Tok], binds: Binds) -> Option<Binds> {
        let Some((first, rest)) = pattern.split_first() else {
            return code.is_empty().then_some(binds);
        };
        let marks = [pattern, code].map(|tokens| matches!(tokens.first(), Some(Tok::Word(word)) if word == "unsafe"));
        if marks[0] != marks[1] {
            return match (Self::unsafe_block(pattern), Self::unsafe_block(code)) {
                (Some(inner), _) => Self::fit(&inner, code, binds),
                (_, Some(inner)) => Self::fit(pattern, &inner, binds),
                _ => None,
            };
        }
        match first {
            Tok::Hole(name) => (1..=code.len()).take_while(|count| !code[count - 1].separates()).find_map(|count| {
                let text = Self::text(&code[..count]);
                if binds.get(name).is_some_and(|known| *known != text) {
                    return None;
                }
                let mut next = binds.clone();
                next.insert(name.clone(), text);
                Self::fit(rest, &code[count..], next)
            }),
            Tok::Group(open, inner) => match code.split_first() {
                Some((Tok::Group(other, inside), tail)) if open == other => {
                    Self::fit(inner, inside, binds).and_then(|binds| Self::fit(rest, tail, binds))
                }
                _ => None,
            },
            _ => {
                let (head, tail) = code.split_first()?;
                first.names(head).then_some(())?;
                Self::fit(rest, tail, binds)
            }
        }
    }
}

/// One pair of code of a statement `#[rewrite]`: the tokens of each closure body with its
/// holes, and the items of its scope in each version (`None`: no scope, each changed body).
struct Pair {
    /// The intent file and the function of the statement.
    name: (String, String),
    holes: [BTreeSet<String>; 2],
    tokens: [Vec<Tok>; 2],
    scope: Option<[Option<String>; 2]>,
}

/// The fit of one node: the key of its site on each side that it has, and the bindings.
struct Fit {
    keys: [Option<Key>; 2],
    binds: Binds,
}

/// The heads of the statements of the intent files, in their order (the method form as its
/// attribute form).
pub(super) fn heads(files: &[IntentFile]) -> Vec<semilla_intent::heads::Head> {
    files.iter().flat_map(file_heads).collect()
}

/// The heads of the statements of one intent file, in their order.
pub(super) fn file_heads(file: &IntentFile) -> Vec<semilla_intent::heads::Head> {
    let text = if semilla_intent::methods::is_method_form(&file.text) {
        semilla_intent::methods::full_text(&file.path, &file.text)
    } else {
        file.text.clone()
    };
    semilla_intent::heads::check(&file.path, &text).0
}

impl Pair {
    /// The pairs of code of the files, in the order of the statements. A pair whose scope the
    /// item tree does not resolve waits for pass B (R106.15-1): it has no site in pass A.
    fn of_files(files: &[IntentFile], resolver: &SyntaxClaims<'_>) -> Vec<Pair> {
        files
            .iter()
            .flat_map(|file| file_heads(file).into_iter().map(|head| (file.path.clone(), head)))
            .filter(|(_, head)| head.kind == "rewrite" && head.closure && head.closures.len() == 2 && head.scope.len() <= 1)
            .filter_map(|(file, head)| {
                let holes = [0, 1].map(|side| head.closures[side].0.iter().cloned().collect::<BTreeSet<String>>());
                let tokens = [Tok::list(&head.closures[0].1, &holes[0])?, Tok::list(&head.closures[1].1, &holes[1])?];
                let scope = match head.scope.first() {
                    Some(path) => Some(resolver.scope_items(path)?),
                    None => None,
                };
                Some(Pair {
                    name: (file, head.function.clone()),
                    holes,
                    tokens,
                    scope,
                })
            })
            .collect()
    }

    /// True when a node of the item `item` of a side is in the scope.
    fn in_scope(&self, side: usize, item: &str) -> bool {
        self.scope.as_ref().is_none_or(|items| items[side].as_deref() == Some(item))
    }

    /// The fits of the closure of a side at the node of `anchor` and at each node that holds it
    /// (the lowest node first), each with its key and its bindings.
    fn side_fits(&self, tree: &Workspace, side: usize, anchor: &Anchor, binds: &Binds) -> Vec<(Key, Binds)> {
        if !self.in_scope(side, &anchor.item) {
            return Vec::new();
        }
        let start: Binds = binds
            .iter()
            .filter(|(name, _)| self.holes[side].contains(*name))
            .map(|(name, text)| (name.clone(), text.clone()))
            .collect();
        (1..=anchor.path.len())
            .rev()
            .filter_map(|length| {
                let part = Anchor {
                    item: anchor.item.clone(),
                    path: anchor.path[..length].to_vec(),
                };
                let node = semilla_syntax::resolve_node(tree, &part)?;
                if node.text.len() > MAX_TEXT {
                    return None;
                }
                let mut code = Tok::list(&node.text, &BTreeSet::new())?;
                if matches!(code.last(), Some(Tok::Word(mark)) if mark == ";") {
                    code.pop();
                }
                let found = Tok::fit(&self.tokens[side], &code, start.clone())?;
                Some(((part.item.clone(), part.to_string()), found))
            })
            .collect()
    }

    /// The fit of one node: a changed node fits on the two sides with one binding of each hole
    /// of the two closures; a node of one side fits on its side.
    fn node_fit(&self, trees: [&Workspace; 2], edit: &Edit) -> Option<Fit> {
        // A moved node with the same text on the two sides has no edit of its own: it is no
        // part of a site.
        if edit.text_before.is_some() && edit.text_before == edit.text_after {
            return None;
        }
        match (&edit.before, &edit.after) {
            (Some(old), Some(new)) => self.side_fits(trees[0], 0, old, &Binds::new()).into_iter().find_map(|(old_key, binds)| {
                let (new_key, more) = self.side_fits(trees[1], 1, new, &binds).into_iter().next()?;
                Some(Fit {
                    keys: [Some(old_key), Some(new_key)],
                    binds: binds.into_iter().chain(more).collect(),
                })
            }),
            (Some(anchor), None) | (None, Some(anchor)) => {
                let side = usize::from(edit.before.is_none());
                let (key, binds) = self.side_fits(trees[side], side, anchor, &Binds::new()).into_iter().next()?;
                let mut keys = [None, None];
                keys[side] = Some(key);
                Some(Fit { keys, binds })
            }
            (None, None) => None,
        }
    }

    /// True when the bindings of an old fit and of a new fit agree on each hole of the two
    /// closures.
    fn agree(&self, old: &Binds, new: &Binds) -> bool {
        self.holes[0]
            .intersection(&self.holes[1])
            .all(|name| old.get(name).is_none_or(|text| new.get(name).is_none_or(|other| other == text)))
    }

    /// [R106.17-1] The sites of the pair (`edits`: the index of each node and its edit): the
    /// nodes that fit at one key of a side are one site; a node of the old side and a node of
    /// the new side with no shared key are one site when their items are one item and their
    /// bindings agree (in the order of the nodes).
    fn sites(&self, trees: [&Workspace; 2], edits: &[(usize, &Edit)]) -> Vec<BTreeSet<usize>> {
        let fits: Vec<(usize, Fit)> = edits
            .iter()
            .filter_map(|(index, edit)| self.node_fit(trees, edit).map(|fit| (*index, fit)))
            .collect();
        let mut sites: Vec<(BTreeSet<usize>, [BTreeSet<Key>; 2], Binds)> = Vec::new();
        for (index, fit) in fits {
            let shared = sites
                .iter()
                .position(|(_, keys, _)| (0..2).any(|side| fit.keys[side].as_ref().is_some_and(|key| keys[side].contains(key))));
            let paired = || {
                sites.iter().position(|(_, keys, binds)| {
                    let side = usize::from(fit.keys[0].is_none());
                    let other = 1 - side;
                    fit.keys[other].is_none()
                        && keys[side].is_empty()
                        && keys[other].iter().all(|key| fit.keys[side].as_ref().is_some_and(|own| own.0 == key.0))
                        && if side == 0 {
                            self.agree(&fit.binds, binds)
                        } else {
                            self.agree(binds, &fit.binds)
                        }
                })
            };
            let at = shared.or_else(paired);
            let Some(at) = at else {
                let keys = fit.keys.clone().map(|key| key.into_iter().collect());
                sites.push((BTreeSet::from([index]), keys, fit.binds));
                continue;
            };
            let (nodes, keys, binds) = &mut sites[at];
            nodes.insert(index);
            keys.iter_mut().zip(fit.keys).for_each(|(known, key)| known.extend(key));
            binds.extend(fit.binds);
        }
        // A site has code on the two sides: a fit of one side alone is no site.
        sites
            .into_iter()
            .filter(|(_, keys, _)| keys.iter().all(|side| !side.is_empty()))
            .map(|(nodes, _, _)| nodes)
            .collect()
    }
}

/// [R106.17-1] The sites of the pairs of code of the intent files by their syntax (pass A),
/// for each statement: each site is a set of the indices of its nodes in `edits` of the step.
/// A node is in the site of the first statement that fits it. Each statement has its name: the
/// intent file and the function.
pub(super) fn sites(
    files: &[IntentFile],
    trees: [&Workspace; 2],
    edits: &[Edit],
    indices: &[usize],
) -> Vec<((String, String), Vec<BTreeSet<usize>>)> {
    let resolver = SyntaxClaims::new(trees);
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    // A statement with a scope fits before a statement with no scope: the narrower scope owns
    // its sites, as in the compiled check.
    let mut pairs: Vec<(usize, Pair)> = Pair::of_files(files, &resolver).into_iter().enumerate().collect();
    pairs.sort_by_key(|(at, pair)| (pair.scope.is_none(), *at));
    let mut found: Vec<(usize, ((String, String), Vec<BTreeSet<usize>>))> = pairs
        .iter()
        .map(|(at, pair)| {
            let open: Vec<(usize, &Edit)> = indices
                .iter()
                .filter(|index| !taken.contains(*index))
                .map(|index| (*index, &edits[*index]))
                .collect();
            let found = pair.sites(trees, &open);
            taken.extend(found.iter().flatten().copied());
            (*at, (pair.name.clone(), found))
        })
        .collect();
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, sites)| sites).collect()
}
