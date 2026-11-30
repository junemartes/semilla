//! [R117.1-1] The record of the expanded code of each macro call, with the origin and the chain
//! of each node (design 117).
//!
//! The driver writes this record at the end of the expansion of the crate, next to the front end
//! record, in two files: the index `<crate>.<kind>.<hash>.macros.json` and the code
//! `<crate>.<kind>.<hash>.macros.nodes`. A reader compares the digests of the index, and reads
//! the code only for a region whose digest differs. The compiler is the one source of each datum:
//!
//! - the text: the printer of the compiler prints each item of the expanded crate that has code
//!   of an expansion, with a mark before and after each node of that code (`marks.rs`); the text
//!   of a region is the marked text of its first node;
//! - the origin of a node: its span (a file and a byte range) and the relation of the span to
//!   the expansion of its syntax context: `a` the span has no expansion (a copy of source
//!   text, such as an argument of the call), `d` the span is inside the definition of the macro,
//!   `c` the span is inside the call site, `x` each other span;
//! - the chain: the expansion of the syntax context of the span, and the parent of each
//!   expansion (`ExpnData::parent`), up to the source;
//! - the definition of each macro: its kind, its def path, its crate, its place, and its
//!   identity (the digest of the source text of a `macro_rules!` macro of this crate, the digest
//!   of the tokens of a `macro_rules!` macro of another crate, else the hash of its crate).
//!
//! The index (`v` 1): `f` the files; `x` the expansions (`k` kind, `n` name, `d` definition, `c`
//! call site, `p` parent); `d` the definitions (`k`, `p` def path, `c` crate, `s` place, `i`
//! identity); `r` the regions (`x` expansion, `k` kind of the first node, `m` its mark, `o` the
//! mark of the region that has it, `h` digest of its tokens with no mark); `n` the definitions
//! that the names of the expanded code name (`p` def path, `n` name, `s` place); `u` each item that
//! the printer cannot print, with the cause; `l` the count of the names of an expansion outside
//! each region; `c` the name and the hash of each crate that the unit loads (a macro of another
//! crate is equal in two versions when its crate has one hash in the two); `us` the time of the
//! record in microseconds.
//!
//! The code: one JSON line for each region inside no other region: `m` its mark, `t` the marked
//! text, and `n` one row for each mark from `m` (the kind, the expansion of the region, the
//! expansion of the syntax context, the relation, the place, and for a name the target that the
//! resolver gives: an index in `n`, `-1` a local, `-2` a name of the type check).
//!
//! A failed write never fails the build. The record gives data only. It never decides a result.

mod cut;
mod marks;

use std::collections::HashMap;

use rustc_middle::ty::TyCtxt;
use rustc_span::def_id::DefId;
use rustc_span::hygiene::{ExpnData, ExpnKind, MacroKind};
use rustc_span::{ExpnId, Span};
use sha2::{Digest, Sha256};

/// The version of the format of the record.
const VERSION: u32 = 1;

/// A place: the index of the file, the start, and the end (bytes in the file).
type Place = (usize, u32, u32);

/// One row of the table of nodes: the kind, the expansion of the region, the expansion of the
/// syntax context, the relation of the span, the place, and for a name the target that the
/// resolver gives (the index of its definition in `n`, `-1` for a local, `-2` for a name whose
/// meaning only the type check gives).
type Row = (&'static str, usize, Option<usize>, &'static str, Option<Place>, Option<i64>);

/// [R119-9] One definition that a name of the expanded code names: its def path (with the
/// crate name first, as the front end record), its name, and its place.
#[derive(serde::Serialize)]
struct Named {
    p: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    n: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    s: Option<Place>,
}

/// One macro expansion.
#[derive(serde::Serialize)]
struct Expansion {
    /// `bang`, `attr`, `derive`, `pass` (a pass of the compiler: the prelude, the test harness),
    /// or `desugar`.
    k: &'static str,
    n: String,
    /// The index of the definition of the macro.
    d: Option<usize>,
    c: Option<Place>,
    /// The index of the expansion that has the call.
    p: Option<usize>,
}

/// One macro definition.
#[derive(serde::Serialize)]
struct Definition {
    /// `rules`, `proc`, or `builtin`.
    k: &'static str,
    p: String,
    c: String,
    s: Option<Place>,
    /// The identity: `text <digest>` or `crate <hash>`.
    i: String,
}

/// The code of one expansion that starts at one node.
#[derive(serde::Serialize)]
struct Region {
    x: usize,
    k: &'static str,
    m: usize,
    /// The mark of the first node of the region that has this region inside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    o: Option<usize>,
    h: String,
}

/// One line of the code file: the code of a region inside no other region. The text of a
/// region inside a region is the part of this text between its two marks.
#[derive(serde::Serialize)]
struct Code<'a> {
    m: usize,
    /// The marked text.
    t: &'a str,
    /// The row of each node of the text, from the mark `m`.
    n: &'a [Row],
}

#[derive(serde::Serialize)]
struct Record {
    v: u32,
    f: Vec<String>,
    x: Vec<Expansion>,
    d: Vec<Definition>,
    r: Vec<Region>,
    n: Vec<Named>,
    u: Vec<(Option<Place>, String)>,
    l: usize,
    c: Vec<(String, String)>,
    us: u128,
}

/// The tables of files, expansions, and definitions while the record grows.
struct Tables<'tcx> {
    tcx: TyCtxt<'tcx>,
    files: Vec<String>,
    file_index: HashMap<String, usize>,
    expansions: Vec<Expansion>,
    expansion_index: HashMap<ExpnId, usize>,
    definitions: Vec<Definition>,
    definition_index: HashMap<DefId, usize>,
    /// The source range of each definition.
    ranges: Vec<Span>,
}

/// The kind word and the name of an expansion.
fn kind(data: &ExpnData) -> (&'static str, String) {
    match data.kind {
        ExpnKind::Macro(MacroKind::Bang, name) => ("bang", name.to_string()),
        ExpnKind::Macro(MacroKind::Attr, name) => ("attr", name.to_string()),
        ExpnKind::Macro(MacroKind::Derive, name) => ("derive", name.to_string()),
        ExpnKind::AstPass(pass) => ("pass", pass.descr().to_string()),
        ExpnKind::Desugaring(kind) => ("desugar", kind.descr().to_string()),
        ExpnKind::Root => ("root", String::new()),
    }
}

impl<'tcx> Tables<'tcx> {
    fn new(tcx: TyCtxt<'tcx>) -> Self {
        Tables {
            tcx,
            files: Vec::new(),
            file_index: HashMap::new(),
            expansions: Vec::new(),
            expansion_index: HashMap::new(),
            definitions: Vec::new(),
            definition_index: HashMap::new(),
            ranges: Vec::new(),
        }
    }

    /// The place of a span: a file of the workspace by its path from the workspace root, each
    /// other file by its name in the compiler.
    fn place(&mut self, span: Span) -> Option<Place> {
        if span.is_dummy() {
            return None;
        }
        let file = self.tcx.sess.source_map().lookup_source_file(span.lo());
        if !file.contains(span.hi()) || span.hi() < span.lo() {
            return None;
        }
        let local = match &file.name {
            rustc_span::FileName::Real(name) => name.local_path().map(crate::workspace_path),
            _ => None,
        };
        let path = local
            .filter(|path| !path.is_empty() && !std::path::Path::new(path).is_absolute())
            .unwrap_or_else(|| file.name.prefer_remapped_unconditionally().to_string());
        Some((
            self.file(path),
            file.original_relative_byte_pos(span.lo()).0,
            file.original_relative_byte_pos(span.hi()).0,
        ))
    }

    /// The index of a file in `f`.
    fn file(&mut self, path: String) -> usize {
        let next = self.files.len();
        let index = *self.file_index.entry(path.clone()).or_insert(next);
        if index == next {
            self.files.push(path);
        }
        index
    }

    /// [R119-9] The definitions of the names of the expanded code, with the places in `f`.
    fn named(&mut self, names: crate::names::Names) -> Vec<Named> {
        names
            .d
            .into_iter()
            .map(|def| {
                let s = def.s.and_then(|[file, start, end]| {
                    let path = names.f.get(usize::try_from(file).ok()?)?.clone();
                    Some((self.file(path), u32::try_from(start).ok()?, u32::try_from(end).ok()?))
                });
                Named { p: def.p, n: def.n, s }
            })
            .collect()
    }

    /// The index of an expansion, after the index of each expansion of its chain. `None`: the
    /// source.
    fn expansion(&mut self, expn: ExpnId) -> Option<usize> {
        if expn == ExpnId::root() {
            return None;
        }
        if let Some(index) = self.expansion_index.get(&expn) {
            return Some(*index);
        }
        let data = expn.expn_data();
        let parent = self.expansion(data.parent);
        let (k, n) = kind(&data);
        let d = data.macro_def_id.map(|def| self.definition(def, &data));
        let c = self.place(data.call_site);
        self.expansions.push(Expansion { k, n, d, c, p: parent });
        let index = self.expansions.len() - 1;
        self.expansion_index.insert(expn, index);
        Some(index)
    }

    /// The def path of a macro definition. The printer of the compiler asks for the self type
    /// of an impl on the path, and the self type needs the lowered tree, which does not exist at
    /// the end of the expansion. So a path of this crate with an impl has the form of the def
    /// path data (`{impl#0}::run::pick`), which needs no query of the type check.
    fn definition_path(&self, def: DefId) -> String {
        let path = self.tcx.def_path(def);
        if def.is_local() && path.data.iter().any(|part| part.data == rustc_hir::definitions::DefPathData::Impl) {
            return path.to_string_no_crate_verbose().trim_start_matches("::").to_string();
        }
        self.tcx.def_path_str(def)
    }

    /// The index of a macro definition.
    fn definition(&mut self, def: DefId, data: &ExpnData) -> usize {
        if let Some(index) = self.definition_index.get(&def) {
            return *index;
        }
        let name = match data.kind {
            ExpnKind::Macro(_, name) => name,
            _ => self.tcx.item_name(def),
        };
        // A macro of this crate is a `macro_rules!` macro: a crate cannot use its own proc
        // macros, and the attributes of a local item need the lowered tree, which does not
        // exist at the end of the expansion.
        let k = if def.is_local() {
            "rules"
        } else if crate::config::builtin_name(self.tcx, def, name).is_some() {
            "builtin"
        } else if crate::config::is_proc_macro(self.tcx, def) {
            "proc"
        } else {
            "rules"
        };
        let (range, i) = self.source(def, k, data.def_site);
        let entry = Definition {
            k,
            p: self.definition_path(def),
            c: self.tcx.crate_name(def.krate).to_string(),
            s: self.place(range),
            i,
        };
        self.definitions.push(entry);
        self.ranges.push(range);
        let index = self.definitions.len() - 1;
        self.definition_index.insert(def, index);
        index
    }

    /// The source range and the identity of a definition.
    ///
    /// - A `macro_rules!` macro of this crate: its span (the full definition) and the digest of
    ///   its source text.
    /// - A `macro_rules!` macro of another crate: the compiler gives only the head as its span
    ///   (`macro_rules! name`), so the range ends at the end of the body that the metadata of the
    ///   crate gives, and the identity is the digest of the tokens of the body.
    /// - A built-in macro and a proc macro: its span and the hash of its crate. The compiler has
    ///   no other identity of its code.
    fn source(&self, def: DefId, kind: &str, def_site: Span) -> (Span, String) {
        let digest = |text: &str| crate::cast::hex(&Sha256::digest(text.as_bytes())[..16]);
        if kind != "rules" {
            return (def_site, format!("crate {}", self.tcx.crate_hash(def.krate)));
        }
        if def.is_local() {
            let text = self.tcx.sess.source_map().span_to_snippet(def_site).unwrap_or_default();
            return (def_site, format!("text {}", digest(&text)));
        }
        match rustc_metadata::creader::CStore::from_tcx(self.tcx).load_macro_untracked(self.tcx, def) {
            rustc_metadata::creader::LoadedMacro::MacroDef { def: body, .. } => {
                let mut words = String::new();
                Words(&mut words).stream(&body.body.tokens);
                (def_site.to(body.body.dspan.entire()), format!("tokens {}", digest(&words)))
            }
            rustc_metadata::creader::LoadedMacro::ProcMacro(_) => (def_site, format!("crate {}", self.tcx.crate_hash(def.krate))),
        }
    }

    /// The row of a node.
    fn row(&mut self, node: &marks::Node, targets: &HashMap<rustc_span::Span, i64>) -> Row {
        let region = self.expansion(node.region).unwrap_or_default();
        let expn = node.span.ctxt().outer_expn();
        let context = self.expansion(expn);
        let relation = match context {
            None => "a",
            Some(index) => {
                let data = expn.expn_data();
                let range = self.expansions[index].d.map_or(data.def_site, |def| self.ranges[def]);
                if range.contains(node.span) {
                    "d"
                } else if data.call_site.contains(node.span) {
                    "c"
                } else {
                    "x"
                }
            }
        };
        let target = (node.kind == marks::Kind::Ident).then(|| targets.get(&node.span).copied()).flatten();
        (node.kind.code(), region, context, relation, self.place(node.span), target)
    }
}

/// The words of a token stream: the kind of each token (with its text), and each group with
/// its delimiter. The words have no span, so a moved definition has equal words.
struct Words<'a>(&'a mut String);

impl Words<'_> {
    fn stream(&mut self, stream: &rustc_ast::tokenstream::TokenStream) {
        stream.iter().for_each(|tree| self.tree(tree));
    }

    fn tree(&mut self, tree: &rustc_ast::tokenstream::TokenTree) {
        use std::fmt::Write as _;
        match tree {
            rustc_ast::tokenstream::TokenTree::Token(token, _) => {
                let _ = write!(self.0, "{:?} ", token.kind);
            }
            rustc_ast::tokenstream::TokenTree::Delimited(_, _, delimiter, inner) => {
                let _ = write!(self.0, "{delimiter:?}( ");
                self.stream(inner);
                self.0.push_str(") ");
            }
        }
    }
}

/// The record of a crate.
pub(crate) struct Origins<'tcx> {
    pub(crate) tcx: TyCtxt<'tcx>,
}

impl Origins<'_> {
    /// Writes the record next to the record file of the unit. A failure writes one line to the
    /// standard error, and the build goes on.
    pub(crate) fn write(&self, unit: &std::path::Path) {
        let index = unit.with_extension("macros.json");
        let code = unit.with_extension("macros.nodes");
        let texts = crate::guarded(|| self.texts()).ok_or("the driver cannot read the expanded code of the crate");
        let written = texts.and_then(|(index_text, code_text)| {
            crate::write_atomically(&code, &code_text)
                .and_then(|()| crate::write_atomically(&index, &index_text))
                .map_err(|_| "the driver cannot write the file")
        });
        if let Err(cause) = written {
            eprintln!("semilla-mir-driver: no macro record for {}: {cause}", index.display());
        }
    }

    /// The text of the index file and the text of the code file.
    fn texts(&self) -> (String, String) {
        let started = std::time::Instant::now();
        let (resolver, krate) = self.tcx.resolver_for_lowering();
        let (resolver, krate) = (resolver.borrow(), krate.borrow());
        let calls = marks::Calls::new();
        let has = |item: &rustc_ast::Item| marks::Expanded(&calls).has(item);
        let items: Vec<&rustc_ast::Item> = krate.items.iter().map(AsRef::as_ref).filter(|item| has(item)).collect();
        let (checked, refused) = crate::pretty::checked_crate(&krate, has);
        let marks = marks::Marks::new(&items, calls);
        let printed = checked.print(self.tcx, &marks);
        let walk = marks.walk.into_inner();
        let marked = cut::Marked::new(printed, walk.nodes.len());
        let (names, targets) = crate::frontnames::Paths::expanded(self.tcx, &resolver, &items);
        let mut tables = Tables::new(self.tcx);
        let rows: Vec<Row> = walk.nodes.iter().map(|node| tables.row(node, &targets)).collect();
        let n = tables.named(names);
        let (r, texts): (Vec<Region>, Vec<Option<(usize, String)>>) = walk
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.root)
            .filter_map(|(m, node)| {
                let (t, h) = marked.node(m)?;
                let region = Region {
                    x: rows[m].1,
                    k: node.kind.code(),
                    m,
                    o: node.outer,
                    h,
                };
                Some((region, node.outer.is_none().then_some((m, t))))
            })
            .unzip();
        let starts: Vec<(usize, String)> = texts.into_iter().flatten().collect();
        let ends = starts.iter().skip(1).map(|(m, _)| *m).chain([rows.len()]);
        let code: String = starts
            .iter()
            .zip(ends)
            .map(|((m, t), end)| crate::to_json(&Code { m: *m, t, n: &rows[*m..end] }) + "\n")
            .collect();
        let u = refused.into_iter().map(|(span, cause)| (tables.place(span), cause)).collect();
        let record = Record {
            v: VERSION,
            f: tables.files,
            x: tables.expansions,
            d: tables.definitions,
            r,
            n,
            u,
            l: walk.loose,
            c: self
                .tcx
                .crates(())
                .iter()
                .map(|krate| (self.tcx.crate_name(*krate).to_string(), self.tcx.crate_hash(*krate).to_string()))
                .collect(),
            us: started.elapsed().as_micros(),
        };
        (crate::to_json(&record), code)
    }
}
