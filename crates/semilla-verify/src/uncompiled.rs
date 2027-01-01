//! The changed code that no build of the target of the check compiles (R68.12-1): the changed
//! tokens of a file in the range of a `cfg` attribute that the target makes false.

use std::collections::BTreeSet;

use semilla_report::TargetHidden;
use semilla_syntax::Workspace;
use semilla_syntax::tt::{Delimiter, LineColumn, Spacing, TokenStream, TokenTree};

use crate::cfgcond::{self, Pred};

/// A position in a file: the line (from 1) and the column (from 0).
type At = (usize, usize);

fn at(position: LineColumn) -> At {
    (position.line, position.column)
}

/// One token of a file, with its start.
struct Token {
    text: String,
    at: At,
}

fn is_punct(tree: Option<&TokenTree>, c: char) -> bool {
    matches!(tree, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

/// The flat token list of a token stream. A group gives its two delimiters. The tokens of a
/// doc comment (`#[doc = "…"]`) are not in the list.
fn flatten(stream: TokenStream, out: &mut Vec<Token>) {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    let mut index = 0;
    while index < trees.len() {
        if is_punct(trees.get(index), '#') {
            let group = if is_punct(trees.get(index + 1), '!') { index + 2 } else { index + 1 };
            if let Some(TokenTree::Group(found)) = trees.get(group) {
                let content: Vec<TokenTree> = found.stream().into_iter().take(2).collect();
                let doc = found.delimiter() == Delimiter::Bracket
                    && matches!(content.first(), Some(TokenTree::Ident(name)) if name == "doc")
                    && is_punct(content.get(1), '=');
                if doc {
                    index = group + 1;
                    continue;
                }
            }
        }
        match &trees[index] {
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                if !open.is_empty() {
                    out.push(Token {
                        text: open.into(),
                        at: at(group.span_open().start()),
                    });
                }
                flatten(group.stream(), out);
                if !close.is_empty() {
                    out.push(Token {
                        text: close.into(),
                        at: at(group.span_close().start()),
                    });
                }
            }
            // The spacing is a part of the token: a macro can see it.
            TokenTree::Punct(punct) => out.push(Token {
                text: format!("{}{}", punct.as_char(), if punct.spacing() == Spacing::Joint { "~" } else { "" }),
                at: at(punct.span().start()),
            }),
            tree => out.push(Token {
                text: tree.to_string(),
                at: at(tree.span().start()),
            }),
        }
        index += 1;
    }
}

/// The tokens of a file text. `None`: the text is not a token list.
fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    flatten(TokenStream::with_places(text).ok()?, &mut out);
    Some(out)
}

/// The token diff of two files: for each token, true if the edit changed it. The diff has two
/// levels (the lines, then the tokens of each changed line group), so that two edits with a
/// long distance do not mark the tokens between them.
fn diff(old: &[Token], new: &[Token]) -> (Vec<bool>, Vec<bool>) {
    // The token ranges of the lines that have a token.
    let lines = |list: &[Token]| -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for (index, token) in list.iter().enumerate() {
            match out.last_mut() {
                Some(last) if list[last.0].at.0 == token.at.0 => last.1 = index + 1,
                _ => out.push((index, index + 1)),
            }
        }
        out
    };
    let key = |list: &[Token], range: &(usize, usize)| -> String {
        list[range.0..range.1]
            .iter()
            .map(|token| token.text.as_str())
            .collect::<Vec<_>>()
            .join("\u{1}")
    };
    let (old_lines, new_lines) = (lines(old), lines(new));
    let old_keys: Vec<String> = old_lines.iter().map(|range| key(old, range)).collect();
    let new_keys: Vec<String> = new_lines.iter().map(|range| key(new, range)).collect();
    let (old_moved, new_moved) = crate::opaque::token_diff(&old_keys, &new_keys, |a, b| a == b);
    let mut old_changed = vec![false; old.len()];
    let mut new_changed = vec![false; new.len()];
    let (mut row, mut column) = (0, 0);
    while row < old_lines.len() || column < new_lines.len() {
        if row < old_lines.len() && column < new_lines.len() && !old_moved[row] && !new_moved[column] {
            row += 1;
            column += 1;
            continue;
        }
        let (first_row, first_column) = (row, column);
        while row < old_lines.len() && old_moved[row] {
            row += 1;
        }
        while column < new_lines.len() && new_moved[column] {
            column += 1;
        }
        if first_row == row && first_column == column {
            // The two lists do not agree (this cannot occur). Mark the rest.
            old_changed
                .iter_mut()
                .skip(old_lines.get(row).map_or(old.len(), |range| range.0))
                .for_each(|flag| *flag = true);
            new_changed
                .iter_mut()
                .skip(new_lines.get(column).map_or(new.len(), |range| range.0))
                .for_each(|flag| *flag = true);
            break;
        }
        // The tokens of the line group.
        let span = |lines: &[(usize, usize)], first: usize, end: usize, len: usize| -> (usize, usize) {
            if first == end {
                let at = lines.get(first).map_or(len, |range| range.0);
                (at, at)
            } else {
                (lines[first].0, lines[end - 1].1)
            }
        };
        let (old_span, new_span) = (
            span(&old_lines, first_row, row, old.len()),
            span(&new_lines, first_column, column, new.len()),
        );
        let (a, b) = crate::opaque::token_diff(&old[old_span.0..old_span.1], &new[new_span.0..new_span.1], |a, b| a.text == b.text);
        for (offset, flag) in a.into_iter().enumerate() {
            old_changed[old_span.0 + offset] = flag;
        }
        for (offset, flag) in b.into_iter().enumerate() {
            new_changed[new_span.0 + offset] = flag;
        }
    }
    (old_changed, new_changed)
}

/// The range of one `cfg` attribute: the code that exists only if the condition is true.
struct Region {
    start: At,
    end: At,
    /// The range of the attribute itself. The parent compiles these tokens.
    attr: (At, At),
    /// The conditions. An attribute has one. The input of a macro call can have more.
    preds: Vec<Pred>,
    /// True for the input of a macro call: Semilla cannot see which code a condition selects.
    macro_input: bool,
    /// The text of the attribute (or the name of the macro) for a message.
    text: String,
}

/// The condition and the text of an attribute that removes its node: `cfg(P)`, or
/// `cfg_attr(P, cfg(Q))` (the node exists if `P` is false or `Q` is true). `content` is the
/// list of the tokens in the brackets of the attribute.
fn condition(content: &[TokenTree]) -> Option<(Pred, String)> {
    let [TokenTree::Ident(path), TokenTree::Group(list)] = content else {
        return None;
    };
    if list.delimiter() != Delimiter::Parenthesis {
        return None;
    }
    let text = |name: &str| format!("#[{name}({})]", cfgcond::show(&crate::srcconfig::compact(&list.stream().to_string())));
    if *path == "cfg" {
        let trees: Vec<TokenTree> = list.stream().into_iter().collect();
        return Some((cfgcond::parse(&trees), text("cfg")));
    }
    if *path != "cfg_attr" {
        return None;
    }
    let mut parts = cfgcond::parts(list.stream()).into_iter();
    let first = cfgcond::parse(&parts.next()?);
    let mut found: Option<Pred> = None;
    for part in parts {
        let inner = match (part.first(), part.get(1), part.len()) {
            (Some(TokenTree::Ident(name)), Some(TokenTree::Group(group)), 2) if name == "cfg" && group.delimiter() == Delimiter::Parenthesis => {
                cfgcond::parse(&group.stream().into_iter().collect::<Vec<_>>())
            }
            // A `cfg_attr` in a `cfg_attr` can have a `cfg`: Semilla does not evaluate it.
            (Some(TokenTree::Ident(name)), _, _) if name == "cfg_attr" => Pred::Other,
            _ => continue,
        };
        found = Some(match found {
            Some(old) => Pred::All(vec![old, inner]),
            None => inner,
        });
    }
    Some((Pred::Any(vec![Pred::Not(Box::new(first)), found?]), text("cfg_attr")))
}

/// The `cfg` ranges of a file text. A text that is not a Rust file has no range.
///
/// The range of an attribute is the range of its node (an item, a field, a statement, an
/// expression, …). An inner attribute of the file applies to the full file. An inner attribute
/// of a module, a function, or a block applies to that node.
fn regions(text: &str) -> Vec<Region> {
    use semilla_syntax::rs::{AstNode, Lines, SyntaxKind, ast, code_range};
    let parsed = [
        semilla_syntax::rs::Edition::Edition2021,
        semilla_syntax::rs::Edition::Edition2024,
        semilla_syntax::rs::Edition::Edition2015,
    ]
    .into_iter()
    .find_map(|edition| semilla_syntax::rs::parse_file(text, edition).ok());
    let Some(file) = parsed else { return Vec::new() };
    let lines = Lines::new(text);
    let pos = |offset: usize| lines.pos(offset);
    let span = |node: &semilla_syntax::rs::SyntaxNode| {
        let range = code_range(node);
        (pos(range.start), pos(range.end))
    };
    let mut out = Vec::new();
    for node in file.syntax().descendants() {
        if node.kind() == SyntaxKind::ATTR {
            let stream = TokenStream::from_node(&node);
            let content: Vec<TokenTree> = stream
                .into_iter()
                .find_map(|tree| match tree {
                    TokenTree::Group(group) if group.delimiter() == Delimiter::Bracket => Some(group.stream().into_iter().collect()),
                    _ => None,
                })
                .unwrap_or_default();
            let Some((pred, shown)) = condition(&content) else { continue };
            let Some(mut owner) = node.parent() else { continue };
            // An inner attribute in a list or a block applies to the node of the list.
            if matches!(
                owner.kind(),
                SyntaxKind::ITEM_LIST
                    | SyntaxKind::ASSOC_ITEM_LIST
                    | SyntaxKind::EXTERN_ITEM_LIST
                    | SyntaxKind::MATCH_ARM_LIST
                    | SyntaxKind::STMT_LIST
            ) {
                owner = owner.parent().unwrap_or(owner);
                if owner.kind() == SyntaxKind::BLOCK_EXPR && owner.parent().is_some_and(|parent| parent.kind() == SyntaxKind::FN) {
                    owner = owner.parent().unwrap_or(owner);
                }
            }
            let (start, end) = if owner.kind() == SyntaxKind::SOURCE_FILE {
                ((0, 0), (usize::MAX, usize::MAX))
            } else {
                span(&owner)
            };
            out.push(Region {
                start,
                end,
                attr: span(&node),
                preds: vec![pred],
                macro_input: false,
                text: shown,
            });
            continue;
        }
        // The syntax tree does not go into the input of a macro call. A `cfg` condition in
        // the input can remove a part of it.
        let (first, tree, name) = if let Some(call) = ast::MacroCall::cast(node.clone()) {
            let name = call
                .path()
                .and_then(|path| path.segment())
                .and_then(|segment| segment.name_ref())
                .map_or_default(|name| name.text().to_string());
            (call.path().map(|path| path.syntax().text_range().start()), call.token_tree(), name)
        } else if let Some(definition) = ast::MacroRules::cast(node.clone()) {
            (
                definition.macro_rules_token().map(|token| token.text_range().start()),
                definition.token_tree(),
                "macro_rules".to_string(),
            )
        } else {
            continue;
        };
        let (Some(first), Some(tree)) = (first, tree) else { continue };
        let input: TokenStream = TokenStream::from_node(tree.syntax())
            .into_iter()
            .flat_map(|tree| match tree {
                TokenTree::Group(group) => group.stream(),
                _ => TokenStream::new(),
            })
            .collect();
        let mut preds: Vec<Pred> = Vec::new();
        for condition in cfgcond::conditions(input) {
            let pred = cfgcond::parse(&condition.into_iter().collect::<Vec<_>>());
            if !preds.contains(&pred) {
                preds.push(pred);
            }
        }
        if !preds.is_empty() {
            let (start, end) = (pos(usize::from(first)), pos(usize::from(tree.syntax().text_range().end())));
            out.push(Region {
                start,
                end,
                attr: ((0, 0), (0, 0)),
                preds,
                macro_input: true,
                text: name,
            });
        }
    }
    out
}

/// R68.12-1: true for an atom of a property of the target (`target_feature="sse2"`,
/// `target_os="linux"`, `unix`, `windows`). The build check builds for one target, so the target
/// decides these atoms. Each other atom (a feature, `test`, `debug_assertions`) is not known here.
pub(crate) fn target_atom(atom: &str) -> bool {
    let name = atom.split('=').next().unwrap_or(atom);
    name.starts_with("target_") || name == "unix" || name == "windows"
}

/// R68.12-1: the value of a condition with the target atoms of `host` and each other atom
/// unknown: `Some(false)` only if no value of the other atoms makes the condition true.
fn target_value(pred: &Pred, host: &BTreeSet<String>) -> Option<bool> {
    match pred {
        Pred::Atom(atom) if target_atom(atom) => Some(host.contains(atom)),
        Pred::Atom(_) | Pred::Other => None,
        Pred::Not(inner) => target_value(inner, host).map(|value| !value),
        Pred::All(list) => {
            let values: Vec<Option<bool>> = list.iter().map(|pred| target_value(pred, host)).collect();
            if values.contains(&Some(false)) {
                Some(false)
            } else if values.iter().all(|value| *value == Some(true)) {
                Some(true)
            } else {
                None
            }
        }
        Pred::Any(list) => {
            let values: Vec<Option<bool>> = list.iter().map(|pred| target_value(pred, host)).collect();
            if values.contains(&Some(true)) {
                Some(true)
            } else if values.iter().all(|value| *value == Some(false)) {
                Some(false)
            } else {
                None
            }
        }
    }
}

/// R68.12-1: each `cfg` attribute of the new tree that hides changed code from the build check:
/// its condition is false for each value of the atoms that are not properties of the target
/// (`host` has the true atoms of the target of the check, from `rustc --print cfg`). The input
/// of a macro call is not a part of the rule: Semilla cannot see which code its condition
/// selects. The rule only adds lines.
pub fn target_hidden(sides: [&Workspace; 2], host: &BTreeSet<String>) -> Vec<TargetHidden> {
    let mut found: Vec<TargetHidden> = Vec::new();
    for (file, text) in &sides[1].rust_files {
        let old = sides[0].rust_files.get(file);
        if old == Some(text) || !text.contains("cfg") {
            continue;
        }
        let Some(new) = tokens(text) else { continue };
        let old = old.and_then(|old| tokens(old)).unwrap_or_default();
        let (_, changed) = diff(&old, &new);
        let regions: Vec<Region> = regions(text)
            .into_iter()
            .filter(|region| !region.macro_input && region.preds.len() == 1)
            .collect();
        for (token, _) in new.iter().zip(&changed).filter(|(_, flag)| **flag) {
            let inside = |range: (At, At)| range.0 <= token.at && token.at < range.1;
            for region in regions.iter().filter(|region| inside((region.start, region.end)) && !inside(region.attr)) {
                if target_value(&region.preds[0], host) != Some(false) {
                    continue;
                }
                let line = region.attr.0.0;
                match found.iter_mut().find(|entry| entry.file == *file && entry.line == line) {
                    Some(entry) => {
                        if !entry.changed.contains(&token.at.0) {
                            entry.changed.push(token.at.0);
                        }
                    }
                    None => found.push(TargetHidden {
                        file: file.clone(),
                        line,
                        attr: region.text.clone(),
                        changed: vec![token.at.0],
                    }),
                }
            }
        }
    }
    found.sort();
    found
}

/// R68.12-1: the true atoms of the output of `rustc --print cfg` (`target_os="linux"`, `unix`).
pub fn print_cfg_atoms(text: &str) -> BTreeSet<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| line.split_whitespace().collect::<String>())
        .collect()
}
