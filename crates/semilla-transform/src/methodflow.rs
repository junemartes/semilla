//! Full method graphs for a checked intent. The two sides use the same
//! statement numbers and the same token images as the source diff.

mod build;
mod calls;
mod declarations;
mod jumps;
mod modules;
mod overlay;
mod project;
mod statements;
mod syntax;

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::methodflow::{MethodGraph, MethodSite, ProjectFlow};
use semilla_syntax::lang::marks;
use semilla_syntax::rs::{AstNode, SyntaxKind, SyntaxNode, ast};

use crate::Verdict;
use crate::pairs::{Kind, Pairs};
use crate::source::Source;
use crate::trace::{Carry, Map, Prov};

type Span = (usize, usize);
type Owners = BTreeSet<usize>;

impl Verdict<'_> {
    /// Complete a review with the untouched files of the same two trees.
    pub fn index_project(&self, project: &mut ProjectFlow) {
        self.mapping.old.index_project(self.mapping.new, project);
    }

    /// Complete source graphs of the Rust methods touched by the mapping.
    /// No graph is available when the full replay fails.
    #[must_use]
    pub fn method_graphs(&self) -> Option<Vec<MethodGraph>> {
        if !self.accepted() {
            return None;
        }
        self.view().map(|view| view.pairs.method_graphs(None))
    }

    /// The edited graphs and the syntax of their unchanged neighbors in
    /// edited files. Files outside replay enter only the interactive review.
    #[must_use]
    pub fn review_graphs(&self) -> Option<(Vec<MethodGraph>, ProjectFlow)> {
        if !self.accepted() {
            return None;
        }
        let view = self.view()?;
        let mut project = ProjectFlow::default();
        let graphs = view.pairs.method_graphs(Some(&mut project));
        project.statement_files = view.statement_files(&graphs);
        project.moved_files = view.pairs.renames.clone();
        Some((graphs, project))
    }
}

struct Method<'a> {
    calls: calls::Calls,
    file: &'a str,
    src: &'a Source,
    map: Option<&'a Map>,
    old: bool,
    site: MethodSite,
    body: ast::Expr,
    anchor: usize,
    owners: Owners,
}

impl Method<'_> {
    fn in_file<'a>(file: &'a str, src: &'a Source, els: &'a crate::elems::Els, map: Option<&'a Map>, old: bool) -> impl Iterator<Item = Method<'a>> {
        els.list
            .iter()
            .enumerate()
            .filter_map(move |(id, el)| {
                let (anchor, body) = Method::code(src, el.node.as_ref()?)?;
                let range = (el.lo, el.hi);
                let mut owners = map.map_or_default(|trace| trace.flow_owners(file, src, old, range));
                if let Some(map) = map
                    && !old
                {
                    owners.extend(map.toks[file].0[el.lo..el.hi].iter().filter_map(|source| match source {
                        Prov::Old {
                            carry: Carry::Move(id) | Carry::Copy(id),
                            ..
                        } => Some(*id),
                        _ => None,
                    }));
                }
                let site = MethodSite {
                    callback: None,
                    item: id,
                    file: file.to_string(),
                    line: src.tokens.line(src.tokens.toks[anchor].start),
                    name: els.path(id),
                };
                Some(Method {
                    calls: calls::Calls::of(src, &body, anchor),
                    file,
                    src,
                    map,
                    old,
                    site,
                    body,
                    anchor,
                    owners,
                })
            })
            .flat_map(Method::contexts)
    }

    /// The anchor and the body of a function, or of the code of a module (see
    /// [`Source::module_code`]). A closure that is the value of a declaration is a function with
    /// the name of the declaration.
    fn code(src: &Source, node: &SyntaxNode) -> Option<(usize, ast::Expr)> {
        if let Some(function) = ast::Fn::cast(node.clone()) {
            return Some((src.fn_anchor(&function)?, function.body()?.into()));
        }
        let value = src.module_code(node)?;
        if let ast::Expr::ClosureExpr(closure) = &value {
            return Some((src.tok_range(&closure.param_list()?.syntax().clone().into()).0, closure.body()?));
        }
        Some((src.tok_range(&node.clone().into()).0, value))
    }

    /// The anchor of the function, or of the code of a module, that holds a nested body.
    fn owner(src: &Source, node: &SyntaxNode) -> Option<usize> {
        let holder = node
            .ancestors()
            .find(|node| node.kind() == SyntaxKind::FN || src.module_code(node).is_some())?;
        Some(Method::code(src, &holder)?.0)
    }

    fn function_braces(&self) -> Option<(usize, usize)> {
        let function = ast::Fn::cast(self.body.syntax().parent()?)?;
        let body = function.body()?.stmt_list()?;
        let opening = self.src.tok_range(&body.l_curly_token()?.into()).0;
        let closing = self.src.tok_range(&body.r_curly_token()?.into()).0;
        Some((opening, closing))
    }

    fn span(&self, node: &SyntaxNode) -> Span {
        self.src.tok_range(&node.clone().into())
    }

    fn owners(&self, range: Span) -> Owners {
        self.map.map_or_default(|map| map.flow_owners(self.file, self.src, self.old, range))
    }

    /// Closures and async blocks have their own entry and exit. Give a
    /// changed body its own graph without crossing a nested function.
    fn contexts(self) -> impl Iterator<Item = Self> {
        let nested = self
            .body
            .syntax()
            .descendants()
            .filter_map(|node| {
                let (anchor, kind, body) = match node.kind() {
                    SyntaxKind::CLOSURE_EXPR => {
                        let expression = ast::ClosureExpr::cast(node.clone())?;
                        (self.span(expression.param_list()?.syntax()).0, "closure", expression.body()?)
                    }
                    SyntaxKind::BLOCK_EXPR => {
                        let expression = ast::BlockExpr::cast(node.clone())?;
                        (self.src.tok_range(&expression.async_token()?.into()).0, "async block", expression.into())
                    }
                    _ => return None,
                };
                if Method::owner(self.src, &node)? != self.anchor {
                    return None;
                }
                // Several closures in one iterator chain can share a line.
                let start = self.src.tokens.toks[anchor].start;
                let prefix = &self.src.tokens.text[..start];
                let line = marks::strip(prefix.rsplit_once('\n').map_or(prefix, |(_, tail)| tail));
                let column = line.chars().count() + 1;
                let site = MethodSite {
                    callback: Some(anchor),
                    item: self.site.item,
                    file: self.file.to_string(),
                    line: self.line(anchor),
                    name: format!("{} > {kind} at column {column}", self.site.name),
                };
                Some(Self {
                    calls: calls::Calls::of(self.src, &body, anchor),
                    site,
                    anchor,
                    body,
                    owners: self.owners(self.span(&node)),
                    ..self
                })
            })
            .collect::<Vec<_>>();
        std::iter::once(self).chain(nested)
    }

    fn line(&self, index: usize) -> usize {
        self.src.tokens.line(self.src.tokens.toks[index].start)
    }
}

/// Each point owns the tokens of its label. An embedded decision owns its
/// own tokens, so an edit inside it does not mark the outer statement.
struct Point {
    label: semilla_core::methodflow::NodeLabel,
    spans: Vec<Span>,
    owners: Owners,
}

#[derive(Default)]
struct Graph {
    nodes: Vec<Point>,
    edges: Vec<(usize, usize, &'static str)>,
}

impl Pairs {
    fn methods(&self, old: bool) -> impl Iterator<Item = Method<'_>> {
        let map = &self.map;
        let (sources, other, elements) = if old {
            (&map.old, &map.new, &self.old_els)
        } else {
            (&map.new, &map.old, &self.new_els)
        };
        elements
            .iter()
            .filter(move |(file, _)| other.get(*file).is_none_or(|peer| peer.tokens.text != sources[*file].tokens.text))
            .flat_map(move |(file, els)| Method::in_file(file, &sources[file], els, Some(map), old))
    }

    /// The checked one-to-one item pair can survive a rewrite of the entire
    /// signature. Copies have a new body and keep the original method intact.
    fn method_pairs(&self) -> BTreeMap<(&str, usize), (&str, usize)> {
        self.records
            .iter()
            .filter(|record| record.kind != Kind::Copied)
            .filter_map(|record| {
                let ([(old, i)], [(new, j)]) = (record.old.as_slice(), record.new.as_slice()) else {
                    return None;
                };
                let left = &self.old_els[old].list[*i];
                let right = &self.new_els[new].list[*j];
                let anchor = |src: &Source, el: &crate::elems::El| {
                    let keyword = ast::Fn::cast(el.node.clone()?)?.fn_token()?;
                    Some(src.tok_range(&keyword.into()).0)
                };
                (left.kind == SyntaxKind::FN && right.kind == SyntaxKind::FN).then_some(())?;
                Some((
                    (old.as_str(), anchor(&self.map.old[old], left)?),
                    (new.as_str(), anchor(&self.map.new[new], right)?),
                ))
            })
            .collect()
    }

    /// A move can rewrite the fn token and split an item into several
    /// records. Require both braces to come from the same move of a body.
    fn moved_body(&self, method: &Method<'_>) -> Option<(&str, (usize, usize))> {
        let (open, close) = method.function_braces()?;
        let sources = &self.map.toks[method.file].0;
        let origin = |index: usize| match &sources[index] {
            Prov::Old {
                file,
                index,
                carry: Carry::Move(id),
            } => Some((file.as_str(), *index, id)),
            _ => None,
        };
        let (file, first, id) = origin(open)?;
        let (other, last, owner) = origin(close)?;
        (file == other && id == owner).then_some((file, (first, last)))
    }

    fn method_graphs(&self, mut project: Option<&mut ProjectFlow>) -> Vec<MethodGraph> {
        let links = self.method_pairs();
        let mut after: BTreeMap<_, _> = self.methods(false).map(|method| ((method.file, method.anchor), method)).collect();
        let moved: BTreeMap<_, _> = after.iter().filter_map(|(&key, method)| Some((self.moved_body(method)?, key))).collect();
        let mut functions = BTreeMap::new();
        let mut graphs = self
            .methods(true)
            .filter_map(|mut before| {
                let image = self.map.images[before.file].0[before.anchor]
                    .as_ref()
                    .map(|(file, i)| (file.as_str(), *i));
                let key = image
                    .or_else(|| links.get(&(before.file, before.anchor)).copied())
                    .or_else(|| moved.get(&(before.file, before.function_braces()?)).copied());
                let next = key.and_then(|key| after.remove(&key));
                if project.is_some()
                    && let Some(method) = &next
                    && before.function_braces().is_some()
                {
                    functions.insert((before.file.to_owned(), before.site.item), (method.file.to_owned(), method.site.item));
                }
                let sites = project.as_ref().map_or_default(|_| self.sites_in(&before, next.as_ref()));
                if let Some(after) = next.as_ref()
                    && before.owners.is_empty()
                    && after.owners.is_empty()
                {
                    if let Some(index) = &mut project {
                        let mut source = after.outline(Some(&before));
                        source.statements.extend(sites);
                        index.context.push(source);
                    }
                    return None;
                }
                before.owners.extend(sites);
                Graph::overlay(&self.map, Some(&before), next.as_ref(), project.is_some())
            })
            .collect::<Vec<_>>();
        graphs.extend(
            after
                .values()
                .filter_map(|method| Graph::overlay(&self.map, None, Some(method), project.is_some())),
        );
        if let Some(index) = project {
            index.items = self.declarations(&functions);
        }
        graphs
    }
}
