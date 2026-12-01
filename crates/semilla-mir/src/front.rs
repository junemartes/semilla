//! [R112.1-1] The front end record of a crate (design 112).
//!
//! The driver writes this record at the end of the front end of the crate: in the callback
//! after the macro expansion and the name resolution, before the type check and the MIR. A
//! build that fails after the front end still leaves the record. The file is
//! `<crate>.<kind>.<hash>.front.json`, next to the record file of the unit, with one object:
//!
//! - `v`: the version of the format (`1`);
//! - `f`: the files of the places of `off`;
//! - `items`: each item of the expanded crate (also an item that a macro call makes, an item of
//!   a test module, an impl, and each associated item of an impl or a trait): the def path
//!   (with the disambiguator of the compiler: `shop::{impl#0}::m`), the kind, the place (for
//!   an item from an expansion: the place of the outermost macro call), and for an item from an
//!   expansion the macro, its definition, and if the macro is of this crate; for an impl its
//!   self type and its trait, as the resolver gives them; for an item with a true `cfg`, the
//!   text of its condition (R126-2);
//! - `names`: what each module of the crate exports: each name with its namespace, the item that
//!   it refers to, and how (`d` a definition, `u` a `use` line, `g` a glob import, `e` an
//!   `extern crate` line, `m` a macro export); the visibility of the name in the module; and
//!   for a name of an import, the place of the import in this module;
//! - `off`: each item that a false `cfg` removes: its module, its name, the place and the text
//!   of the condition;
//! - `calls`: the expansion of each macro call, in the format of the expansion records of the
//!   unit record (design 63);
//! - `paths`: the meaning of each name of the source, in the format of the name record (R112.2-8).
//!
//! The record gives names and places only. It never decides a result.

use rustc_hir::def::{DefKind, Namespace, Res};
use rustc_middle::middle::resolve::{PartialRes, Reexport};
use rustc_middle::ty::TyCtxt;
use rustc_span::def_id::{CRATE_DEF_ID, DefId, LOCAL_CRATE, LocalDefId};
use rustc_span::hygiene::ExpnKind;

/// The version of the format of the record.
const VERSION: u32 = 1;

/// The head of an impl: the form of its self type, the def path of its trait, and the text of
/// the trait path. The record keeps it as a JSON array of three strings.
type Head = (String, String, String);

/// One item of the expanded crate.
#[derive(serde::Serialize)]
struct Item {
    /// The def path, with the disambiguator of the compiler.
    p: String,
    /// The kind (`struct`, `function`, `implementation`, …).
    k: String,
    /// The place: the file, the line (from 1), and the column (from 0).
    s: (String, usize, usize),
    /// True for a `#[test]` function.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    t: bool,
    /// For an item from an expansion: the name of the macro, the def path of its definition,
    /// and true if the macro is of this crate.
    #[serde(skip_serializing_if = "Option::is_none")]
    m: Option<(String, String, bool)>,
    /// For an impl: its self type (the def path of a path type, `&` and the form of the inner
    /// type for a reference, `_` for a type parameter, `?` for each other type), the def path of
    /// its trait, and the text of the trait path as the source writes it (empty for an inherent
    /// impl).
    #[serde(skip_serializing_if = "Option::is_none")]
    i: Option<Head>,
    /// [R126-2] The text of the condition of each true `cfg` of the item (the trace of the
    /// expansion), joined with `, `.
    #[serde(skip_serializing_if = "Option::is_none")]
    c: Option<String>,
}

/// One name that a module exports.
#[derive(serde::Serialize)]
struct Name {
    /// The def path of the module.
    m: String,
    /// The name.
    n: String,
    /// The namespace: `t` type, `v` value, `m` macro.
    s: &'static str,
    /// The def path of the item.
    p: String,
    /// How the module has the name: `d`, `u`, `g`, `e`, or `m`.
    w: &'static str,
    /// [R114-6] The visibility of the name in the module, as the resolver gives it: `pub`, or
    /// the def path of the module that the visibility restricts it to.
    v: String,
    /// [R114-6] For a name of an import of this module (`u`, `g`, `e`): the place of the import
    /// (for an import from a macro call, the place of the outermost call).
    #[serde(skip_serializing_if = "Option::is_none")]
    u: Option<(String, usize, usize)>,
}

/// One item that a false `cfg` removes.
#[derive(serde::Serialize)]
struct Off {
    /// The def path of the module.
    m: String,
    n: String,
    /// The place of the condition: the file, the start, and the end (bytes).
    r: [i64; 3],
    /// The text of the condition.
    c: String,
}

/// The front end record of a crate.
#[derive(serde::Serialize)]
struct Record<'a> {
    v: u32,
    f: Vec<String>,
    items: Vec<Item>,
    names: Vec<Name>,
    off: Vec<Off>,
    calls: &'a [crate::expand::Expansion],
    /// [R112.2-8] The names of the source: see `frontnames.rs`.
    paths: crate::names::Names,
}

/// The associated items and the impls of the syntax tree after the expansion, by node id.
#[derive(Default)]
struct Walk<'a> {
    /// The node id and the span of each associated item of an impl or a trait.
    assoc: Vec<(rustc_ast::NodeId, rustc_span::Span)>,
    /// The node id and the head of each impl.
    impls: Vec<(rustc_ast::NodeId, &'a rustc_ast::Impl)>,
    /// [R126-2] The node id of each item with a true `cfg`, and the text of its condition.
    cfgs: Vec<(rustc_ast::NodeId, String)>,
}

impl<'a> Walk<'a> {
    /// Adds the impls and the traits of `items` and of their modules.
    fn items(&mut self, items: &'a [Box<rustc_ast::Item>]) {
        for item in items {
            self.item(item);
        }
    }

    fn item(&mut self, item: &'a rustc_ast::Item) {
        use rustc_ast::{ItemKind, ModKind};
        let conditions: Vec<String> = item.attrs.iter().filter_map(Self::condition).collect();
        if !conditions.is_empty() {
            self.cfgs.push((item.id, conditions.join(", ")));
        }
        match &item.kind {
            ItemKind::Impl(value) => {
                self.impls.push((item.id, value));
                self.assoc.extend(value.items.iter().map(|inner| (inner.id, inner.span)));
            }
            ItemKind::Trait(value) => self.assoc.extend(value.items.iter().map(|inner| (inner.id, inner.span))),
            ItemKind::Mod(_, _, ModKind::Loaded(inner, ..)) => self.items(inner),
            _ => {}
        }
    }

    /// [R126-2] The text of the condition of a true `cfg`: the expansion replaces the attribute
    /// with its trace.
    fn condition(attr: &rustc_ast::Attribute) -> Option<String> {
        match &attr.kind {
            rustc_ast::AttrKind::Synthetic(synthetic) => match &**synthetic {
                rustc_ast::SyntheticAttr::CfgTrace(entry) => Some(crate::names::cfg_text(entry)),
                rustc_ast::SyntheticAttr::CfgAttrTrace(_) => None,
            },
            _ => None,
        }
    }
}

/// The parts of the crate that the record reads: the items after the expansion (with their def
/// ids), and the expansion of each macro call.
pub(crate) struct Front<'a, 'tcx> {
    pub tcx: TyCtxt<'tcx>,
    pub made: &'a [(Option<LocalDefId>, crate::made::MadeItem)],
    pub calls: &'a [crate::expand::Expansion],
}

impl Front<'_, '_> {
    /// Writes the record next to the record file of the unit. An error writes one line to the
    /// error output and changes nothing of the build.
    pub(crate) fn write(&self, unit: &std::path::Path) {
        let path = unit.with_extension("front.json");
        let text = crate::guarded(|| self.text()).ok_or("the driver cannot read the front end of the crate");
        let written = text.and_then(|text| crate::write_atomically(&path, &text).map_err(|_| "the driver cannot write the file"));
        if let Err(cause) = written {
            eprintln!("semilla-mir-driver: no front end record for {}: {cause}", path.display());
        }
    }

    fn text(&self) -> String {
        let mut files = Vec::new();
        let mut items: Vec<Item> = self
            .made
            .iter()
            .filter_map(|(def, item)| def.map(|def| self.item(def, (item.file.clone(), item.line, item.col), item.test)))
            .collect();
        let (associated, heads, cfgs) = self.associated();
        for item in &mut items {
            item.i = heads.get(&item.p).cloned();
            item.c = cfgs.get(&item.p).cloned();
        }
        items.extend(associated);
        let modules: Vec<LocalDefId> = std::iter::once(CRATE_DEF_ID)
            .chain(
                self.made
                    .iter()
                    .filter_map(|(def, _)| *def)
                    .filter(|def| self.tcx.def_kind(*def) == DefKind::Mod),
            )
            .collect();
        let names = modules.iter().flat_map(|module| self.names(*module)).collect();
        let off = self
            .tcx
            .stripped_cfg_items(LOCAL_CRATE)
            .iter()
            .filter_map(|item| {
                let (file, start, end) = crate::spans::range(self.tcx, item.cfg.1, &mut files)?;
                Some(Off {
                    m: self.path(item.parent_scope),
                    n: item.ident.name.to_string(),
                    r: [file, start, end],
                    c: crate::names::cfg_text(&item.cfg.0),
                })
            })
            .collect();
        let record = Record {
            v: VERSION,
            f: files,
            items,
            names,
            off,
            calls: self.calls,
            paths: crate::frontnames::Paths::of(self.tcx),
        };
        serde_json::json!({ "front": record }).to_string()
    }

    /// The def path of a definition with the disambiguators of the compiler. It needs no type
    /// check: an impl is `{impl#N}`.
    fn path(&self, def: DefId) -> String {
        format!(
            "{}{}",
            self.tcx.crate_name(def.krate),
            self.tcx.def_path(def).to_string_no_crate_verbose()
        )
    }

    /// The associated items of the impls and the traits that the list of the made items does
    /// not have (an item that no macro call makes), from the syntax tree after the expansion:
    /// the resolver gives their def ids, so no query of the type check runs. [R126-2] Also the
    /// condition of each item with a true `cfg`, by its def path.
    fn associated(
        &self,
    ) -> (
        Vec<Item>,
        std::collections::HashMap<String, Head>,
        std::collections::HashMap<String, String>,
    ) {
        let made: std::collections::HashSet<LocalDefId> = self.made.iter().filter_map(|(def, _)| *def).collect();
        let (resolver, krate) = self.tcx.resolver_for_lowering();
        let (resolver, krate) = (resolver.borrow(), krate.borrow());
        let mut found = Walk::default();
        found.items(&krate.items);
        let heads = found
            .impls
            .iter()
            .filter_map(|(id, head)| Some((self.path(resolver.owners.get(id)?.def_id.to_def_id()), self.head(&resolver, head))))
            .collect();
        let cfgs = found
            .cfgs
            .iter()
            .filter_map(|(id, text)| Some((self.path(resolver.owners.get(id)?.def_id.to_def_id()), text.clone())))
            .collect();
        let items = found
            .assoc
            .into_iter()
            .filter_map(|(id, span)| Some((resolver.owners.get(&id)?.def_id, span)))
            .filter(|(def, _)| !made.contains(def))
            .filter_map(|(def, span)| Some(self.item(def, crate::made::place(self.tcx, span)?, false)))
            .collect();
        (items, heads, cfgs)
    }

    /// The self type and the trait of one impl, as the resolver gives them.
    fn head(&self, resolver: &rustc_middle::middle::resolve::ResolverAstLowering<'_>, head: &rustc_ast::Impl) -> Head {
        let (trait_path, written) = head.of_trait.as_ref().map_or_default(|header| {
            let def = resolver
                .partial_res_map
                .get(&header.trait_ref.ref_id)
                .and_then(PartialRes::full_res)
                .and_then(|res| res.opt_def_id());
            (
                def.map_or_default(|def| self.path(def)),
                crate::pretty::path(&header.trait_ref.path).unwrap_or_else(|cause| crate::pretty::not_known(&cause)),
            )
        });
        (self.type_form(resolver, &head.self_ty), trait_path, written)
    }

    /// The form of a self type: see [`Item::i`].
    fn type_form(&self, resolver: &rustc_middle::middle::resolve::ResolverAstLowering<'_>, ty: &rustc_ast::Ty) -> String {
        match &ty.kind {
            rustc_ast::TyKind::Ref(_, inner, _) => format!("&{}", self.type_form(resolver, inner)),
            rustc_ast::TyKind::Path(None, _) => match resolver.partial_res_map.get(&ty.id).and_then(PartialRes::full_res) {
                Some(Res::Def(DefKind::TyParam, _)) => "_".to_string(),
                Some(Res::Def(_, def)) => self.path(def),
                _ => "?".to_string(),
            },
            _ => "?".to_string(),
        }
    }

    fn item(&self, def: LocalDefId, place: (String, usize, usize), test: bool) -> Item {
        let tcx = self.tcx;
        let data = tcx.source_span(def).ctxt().outer_expn_data();
        let m = match data.kind {
            ExpnKind::Macro(_, name) => Some((
                name.to_string(),
                data.macro_def_id.map_or_default(|macro_def| self.path(macro_def)),
                data.macro_def_id.is_some_and(DefId::is_local),
            )),
            _ => None,
        };
        let k = tcx.def_kind(def).descr(def.to_def_id()).to_string();
        Item {
            p: self.path(def.to_def_id()),
            k,
            s: place,
            t: test,
            m,
            i: None,
            c: None,
        }
    }

    /// The names that one module exports.
    fn names(&self, module: LocalDefId) -> Vec<Name> {
        let m = self.path(module.to_def_id());
        self.tcx
            .module_children_local(module)
            .iter()
            .filter_map(|child| {
                let Res::Def(kind, def) = child.res else { return None };
                let w = match child.reexport_chain.first() {
                    None => "d",
                    Some(Reexport::Single(_)) => "u",
                    Some(Reexport::Glob(_)) => "g",
                    Some(Reexport::ExternCrate(_)) => "e",
                    Some(Reexport::MacroUse | Reexport::MacroExport) => "m",
                };
                let s = match kind.ns() {
                    Some(Namespace::TypeNS) => "t",
                    Some(Namespace::ValueNS) => "v",
                    Some(Namespace::MacroNS) => "m",
                    None => return None,
                };
                let visibility = match child.vis {
                    rustc_middle::ty::Visibility::Public => "pub".to_string(),
                    rustc_middle::ty::Visibility::Restricted(scope) => self.path(scope.into()),
                };
                let import = child
                    .reexport_chain
                    .first()
                    .and_then(|first| first.id())
                    .and_then(DefId::as_local)
                    .and_then(|import| crate::made::place(self.tcx, self.tcx.source_span(import)));
                Some(Name {
                    m: m.clone(),
                    n: child.ident.name.to_string(),
                    s,
                    p: self.path(def),
                    w,
                    v: visibility,
                    u: import,
                })
            })
            .collect()
    }
}
