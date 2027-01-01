//! [R118-3] The marked text of a region of expanded code (design 117.4 and 118).
//!
//! The driver writes `/*<N*/` before and `/*N>*/` after each node of a region, and only
//! `/*N>*/` after a name. A mark is a comment token of the parser library, so a mark inside a
//! string literal is a part of the literal and is no mark.

use ra_ap_syntax::{Edition, NodeOrToken, SourceFile, SyntaxKind};

/// The plain text of a marked text that parses as a source file (an item, or a wrap that the
/// caller adds): the text with no mark token.
#[must_use]
pub fn plain(text: &str) -> String {
    SourceFile::parse(text, Edition::Edition2021)
        .syntax_node()
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|token| token.kind() != SyntaxKind::COMMENT || !is_mark(token.text()))
        .map(|token| token.text().to_string())
        .collect()
}

/// True for the text of a mark: `/*<N*/` is the open mark of the node `N`, `/*N>*/` its end mark.
fn is_mark(comment: &str) -> bool {
    comment
        .strip_prefix("/*")
        .and_then(|rest| rest.strip_suffix("*/"))
        .and_then(|inner| inner.strip_prefix('<').or_else(|| inner.strip_suffix('>')))
        .is_some_and(|number| number.parse::<usize>().is_ok())
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn a_mark_is_a_comment_token() {
        assert_eq!(
            plain("fn r() { /*<0*/ /*<1*/f(x/*2>*/)/*1>*/ + \"/*<9*/\" /* 3 */ /*0>*/ }"),
            "fn r() {  f(x) + \"/*<9*/\" /* 3 */  }"
        );
    }
}
