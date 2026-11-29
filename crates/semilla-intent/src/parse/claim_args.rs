//! The arguments of a claim attribute: the targets and the options.

use ra_ap_syntax::{AstNode, Edition, ast};

use super::{Conv, WRAP, ipath, rust_message, signed, string_value};
use crate::prelude::EXCEPT;
use crate::{Error, Options, Place, Target};

/// The arguments of one claim attribute while they are read: the converter of the argument
/// text, the name of the claim, and the targets and the options so far.
pub(super) struct ClaimArgs<'a> {
    conv: Conv<'a>,
    name: &'a str,
    targets: Vec<Target>,
    options: Options,
}

impl<'a> ClaimArgs<'a> {
    /// Parses the token tree of the attribute `name` as the arguments of a call. Returns the
    /// empty arguments with the call.
    pub(super) fn parse(conv: &Conv<'a>, tree: &ast::TokenTree, name: &'a str, place: &Place) -> Result<(ClaimArgs<'a>, ast::CallExpr), Error> {
        let inner = tree.syntax().text().to_string();
        let body = &inner[1..inner.len().saturating_sub(1)];
        let wrapped = format!("{WRAP}{body}); }}");
        let parse = ast::SourceFile::parse(&wrapped, Edition::Edition2024);
        let mut arg_conv = Conv::new(conv.file, conv.text);
        arg_conv.shift = signed(usize::from(tree.syntax().text_range().start())) + 1 - signed(WRAP.len());
        if let Some(error) = parse.errors().first() {
            return Err(Error {
                place: arg_conv.place(error.range()),
                message: format!(
                    "expected the arguments of `#[{name}(…)]`: paths, text literals, and `key = value` options; the Rust parser {}",
                    rust_message(&error.to_string())
                ),
            });
        }
        let call = parse.tree().syntax().descendants().find_map(ast::CallExpr::cast).ok_or_else(|| Error {
            place: place.clone(),
            message: format!("expected the arguments of `#[{name}(…)]`"),
        })?;
        let args = ClaimArgs {
            conv: arg_conv,
            name,
            targets: Vec::new(),
            options: Options::default(),
        };
        Ok((args, call))
    }

    /// Adds one argument: an option `key = value`, an item path, or a text.
    pub(super) fn add_arg(&mut self, arg: &ast::Expr) -> Result<(), Error> {
        let arg_place = self.conv.node_place(arg.syntax());
        match arg {
            ast::Expr::BinExpr(bin) if matches!(bin.op_kind(), Some(ast::BinaryOp::Assignment { op: None })) => self.add_option(bin, arg, arg_place),
            ast::Expr::PathExpr(path) => match path.path() {
                Some(path) => {
                    self.targets.push(Target::Path(ipath(&self.conv, &path)?));
                    Ok(())
                }
                None => Err(Error {
                    place: arg_place,
                    message: "expected a path".into(),
                }),
            },
            ast::Expr::Literal(literal) if string_value(literal).is_some() => {
                self.targets.push(Target::Text(string_value(literal).unwrap_or_default(), arg_place));
                Ok(())
            }
            // A pattern of `rewrite` (`.inner`) or a path with a generic argument: the text.
            _ if self.name == "rewrite" => {
                self.targets.push(Target::Text(arg.syntax().text().to_string(), arg_place));
                Ok(())
            }
            _ => Err(Error {
                place: arg_place,
                message: format!(
                    "expected an item path (`shop::total`, `after::shop::Cart::len`) or an option, not `{}`",
                    arg.syntax().text()
                ),
            }),
        }
    }

    /// Adds one option: `cfg = "…"`, `reason = "…"`, or `except = [NAME, …]`.
    fn add_option(&mut self, bin: &ast::BinExpr, arg: &ast::Expr, arg_place: Place) -> Result<(), Error> {
        let key = bin.lhs().map_or_default(|lhs| lhs.syntax().text().to_string());
        let value = bin.rhs();
        match (key.as_str(), value) {
            ("cfg", Some(ast::Expr::Literal(literal))) => {
                self.options.cfg = Some(string_value(&literal).ok_or_else(|| Error {
                    place: arg_place.clone(),
                    message: "expected a text: `cfg = \"…\"`".into(),
                })?);
            }
            ("reason", Some(ast::Expr::Literal(literal))) => {
                self.options.reason = Some(string_value(&literal).ok_or_else(|| Error {
                    place: arg_place.clone(),
                    message: "expected a text: `reason = \"…\"`".into(),
                })?);
            }
            ("except", Some(ast::Expr::ArrayExpr(list))) => self.add_except(&list)?,
            _ => {
                return Err(Error {
                    place: arg_place,
                    message: format!(
                        "expected an option `cfg = \"…\"`, `reason = \"…\"`, or `except = [NAME, …]`, not `{}`",
                        arg.syntax().text()
                    ),
                });
            }
        }
        Ok(())
    }

    /// Adds the names of an option `except = [NAME, …]`.
    fn add_except(&mut self, list: &ast::ArrayExpr) -> Result<(), Error> {
        for item in list.exprs() {
            let text = item.syntax().text().to_string();
            if !text.chars().all(|c| c.is_alphanumeric() || c == '_') {
                return Err(Error {
                    place: self.conv.node_place(item.syntax()),
                    message: format!(
                        "expected a name in `except = [...]` (for example {}), not `{text}`",
                        crate::quoted_list(&EXCEPT.iter().map(std::string::ToString::to_string).collect::<Vec<_>>())
                    ),
                });
            }
            self.options.except.push(text);
        }
        Ok(())
    }

    /// The targets and the options of the attribute.
    pub(super) fn finish(self) -> (Vec<Target>, Options) {
        (self.targets, self.options)
    }
}
