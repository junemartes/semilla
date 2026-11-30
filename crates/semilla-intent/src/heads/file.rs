//! The claims of a file from the heads, for a file of the compiled language.

use ra_ap_syntax::{AstNode, Edition, ast};

use super::{Head, Lines, check, record_text, string_value};

/// [R78.3-5] The claims of a file from the heads, for a file that the parser of batch 10r1 does
/// not read (a form of the compiled language): rustc is the check of the body, so a body is a
/// mark that the claim has one. A scope of more than one item (R80.3-1) is one claim: the
/// oracle checks each item of it.
#[must_use]
pub fn as_file(path: &str, text: &str) -> crate::File {
    let (heads, _) = check(path, text);
    let mut file = crate::File {
        path: path.to_string(),
        items: Source { path, text }.intents(),
    };
    for head in heads {
        head.push_claims(path, &mut file.items);
    }
    file
}

/// The path and the text of an intent file.
struct Source<'a> {
    path: &'a str,
    text: &'a str,
}

impl Source<'_> {
    /// The `intent!` texts of the file, in the order of the file.
    fn intents(&self) -> Vec<crate::Item> {
        let parse = ast::SourceFile::parse(self.text, Edition::Edition2024);
        parse
            .tree()
            .syntax()
            .descendants()
            .filter_map(ast::MacroCall::cast)
            .filter(|call| call.path().is_some_and(|path| path.syntax().text() == "intent"))
            .map(|call| self.intent(&call))
            .collect()
    }

    fn intent(&self, call: &ast::MacroCall) -> crate::Item {
        let inner = call.token_tree().map_or_default(|tree| tree.syntax().text().to_string());
        let value = inner
            .trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .trim()
            .trim_matches('"')
            .to_string();
        let place = crate::Place {
            file: self.path.to_string(),
            line: Lines::new(self.text).at(self.text, usize::from(call.syntax().text_range().start())).0,
            column: 1,
        };
        crate::Item::Intent(value, place)
    }
}

impl Head {
    fn claim_kind(&self) -> crate::ClaimKind {
        match self.kind.as_str() {
            "same" => crate::ClaimKind::Same,
            "change" => crate::ClaimKind::Change,
            "different" => crate::ClaimKind::Different,
            "rename" => crate::ClaimKind::Rename,
            "moved" => crate::ClaimKind::Moved,
            "rewrite" => crate::ClaimKind::Rewrite,
            "extract" => crate::ClaimKind::Extract,
            "inlined" => crate::ClaimKind::Inlined,
            _ => crate::ClaimKind::Later,
        }
    }

    fn func(&self, place: &crate::Place) -> crate::Func {
        let body = (!self.empty_body).then(|| crate::Expr {
            kind: crate::ExprKind::Other("a body that rustc checks (design 78)".into()),
            place: place.clone(),
            text: String::new(),
        });
        let params = self
            .signature
            .iter()
            .map(|(name, ty)| (name.clone(), crate::Type::Other(ty.clone()), place.clone()))
            .collect();
        crate::Func {
            name: self.function.clone(),
            params,
            ret: None,
            body,
            place: place.clone(),
        }
    }

    fn targets(&self, kind: crate::ClaimKind, place: &crate::Place) -> Vec<crate::Target> {
        // [R104.5-1] `extract` and `inlined` have two targets: each one is a list of paths with
        // a comma between them (one path is a list of one).
        if matches!(kind, crate::ClaimKind::Extract | crate::ClaimKind::Inlined) && self.first > 0 && self.scope.len() > self.first {
            let join = |list: &[String]| list.iter().map(|scope| record_text(scope)).collect::<Vec<_>>().join(",");
            return vec![
                crate::Target::Text(join(&self.scope[..self.first]), place.clone()),
                crate::Target::Text(join(&self.scope[self.first..]), place.clone()),
            ];
        }
        self.scope
            .iter()
            .map(|scope| crate::Target::Text(string_value(scope).unwrap_or_else(|| record_text(scope)), place.clone()))
            .collect()
    }

    /// Pushes the claims of the head: one claim for a kind with a pair or a list of targets,
    /// else one claim for each target.
    fn push_claims(&self, path: &str, items: &mut Vec<crate::Item>) {
        let place = crate::Place {
            file: path.to_string(),
            line: self.line,
            column: 1,
        };
        let kind = self.claim_kind();
        let func = self.func(&place);
        let options = crate::Options {
            cfg: self.cfg.clone(),
            reason: self.reason.clone(),
            except: self.except.clone(),
        };
        let attribute = self.kind.clone();
        let targets = self.targets(kind, &place);
        if matches!(
            kind,
            crate::ClaimKind::Rename | crate::ClaimKind::Moved | crate::ClaimKind::Rewrite | crate::ClaimKind::Extract | crate::ClaimKind::Inlined
        ) || kind == crate::ClaimKind::Later
        {
            items.push(crate::Item::Claim(crate::Claim {
                kind,
                attribute,
                targets,
                options,
                func,
                place,
            }));
        } else {
            items.extend(targets.into_iter().map(|target| {
                crate::Item::Claim(crate::Claim {
                    kind,
                    attribute: attribute.clone(),
                    targets: vec![target],
                    options: options.clone(),
                    func: func.clone(),
                    place: place.clone(),
                })
            }));
        }
    }
}
