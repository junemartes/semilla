//! Descriptions and claim suggestions for uncovered edits.
//!
//! The suggestions are untrusted help for the agent (design B21). The verifier never accepts a
//! suggestion without a claim.

/// The words and the other characters of a token text (a delimiter can touch a word: `(len)`).
pub(crate) fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = None;
    for (index, c) in text.char_indices() {
        let word = c.is_alphanumeric() || c == '_';
        match (word, start) {
            (true, None) => start = Some(index),
            (false, Some(from)) => {
                out.push(&text[from..index]);
                start = None;
            }
            _ => {}
        }
        if !word && !c.is_whitespace() {
            out.push(&text[index..index + c.len_utf8()]);
        }
    }
    if let Some(from) = start {
        out.push(&text[from..]);
    }
    out
}

/// The similarity of two items, from 0 to 1: the longest common token sequence of their texts,
/// with the item names replaced by one token. Large items use the token sets.
#[must_use]
pub fn similarity(a: &semilla_syntax::Item, b: &semilla_syntax::Item) -> f64 {
    let name = |item: &semilla_syntax::Item| item.path.rsplit("::").next().unwrap_or("").to_string();
    let tokens = |item: &semilla_syntax::Item| -> Vec<String> {
        let own = name(item);
        item.text
            .split(' ')
            .filter(|t| !t.is_empty())
            .map(|t| if t == own { "$name".to_string() } else { t.to_string() })
            .collect()
    };
    let (x, y) = (tokens(a), tokens(b));
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    if x.len() * y.len() > 4_000_000 {
        let (sx, sy): (std::collections::BTreeSet<&String>, std::collections::BTreeSet<&String>) = (x.iter().collect(), y.iter().collect());
        return crate::num::count_f64(sx.intersection(&sy).count()) / crate::num::count_f64(sx.union(&sy).count());
    }
    let mut previous = vec![0usize; y.len() + 1];
    for token in &x {
        let mut current = vec![0usize; y.len() + 1];
        for (j, other) in y.iter().enumerate() {
            current[j + 1] = if token == other {
                previous[j] + 1
            } else {
                current[j].max(previous[j + 1])
            };
        }
        previous = current;
    }
    2.0 * crate::num::count_f64(previous[y.len()]) / crate::num::count_f64(x.len() + y.len())
}
