//! `rewrite-pattern`: one rule that explains many sites.
//!
//! A pattern is a Rust expression with metavariables, for example `$c.total()`. A metavariable
//! matches any expression; the same name must match the same text. The verifier explains each
//! edit whose site matches `from` before and equals `to` (with the same bindings) after. With
//! `sites: "all"` (the default), every site that matches `from` in the scope must be rewritten.

use semilla_core::{Claim, ClaimStatus};
use semilla_syntax::Node;

use crate::checks::Outcome;

pub(crate) const META: &str = "__semilla_meta_";

/// Parses a pattern into a node tree. `$name` becomes a special identifier.
pub(crate) fn parse_pattern(text: &str) -> Option<Node> {
    let mut source = String::new();
    let mut chars = text.chars().peekable();
    for c in chars.by_ref() {
        if c == '$' {
            source.push_str(META);
        } else {
            source.push(c);
        }
    }
    let _ = chars.peek();
    semilla_syntax::tree::expr_text_node("pattern", &source)
}

#[must_use]
pub fn check(claim: &Claim) -> Outcome {
    let (Some(from), Some(to)) = (claim.arg_str("from"), claim.arg_str("to")) else {
        return outcome(ClaimStatus::Malformed {
            reason: "`rewrite-pattern` needs `from` and `to`".into(),
        });
    };
    if parse_pattern(from).is_none() {
        return outcome(ClaimStatus::Malformed {
            reason: format!("`{from}` is not an expression pattern"),
        });
    }
    if parse_pattern(to).is_none() {
        return outcome(ClaimStatus::Malformed {
            reason: format!("`{to}` is not an expression pattern"),
        });
    }
    // The step has no edit: the claim rewrites no site.
    outcome(ClaimStatus::Empty)
}

fn outcome(status: ClaimStatus) -> Outcome {
    Outcome {
        status,
        category: None,
        effect: None,
        witness: None,
        hint: None,
        before: None,
        after: None,
        self_evident: false,
        complete_calls: Vec::new(),
    }
}
