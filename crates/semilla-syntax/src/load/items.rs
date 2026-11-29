//! The load of one item list: each item of a module gets its path and its record.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;

use super::{
    Declaration, ItemKind, Loader, Source, Text, Twins, attributes, both, const_name, declarations, has_attr, impl_methods, impl_owner, is_cfg_test,
    member_name, module_dir, name_of, other_name, plain_start, texts, vis_text, without_parts,
};
use crate::rs::{AstNode, ast, compare_opt};
use crate::tree;
use ast::{HasModuleItem, HasName};

/// The state of the load of one item list: the module, the counters of the names, and the
/// declarations in the inputs of the macro calls.
struct ListState<'a> {
    module: &'a str,
    source: &'a Source,
    dir: &'a Path,
    test: bool,
    twins: Twins,
    /// The number of the next macro call of each name (also `OWNER::NAME` in an `impl`).
    call_index: BTreeMap<String, usize>,
    use_index: usize,
    other_index: usize,
    /// Design 59, A-a: the `mod NAME;` lines in the inputs of the macro calls of the list,
    /// with the path of the call, in source order.
    declared: Vec<(Declaration, String)>,
}

impl Loader<'_> {
    pub(super) fn load_items(&mut self, items: &[ast::Item], module: &str, source: &Source, dir: &Path, test: bool) -> Result<()> {
        let mut list = ListState {
            module,
            source,
            dir,
            test,
            twins: Twins::new(items),
            call_index: BTreeMap::new(),
            use_index: 0,
            other_index: 0,
            declared: Vec::new(),
        };
        for item in items {
            self.load_item(&mut list, item)?;
        }
        self.load_declared(items, module, source, dir, test, list.declared)
    }

    fn load_item(&mut self, list: &mut ListState<'_>, item: &ast::Item) -> Result<()> {
        let (module, source, test) = (list.module, list.source, list.test);
        let attrs = attributes(item.syntax());
        match item {
            ast::Item::Module(item_mod) => self.load_module(list, item, item_mod, &attrs)?,
            ast::Item::Fn(item_fn) => {
                let path = format!("{module}::{}", list.twins.name(&name_of(item_fn)));
                let body = item_fn.body().map(|body| source.builder().block("body", &body));
                let is_test = test || has_attr(&attrs, "test");
                self.add(&path, ItemKind::Fn, item, &vis_text(item_fn), &attrs, body, Vec::new(), source, is_test);
                self.set_signature(source, item_fn);
            }
            ast::Item::Impl(item_impl) => self.load_impl(list, item, item_impl, &attrs),
            ast::Item::Struct(item_struct) => {
                let path = format!("{module}::{}", list.twins.name(&name_of(item_struct)));
                let members = both(self.add_fields(&path, item_struct.field_list(), source, test));
                self.add(&path, ItemKind::Struct, item, &vis_text(item_struct), &attrs, None, members, source, test);
            }
            ast::Item::Enum(item_enum) => self.load_enum(list, item, item_enum, &attrs),
            ast::Item::Trait(item_trait) if item_trait.eq_token().is_none() => self.load_trait(list, item, item_trait, &attrs),
            ast::Item::Const(item_const) => {
                let path = format!("{module}::{}", list.twins.name(&const_name(item_const)));
                self.add(
                    &path,
                    ItemKind::Const,
                    item,
                    &vis_text(item_const),
                    &attrs,
                    None,
                    Vec::new(),
                    source,
                    test,
                );
            }
            ast::Item::Static(item_static) => {
                let path = format!("{module}::{}", list.twins.name(&name_of(item_static)));
                self.add(
                    &path,
                    ItemKind::Static,
                    item,
                    &vis_text(item_static),
                    &attrs,
                    None,
                    Vec::new(),
                    source,
                    test,
                );
            }
            ast::Item::TypeAlias(item_type) => {
                let path = format!("{module}::{}", list.twins.name(&name_of(item_type)));
                self.add(&path, ItemKind::Type, item, &vis_text(item_type), &attrs, None, Vec::new(), source, test);
            }
            ast::Item::Use(item_use) => {
                let path = format!("{module}::use#{}", list.use_index);
                list.use_index += 1;
                self.add(&path, ItemKind::Use, item, &vis_text(item_use), &attrs, None, Vec::new(), source, test);
            }
            ast::Item::MacroRules(_) | ast::Item::MacroCall(_) => {
                let path = self.macro_path(list, item);
                self.add(&path, ItemKind::Macro, item, &Text::default(), &attrs, None, Vec::new(), source, test);
            }
            ast::Item::ExternBlock(block) => self.load_extern_block(list, item, block, &attrs),
            other => {
                // The name does not have a line number: a new line above the item must not
                // change its name.
                let name = if let Some(name) = other_name(other) {
                    list.twins.name(&name)
                } else {
                    list.other_index += 1;
                    format!("item#{}", list.other_index - 1)
                };
                // The docs and the attributes are parts of their own (design 56.2, rule
                // 2): the signature is the text after them.
                let signature = without_parts(other.syntax(), plain_start(other.syntax()), &[]);
                self.add_parts(
                    &format!("{module}::{name}"),
                    ItemKind::Other,
                    item.syntax(),
                    &Text::default(),
                    &attrs,
                    None,
                    Vec::new(),
                    source,
                    test,
                    signature,
                );
            }
        }
        Ok(())
    }

    /// A `mod` item: an inline module loads its items, a `mod NAME;` line loads its files.
    fn load_module(&mut self, list: &mut ListState<'_>, item: &ast::Item, item_mod: &ast::Module, attrs: &[super::Attr]) -> Result<()> {
        let (module, source, dir) = (list.module, list.source, list.dir);
        let name = name_of(item_mod);
        let path = format!("{module}::{}", list.twins.name(&name));
        let is_test = list.test || is_cfg_test(attrs);
        if let Some(content) = item_mod.item_list() {
            let content: Vec<ast::Item> = content.items().collect();
            self.load_items(&content, &path, source, &dir.join(&name), is_test)?;
        } else {
            // `#[path = "…"]` names the file (invariant I4: the syntax tree must read the
            // file that the compiler reads). Outside an inline module, the path is
            // relative to the folder of the current file. Inside an inline module, it
            // is relative to the folder of that module.
            // A `cfg_attr(COND, path = "…")` attribute names one more file (design
            // 37.3). The loader reads each file that exists, also if the condition
            // is off. With two files or more, each file is a twin module (`name#N`).
            let file = &source.rel;
            let base = if *dir == module_dir(&self.root.join(file)) {
                self.root.join(file).parent().map_or_default(Path::to_path_buf)
            } else {
                dir.to_path_buf()
            };
            let files = self.mod_files(attrs, &base, dir, &name);
            for (index, (found, by_attr)) in files.iter().enumerate() {
                let path = if files.len() > 1 { format!("{path}#{index}") } else { path.clone() };
                self.child(found, &path, is_test, *by_attr, None)?;
            }
        }
        self.add(&path, ItemKind::Mod, item, &vis_text(item_mod), attrs, None, Vec::new(), source, is_test);
        Ok(())
    }

    /// An `impl` block: each method is a function item, and each other member is an item with
    /// the path form of a method (design 56.2): a constant, a type, a macro call.
    fn load_impl(&mut self, list: &mut ListState<'_>, item: &ast::Item, item_impl: &ast::Impl, attrs: &[super::Attr]) {
        let (module, source, test) = (list.module, list.source, list.test);
        let owner = impl_owner(item_impl);
        for method in impl_methods(item_impl) {
            let path = format!("{module}::{}", list.twins.name(&format!("{owner}::{}", name_of(&method))));
            let body = method.body().map(|body| source.builder().block("body", &body));
            let method_attrs = attributes(method.syntax());
            let is_test = test || has_attr(&method_attrs, "test");
            let signature = texts(&tree::signature_tokens(&method));
            self.add_parts(
                &path,
                ItemKind::Fn,
                method.syntax(),
                &vis_text(&method),
                &method_attrs,
                body,
                Vec::new(),
                source,
                is_test,
                signature,
            );
            self.set_signature(source, &method);
        }
        let mut members = Vec::new();
        for member in item_impl.assoc_item_list().into_iter().flat_map(|list| list.assoc_items()) {
            match &member {
                ast::AssocItem::Fn(method) if method.body().is_some() => {
                    members.push(both(vec![format!("fn {}", name_of(method))]).remove(0));
                }
                other => {
                    let mut path_of = |call: bool, name: &str| {
                        if call {
                            let index = list.call_index.entry(format!("{owner}::{name}")).or_insert(0);
                            *index += 1;
                            format!("{module}::{owner}::{name}#{}", *index - 1)
                        } else {
                            format!("{module}::{}", list.twins.name(&format!("{owner}::{name}")))
                        }
                    };
                    members.push(self.add_member(other.syntax(), &mut path_of, source, test));
                }
            }
        }
        let path = format!("{module}::{}", list.twins.name(&format!("impl {owner}")));
        self.add(&path, ItemKind::Impl, item, &Text::default(), attrs, None, members, source, test);
    }

    /// An enum. The member list of an enum is the order of its variant names. Each variant is
    /// an item, and each variant field is an item.
    fn load_enum(&mut self, list: &mut ListState<'_>, item: &ast::Item, item_enum: &ast::Enum, attrs: &[super::Attr]) {
        let (module, source, test) = (list.module, list.source, list.test);
        let path = format!("{module}::{}", list.twins.name(&name_of(item_enum)));
        let variants: Vec<ast::Variant> = item_enum.variant_list().into_iter().flat_map(|list| list.variants()).collect();
        let mut variant_twins = Twins::from_names(variants.iter().map(name_of));
        for variant in &variants {
            let variant_path = format!("{path}::{}", variant_twins.name(&name_of(variant)));
            let fields = both(self.add_fields(&variant_path, variant.field_list(), source, test));
            // The header: the name, the kind of the fields, and the discriminant.
            let start = variant.name().map_or(0, |name| usize::from(name.syntax().text_range().start()));
            let header = without_parts(
                variant.syntax(),
                start,
                &variant.field_list().map(|list| list.syntax().clone()).into_iter().collect::<Vec<_>>(),
            );
            self.add_parts(
                &variant_path,
                ItemKind::Variant,
                variant.syntax(),
                &Text::default(),
                &attributes(variant.syntax()),
                None,
                fields,
                source,
                test,
                header,
            );
        }
        let members = both(variants.iter().map(name_of).collect());
        self.add(&path, ItemKind::Enum, item, &vis_text(item_enum), attrs, None, members, source, test);
    }

    /// A trait. A trait method is a function item: `shop::Price::label`. A default body gets
    /// statement edits, and its MIR name is the same path. The member list keeps the order of
    /// the methods and the other trait items as text.
    fn load_trait(&mut self, list: &mut ListState<'_>, item: &ast::Item, item_trait: &ast::Trait, attrs: &[super::Attr]) {
        let (module, source, test) = (list.module, list.source, list.test);
        let path = format!("{module}::{}", list.twins.name(&name_of(item_trait)));
        let trait_items: Vec<ast::AssocItem> = item_trait.assoc_item_list().into_iter().flat_map(|list| list.assoc_items()).collect();
        let mut method_twins = Twins::from_names(trait_items.iter().filter_map(|it| member_name(it.syntax())));
        let mut calls: BTreeMap<String, usize> = BTreeMap::new();
        let mut members = Vec::new();
        for trait_item in &trait_items {
            match trait_item {
                ast::AssocItem::Fn(method) => {
                    let method_path = format!("{path}::{}", method_twins.name(&name_of(method)));
                    let body = method.body().map(|block| source.builder().block("body", &block));
                    let method_attrs = attributes(method.syntax());
                    let is_test = test || has_attr(&method_attrs, "test");
                    let signature = texts(&tree::signature_tokens(method));
                    self.add_parts(
                        &method_path,
                        ItemKind::Fn,
                        method.syntax(),
                        &Text::default(),
                        &method_attrs,
                        body,
                        Vec::new(),
                        source,
                        is_test,
                        signature,
                    );
                    self.set_signature(source, method);
                    let name = format!("fn {}", name_of(method));
                    members.push((name.clone(), name));
                }
                // A constant, a type, and a macro call of a trait are items
                // (design 56.2).
                other => {
                    let mut path_of = |call: bool, name: &str| {
                        if call {
                            let index = calls.entry(name.to_string()).or_insert(0);
                            *index += 1;
                            format!("{path}::{name}#{}", *index - 1)
                        } else {
                            format!("{path}::{}", method_twins.name(name))
                        }
                    };
                    members.push(self.add_member(other.syntax(), &mut path_of, source, test));
                }
            }
        }
        self.add(&path, ItemKind::Trait, item, &vis_text(item_trait), attrs, None, members, source, test);
    }

    /// The path of a macro definition or a macro call. A definition keeps the plain name
    /// `name!`, with a twin suffix only if the module has two definitions of the name. A call
    /// always has a number: `name!#N`, in source order. So a new call at the end changes no
    /// other name. With two or more definitions, the numbers of the calls start after the
    /// numbers of the definitions. The `mod NAME;` lines in the input of a call go to
    /// `declared`.
    fn macro_path(&self, list: &mut ListState<'_>, item: &ast::Item) -> String {
        let module = list.module;
        match item {
            ast::Item::MacroRules(definition) => format!("{module}::{}", list.twins.name(&format!("{}!", name_of(definition)))),
            ast::Item::MacroCall(call) => {
                // The path of the call has no space (design 59): `crate::table!`.
                let name = format!("{}!", compare_opt(call.path().as_ref()).replace(' ', ""));
                let definitions = list.twins.count.get(&name).copied().filter(|count| *count >= 2).unwrap_or(0);
                let index = list.call_index.entry(name.clone()).or_insert(definitions);
                *index += 1;
                let path = format!("{module}::{name}#{}", *index - 1);
                if let Some(tree) = call.token_tree() {
                    let mut found = Vec::new();
                    declarations(tree.syntax(), &list.source.text, self.edition, &[], &mut found);
                    list.declared.extend(found.into_iter().map(|declaration| (declaration, path.clone())));
                }
                path
            }
            _ => unreachable!(),
        }
    }

    /// A block of foreign items (design 56.2): each member is an item with a path in the block.
    /// The signature of the block is its header.
    fn load_extern_block(&mut self, list: &mut ListState<'_>, item: &ast::Item, block: &ast::ExternBlock, attrs: &[super::Attr]) {
        let (module, source, test) = (list.module, list.source, list.test);
        let path = format!("{module}::{}", list.twins.name(&other_name(item).unwrap_or_default()));
        let extern_list = block.extern_item_list();
        let foreign: Vec<ast::ExternItem> = extern_list.iter().flat_map(ra_ap_syntax::ast::ExternItemList::extern_items).collect();
        let mut member_twins = Twins::from_names(foreign.iter().filter_map(|member| member_name(member.syntax())));
        let mut calls: BTreeMap<String, usize> = BTreeMap::new();
        let mut members = Vec::new();
        for member in &foreign {
            let mut path_of = |call: bool, name: &str| {
                if call {
                    let index = calls.entry(name.to_string()).or_insert(0);
                    *index += 1;
                    format!("{path}::{name}#{}", *index - 1)
                } else {
                    format!("{path}::{}", member_twins.name(name))
                }
            };
            members.push(self.add_member(member.syntax(), &mut path_of, source, test));
        }
        let header = without_parts(
            block.syntax(),
            plain_start(block.syntax()),
            &extern_list.map(|list| list.syntax().clone()).into_iter().collect::<Vec<_>>(),
        );
        self.add_parts(
            &path,
            ItemKind::Other,
            item.syntax(),
            &Text::default(),
            attrs,
            None,
            members,
            source,
            test,
            header,
        );
    }
}
