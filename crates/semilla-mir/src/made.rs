//! The items of the expanded code, with the place of the macro call that makes each one
//! (batch 6b, part 2; design 34.2).
//!
//! The syntax tree of Semilla does not expand a macro call. The compiler does: after the
//! expansion, each item has a span, and the span of an item from a macro has the place of the
//! outermost call. The driver writes each item with that place. Semilla puts an item under a
//! macro call if the place is in the source range of the call.

use rustc_middle::ty::TyCtxt;
use rustc_span::def_id::LocalDefId;

/// One item of the expanded code.
#[derive(Clone, serde::Serialize)]
pub(crate) struct MadeItem {
    /// The file of the place, relative to the workspace root.
    pub file: String,
    /// The line (from 1) and the column (from 0, in characters) of the place: the start of the
    /// outermost macro call, or the start of the item for an item with no macro.
    pub line: usize,
    pub col: usize,
    /// True if the span of the item comes from a macro expansion.
    pub expanded: bool,
    /// The module path of the item in the crate (`a::b`; empty for the crate root).
    pub module: String,
    /// The source text of the item after the expansion. A module has no content here: each
    /// item of the module has its own record.
    pub text: String,
    /// True if the item is a `#[test]` function.
    pub test: bool,
    /// True if a different crate can reach the item (the effective visibility).
    pub public: bool,
    /// For an associated item that a macro call in an impl or a trait makes: the self type of
    /// the impl or the name of the trait (batch 10c, R63.4-2).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub owner: String,
}

/// [R149-1] True when a part of the definition path of an item has no name from the source (the
/// compiler gives it a number: a closure, an anonymous constant, a coroutine). Two such parts
/// print no number in the path of the compiler: an impl part prints its header (its self type
/// and trait), and a constructor part prints the path of its type or variant.
pub(crate) fn numbered(item: rustc_public::DefId) -> bool {
    use rustc_hir::definitions::DefPathData;
    rustc_middle::ty::tls::with(|tcx| {
        let def = rustc_public::rustc_internal::internal(tcx, item);
        tcx.def_path(def)
            .data
            .iter()
            .any(|part| part.data.get_opt_name().is_none() && !matches!(part.data, DefPathData::Impl | DefPathData::Ctor))
    })
}

/// [R149-2] The name of the item that holds the definition of an item, when that item has a body
/// (a function, a closure, a constant, a static): the owner of a closure, or of a function inside
/// a function. `None` for an item of a module, an impl, or a trait.
pub(crate) fn owner(item: rustc_public::DefId) -> Option<String> {
    use rustc_hir::def::DefKind;
    let parent = rustc_middle::ty::tls::with(|tcx| {
        let parent = tcx.opt_parent(rustc_public::rustc_internal::internal(tcx, item))?;
        let kind = tcx.def_kind(parent);
        (kind.is_fn_like() || matches!(kind, DefKind::Const | DefKind::AssocConst | DefKind::Static { .. } | DefKind::AnonConst)).then_some(parent)
    })?;
    Some(rustc_public::rustc_internal::stable(parent).name())
}

/// [R149-3] The place before the macro expansion of the span of a body from a macro expansion:
/// the file and the byte range of its tokens as written, in the body of the macro definition or
/// in the input of a call. The file is a path of the workspace, else the name that the compiler
/// gives the file (the standard library, a registry crate). The range ends at its start when the
/// span ends in a different file. `None` for a body with no expansion.
pub(crate) fn source_place(span: rustc_public::ty::Span) -> Option<(String, i64, i64)> {
    rustc_middle::ty::tls::with(|tcx| {
        let span = rustc_public::rustc_internal::internal(tcx, span);
        if !span.from_expansion() || span.is_dummy() {
            return None;
        }
        let file = tcx.sess.source_map().lookup_source_file(span.lo());
        let start = i64::from(file.original_relative_byte_pos(span.lo()).0);
        let end = if file.contains(span.hi()) && span.hi() >= span.lo() {
            i64::from(file.original_relative_byte_pos(span.hi()).0)
        } else {
            start
        };
        let name = match &file.name {
            rustc_span::FileName::Real(real) => real
                .local_path()
                .map(crate::workspace_path)
                .filter(|path| !path.is_empty() && !std::path::Path::new(path).is_absolute()),
            _ => None,
        };
        let name = name.unwrap_or_else(|| file.name.prefer_local_unconditionally().to_string());
        Some((name, start, end))
    })
}

/// [R149-3] The first token of a body from a macro expansion that comes from the input of a
/// macro call: of the spans of its statements and terminators with no expansion, in a file of
/// the workspace, the one with the first start (the file and the byte range as written). Two
/// rounds of a repetition `$( … )*` in one call have the same place in the definition and
/// different input tokens. `None` for a body with no expansion or with no input token.
pub(crate) fn input_place(body: &rustc_public::mir::Body) -> Option<(String, i64, i64)> {
    rustc_middle::ty::tls::with(|tcx| {
        if !rustc_public::rustc_internal::internal(tcx, body.span).from_expansion() {
            return None;
        }
        let mut files = Vec::new();
        let spans = body.blocks.iter().flat_map(|block| {
            block
                .statements
                .iter()
                .map(|statement| statement.source_info.span)
                .chain([block.terminator.source_info.span])
        });
        let (index, start, end) = spans
            .map(|span| rustc_public::rustc_internal::internal(tcx, span))
            .filter(|span| !span.from_expansion())
            .filter_map(|span| crate::spans::range(tcx, span, &mut files))
            .min_by_key(|(index, start, _)| (*start, *index))?;
        Some((files.get(usize::try_from(index).ok()?)?.clone(), start, end))
    })
}

/// The place of a span: the start of the outermost macro call of its expansion, in a real file
/// of the local crate. `None` for code that the compiler adds with no source place.
pub(crate) fn place(tcx: TyCtxt<'_>, span: rustc_span::Span) -> Option<(String, usize, usize)> {
    let site = span.source_callsite();
    if site.is_dummy() {
        return None;
    }
    let position = tcx.sess.source_map().lookup_char_pos(site.lo());
    if position.file.cnum != rustc_span::def_id::LOCAL_CRATE {
        return None;
    }
    let rustc_span::FileName::Real(name) = &position.file.name else {
        return None;
    };
    let path = name.local_path()?;
    Some((crate::workspace_path(path), position.line, position.col.0))
}

/// [R139-2] The lines of the outermost macro call of the expansion of a span: the file, the line
/// of its first token, and the line of its last token, in a real file of the local crate.
pub(crate) fn lines(tcx: TyCtxt<'_>, span: rustc_span::Span) -> Option<(String, usize, usize)> {
    let site = span.source_callsite();
    let (file, first, _) = place(tcx, span)?;
    let last = tcx.sess.source_map().lookup_char_pos(site.hi()).line;
    Some((file, first, last))
}

/// Reads the items after the macro expansion. Call it before the compiler lowers the syntax
/// tree. The `public` value is not known at this time: [`finish`] sets it.
pub(crate) fn collect(tcx: TyCtxt<'_>) -> Vec<(Option<LocalDefId>, MadeItem)> {
    let (resolver, krate) = tcx.resolver_for_lowering();
    let (resolver, krate) = (resolver.borrow(), krate.borrow());
    let mut out = Vec::new();
    walk(tcx, &|id| resolver.owners.get(&id).map(|owner| owner.def_id), &krate.items, "", &mut out);
    out
}

fn walk<D: Fn(rustc_ast::NodeId) -> Option<LocalDefId>>(
    tcx: TyCtxt<'_>,
    def_id: &D,
    items: &[Box<rustc_ast::Item>],
    module: &str,
    out: &mut Vec<(Option<LocalDefId>, MadeItem)>,
) {
    use rustc_ast::{ItemKind, ModKind};
    // The test harness makes a constant for each `#[test]` function, with the same name.
    let marker = |item: &rustc_ast::Item| item.attrs.iter().any(|attr| attr.has_name(rustc_span::sym::rustc_test_marker));
    let tests: Vec<rustc_span::Symbol> = items
        .iter()
        .filter(|item| marker(item))
        .filter_map(|item| item.kind.ident())
        .map(|ident| ident.name)
        .collect();
    for item in items {
        if marker(item) {
            continue;
        }
        // The expansion of `#[test]` adds `extern crate test;` next to the function.
        if !tests.is_empty()
            && item.span.from_expansion()
            && matches!(item.kind, ItemKind::ExternCrate(..))
            && item.kind.ident().is_some_and(|ident| ident.name == rustc_span::sym::test)
        {
            continue;
        }
        let Some((file, line, col)) = place(tcx, item.span) else { continue };
        let inner = match &item.kind {
            ItemKind::Mod(_, ident, ModKind::Loaded(inner, ..)) => Some((ident.to_string(), inner)),
            _ => None,
        };
        let text = match &inner {
            Some(_) => {
                let mut copy = (**item).clone();
                if let ItemKind::Mod(_, _, ModKind::Loaded(inner, ..)) = &mut copy.kind {
                    inner.clear();
                }
                crate::pretty::item(&copy)
            }
            None => crate::pretty::item(item),
        };
        // R66.11-1: an item that the driver cannot print has a text that is never equal to
        // another text, with the cause.
        let text = text.unwrap_or_else(|cause| crate::pretty::not_known(&cause));
        let is_test = matches!(item.kind, ItemKind::Fn(_)) && item.kind.ident().is_some_and(|ident| tests.contains(&ident.name));
        out.push((
            def_id(item.id),
            MadeItem {
                file,
                line,
                col,
                expanded: item.span.from_expansion(),
                module: module.to_string(),
                text,
                test: is_test,
                public: false,
                owner: String::new(),
            },
        ));
        // An associated item that a macro call in the block makes (batch 10c, R63.4-2): the
        // item of the block has no place in the call, so the made item has its own record.
        let assoc = match &item.kind {
            ItemKind::Impl(value) if !item.span.from_expansion() => Some((
                crate::pretty::ty(&value.self_ty).unwrap_or_else(|cause| crate::pretty::not_known(&cause)),
                &value.items,
            )),
            ItemKind::Trait(value) if !item.span.from_expansion() => Some((value.ident.to_string(), &value.items)),
            _ => None,
        };
        if let Some((owner, list)) = assoc {
            for inner in list.iter().filter(|inner| inner.span.from_expansion()) {
                let Some((file, line, col)) = place(tcx, inner.span) else { continue };
                let text = crate::pretty::assoc_item(inner).unwrap_or_else(|cause| crate::pretty::not_known(&cause));
                out.push((
                    def_id(inner.id),
                    MadeItem {
                        file,
                        line,
                        col,
                        expanded: true,
                        module: module.to_string(),
                        text,
                        test: false,
                        public: false,
                        owner: owner.clone(),
                    },
                ));
            }
        }
        if let Some((name, inner)) = inner {
            let path = if module.is_empty() { name } else { format!("{module}::{name}") };
            walk(tcx, def_id, inner, &path, out);
        }
    }
}

/// Sets the `public` value of each item, after the analysis.
pub(crate) fn finish(tcx: TyCtxt<'_>, items: Vec<(Option<LocalDefId>, MadeItem)>) -> Vec<MadeItem> {
    let visibilities = tcx.effective_visibilities(());
    items
        .into_iter()
        .map(|(def_id, mut item)| {
            // With no def id, the answer is not known: the safe answer is "public".
            item.public = def_id.is_none_or(|def_id| visibilities.is_reachable(def_id));
            item
        })
        .collect()
}
