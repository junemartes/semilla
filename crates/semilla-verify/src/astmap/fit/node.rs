//! [R116-1] [R116-2] [R116-3] The fit of a closure on the nodes of the parser library (design
//! 116). A hole binds one node. Two nodes fit by their kind, their child nodes, and the tokens
//! that carry meaning. A path of a closure with the facade of a version fits a path of the code
//! when the two name one definition: the front end record of the compiler gives the definition
//! of the path of the closure, and the name record gives the definition of the path of the code.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ast::{HasGenericArgs, HasName};
use semilla_core::front::{FrontIndex, FrontState, Lookup};
use semilla_core::frontnames::{Early, EarlyNames};
use semilla_core::namerec::{NameIndex, Target};
use semilla_syntax::Workspace;
use semilla_syntax::rs::{self, AstNode, NodeOrToken, SyntaxElement, SyntaxKind, SyntaxNode, TextRange, TextSize, ast};
use semilla_syntax::tt::compare_text;

use super::Binds;
use super::near::meaning;
use crate::astmap::syntax::{RULE_FRONT, WAITS};
use crate::macros::{Made, Names};

/// [R116-3] The key of a binding that only a diagnosis fit makes: a path of the closure that
/// names another definition than the path of the code.
pub(super) const OTHER_DEFINITION: &str = "!definition";
/// [R112.2-1] The key of a binding that only a diagnosis fit makes: a name that waits for the
/// record of the compiler.
pub(super) const WAITING: &str = "!waits";

/// [R110.3-3] The key of a local in the bindings: no name of a hole starts with `'`.
fn local_key(name: &str) -> String {
    format!("'{name}")
}

/// A closure, or the body of a function, as a pattern: the nodes of its body (one expression,
/// or the statements of a block body in order), its holes (the parameters), and its locals (the
/// names that the body binds).
#[derive(Clone)]
pub(in crate::astmap) struct Pattern {
    parts: Vec<SyntaxNode>,
    holes: BTreeSet<String>,
    locals: BTreeSet<String>,
    /// [R129-1] The pattern of the statements inside an `unsafe` block that is the whole body
    /// of the closure: the block gives the closure the unsafe context of its site.
    pub(super) context: Option<Box<Pattern>>,
}

impl Pattern {
    /// [R110.3-1] The pattern of a closure of a statement: each parameter pattern `NAME`,
    /// `mut NAME`, `ref NAME`, or `ref mut NAME` is the hole `NAME`. `None`: the body is no
    /// expression of the parser.
    pub(in crate::astmap) fn closure(params: &[String], body: &str) -> Option<Pattern> {
        let holes = params.iter().filter_map(|param| Self::param_name(param)).collect();
        let body = rs::parse_expr(body)?;
        Some(Self::new(body.syntax(), holes).in_context(body.syntax()))
    }

    /// The pattern of the body of a function of a version, with each parameter as a hole.
    pub(in crate::astmap) fn function(code: &Code<'_>, item: &str) -> Option<Pattern> {
        let body = code.tree.items.get(item)?.body.as_ref()?;
        let block = code.at(item, body).nodes().into_iter().find_map(ast::BlockExpr::cast)?;
        let holes = block
            .syntax()
            .parent()
            .and_then(ast::Fn::cast)
            .and_then(|function| function.param_list())
            .map_or_default(|list| list.params().filter_map(|param| Self::bound_name(&param.pat()?)).collect());
        Some(Self::new(block.syntax(), holes))
    }

    /// [R110.3-2] A block body with no modifier and no label is the syntax of the closure: its
    /// statements are the parts of the pattern. Each other body is one part.
    fn new(body: &SyntaxNode, holes: BTreeSet<String>) -> Pattern {
        let parts = match ast::BlockExpr::cast(body.clone()) {
            Some(block) if block.modifier().is_none() && block.label().is_none() => block.stmt_list().map_or_default(|list| rs::statements(&list)),
            _ => vec![body.clone()],
        };
        Self::of_parts(parts, holes)
    }

    pub(super) fn of_parts(parts: Vec<SyntaxNode>, holes: BTreeSet<String>) -> Pattern {
        let locals = parts
            .iter()
            .flat_map(SyntaxNode::descendants)
            .filter_map(ast::IdentPat::cast)
            .filter_map(|pat| Some(pat.name()?.text().to_string()))
            .filter(|name| !holes.contains(name))
            .collect();
        Pattern {
            parts,
            holes,
            locals,
            context: None,
        }
    }

    pub(super) fn parts(&self) -> &[SyntaxNode] {
        &self.parts
    }

    /// [R110.3-1] The hole of the text of a parameter pattern.
    pub(in crate::astmap) fn param_name(text: &str) -> Option<String> {
        Self::bound_name(&rs::parse_pat(text)?)
    }

    fn bound_name(pat: &ast::Pat) -> Option<String> {
        match pat {
            ast::Pat::IdentPat(pat) => Some(pat.name()?.text().to_string()),
            _ => None,
        }
    }

    pub(in crate::astmap) fn holes(&self) -> &BTreeSet<String> {
        &self.holes
    }

    /// True when the pattern has a part that is no hole: a body of holes only fits each code.
    pub(in crate::astmap) fn shows_code(&self) -> bool {
        self.parts.iter().any(|part| self.hole(part).is_none())
    }

    /// The count of the statements of a pattern that fits a run of statements (two or more).
    pub(in crate::astmap) fn run_length(&self) -> Option<usize> {
        (self.parts.len() > 1).then_some(self.parts.len())
    }

    /// The name of a hole when the node is a path of one segment that names a hole.
    pub(super) fn hole(&self, node: &SyntaxNode) -> Option<String> {
        let path = match node.kind() {
            SyntaxKind::PATH_EXPR => ast::PathExpr::cast(node.clone())?.path()?,
            SyntaxKind::PATH_TYPE => ast::PathType::cast(node.clone())?.path()?,
            _ => return None,
        };
        single(&path).filter(|name| self.holes.contains(name))
    }
}

/// The name of a path of one segment with no generic arguments.
fn single(path: &ast::Path) -> Option<String> {
    (path.qualifier().is_none() && path.segment()?.generic_arg_list().is_none()).then_some(())?;
    Some(path.segment()?.name_ref()?.text().to_string())
}

/// The nodes of the parser at a node of the item tree.
pub(in crate::astmap) enum Found {
    /// The nodes with the byte range of the node (an expression statement and its expression
    /// with no `;` have one range).
    Nodes(Vec<SyntaxNode>),
    /// [R116-5] The node is inside the token tree of a macro call: the name of the macro.
    Macro(String),
}

impl Found {
    pub(in crate::astmap) fn nodes(self) -> Vec<SyntaxNode> {
        match self {
            Found::Nodes(nodes) => nodes,
            Found::Macro(_) => Vec::new(),
        }
    }
}

/// What a name means, by the record of the compiler.
pub(in crate::astmap) enum Named {
    Def(Definition),
    Local,
    /// The record of the version is not there: the cause, as the end of a sentence.
    Waits(String),
    Unknown,
}

/// A definition: its def path, and its place in the source (the file, the line of its start,
/// and its name) when the record has one.
pub(in crate::astmap) struct Definition {
    pub(in crate::astmap) path: String,
    place: Option<(String, usize, String)>,
}

impl Definition {
    /// The two records print the def path of an associated item in two forms, so the place
    /// decides when the paths differ.
    fn same(&self, other: &Definition) -> bool {
        self.path == other.path || (self.place.is_some() && self.place == other.place)
    }
}

/// The records of a version for the fit.
enum Records<'a> {
    Index(&'a FrontIndex, Meanings<'a>),
    /// The two records of the version are not both there: the cause, as the end of a sentence.
    /// The fit then waits; no other source gives a name.
    Waits(String),
}

/// The source of the meaning of a name of the code: the name record, or before it the names of
/// the front end record (R112.2-8).
enum Meanings<'a> {
    Full(&'a NameIndex),
    Early(&'a EarlyNames),
}

/// One version for the fit: its tree, its files parsed at the first use, and its records.
pub(in crate::astmap) struct Code<'a> {
    pub(in crate::astmap) tree: &'a Workspace,
    pub(super) side: usize,
    files: BTreeMap<&'a str, OnceCell<Option<SyntaxNode>>>,
    front: Option<Arc<FrontState>>,
    names: Option<Arc<NameIndex>>,
    /// The source tree of the version: the tree itself, or for a virtual crate of expanded code
    /// the tree of the version whose records the crate reads.
    source: &'a Workspace,
    /// [R119-5] [R119-9] For a virtual crate of expanded code: the source place of each copy of
    /// a name, and the target of each name that the record of the driver gives.
    copies: Option<&'a Names>,
}

impl<'a> Code<'a> {
    pub(in crate::astmap) fn new(tree: &'a Workspace, side: usize) -> Code<'a> {
        Code {
            tree,
            side,
            files: tree.rust_files.keys().map(|file| (file.as_str(), OnceCell::new())).collect(),
            front: tree.front.get(),
            names: tree.names.get(),
            source: tree,
            copies: None,
        }
    }

    /// [R119-5] The code of a virtual crate of expanded code of a version: the records of the
    /// compiler are the records of the source tree, and a name of the expanded code has the
    /// meaning of the source name that it copies. A name that the macro makes has the target that
    /// the resolver gives in the record of the driver (R119-9).
    pub(in crate::astmap) fn expanded(tree: &'a Workspace, side: usize, source: &'a Workspace, copies: &'a Names) -> Code<'a> {
        Code {
            front: source.front.get(),
            names: source.names.get(),
            source,
            copies: Some(copies),
            ..Code::new(tree, side)
        }
    }

    fn root(&self, file: &str) -> Option<SyntaxNode> {
        let cell = self.files.get(file)?;
        cell.get_or_init(|| {
            let edition = self.tree.editions.get(file).copied().unwrap_or(rs::Edition::Edition2021);
            let text = self.tree.rust_files.get(file)?;
            rs::parse_file(text, edition).ok().map(|parsed| parsed.syntax().clone())
        })
        .clone()
    }

    /// The nodes of the parser at a node of an item of this version.
    pub(in crate::astmap) fn at(&self, item: &str, node: &semilla_syntax::Node) -> Found {
        let empty = Found::Nodes(Vec::new());
        let Some(root) = self.tree.items.get(item).and_then(|found| self.root(&found.file)) else {
            return empty;
        };
        let (Ok(start), Ok(end)) = (TextSize::try_from(node.span.0), TextSize::try_from(node.span.1)) else {
            return empty;
        };
        let range = TextRange::new(start, end.max(start));
        if !root.text_range().contains_range(range) {
            return empty;
        }
        let lowest = match root.covering_element(range) {
            NodeOrToken::Node(found) => found,
            NodeOrToken::Token(token) => match token.parent() {
                Some(parent) => parent,
                None => return empty,
            },
        };
        if let Some(call) = lowest.ancestors().find_map(ast::MacroCall::cast).filter(|call| {
            call.token_tree()
                .is_some_and(|tree| tree.syntax().text_range().contains_range(range) && tree.syntax().text_range() != range)
        }) {
            return Found::Macro(call.path().map_or_else(String::new, |path| compare_text(path.syntax()).replace(' ', "")));
        }
        Found::Nodes(
            lowest
                .ancestors()
                .filter(|found| rs::code_range(found) == (node.span.0..node.span.1))
                .collect(),
        )
    }

    /// [R112.2-1] The cause when this version has no record of the compiler yet. `None`: the
    /// fit reads the records of the version.
    pub(in crate::astmap) fn waits(&self) -> Option<String> {
        match self.records() {
            Records::Waits(cause) => Some(cause),
            Records::Index(..) => None,
        }
    }

    fn records(&self) -> Records<'_> {
        let version = crate::astmap::version_words(self.side);
        let waits = || {
            Records::Waits(format!(
                "; {WAITS}: the name needs the record of the compiler for {version} ({RULE_FRONT})"
            ))
        };
        match (self.front.as_deref(), self.names.as_deref()) {
            (Some(FrontState::Index(front)), Some(names)) => Records::Index(front, Meanings::Full(names)),
            (Some(FrontState::Index(front)), None) => front
                .early
                .as_ref()
                .map_or_else(waits, |early| Records::Index(front, Meanings::Early(early))),
            (Some(FrontState::Gap(cause)), _) => Records::Waits(format!("; the compiler did not see the code of {version}: {cause} ({RULE_FRONT})")),
            (None | Some(FrontState::Waits), _) => waits(),
        }
    }

    /// [R116-3] The definition that a path of a closure names in this version (the path with no
    /// facade and no generic arguments), by the front end record.
    pub(super) fn written(&self, plain: &str) -> Named {
        match self.records() {
            Records::Index(front, _) => match front.resolve(plain) {
                Lookup::Item(item) => Named::Def(Definition {
                    path: item.path.clone(),
                    place: Some((item.file.clone(), item.line, item.name().to_string())),
                }),
                Lookup::Outside(path) => Named::Def(Definition { path, place: None }),
                // The front end record has no item for a variant or a field: the written path from
                // the crate root is then the def path that the name record prints for it.
                _ => Named::Def(Definition {
                    path: plain.to_string(),
                    place: None,
                }),
            },
            Records::Waits(cause) => Named::Waits(cause),
        }
    }

    /// [R116-3] What a name of the code means (the name at `range` in the file of `item`), by the
    /// name record.
    pub(in crate::astmap) fn resolved(&self, item: &str, range: TextRange) -> Named {
        match self.records() {
            Records::Index(_, names) => {
                let own = (usize::from(range.start()), usize::from(range.end()));
                let place = match self.copies {
                    Some(names) => match names.copies.get(&own) {
                        Some((file, start, end)) => Some((file.as_str(), *start, *end)),
                        // [R119-9] A name that the macro makes: the target of the record of the
                        // driver.
                        None => {
                            return names.made.get(&own).map_or(Named::Unknown, |made| match made {
                                Made::Local => Named::Local,
                                Made::Def(path, place) => Named::Def(Definition {
                                    path: path.clone(),
                                    place: place.clone(),
                                }),
                            });
                        }
                    },
                    None => self.tree.items.get(item).map(|found| (found.file.as_str(), own.0, own.1)),
                };
                let Some((file, start, end)) = place else {
                    return Named::Unknown;
                };
                let (index, meaning) = match names {
                    Meanings::Full(names) => (
                        names,
                        names
                            .targets_in(file, start, end)
                            .find(|(from, to, _)| (*from, *to) == (start, end))
                            .map_or(Early::None, |(_, _, target)| Early::Known(target)),
                    ),
                    Meanings::Early(early) => (&early.index, early.meaning(file, start, end)),
                };
                match meaning {
                    Early::Known(Target::Local) => Named::Local,
                    Early::Known(Target::Def(at)) => index.defs.get(at).map_or(Named::Unknown, |def| Named::Def(self.definition(def))),
                    Early::TypeCheck => Named::Waits(format!(
                        "; {WAITS}: the type check gives the meaning of the name, so it needs the name record of the compiler for {} ({RULE_FRONT})",
                        crate::astmap::version_words(self.side)
                    )),
                    Early::None => Named::Unknown,
                }
            }
            Records::Waits(cause) => Named::Waits(cause),
        }
    }

    fn definition(&self, def: &semilla_core::namerec::Def) -> Definition {
        let line = |file: &str, start: usize| Some(self.source.rust_files.get(file)?.get(..start)?.matches('\n').count() + 1);
        let place = def
            .file
            .as_ref()
            .zip(def.span)
            .and_then(|(file, (start, _))| Some((file.clone(), line(file, start)?, def.name.clone())));
        Definition {
            path: def.path.clone(),
            place,
        }
    }
}

/// The fit of one pattern in one item of one version.
pub(in crate::astmap) struct Matcher<'a> {
    pub(in crate::astmap) pattern: &'a Pattern,
    pub(in crate::astmap) code: &'a Code<'a>,
    pub(in crate::astmap) item: &'a str,
    /// True for the diagnosis of a statement with no site: a path that names another
    /// definition, or a name that waits for the record, fits with a note in the bindings.
    pub(in crate::astmap) lenient: bool,
}

impl Matcher<'_> {
    /// [R116-1] The bindings when a pattern of one part fits the node.
    pub(in crate::astmap) fn fit_node(&self, code: &SyntaxNode, binds: &Binds) -> Option<Binds> {
        let [part] = self.pattern.parts.as_slice() else {
            return None;
        };
        let mut next = binds.clone();
        self.node(part, code, &mut next).then_some(next)
    }

    /// [R110.3-2] The fits of a pattern of statements at the runs of the block of the statement
    /// `code` that hold it: the index of the first statement of each run and the bindings.
    pub(in crate::astmap) fn fit_runs(&self, code: &SyntaxNode, binds: &Binds) -> Vec<(usize, Binds)> {
        let Some(count) = self.pattern.run_length() else {
            return Vec::new();
        };
        let Some(list) = code.parent().and_then(ast::StmtList::cast) else {
            return Vec::new();
        };
        let statements = rs::statements(&list);
        let Some(at) = statements.iter().position(|statement| statement == code) else {
            return Vec::new();
        };
        (at.saturating_sub(count - 1)..=at)
            .filter(|first| first + count <= statements.len())
            .filter_map(|first| Some((first, self.fit_run(&statements[first..first + count], binds)?)))
            .collect()
    }

    fn fit_run(&self, run: &[SyntaxNode], binds: &Binds) -> Option<Binds> {
        let mut next = binds.clone();
        (run.len() == self.pattern.parts.len() && self.pattern.parts.iter().zip(run).all(|(part, node)| self.node(part, node, &mut next)))
            .then_some(next)
    }

    /// [R106.18-1] True when the pattern fits a node or a run of statements inside the node.
    pub(in crate::astmap) fn fits_in(&self, root: &SyntaxNode) -> bool {
        let none = Binds::new();
        let runs = |list: ast::StmtList| {
            self.pattern
                .run_length()
                .is_some_and(|count| rs::statements(&list).windows(count).any(|run| self.fit_run(run, &none).is_some()))
        };
        root.descendants()
            .any(|node| self.fit_node(&node, &none).is_some() || ast::StmtList::cast(node).is_some_and(runs))
    }

    /// The bindings of the first fit of a pattern of one part at a node inside the node.
    pub(in crate::astmap) fn first_inside(&self, root: &SyntaxNode) -> Option<Binds> {
        let none = Binds::new();
        root.descendants().find_map(|node| self.fit_node(&node, &none))
    }

    /// [R110.6-3] True when the pattern fits each statement of the block, in order.
    pub(in crate::astmap) fn fits_block(&self, block: &SyntaxNode) -> bool {
        self.fit_block(block, &Binds::new()).is_some()
    }

    /// [R110.3-2] The bindings when the pattern fits each statement of a block with no
    /// modifier and no label, in order: the block is the node of the run of its statements.
    pub(in crate::astmap) fn fit_block(&self, block: &SyntaxNode, binds: &Binds) -> Option<Binds> {
        let block = ast::BlockExpr::cast(block.clone()).filter(|block| block.modifier().is_none() && block.label().is_none())?;
        self.fit_run(&block.stmt_list().map_or_default(|list| rs::statements(&list)), binds)
    }

    fn node(&self, pat: &SyntaxNode, code: &SyntaxNode, binds: &mut Binds) -> bool {
        // [R116-2] The `;` of an expression statement is no difference: the statement fits the
        // expression of the other side.
        let statement = |node: &SyntaxNode| {
            ast::ExprStmt::cast(node.clone())
                .and_then(|stmt| stmt.expr())
                .map(|expr| expr.syntax().clone())
        };
        if pat.kind() != SyntaxKind::EXPR_STMT
            && let Some(expr) = statement(code)
        {
            return self.node(pat, &expr, binds);
        }
        if let Some(name) = self.pattern.hole(pat) {
            let kind = code.kind();
            return (ast::Expr::can_cast(kind) || ast::Type::can_cast(kind)) && bind(binds, name, &compare_text(code));
        }
        if pat.kind() != code.kind() {
            return statement(pat).is_some_and(|expr| self.node(&expr, code, binds));
        }
        match pat.kind() {
            SyntaxKind::PATH => self.path(pat, code, binds),
            SyntaxKind::IDENT_PAT => self.ident_pat(pat, code, binds),
            SyntaxKind::NAME_REF => self.name_ref(pat, code, binds),
            // [R116-5] The inside of a macro call is a token tree: it fits only an equal tree.
            SyntaxKind::TOKEN_TREE => compare_text(pat) == compare_text(code),
            _ => self.all(&elements(pat), &elements(code), binds),
        }
    }

    fn all(&self, own: &[SyntaxElement], other: &[SyntaxElement], binds: &mut Binds) -> bool {
        own.len() == other.len() && own.iter().zip(other).all(|pair| self.element(pair, binds))
    }

    fn element(&self, pair: (&SyntaxElement, &SyntaxElement), binds: &mut Binds) -> bool {
        match pair {
            (NodeOrToken::Node(pat), NodeOrToken::Node(code)) => self.node(pat, code, binds),
            (NodeOrToken::Token(pat), NodeOrToken::Token(code)) => pat.kind() == code.kind() && pat.text() == code.text(),
            _ => false,
        }
    }

    /// [R116-3] A path fits by its definition. A path of one segment that names a local of the
    /// pattern fits a local of the code. [R116-4] A path with no facade of a version (a name of
    /// the standard library, of a dependency, or of the prelude) fits by its text.
    fn path(&self, pat: &SyntaxNode, code: &SyntaxNode, binds: &mut Binds) -> bool {
        let (Some(own), Some(other)) = (ast::Path::cast(pat.clone()), ast::Path::cast(code.clone())) else {
            return false;
        };
        let range = other
            .segment()
            .and_then(|segment| segment.name_ref())
            .map(|name| name.syntax().text_range());
        let text = compare_text(code).replace(' ', "");
        let found = || range.map_or(Named::Unknown, |range| self.code.resolved(self.item, range));
        if let Some(name) = single(&own).filter(|name| self.pattern.locals.contains(name)) {
            return match (single(&other), found()) {
                (Some(code_name), Named::Local) => self.local(binds, &name, &code_name),
                (Some(_), Named::Waits(cause)) => self.note(binds, WAITING, format!("the fit needs the meaning of the name `{text}`{cause}")),
                _ => false,
            };
        }
        let own_text = compare_text(pat).replace(' ', "");
        let Some(written) = own_text.strip_prefix(crate::astmap::facade(self.code.side)) else {
            // [R116-4] A full path of the closure that the name record prints for the definition
            // of the code (`core::hint::unreachable_unchecked` for `hint::unreachable_unchecked`)
            // names that definition.
            let full = crate::astmap::no_args(&own_text);
            return compare_text(pat) == compare_text(code) || matches!(found(), Named::Def(right) if right.path == full);
        };
        let wanted = self.code.written(&crate::astmap::no_args(written));
        match (wanted, found()) {
            (Named::Def(left), Named::Def(right)) if left.same(&right) => self.generic_args(&own, &other, binds),
            (Named::Waits(cause), _) | (_, Named::Waits(cause)) => {
                self.note(binds, WAITING, format!("the fit needs the definition of `{own_text}`{cause}"))
            }
            (Named::Def(left), Named::Def(right)) => self.note(
                binds,
                OTHER_DEFINITION,
                format!("the code names `{}`, the fact names `{}`", right.path, left.path),
            ),
            (Named::Unknown, Named::Def(right)) => self.note(
                binds,
                OTHER_DEFINITION,
                format!("the code names `{}`, and the record of the compiler has no item `{written}`", right.path),
            ),
            _ => false,
        }
    }

    /// [R116-4] A method name or a field name of the code fits a name of the closure with an
    /// equal text (row S7) only when the record of the compiler gives the meaning of the name of
    /// the code. The type check gives that meaning, so before the record the name waits for the
    /// front end: no text compare answers in place of the compiler.
    fn name_ref(&self, pat: &SyntaxNode, code: &SyntaxNode, binds: &mut Binds) -> bool {
        let text = compare_text(code);
        compare_text(pat) == text
            && match self.code.resolved(self.item, code.text_range()) {
                Named::Waits(cause) => self.note(binds, WAITING, format!("the fit needs the meaning of the name `{text}`{cause}")),
                Named::Def(_) | Named::Local | Named::Unknown => true,
            }
    }

    /// A note of the diagnosis: in the diagnosis the node fits, with the note; else it does not.
    fn note(&self, binds: &mut Binds, key: &str, text: String) -> bool {
        if self.lenient {
            binds.entry(key.to_string()).or_insert(text);
        }
        self.lenient
    }

    /// The generic arguments of the last segment of two paths fit node by node.
    fn generic_args(&self, own: &ast::Path, other: &ast::Path, binds: &mut Binds) -> bool {
        let args = |path: &ast::Path| {
            path.segment()
                .and_then(|segment| segment.generic_arg_list())
                .map(|list| list.syntax().clone())
        };
        match (args(own), args(other)) {
            (Some(left), Some(right)) => self.node(&left, &right, binds),
            (None, None) => true,
            _ => false,
        }
    }

    /// [R110.3-3] A name that a pattern of the code binds fits a local of the pattern; a name of
    /// a constant or a unit variant there fits by its text (R116-4). The keywords `ref` and
    /// `mut` and a sub-pattern fit as nodes.
    fn ident_pat(&self, pat: &SyntaxNode, code: &SyntaxNode, binds: &mut Binds) -> bool {
        let (Some(own), Some(other)) = (ast::IdentPat::cast(pat.clone()), ast::IdentPat::cast(code.clone())) else {
            return false;
        };
        let (Some(own_name), Some(code_name)) = (own.name(), other.name()) else {
            return false;
        };
        let (own_text, code_text) = (own_name.text().to_string(), code_name.text().to_string());
        let name_fits = match self.code.resolved(self.item, code_name.syntax().text_range()) {
            Named::Local => self.local(binds, &own_text, &code_text),
            Named::Waits(cause) => self.note(binds, WAITING, format!("the fit needs the meaning of the name `{code_text}`{cause}")),
            Named::Def(_) | Named::Unknown => own_text == code_text,
        };
        let rest = |node: &SyntaxNode| {
            elements(node)
                .into_iter()
                .filter(|element| element.kind() != SyntaxKind::NAME)
                .collect::<Vec<_>>()
        };
        name_fits && self.all(&rest(pat), &rest(code), binds)
    }

    /// [R110.3-3] A local binds one name of the code, the same name at each use, and a name that
    /// no other local binds.
    fn local(&self, binds: &mut Binds, own: &str, code: &str) -> bool {
        let key = local_key(own);
        let taken = binds
            .iter()
            .any(|(other, value)| other.starts_with('\'') && *other != key && *value == code);
        !taken && self.pattern.locals.contains(own) && bind(binds, key, code)
    }
}

/// A value of a hole or a local: the first fit binds it, each next fit must be equal.
fn bind(binds: &mut Binds, name: String, value: &str) -> bool {
    *binds.entry(name).or_insert_with(|| value.to_string()) == value
}

/// [R116-2] The parts of a node that carry meaning: its child nodes and its tokens, with no
/// trivia and no separator. The parser gives each element of a list and each statement as a
/// node of its own, so a `,` or a `;` holds no fact that the nodes do not have.
fn elements(node: &SyntaxNode) -> Vec<SyntaxElement> {
    node.children_with_tokens().filter(|element| meaning(element.kind())).collect()
}

#[cfg(test)]
#[path = "node_tests.rs"]
mod tests;
