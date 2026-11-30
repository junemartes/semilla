//! The command `names`: the definition that rust-analyzer gives each name of some files, as
//! "go to definition" finds it (`NameRefClass::classify`). A name in the input of a macro call
//! resolves through the expansion (`descend_into_macros_exact`). Each line: the file, the
//! start and the end (byte offsets), the text, and the definition: `local`, a def path with the
//! crate first, or `-` (no definition).

use ra_ap_hir::{AsAssocItem, Semantics};
use ra_ap_ide_db::{
    RootDatabase,
    defs::{Definition, NameClass, NameRefClass},
};
use ra_ap_syntax::{AstNode, NodeOrToken, SyntaxKind, SyntaxToken, ast};

use crate::load::Version;

pub(crate) struct Names;

impl Names {
    pub(crate) fn run(version: &Version, files: &[String]) -> anyhow::Result<()> {
        ra_ap_hir::attach_db(&version.db, || {
            let sema = Semantics::new(&version.db);
            version
                .local_files()
                .into_iter()
                .filter(|(_, name)| files.iter().any(|wanted| wanted == name))
                .for_each(|(id, name)| {
                    let file = sema.parse_guess_edition(id);
                    file.syntax()
                        .descendants_with_tokens()
                        .filter_map(NodeOrToken::into_token)
                        .filter(|token| token.kind() == SyntaxKind::IDENT || token.kind().is_keyword(ra_ap_syntax::Edition::CURRENT))
                        .for_each(|token| {
                            let def = Self::resolve(&sema, &token);
                            let range = token.text_range();
                            if let Some(def) = def {
                                println!("{name}\t{}\t{}\t{}\t{def}", u32::from(range.start()), u32::from(range.end()), token.text());
                            }
                        });
                });
        });
        Ok(())
    }

    /// The definition of a name token: directly in the source tree, else through each macro
    /// expansion that holds a copy of it (the first copy with a definition). `None` for a token
    /// that is no name and no name reference.
    fn resolve(sema: &Semantics<'_, RootDatabase>, token: &SyntaxToken) -> Option<String> {
        let in_macro = token.parent_ancestors().any(|node| node.kind() == SyntaxKind::TOKEN_TREE);
        let copies = if in_macro { sema.descend_into_macros_exact(token.clone()).into_iter().collect() } else { vec![token.clone()] };
        let defs: Vec<String> = copies.iter().filter_map(|copy| Self::own(sema, copy)).collect();
        match (defs.iter().find(|def| *def != "-"), defs.is_empty()) {
            (Some(def), _) => Some(def.clone()),
            (None, false) => Some("-".to_string()),
            (None, true) => None,
        }
    }

    /// The definition of a token of a tree with no macro call around it.
    fn own(sema: &Semantics<'_, RootDatabase>, token: &SyntaxToken) -> Option<String> {
        if let Some(name) = token.parent().and_then(ast::Name::cast) {
            return Some(Self::name(sema, &name));
        }
        let name_ref = token.parent().and_then(ast::NameRef::cast)?;
        Some(NameRefClass::classify(sema, &name_ref).map_or_else(
            || "-".to_string(),
            |class| match class {
                NameRefClass::Definition(def, _) => Self::path(sema.db, def),
                NameRefClass::FieldShorthand { .. } => "local".to_string(),
                NameRefClass::ExternCrateShorthand { krate, .. } => Self::path(sema.db, Definition::Crate(krate)),
            },
        ))
    }

    /// The definition of a name: a local binding (also `self`), an item, or a constant that a
    /// pattern names.
    fn name(sema: &Semantics<'_, RootDatabase>, name: &ast::Name) -> String {
        if name.syntax().parent().is_some_and(|node| node.kind() == SyntaxKind::SELF_PARAM) {
            return "local".to_string();
        }
        match NameClass::classify(sema, name) {
            Some(NameClass::Definition(def) | NameClass::ConstReference(def)) => Self::path(sema.db, def),
            Some(NameClass::PatFieldShorthand { .. }) => "local".to_string(),
            None => "-".to_string(),
        }
    }

    /// The def path of a definition: the crate, the modules, the container (a type or a trait
    /// for an associated item), and the name. `local` for a local binding.
    fn path(db: &RootDatabase, def: Definition<'_>) -> String {
        if matches!(def, Definition::Local(_)) {
            return "local".to_string();
        }
        let krate = def
            .krate(db)
            .and_then(|krate| krate.display_name(db))
            .map_or_else(|| "?".to_string(), |name| name.crate_name().to_string());
        let modules: Vec<String> = def
            .canonical_module_path(db)
            .into_iter()
            .flatten()
            .filter_map(|module| module.name(db).map(|name| name.as_str().to_string()))
            .collect();
        let container = Self::container(db, def);
        let name = def.name(db).map_or_else(String::new, |name| name.as_str().to_string());
        std::iter::once(krate)
            .chain(modules)
            .chain(container)
            .chain((!name.is_empty()).then_some(name))
            .collect::<Vec<_>>()
            .join("::")
    }

    /// The type or the trait that holds an associated item or a field.
    fn container(db: &RootDatabase, def: Definition<'_>) -> Option<String> {
        let assoc = match def {
            Definition::Function(it) => it.as_assoc_item(db),
            Definition::Const(it) => it.as_assoc_item(db),
            Definition::TypeAlias(it) => it.as_assoc_item(db),
            Definition::Field(field) => return Some(field.parent_def(db).name(db).as_str().to_string()),
            Definition::EnumVariant(variant) => return Some(variant.parent_enum(db).name(db).as_str().to_string()),
            _ => None,
        }?;
        match assoc.container(db) {
            ra_ap_hir::AssocItemContainer::Trait(t) => Some(t.name(db).as_str().to_string()),
            ra_ap_hir::AssocItemContainer::Impl(i) => {
                let ty = i.self_ty(db);
                Some(ty.as_adt().map_or_else(|| "{impl}".to_string(), |adt| adt.name(db).as_str().to_string()))
            }
        }
    }
}
