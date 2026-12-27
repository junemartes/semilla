//! Declaration paths and owners come from the same trees as the method overlay.
//! File-local element ids keep overloaded methods and same-line items distinct.

use super::{Kind, Owners, Pairs, Source};
use crate::elems::{El, Els};
use crate::pairs::At;
use crate::scope::ItemScope;
use crate::trace::{Carry, Prov};
use semilla_core::methodflow::{CallSite, FunctionSource, ItemSite, ProjectItem};
use semilla_core::view::Status;
use semilla_syntax::lang::marks;
use semilla_syntax::rs::{
    AstNode, SyntaxKind, SyntaxNode,
    ast::{self, HasName},
};
use std::collections::BTreeMap;

impl El {
    /// True for an item, a member, and a statement of a module that has code to run.
    fn declaration(&self, src: &Source) -> bool {
        ast::Item::can_cast(self.kind)
            || matches!(self.kind, SyntaxKind::RECORD_FIELD | SyntaxKind::TUPLE_FIELD | SyntaxKind::VARIANT)
            || self.node.as_ref().is_some_and(|node| src.module_code(node).is_some())
    }

    /// Keep module qualifiers but exclude arguments of the receiver and trait.
    fn type_path(ty: ast::Type) -> Option<String> {
        match ty {
            ast::Type::PathType(t) => Self::path(&t.path()?),
            ast::Type::RefType(t) => Self::type_path(t.ty()?),
            ast::Type::ParenType(t) => Self::type_path(t.ty()?),
            _ => None,
        }
    }

    fn path(path: &ast::Path) -> Option<String> {
        let segments = path.segments().map(|s| Some(s.name_ref()?.to_string())).collect::<Option<Vec<_>>>()?;
        Some(segments.join("::"))
    }

    fn imports(tree: &ast::UseTree, mut parts: Vec<String>) -> Vec<(String, String)> {
        if let Some(part) = tree.path().as_ref().and_then(Self::path) {
            parts.push(part);
        }
        if let Some(list) = tree.use_tree_list() {
            return list.use_trees().flat_map(|child| Self::imports(&child, parts.clone())).collect();
        }
        let Some(last) = parts.last() else { return Vec::new() };
        let name = tree
            .rename()
            .and_then(|r| r.name())
            .map_or_else(|| last.rsplit("::").next().unwrap_or_default().to_owned(), |n| n.to_string());
        vec![(name, parts.join("::"))]
    }

    fn call_site(node: &SyntaxNode, src: &Source, start: usize) -> Option<CallSite> {
        let own = src.lang.words().receivers;
        let (name, qualifier) = if let Some(method) = ast::MethodCallExpr::cast(node.clone()) {
            let receiver = method.receiver().map(|expr| expr.syntax().text().to_string());
            let qualifier = if receiver.is_some_and(|name| own.contains(&name.as_str())) {
                "Self"
            } else {
                "."
            };
            (method.name_ref()?, qualifier.to_owned())
        } else {
            let callee = ast::CallExpr::cast(node.clone())?.expr()?;
            let path = ast::PathExpr::cast(callee.syntax().clone())?.path()?;
            (
                path.segment()?.name_ref()?,
                path.qualifier().as_ref().and_then(Self::path).unwrap_or_default(),
            )
        };
        let offset = usize::from(name.syntax().text_range().start());
        Some(CallSite {
            name: name.to_string(),
            offset: src.tokens.file_offset(offset) - src.tokens.file_offset(start),
            line: src.tokens.line(offset),
            qualifier,
        })
    }

    /// Keep a single source listing per function, including its closures.
    /// A nested function owns its own call sites. Macro text is opaque. The code of a module
    /// (see [`Source::module_code`]) has a listing too.
    fn function(node: &SyntaxNode, src: &Source, start: usize) -> Option<FunctionSource> {
        let body = match ast::Fn::cast(node.clone()) {
            Some(function) => function.body()?.syntax().clone(),
            None => src.module_code(node)?.syntax().clone(),
        };
        let own = |child: &SyntaxNode| child.ancestors().find(|at| at == node || at.kind() == SyntaxKind::FN).as_ref() == Some(node);
        let mut calls = body
            .descendants()
            .filter(|child| matches!(child.kind(), SyntaxKind::CALL_EXPR | SyntaxKind::METHOD_CALL_EXPR))
            .filter(own)
            .filter_map(|child| Self::call_site(&child, src, start))
            .collect::<Vec<_>>();
        calls.sort_by_key(|call| call.offset);
        Some(FunctionSource {
            first: src.tokens.line(start),
            text: marks::strip(&node.text().to_string()).into_owned(),
            calls,
        })
    }

    fn site(&self, file: &str, src: &Source, id: usize, parent: Option<usize>) -> Option<ItemSite> {
        let node = self.node.as_ref()?;
        let implementation = ast::Impl::cast(node.clone());
        let target = implementation.as_ref().and_then(ast::Impl::self_ty).and_then(Self::type_path);
        let trait_path = implementation.as_ref().and_then(ast::Impl::trait_).and_then(Self::type_path);
        let imports = match ast::Use::cast(node.clone()) {
            Some(item) if !src.lang.is_lowered() => item.use_tree().map_or_else(Vec::new, |tree| Self::imports(&tree, Vec::new())),
            Some(item) => Source::module_imports(file, &item),
            None => Vec::new(),
        };
        let start = usize::from(node.text_range().start());
        let anchor = ast::Fn::cast(node.clone()).and_then(|function| src.fn_anchor(&function));
        let line = src.tokens.line(anchor.map_or(start, |at| src.tokens.toks[at].start));
        let kind = match self.kind {
            SyntaxKind::RECORD_FIELD | SyntaxKind::TUPLE_FIELD => "field".into(),
            SyntaxKind::MODULE => "mod".into(),
            SyntaxKind::TYPE_ALIAS => "type".into(),
            SyntaxKind::EXPR_STMT | SyntaxKind::LET_STMT => "stmt".into(),
            SyntaxKind::TRAIT => ItemScope::class_word(node).into(),
            other => format!("{other:?}").to_lowercase(),
        };
        let member = ast::RecordField::cast(node.clone())
            .and_then(|field| field.name())
            .or_else(|| ast::Variant::cast(node.clone()).and_then(|variant| variant.name()));
        let name = member.map_or_else(|| self.label.clone(), |name| format!("{kind} {name}"));
        Some(ItemSite {
            function: Self::function(node, src, start),
            id,
            parent,
            kind,
            file: file.to_string(),
            line,
            start: src.tokens.file_offset(start),
            end: src.tokens.line(src.tokens.toks[self.hi - 1].start),
            name,
            target,
            trait_path,
            bases: src.bases(node),
            imports,
        })
    }
}

impl Els {
    fn sites<'a>(&'a self, path: &'a str, src: &'a Source) -> impl Iterator<Item = ItemSite> + 'a {
        self.list
            .iter()
            .enumerate()
            .filter(|(_, el)| el.declaration(src))
            .filter_map(move |(i, el)| {
                let parent = std::iter::successors(el.parent, |id| self.list[*id].parent).find(|id| self.list[*id].declaration(src));
                el.site(path, src, i, parent)
            })
    }

    pub(super) fn unchanged_items(&self, file: &str, src: &Source) -> Vec<ProjectItem> {
        self.sites(file, src)
            .map(|site| ProjectItem {
                old: None,
                new: Some(site),
                status: Status::Same,
                statements: Vec::new(),
            })
            .collect()
    }
}

impl Pairs {
    fn item_sites(&self, old: bool) -> BTreeMap<At, ItemSite> {
        let (files, sources, other) = if old {
            (&self.old_els, &self.map.old, &self.map.new)
        } else {
            (&self.new_els, &self.map.new, &self.map.old)
        };
        files
            .iter()
            .filter(|(file, _)| other.get(*file).is_none_or(|peer| peer.tokens.text != sources[*file].tokens.text))
            .flat_map(|(file, els)| els.sites(file, &sources[file]).map(|site| ((site.file.clone(), site.id), site)))
            .collect()
    }

    /// A kept or moved parent can carry a whole subtree without individual
    /// records for its children. The first token identifies its image.
    fn carried_item(&self, at: &At) -> Option<At> {
        let original = &self.old_els[&at.0].list[at.1];
        let (file, tok) = self.map.images.get(&at.0)?.0[original.lo].as_ref()?;
        let els = &self.new_els[file];
        let index = std::iter::successors(els.at_tok(*tok), |id| els.list[*id].parent)
            .find(|id| els.list[*id].lo == *tok && els.list[*id].kind == original.kind)?;
        Some((file.clone(), index))
    }

    fn item_owners(&self, site: &ItemSite, old: bool) -> Owners {
        let file = &site.file;
        let (els, src) = if old {
            (&self.old_els[file], &self.map.old[file])
        } else {
            (&self.new_els[file], &self.map.new[file])
        };
        let el = &els.list[site.id];
        let mut ids = self.map.flow_owners(file, src, old, (el.lo, el.hi));
        if old {
            ids.extend(self.edit_sites(file, el.start, el.end));
        } else {
            ids.extend(self.map.toks[file].0[el.lo..el.hi].iter().filter_map(|origin| match origin {
                Prov::Old {
                    carry: Carry::Move(id) | Carry::Copy(id),
                    ..
                } => Some(*id),
                _ => None,
            }));
        }
        ids
    }

    fn declaration_pair(&self, before: ItemSite, next: Option<ItemSite>, kind: Option<Kind>) -> ProjectItem {
        let mut owners = self.item_owners(&before, true);
        owners.extend(self.file_moves.get(&before.file));
        let status = if let Some(after) = &next {
            owners.extend(self.item_owners(after, false));
            if before.file != after.file || kind == Some(Kind::Moved) {
                Status::Moved
            } else if kind == Some(Kind::Changed) || !owners.is_empty() {
                Status::Changed
            } else {
                Status::Same
            }
        } else {
            Status::Removed
        };
        ProjectItem {
            old: Some(before),
            new: next,
            status,
            statements: owners.into_iter().collect(),
        }
    }

    pub(super) fn declarations(&self, functions: &BTreeMap<At, At>) -> Vec<ProjectItem> {
        let links: BTreeMap<_, _> = self
            .records
            .iter()
            .filter(|r| r.kind != Kind::Copied)
            .filter_map(|r| {
                let ([a], [b]) = (r.old.as_slice(), r.new.as_slice()) else { return None };
                Some((a, (b, r.kind)))
            })
            .collect();
        let mut after = self.item_sites(false);
        let mut items = self
            .item_sites(true)
            .into_iter()
            .map(|(key, before)| {
                let link = links.get(&key);
                let image = functions
                    .get(&key)
                    .cloned()
                    .or_else(|| link.map(|(at, _)| (*at).clone()))
                    .or_else(|| self.carried_item(&key));
                let next = image.and_then(|id| after.remove(&id));
                self.declaration_pair(before, next, link.map(|(_, kind)| *kind))
            })
            .collect::<Vec<_>>();
        items.extend(after.into_values().map(|site| ProjectItem {
            statements: self.item_owners(&site, false).into_iter().collect(),
            old: None,
            new: Some(site),
            status: Status::Added,
        }));
        items
    }
}
