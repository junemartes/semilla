//! The attributes of an item (the `derive` list, the name of an attribute, the attributes of a
//! new item), the words of the facts of inactive code, and the note of the
//! configuration of a body.

use semilla_syntax::tt::{Delimiter, TokenStream, TokenTree};

/// The changed elements of two arrays of one length: the element form of the size rule
/// (R71.1-1; R68.6-3 before batch 11c). The rule is in `semilla_core::budget`.
pub(crate) use semilla_core::budget::array_change;

/// Splits an attribute text into the attributes and keeps the text of each attribute. A `#`
/// or a `]` in a string literal is text.
fn attribute_texts(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, None);
    let mut index = 0;
    while index < chars.len() {
        match chars[index] {
            '"' => {
                index += 1;
                while index < chars.len() && chars[index] != '"' {
                    if chars[index] == '\\' {
                        index += 1;
                    }
                    index += 1;
                }
            }
            '#' if depth == 0 => {
                start.get_or_insert(index);
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0
                    && let Some(from) = start.take()
                {
                    let text: String = chars[from..=index.min(chars.len() - 1)].iter().collect();
                    out.push(semilla_syntax::tree::one_line(&text));
                }
            }
            _ => {}
        }
        index += 1;
    }
    out
}

/// One attribute, read from its tokens (design 55.1): the path, and the elements of its list.
struct Meta {
    path: String,
    /// The elements of `path(…)`, split at the commas of the list. `None` with no list.
    list: Option<Vec<Vec<TokenTree>>>,
}

/// Reads a path and an optional list in parentheses: `derive(Clone)`, `repr(u8)`, `inline`.
fn read_meta(trees: &[TokenTree]) -> Option<Meta> {
    let mut path = String::new();
    let mut at = 0;
    while let Some(tree) = trees.get(at) {
        match tree {
            TokenTree::Ident(word) => path.push_str(&word.to_string()),
            TokenTree::Punct(mark) if mark.as_char() == ':' => path.push(':'),
            _ => break,
        }
        at += 1;
    }
    let path = path.trim_start_matches("::").to_string();
    if path.is_empty() {
        return None;
    }
    let list = match trees.get(at) {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis => {
            let mut elements: Vec<Vec<TokenTree>> = vec![Vec::new()];
            for tree in group.stream() {
                match &tree {
                    TokenTree::Punct(mark) if mark.as_char() == ',' => elements.push(Vec::new()),
                    _ => elements.last_mut().unwrap().push(tree),
                }
            }
            elements.retain(|element| !element.is_empty());
            Some(elements)
        }
        _ => None,
    };
    Some(Meta { path, list })
}

/// Reads one attribute text (`#[…]` or `#![…]`). `None` for a text that is not one attribute.
fn attribute_meta(text: &str) -> Option<Meta> {
    let stream: TokenStream = text.parse().ok()?;
    let inner = stream.into_iter().find_map(|tree| match tree {
        TokenTree::Group(group) if group.delimiter() == Delimiter::Bracket => Some(group.stream()),
        _ => None,
    })?;
    read_meta(&inner.into_iter().collect::<Vec<_>>())
}

/// The text of some tokens with no white space.
fn compact_tokens(trees: &[TokenTree]) -> String {
    trees
        .iter()
        .map(std::string::ToString::to_string)
        .collect::<String>()
        .split_whitespace()
        .collect()
}

/// Adds the entries of each derive list of an attribute (design 55.1): the list of a `derive`
/// attribute, and each `derive(…)` in a `cfg_attr`. Each entry is the condition of its
/// `cfg_attr` (empty for a plain `derive`) and the path of the trait.
fn derive_entries(meta: &Meta, condition: &str, out: &mut Vec<(String, String)>) {
    let Some(list) = &meta.list else { return };
    if meta.path == "derive" {
        out.extend(list.iter().map(|element| (condition.to_string(), compact_tokens(element))));
    } else if meta.path == "cfg_attr" {
        let Some((first, rest)) = list.split_first() else { return };
        let inner = compact_tokens(first);
        let condition = if condition.is_empty() { inner } else { format!("{condition},{inner}") };
        for element in rest {
            if let Some(meta) = read_meta(element) {
                derive_entries(&meta, &condition, out);
            }
        }
    }
}

/// The entries of the derive lists of some attribute texts: see [`derive_entries`]. The source is
/// the token tree of each attribute, not a search for the word `derive` in its text.
pub(crate) fn derive_list(attrs: &[String]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for text in attrs.iter().flat_map(|text| attribute_texts(text)) {
        if let Some(meta) = attribute_meta(&text) {
            derive_entries(&meta, "", &mut out);
        }
    }
    out
}

/// True if a derive list of the attribute texts names the trait (the last segment of a path).
pub(crate) fn derives_trait(attrs: &[String], trait_name: &str) -> bool {
    derive_list(attrs).iter().any(|(_, path)| path.rsplit("::").next() == Some(trait_name))
}

/// True for the name of an attribute of a lint tool (`clippy::`, `diagnostic::`, `rustfmt::`).
pub(crate) fn is_lint_tool(name: &str) -> bool {
    ["clippy::", "diagnostic::", "rustfmt::"].iter().any(|prefix| name.starts_with(prefix))
}
