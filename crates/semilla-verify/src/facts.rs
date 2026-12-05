//! The derived facts (design 22.5).
//!
//! A fact is the difference in one part of a paired entity: the type of a field, a new member, a
//! parameter, the return type, a visibility, an attribute. The diff determines it, so the agent
//! writes no claim. The mechanism is generic: each edit of an entity part that no claim explains
//! becomes (a part of) one fact. A body edit is never a fact.

use semilla_syntax::tt::{Delimiter, TokenStream, TokenTree};

use crate::checks::BodyIndex;

/// [R123-14] The cause of the result `no compare` of a doc test entry: the record of rustdoc
/// gives the code text of each doc test, and no build of the step compiles it.
pub(crate) const DOC_TEST_COMPARE: &str = "the build check of the step does not compile doc tests (`cargo test --doc` compiles them)";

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

/// True for an attribute whose change needs no reason (the shared list of the built-in
/// attributes, R65.4-1): an attribute that cannot change a MIR body or the behavior, and
/// `derive`. A derive can change bodies, but the MIR compare shows these bodies, and the fact
/// owns them (it is not neutral then).
fn no_spotlight_attribute(name: &str) -> bool {
    semilla_core::names::attribute_no_mir(name) || name == "derive"
}

pub(crate) fn is_lint_tool(name: &str) -> bool {
    ["clippy::", "diagnostic::", "rustfmt::"].iter().any(|prefix| name.starts_with(prefix))
}

/// The name of one attribute text, for example `cfg` for `# [cfg (test)]` and `rustfmt::skip`
/// for `#[rustfmt::skip]`.
pub(crate) fn attribute_name(text: &str) -> Option<String> {
    let inner = text
        .trim()
        .strip_prefix('#')?
        .trim_start()
        .strip_prefix('!')
        .unwrap_or_else(|| text.trim().strip_prefix('#').unwrap())
        .trim_start();
    let inner = inner.strip_prefix('[')?.trim_start();
    let end = inner
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':' || c == ' '))
        .unwrap_or(inner.len());
    let name: String = inner[..end].split_whitespace().collect();
    let name = name.trim_start_matches("::").to_string();
    if name == "doc" {
        return Some(doc_attribute_name(inner[end..].trim()));
    }
    (!name.is_empty()).then_some(name)
}

/// The keys of `doc(…)` that change only the doc pages (batch 6a, A3; the table of design 33.3).
const DOC_PAGE_KEYS: &[&str] = &["hidden", "alias", "inline", "no_inline", "cfg"];

/// The name of a `doc` attribute from the text after the word `doc` (batch 6a, A3). Only doc
/// text is a doc comment.
///
/// - `doc = "literal"`: `doc` (doc text).
/// - `doc(hidden)` and each other key that changes only the doc pages (also `html_…`): `doc`.
/// - `doc(test(…))`: `doc(test)`. It changes each doc test of the crate.
/// - `doc = macro!(…)`: `doc = macro`. The macro can add doc tests.
/// - Each other key: `doc(KEY)`. Semilla does not know it, so it is not harmless.
fn doc_attribute_name(rest: &str) -> String {
    if let Some(value) = rest.strip_prefix('=') {
        let value = value.trim_start();
        let literal = value.starts_with('"') || value.starts_with("r\"") || value.starts_with("r#");
        return if literal { "doc".into() } else { "doc = macro".into() };
    }
    let Some(inner) = rest.strip_prefix('(') else { return "doc".into() };
    let mut keys = Vec::new();
    let (mut depth, mut word, mut start) = (0i32, String::new(), true);
    for ch in inner.chars() {
        match ch {
            '"' => break,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => start = true,
            _ => {}
        }
        if depth < 0 {
            break;
        }
        if depth == 0 && start && (ch.is_alphanumeric() || ch == '_') {
            word.push(ch);
        } else if !word.is_empty() {
            keys.push(std::mem::take(&mut word));
            start = false;
        }
    }
    if !word.is_empty() {
        keys.push(word);
    }
    if keys.iter().any(|key| key == "test") {
        return "doc(test)".into();
    }
    match keys
        .iter()
        .find(|key| !DOC_PAGE_KEYS.contains(&key.as_str()) && !key.starts_with("html_"))
    {
        Some(key) => format!("doc({key})"),
        None => "doc".into(),
    }
}

/// The spotlight of a changed `doc(test(…))` attribute (batch 6a, A3).
pub(crate) const DOC_TEST_SPOTLIGHT: &str = "a changed `doc(test(…))` attribute: it changes each doc test of the crate";

/// Splits an attribute text into the attributes, with no white space. One line can hold more than
/// one attribute: `# [test] # [ignore]`.
fn split_attributes(text: &str) -> Vec<String> {
    let compact: String = text.split_whitespace().collect();
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, None);
    let chars: Vec<char> = compact.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        if depth == 0 && c == '#' {
            start.get_or_insert(index);
        } else if c == '[' {
            depth += 1;
        } else if c == ']' {
            depth -= 1;
            if depth == 0
                && let Some(from) = start.take()
            {
                out.push(chars[from..=index].iter().collect());
            }
        }
        index += 1;
    }
    out
}

/// The attributes of a new item that need a reason (brief 5h, B2): the names, in source order.
///
/// A new item follows the allow list of a changed item (`no_spotlight_attribute` and the lint tools). Two
/// more attributes are allowed on a new item: `#[test]` and exactly `#[cfg(test)]`. They only
/// add test code. Each other attribute needs a reason, also an attribute that Semilla does not
/// know (invariant I3).
#[must_use]
pub fn new_item_attributes(item: &semilla_syntax::Item) -> Vec<String> {
    new_attributes(&item.attrs)
}

/// [`new_item_attributes`] for the attribute texts of an item.
pub(crate) fn new_attributes(attrs: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    for attribute in attrs.iter().flat_map(|text| split_attributes(text)) {
        if attribute == "#[test]" || attribute == "#[cfg(test)]" {
            continue;
        }
        // An attribute that does not parse is unknown, so it is not harmless.
        let name = attribute_name(&attribute).unwrap_or_else(|| "unknown".into());
        if !no_spotlight_attribute(&name) && !is_lint_tool(&name) && !names.contains(&name) {
            names.push(name);
        }
    }
    // An attribute text that the split does not read is unknown.
    if names.is_empty() && attrs.iter().any(|text| split_attributes(text).is_empty() && !text.trim().is_empty()) {
        names.push("unknown".into());
    }
    names
}

/// The spotlight of a fact in a function with no body record.
pub(crate) const INACTIVE: &str = "a fact in inactive code (no checked configuration compiles it)";

/// The start of the note of a fact whose bodies have code under a build condition that
/// Semilla did not check (design 35). The note asks for no reason.
pub(crate) const CONFIG_NOTE: &str = "this body uses";

/// The note of a fact whose bodies have equal compiled code in only some of the checked
/// configurations (batch 5u, part A), or `None`. The note is not a spotlight: the fact needs no
/// reason. The status of such a body is not `Equal`, so the compare result is `code different`.
///
/// "Equal" is the intersection: a configuration is in the list only if each body of the fact
/// that is not equal is equal in it. "Different" is the union.
pub(crate) fn config_note<'a>(items: impl Iterator<Item = &'a String>, body_index: &BodyIndex) -> Option<String> {
    let mut proved: Option<std::collections::BTreeSet<String>> = None;
    let mut not_proved: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for item in items {
        let Some(equal) = body_index.equal_in(item) else { continue };
        proved = Some(match proved {
            Some(old) => old.intersection(equal).cloned().collect(),
            None => equal.clone(),
        });
        not_proved.extend(body_index.differs_in(item));
    }
    let proved = proved.filter(|proved| !proved.is_empty())?;
    if not_proved.is_empty() {
        return None;
    }
    let list = |names: &std::collections::BTreeSet<String>| names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
    Some(format!("{EQUAL_IN} {}; different in {}", list(&proved), list(&not_proved)))
}

/// The note of a fact with a body that has code under a build condition that Semilla did not
/// check (design 35), or `None`. The data: the causes of the old rule that stopped a proof
/// (`stopped`), and the uses in the changed statements (`config`). The note changes no
/// category, no compare result, and no decision. It asks for no reason.
///
/// `carried` has the items whose `include!` file has a fact with a spotlight in this step.
pub(crate) fn stop_note<'a>(
    items: impl Iterator<Item = &'a String>,
    body_index: &BodyIndex,
    carried: &std::collections::BTreeSet<String>,
) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for item in items {
        let mut causes: Vec<String> = body_index.stopped(item).to_vec();
        for call in body_index.config(item) {
            // A file that the code reads at build time has its own spotlight.
            if include_text(&call, item).is_some() || (carried.contains(item) && call.strip_suffix(crate::srcconfig::UNSEEN) == Some("include!")) {
                continue;
            }
            if !causes.contains(&call) {
                causes.push(call);
            }
        }
        if causes.is_empty() {
            continue;
        }
        // A state that no checked unit has (batch 5t, part B) is its own sentence.
        let (gaps, mut causes): (Vec<String>, Vec<String>) = causes.into_iter().partition(|text| text.starts_with(crate::joint::GAP));
        // A macro or an attribute of another crate that Semilla cannot see into gives no note
        // (design 35): such a call is in most bodies, and the note names no condition.
        causes.retain(|text| !text.ends_with(crate::srcconfig::UNSEEN));
        // The rule of the rival impl gives no note (design 35.5). The rule code stays.
        causes.retain(|text| !is_rival(text));
        let show = |text: &String| match text {
            _ if text.starts_with('`') || text.starts_with("static `") || text.starts_with("code that") => text.clone(),
            _ => format!("`{text}`"),
        };
        let uses: Vec<String> = causes.iter().take(3).map(show).collect();
        let more = if causes.len() > 3 {
            format!(" and {} more", causes.len() - 3)
        } else {
            String::new()
        };
        let mut part = if causes.is_empty() {
            String::new()
        } else {
            format!("{CONFIG_NOTE} {}{more}, which Semilla did not check (`{item}`)", uses.join(", "))
        };
        if let Some(gap) = gaps.first() {
            part = if part.is_empty() {
                format!("`{item}`: {gap}")
            } else {
                format!("{part}; {gap}")
            };
        }
        if part.is_empty() {
            continue;
        }
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    if parts.is_empty() { None } else { Some(parts.join("; ")) }
}

/// True if the cause is a message of the rival rule (`semilla-mir`, `rival.rs`): "`cmp` (the call
/// means `Ord::cmp` now …)".
fn is_rival(text: &str) -> bool {
    text.contains(" (the call means `") || text.contains(" (the path means `")
}

/// The start of the note of [`config_note`].
pub(crate) const EQUAL_IN: &str = "the compiled code is equal in";

/// The spotlight text of a name with characters outside ASCII (batch 5k, D7).
pub(crate) const NON_ASCII: &str = "an identifier with characters outside ASCII";

/// The spotlight text of a changed literal with a new character outside ASCII (batch 5w, part B).
pub(crate) const NON_ASCII_LITERAL: &str = "a changed literal has a new character outside ASCII";

/// The start of the note for a new literal with a character outside ASCII (batch 5w, part B).
pub(crate) const NON_ASCII_NOTE: &str = "new literals with characters outside ASCII:";

/// A part of a text with code: a literal, or a name with a character outside ASCII.
pub(crate) struct Mark {
    pub range: std::ops::Range<usize>,
    pub text: String,
    /// True for a string, a raw string, a byte string, or a char literal.
    pub literal: bool,
}

/// The literals of a text with code, and its identifiers with a character outside ASCII
/// (batch 5k, D7, and batch 5w, part B). A literal is a string, a raw string, a byte string, or
/// a char. The text of a literal and of a line comment is not a name. A text that is not clear
/// counts as a name: the reviewer then reads it.
pub(crate) fn marks(text: &str) -> Vec<Mark> {
    marks_of(text, false)
}

/// See [`marks`]. With `cut`, the text is an output text of Semilla: a string that ends with
/// the cut mark `…` before the end of its code span ends before the mark (batch 5y, C4).
fn marks_of(text: &str, cut: bool) -> Vec<Mark> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let at = |index: usize| chars.get(index).map(|(_, c)| *c);
    let offset = |index: usize| chars.get(index).map_or(text.len(), |(offset, _)| *offset);
    let mut found = Vec::new();
    let mut literal = |from: usize, to: usize| {
        found.push(Mark {
            range: offset(from)..offset(to),
            text: text[offset(from)..offset(to)].to_string(),
            literal: true,
        });
    };
    // The index after the end of a string that starts after the quote mark at `from - 1`.
    let string_end = |from: usize| {
        let mut index = from;
        while let Some(c) = at(index) {
            index += 1;
            match c {
                '\\' => index += 1,
                '"' => break,
                // Batch 5y, C4: the cut mark of Semilla at the end of a code span is not text
                // of the literal. The literal ends before the mark.
                '\u{2026}' if cut && at(index) == Some('`') => return index - 1,
                _ => {}
            }
        }
        index.min(chars.len())
    };
    let mut names = Vec::new();
    let mut index = 0;
    while let Some(c) = at(index) {
        if c == '"' {
            let end = string_end(index + 1);
            literal(index, end);
            index = end;
        } else if c == '\'' {
            // A char literal: `'x'` or `'\…'`. A lifetime and an apostrophe have no end mark.
            let end = match (at(index + 1), at(index + 2)) {
                (Some('\\'), _) => (index + 3..index + 13).find(|end| at(*end) == Some('\'')).map(|end| end + 1),
                (Some(inner), Some('\'')) if inner != '\'' => Some(index + 3),
                _ => None,
            };
            match end {
                Some(end) => {
                    literal(index, end);
                    index = end;
                }
                None => index += 1,
            }
        } else if c == '/' && at(index + 1) == Some('/') {
            while at(index).is_some_and(|c| c != '\n') {
                index += 1;
            }
        } else if c.is_alphanumeric() || c == '_' {
            let mut end = index + 1;
            while at(end).is_some_and(|c| c.is_alphanumeric() || c == '_') {
                end += 1;
            }
            let word = &text[offset(index)..offset(end)];
            // A raw string: `r"…"`, `r#"…"#`, also with the prefix `b` or `c`.
            let hashes = (end..usize::MAX).take_while(|at_hash| at(*at_hash) == Some('#')).count();
            if matches!(word, "r" | "br" | "cr") && at(end + hashes) == Some('"') {
                let close: String = std::iter::once('"').chain(std::iter::repeat_n('#', hashes)).collect();
                let from = offset(end + hashes + 1);
                let to = text[from..].find(&close).map_or(text.len(), |found| from + found + close.len());
                let stop = chars.partition_point(|(offset, _)| *offset < to);
                literal(index, stop);
                index = stop;
                continue;
            }
            if !word.is_ascii() {
                names.push(Mark {
                    range: offset(index)..offset(end),
                    text: word.to_string(),
                    literal: false,
                });
            }
            index = end;
        } else {
            index += 1;
        }
    }
    found.extend(names);
    found.sort_by_key(|mark| mark.range.start);
    found
}

/// The identifiers with a character outside ASCII in a text with code (batch 5k, D7), with the
/// byte range of each one. Such a name can look the same as a different name (`charge` and
/// `сharge` with a Cyrillic first letter). The text of a literal is not a name (see [`marks`]).
pub(crate) fn non_ascii_names(text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    marks(text)
        .into_iter()
        .filter(|mark| !mark.literal)
        .map(|mark| (mark.range, mark.text))
        .collect()
}

/// The text with the escape form after each name and each literal with characters outside
/// ASCII: `сharge` becomes `сharge` (`\u{441}harge`), and `"μs"` becomes `"μs"` (`"\u{3bc}s"`).
/// The form comes after the code span of the name or the literal.
pub(crate) fn with_ascii_forms(text: &str) -> String {
    let mut out = text.to_string();
    for mark in marks_of(text, true).into_iter().rev() {
        let Some(form) = semilla_core::text::ascii_form(&mark.text) else {
            continue;
        };
        // Each output shows a hidden character as its escape. A second form adds nothing.
        if mark.text.chars().all(|c| c.is_ascii() || semilla_core::text::is_hidden(c)) {
            continue;
        }
        // Inside a code span: after the backtick that closes the span.
        let inside = text[..mark.range.start].matches('`').count() % 2 == 1;
        let at = match text[mark.range.end..].find('`').filter(|_| inside) {
            Some(close) => mark.range.end + close + 1,
            None => mark.range.end,
        };
        out.insert_str(at, &format!(" (`{form}`)"));
    }
    out
}

/// A literal of a new text that is not in the old text, with a character outside ASCII.
#[derive(Debug, PartialEq)]
pub(crate) struct NewLiteral {
    pub text: String,
    /// The characters outside ASCII that the old literal does not have at that place. Empty
    /// if the old text has no literal for this one (a new literal in new code).
    pub chars: Vec<char>,
}

/// The literals of `new` with a character outside ASCII that `old` does not have (batch 5w,
/// part B). A literal of `new` that replaces a literal of `old` gets the characters outside
/// ASCII that the old literal does not have at that place: a letter that looks the same as the
/// old letter (`µ` U+00B5 and `μ` U+03BC) is such a character.
///
/// The old literal of a new literal is the literal with the longest common sequence of
/// characters, from the literals of `old` that `new` does not have.
pub(crate) fn new_literals(old: &str, new: &str) -> Vec<NewLiteral> {
    let literals = |text: &str| -> Vec<String> { marks(text).into_iter().filter(|mark| mark.literal).map(|mark| mark.text).collect() };
    let (mut old, new) = (literals(old), literals(new));
    // The literals that are equal on the two sides are not a change.
    let mut added = Vec::new();
    for literal in new {
        match old.iter().position(|other| *other == literal) {
            Some(index) => {
                old.remove(index);
            }
            None => added.push(literal),
        }
    }
    // The characters of `new` outside ASCII that are not in the longest common sequence.
    let extra = |old: &str, new: &str| -> (usize, Vec<char>) {
        let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
        if a.len().saturating_mul(b.len()) > 4_000_000 {
            return (0, b.into_iter().filter(|c| !c.is_ascii()).collect());
        }
        let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                table[i][j] = if a[i] == b[j] {
                    table[i + 1][j + 1] + 1
                } else {
                    table[i + 1][j].max(table[i][j + 1])
                };
            }
        }
        let (mut i, mut j, mut found) = (0, 0, Vec::new());
        while j < b.len() {
            if i < a.len() && a[i] == b[j] {
                i += 1;
                j += 1;
            } else if i < a.len() && table[i + 1][j] >= table[i][j + 1] {
                i += 1;
            } else {
                if !b[j].is_ascii() {
                    found.push(b[j]);
                }
                j += 1;
            }
        }
        (table[0][0], found)
    };
    let mut found = Vec::new();
    for literal in added.into_iter().filter(|literal| !literal.is_ascii()) {
        // The best old literal. With two equal sequences, the one that gives more characters.
        let chars = old
            .iter()
            .map(|other| extra(other, &literal))
            .max_by(|a, b| a.0.cmp(&b.0).then(a.1.len().cmp(&b.1.len())))
            .map_or_default(|(_, chars)| chars);
        let mut unique = Vec::new();
        for c in chars {
            if !unique.contains(&c) {
                unique.push(c);
            }
        }
        if !found.iter().any(|other: &NewLiteral| other.text == literal) {
            found.push(NewLiteral {
                text: literal,
                chars: unique,
            });
        }
    }
    found
}

/// The two sides of a text with a change (`OLD → NEW`): the text before the first arrow that
/// is not in a literal, and the text after it.
pub(crate) fn change_sides(text: &str) -> Option<(&str, &str)> {
    let literals: Vec<std::ops::Range<usize>> = marks(text).into_iter().filter(|mark| mark.literal).map(|mark| mark.range).collect();
    let at = text
        .match_indices(" → ")
        .map(|(at, _)| at)
        .find(|at| !literals.iter().any(|range| range.contains(at)))?;
    Some((&text[..at], &text[at + " → ".len()..]))
}

/// The spotlight of a fact whose bodies read a file at build time (batch 6a, B4), or `None`.
/// A use of the build configuration gives a note, not a spotlight (design 35): see [`stop_note`].
pub(crate) fn file_spotlight<'a>(items: impl Iterator<Item = &'a String>, body_index: &BodyIndex) -> Option<String> {
    let mut files: Vec<String> = Vec::new();
    for item in items {
        for call in body_index.config(item) {
            // A file that the code reads at build time is not a build condition (batch 6a, B4):
            // the text names the file. Each other use is a note (design 35).
            if call.ends_with(crate::srcconfig::UNSEEN) || call.starts_with(crate::joint::GAP) {
                continue;
            }
            if let Some(file) = include_text(&call, item)
                && !files.contains(&file)
            {
                files.push(file);
            }
        }
    }
    if files.is_empty() {
        return None;
    }
    let more = if files.len() > 3 {
        format!(" and {} more", files.len() - 3)
    } else {
        String::new()
    };
    files.truncate(3);
    Some(format!("{INCLUDE_SPOTLIGHT}{}{more}", files.join(", ")))
}

/// The start of the spotlight text of a file that the code reads at build time (batch 6a, B4).
pub(crate) const INCLUDE_SPOTLIGHT: &str = "a file that the code reads at build time: ";

/// True if a use of the item is a read of a file at build time.
pub(crate) fn reads_files(body_index: &BodyIndex, item: &str) -> bool {
    body_index.config(item).iter().any(|call| include_text(call, item).is_some())
}

/// The text of a use of `include_str!`, `include_bytes!`, or `include!` for the spotlight:
/// "`PATH` (`include_str!` in `ITEM`)". `None` for each other use. A path that is not one
/// literal shows as its source text.
fn include_text(call: &str, item: &str) -> Option<String> {
    let name = ["include_str!", "include_bytes!", "include!"]
        .into_iter()
        .find(|name| call.starts_with(&format!("{name}(")))?;
    let argument = call[name.len() + 1..].strip_suffix(')').unwrap_or(&call[name.len() + 1..]).trim();
    let literal = argument
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .filter(|path| !path.contains('"'));
    Some(format!("`{}` (`{name}` in `{item}`)", literal.unwrap_or(argument)))
}
