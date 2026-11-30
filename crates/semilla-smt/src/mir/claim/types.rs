//! The types that a claim names by a path.

use semilla_intent::{IPath, Type, Version};

use super::{Eval, Fail, Lookup, candidate_text, fail, ty_text};
use crate::mir::{IrTy, SeqE, Ty, same_type};

/// A type and the version that it comes from.
type Found = (Ty, Option<Version>);

impl<L: Lookup> Eval<'_, '_, L> {
    pub(super) fn path_type(&mut self, path: &IPath) -> Result<Found, Fail> {
        let name = path.name();
        if path.version.is_none()
            && path.segments.len() == 1
            && let Some(found) = self.prelude_type(path, &name)?
        {
            return Ok(found);
        }
        let text = if path.generics.is_empty() {
            name.clone()
        } else {
            format!("{name}<{}>", path.generics.iter().map(Type::text).collect::<Vec<_>>().join(", "))
        };
        if let Some(version) = path.version {
            self.version_type(path, version, &name, &text)
        } else {
            self.unversioned_type(path, &name, &text)
        }
    }

    /// A type of the prelude with the name `name`: a scalar, a `Vec`, an `Option`, a `Result`, or
    /// a `String`. `None` for each other name.
    fn prelude_type(&mut self, path: &IPath, name: &str) -> Result<Option<Found>, Fail> {
        if let Some(scalar) = scalar_type(name) {
            return Ok(Some((self.add(scalar), None)));
        }
        let mut args = Vec::new();
        let mut ver = None;
        for generic in &path.generics {
            let (found, v) = self.resolve_type(generic)?;
            ver = ver.or(v);
            args.push(found);
        }
        Ok(Some(match (name, args.as_slice()) {
            ("Vec", [item]) => {
                if SeqE::of(item).is_none() {
                    return Err(Fail::Claimed(format!(
                        "a `Vec<{}>`: the model has sequences of integers, `char`, and `bool` only",
                        ty_text(item)
                    )));
                }
                let e = self.import(item);
                (self.add(IrTy::Seq { e, n: None, k: "v".into() }), ver)
            }
            ("Option", [item]) => {
                let text = format!("core::option::Option<{}>", ty_text(item));
                (self.std_enum(ver, text, [("None", &[]), ("Some", std::slice::from_ref(item))]), ver)
            }
            ("Result", [ok, err]) => {
                let text = format!("core::result::Result<{}, {}>", ty_text(ok), ty_text(err));
                (
                    self.std_enum(ver, text, [("Ok", std::slice::from_ref(ok)), ("Err", std::slice::from_ref(err))]),
                    ver,
                )
            }
            ("String", []) => {
                let text = "alloc::string::String".to_string();
                let found = self
                    .named_type(Version::After, &text)
                    .or_else(|| self.named_type(Version::Before, &text))
                    .unwrap_or_else(|| self.add(IrTy::Opaque { n: text, d: true }));
                (found, None)
            }
            _ => return Ok(None),
        }))
    }

    /// The enum `text` of the standard library: the type of a version (first `ver`, then the new
    /// one, then the old one), or a new enum with two variants and the fields of each variant.
    fn std_enum(&mut self, ver: Option<Version>, text: String, variants: [(&str, &[Ty]); 2]) -> Ty {
        if let Some(found) = ver
            .and_then(|ver| self.named_type(ver, &text))
            .or_else(|| self.named_type(Version::After, &text))
            .or_else(|| self.named_type(Version::Before, &text))
        {
            return found;
        }
        let v: Vec<Vec<u32>> = variants
            .iter()
            .map(|(_, fields)| fields.iter().map(|field| self.import(field)).collect())
            .collect();
        let dt = self.add(IrTy::Int(64, true)).id;
        self.add(IrTy::Adt {
            n: text,
            v,
            vn: variants.iter().map(|(variant, _)| (*variant).into()).collect(),
            d: vec!["0".into(), "1".into()],
            dt: Some(dt),
            e: true,
            fs: variants
                .iter()
                .map(|(_, fields)| (0..fields.len()).map(|index| index.to_string()).collect())
                .collect(),
        })
    }

    /// The type `text` of the version `version`.
    fn version_type(&mut self, path: &IPath, version: Version, name: &str, text: &str) -> Result<Found, Fail> {
        if let Some(found) = self.named_type(version, text) {
            return Ok((found, Some(version)));
        }
        let candidates = self.type_candidates(version, name);
        Err(fail(
            &path.place,
            format!(
                "`{}`: the {} version has no type `{text}` in the compiler data of its bodies{}",
                path.text(),
                version.word(),
                candidate_text(&candidates)
            ),
        ))
    }

    /// The type `text` with no version: one type that is the same in the two versions.
    fn unversioned_type(&mut self, path: &IPath, name: &str, text: &str) -> Result<Found, Fail> {
        let (a, b) = (self.named_type(Version::Before, text), self.named_type(Version::After, text));
        match (a, b) {
            (Some(a), Some(b)) if same_type(&a, &b, 0, &|text: &str| self.old.workspace.rename(text)) => Ok((b, Some(Version::After))),
            (Some(_), Some(_)) => Err(fail(
                &path.place,
                format!("`{text}` is a different type in the two versions: write `before::{text}` or `after::{text}`"),
            )),
            (Some(_), None) => Err(fail(
                &path.place,
                format!("only the old version has the type `{text}`: write `before::{text}`"),
            )),
            (None, Some(_)) => Err(fail(
                &path.place,
                format!("only the new version has the type `{text}`: write `after::{text}`"),
            )),
            (None, None) if self.is_workspace_crate(&path.segments[0]) => {
                let candidates = self.type_candidates(Version::After, name);
                Err(fail(
                    &path.place,
                    format!("no version has the type `{text}`{}", candidate_text(&candidates)),
                ))
            }
            (None, None) => Err(Fail::Claimed(format!("the type `{text}` is outside the model of this batch"))),
        }
    }
}

/// The scalar type with the name `name`: `bool`, `char`, `usize`, `isize`, or an integer type
/// with 8 to 128 bits.
fn scalar_type(name: &str) -> Option<IrTy> {
    match name {
        "bool" => Some(IrTy::Bool),
        "char" => Some(IrTy::Char),
        "usize" => Some(IrTy::Int(64, false)),
        "isize" => Some(IrTy::Int(64, true)),
        other => other
            .strip_prefix('u')
            .or_else(|| other.strip_prefix('i'))
            .and_then(|bits| bits.parse::<u32>().ok())
            .filter(|bits| [8, 16, 32, 64, 128].contains(bits))
            .map(|bits| IrTy::Int(bits, other.starts_with('i'))),
    }
}
