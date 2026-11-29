//! The records of the macro calls of a crate after the macro expansion.

use std::collections::HashMap;
use std::sync::Mutex;

use rustc_ast::visit;
use rustc_middle::ty::TyCtxt;
use rustc_span::hygiene::{ExpnData, MacroKind};
use rustc_span::{ExpnId, ExpnKind, Span, Symbol, SyntaxContext};

use super::{
    Expansion, Idents, Marks, Node, Open, Origins, SpanKey, TEXTS, Texts, Walk, definition, flat, from_sysroot, header, identity, mark_node, place,
    print_node, stable_paths, visit_node,
};

/// Reads the expansion of each macro call (R63.1-1). Call it after the macro expansion.
pub(crate) fn collect(tcx: TyCtxt<'_>) -> Vec<Expansion> {
    let (_, krate) = tcx.resolver_for_lowering();
    let krate = krate.borrow();
    let mut walk = Walk {
        tcx,
        open: Vec::new(),
        index: HashMap::new(),
        stack: Vec::new(),
        module: Vec::new(),
        container: String::new(),
        self_ty: String::new(),
        names: HashMap::new(),
        seen: crate::HashSet::default(),
        data_files: None,
    };
    visit::walk_crate(&mut walk, &krate);
    let crate_name = tcx.crate_name(rustc_span::def_id::LOCAL_CRATE).to_string();
    let mut texts: HashMap<SpanKey, Option<String>> = HashMap::new();
    // The environment variables and the files that the compiler read (R65.1-2).
    let env: Vec<(String, Option<String>)> = tcx
        .sess
        .env_depinfo
        .lock()
        .iter()
        .map(|(name, value)| (name.to_string(), value.map(|value| value.to_string())))
        .collect();
    let read: Vec<String> = tcx.sess.file_depinfo.lock().iter().map(std::string::ToString::to_string).collect();
    let facts = Collect {
        tcx,
        crate_name,
        env,
        read,
        index: walk.index.clone(),
        data_files: walk.data_files.take().unwrap_or_default(),
    };
    let mut out: Vec<Expansion> = Vec::with_capacity(walk.open.len());
    for open in walk.open {
        if let Some(expansion) = facts.expansion(open, &mut texts) {
            out.push(expansion);
        }
    }
    if let Ok(mut shared) = TEXTS.get_or_init(|| Mutex::new(HashMap::new())).lock() {
        shared.extend(texts);
    }
    out
}

/// The facts of the crate that each record of a macro call reads.
struct Collect<'tcx> {
    tcx: TyCtxt<'tcx>,
    crate_name: String,
    env: Vec<(String, Option<String>)>,
    read: Vec<String>,
    /// The index in the list of records of each expansion with a record.
    index: HashMap<ExpnId, usize>,
    data_files: HashMap<u64, String>,
}

impl Collect<'_> {
    /// The record of one macro call. `None`: the expansion is not a macro or has no code. Adds
    /// the texts of the expressions of the code to `texts`.
    fn expansion(&self, mut open: Open, texts: &mut HashMap<SpanKey, Option<String>>) -> Option<Expansion> {
        let tcx = self.tcx;
        let data = open.expn.expn_data();
        let ExpnKind::Macro(kind, name) = data.kind else { return None };
        mark_hygiene(&mut open.nodes);
        // R60.2-12: a point of the graph in a macro of the standard library keeps the text of
        // the call, so the texts of its expansion are not kept.
        if !from_sysroot(tcx, data.macro_def_id) {
            for node in &open.nodes {
                visit_node(&mut Texts(texts), node);
            }
        }
        let form = match open.nodes.first() {
            Some(Node::Item(_)) => "items",
            Some(Node::Assoc(_)) => "assoc",
            Some(Node::Stmt(_)) => "stmts",
            Some(Node::Expr(_)) => "expr",
            Some(Node::Pat(_)) => "pat",
            Some(Node::Ty(_)) => "ty",
            None => return None,
        };
        let items = self.items(&open);
        let separator = if form == "items" || form == "assoc" { "\n\n" } else { "\n" };
        let text: Vec<String> = open.nodes.iter().map(print_node).collect();
        let text = stable_paths(&text.join(separator).replace("$crate", "crate"));
        let (placeless, context) = self.context_text(&open, &data, separator);
        // R65.1-3: the identity of the macro of the call, then of each macro of its chain.
        let def_text = definition(tcx, data.macro_def_id, data.def_site);
        let mut ids: Vec<String> = identity(tcx, data.macro_def_id, name, &def_text, data.def_site).into_iter().collect();
        for id in std::mem::take(&mut open.ids) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        let call_site = data.call_site;
        let outer = self.outer(call_site);
        let (at, via) = self.call_place(call_site, outer);
        let (file, r, line, col, end_line, end_col) = place(tcx, at);
        let call = clip(flat(&tcx.sess.source_map().span_to_snippet(call_site).unwrap_or_default()));
        Some(Expansion {
            file,
            r,
            line,
            col,
            end_line,
            end_col,
            outer,
            name: name.to_string(),
            kind: match kind {
                MacroKind::Bang => "bang",
                MacroKind::Attr => "attr",
                MacroKind::Derive => "derive",
            },
            def: def_text,
            form,
            container: if form == "assoc" { open.container.clone() } else { String::new() },
            call,
            text,
            items,
            uses: std::mem::take(&mut open.uses),
            module: open.module.clone(),
            via,
            reads: std::mem::take(&mut open.reads),
            placeless,
            context,
            ids,
        })
    }

    /// The full paths of the items that the code defines, and the header of each `impl`.
    fn items(&self, open: &Open) -> Vec<String> {
        let crate_name = &self.crate_name;
        let module = |name: &str| {
            if open.module.is_empty() {
                format!("{crate_name}::{name}")
            } else {
                format!("{crate_name}::{}::{name}", open.module)
            }
        };
        let mut items = Vec::new();
        for node in &open.nodes {
            match node {
                Node::Item(item) => match (&item.kind, item.kind.ident()) {
                    (rustc_ast::ItemKind::Impl(_), _) => items.push(header(item)),
                    (_, Some(ident)) => items.push(module(ident.as_str())),
                    _ => {}
                },
                Node::Assoc(item) => {
                    if let Some(ident) = item.kind.ident() {
                        items.push(module(&format!("{}::{ident}", open.self_ty)));
                    }
                }
                _ => {}
            }
        }
        items
    }

    /// R65.1-1: the text with a mark for each token of the context of the call, and the source
    /// of each mark. Two empty values if the code has no such token.
    fn context_text(&self, open: &Open, data: &ExpnData, separator: &str) -> (String, Vec<[String; 2]>) {
        let crate_name = &self.crate_name;
        let module = if open.module.is_empty() {
            crate_name.clone()
        } else {
            format!("{crate_name}::{}", open.module)
        };
        let mut origins = Origins {
            tcx: self.tcx,
            top: data.call_site.source_callsite(),
            module,
            env: self.env.clone(),
            read: self.read.clone(),
            data_files: self.data_files.clone(),
            bytes: None,
            context: Vec::new(),
        };
        let mut copy = open.nodes.clone();
        for node in &mut copy {
            mark_node(&mut origins, node);
        }
        if origins.context.is_empty() {
            return (String::new(), Vec::new());
        }
        let text: Vec<String> = copy.iter().map(print_node).collect();
        let context = origins
            .context
            .into_iter()
            .map(|[source, value]| [source, stable_paths(&value)])
            .collect();
        (stable_paths(&text.join(separator).replace("$crate", "crate")), context)
    }

    /// The expansion that has this call in its code: the nearest one with a record.
    fn outer(&self, call_site: Span) -> Option<usize> {
        let mut current = call_site;
        while current.from_expansion() {
            let parent = current.ctxt().outer_expn();
            if let Some(found) = self.index.get(&parent) {
                return Some(*found);
            }
            current = parent.expn_data().call_site;
        }
        None
    }

    /// The place of the record and the text `via`.
    ///
    /// R63.9-3: a call whose tokens come from an expansion with no record (a macro that a
    /// macro defines: `sum!(1, 2)` makes `make!{@inner …}`) is an outer call. Its place is
    /// the place of the call in a file that makes it (the call site in the source), and
    /// `via` has the text of that call. A call inside an expansion with a record keeps the
    /// place of its tokens.
    fn call_place(&self, call_site: Span, outer: Option<usize>) -> (Span, String) {
        if call_site.from_expansion() && outer.is_none() {
            let source = call_site.source_callsite();
            let via = clip(flat(&self.tcx.sess.source_map().span_to_snippet(source).unwrap_or_default()));
            (source, via)
        } else if call_site.from_expansion() {
            (call_site, String::new())
        } else {
            (call_site.source_callsite(), String::new())
        }
    }
}

/// The marks of the identifiers (R63.1-4): each name with two or more syntax contexts gets a
/// mark for each context after the first.
fn mark_hygiene(nodes: &mut [Node]) {
    let mut idents = Idents(Vec::new());
    for node in nodes.iter() {
        visit_node(&mut idents, node);
    }
    let mut contexts: HashMap<Symbol, Vec<SyntaxContext>> = HashMap::new();
    for (name, ctxt) in idents.0 {
        let list = contexts.entry(name).or_default();
        if !list.contains(&ctxt) {
            list.push(ctxt);
        }
    }
    let mut marks = HashMap::new();
    for (name, list) in contexts {
        let text = name.as_str();
        if list.len() < 2 || text.starts_with('\'') || rustc_span::Ident::with_dummy_span(name).is_reserved() || text.is_empty() {
            continue;
        }
        for (number, ctxt) in list.iter().enumerate().skip(1) {
            marks.insert((name, *ctxt), Symbol::intern(&format!("{text}\u{b7}{number}")));
        }
    }
    if !marks.is_empty() {
        let mut marks = Marks(marks);
        for node in nodes.iter_mut() {
            mark_node(&mut marks, node);
        }
    }
}

/// A text of at most 200 characters: a longer text ends with `…`.
fn clip(text: String) -> String {
    if text.chars().count() > 200 {
        text.chars().take(200).collect::<String>() + "…"
    } else {
        text
    }
}
