//! The items and the words of one file, from its syntax tree.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use semilla_syntax::rs::{AstNode, SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken, TextRange, ast};

use super::text::{Text, in_name, plain_name};
use super::{LibraryItem, Owner, Place};
use crate::tree::FileTree;

/// One item that has a name.
#[derive(Clone, Debug)]
pub(super) struct Item {
    kind: SyntaxKind,
    name: String,
    /// The offset of the name, after its `r#`.
    at: u32,
    range: TextRange,
    owner: Option<Owner>,
}

/// The syntax of a file.
#[derive(Debug)]
pub(super) struct Syntax {
    pub(super) text: Text,
    /// The items in the order of their first byte. An item comes before the items in it.
    items: Vec<Item>,
    /// The place in `items` of the item whose name starts at an offset.
    names: HashMap<u32, usize>,
    /// The range of each identifier and of each name of a package in a string, in order.
    words: Vec<TextRange>,
    /// True for a language whose types have the text of their methods. In Rust, an `impl` block is
    /// not a part of the type.
    has_methods: bool,
}

/// The place of an item in [`Syntax`].
pub(super) type ItemNumber = usize;

/// The end of the symbol text of an item, in the SCIP format, or `None` for a node that is not an
/// item with a definition of its own.
pub(super) fn suffix(kind: SyntaxKind) -> Option<&'static str> {
    match kind {
        SyntaxKind::FN => Some("()."),
        SyntaxKind::STRUCT | SyntaxKind::ENUM | SyntaxKind::UNION | SyntaxKind::TRAIT | SyntaxKind::TYPE_ALIAS => Some("#"),
        SyntaxKind::CONST | SyntaxKind::STATIC => Some("."),
        SyntaxKind::MACRO_RULES | SyntaxKind::MACRO_DEF => Some("!"),
        _ => None,
    }
}

impl Syntax {
    pub(super) fn read(path: &Path) -> Result<Syntax> {
        let text = Text::read(path)?;
        let tree = FileTree::parse(path, &text.text);
        Ok(Syntax::of(text, &tree))
    }

    /// The syntax of a text that has the tree `tree`.
    pub(super) fn of(text: Text, tree: &FileTree) -> Syntax {
        let names = tree.root.descendants().filter(|node| node.kind() == SyntaxKind::NAME);
        let items: Vec<Item> = names.filter_map(|name| Item::of(&name, tree)).collect();
        let packages = tree.packages().map(|(_, name)| name);
        let mut words: Vec<TextRange> = tree.words().map(|word| tree.range(word.text_range())).chain(packages).collect();
        words.sort_by_key(|word| word.start());
        Syntax {
            names: items.iter().enumerate().map(|(number, item)| (item.at, number)).collect(),
            words,
            items,
            text,
            has_methods: tree.lang.is_lowered(),
        }
    }

    /// The word at a place of this file.
    pub(super) fn word(&self, place: &Place) -> &str {
        let rest = self.text.after(place.into()).unwrap_or_default();
        rest.split(|letter| !in_name(letter)).next().unwrap_or_default()
    }

    /// The ranges of all identifiers, in the order of the text.
    pub(super) fn all_words(&self) -> &[TextRange] {
        &self.words
    }

    /// The offset of a place of this file.
    pub(super) fn offset(&self, place: &Place) -> Option<u32> {
        self.text.offset(place.into())
    }

    /// The innermost item that has a place.
    pub(super) fn around(&self, place: &Place) -> Option<ItemNumber> {
        let at = self.offset(place)?.into();
        let before = self.items.partition_point(|item| item.range.start() <= at);
        self.items[..before].iter().rposition(|item| item.range.contains(at))
    }

    /// True for the place of the name of an item.
    pub(super) fn is_name_of(&self, place: &Place, item: ItemNumber) -> bool {
        self.offset(place) == Some(self.items[item].at)
    }

    pub(super) fn is_function(&self, item: ItemNumber) -> bool {
        self.items[item].kind == SyntaxKind::FN
    }

    /// The end of the symbol text for the definition at a place. A place that is not the name of
    /// an item is a field, a variant, or a variable.
    pub(super) fn suffix(&self, place: &Place) -> &'static str {
        let item = self.offset(place).and_then(|at| self.names.get(&at));
        item.and_then(|item| suffix(self.items[*item].kind)).unwrap_or(".")
    }

    /// The ranges of the identifiers in an item. The methods of a type are items of their own.
    pub(super) fn words(&self, item: ItemNumber) -> impl Iterator<Item = TextRange> {
        let Item { range, .. } = self.items[item];
        let splits = self.has_methods && self.items[item].is_type();
        let inside = self.items[item + 1..].iter().take_while(move |other| other.range.end() <= range.end());
        let methods: Vec<TextRange> = inside
            .filter(|other| splits && other.kind == SyntaxKind::FN)
            .map(|other| other.range)
            .collect();
        let first = self.words.partition_point(|word| word.start() < range.start());
        let words = self.words[first..].iter().copied().take_while(move |word| word.start() < range.end());
        words.filter(move |word| {
            let before = methods.partition_point(|method| method.start() <= word.start());
            !methods[..before].iter().rev().any(|method| method.contains(word.start()))
        })
    }

    /// The type or the trait of a function, when this file has its definition.
    pub(super) fn owner(&self, item: ItemNumber) -> Option<ItemNumber> {
        let owner = &self.items[item].owner.as_ref()?.name;
        self.items.iter().position(|item| item.is_type() && item.name == *owner)
    }

    /// The item in the form of the facts.
    pub(super) fn library_item(&self, path: &str, item: ItemNumber) -> Result<LibraryItem> {
        let item = &self.items[item];
        let (start, end): (u32, u32) = (item.range.start().into(), item.range.end().into());
        let line = |offset: u32| self.text.point(offset).line.checked_add(1).context("a line number is too large");
        Ok(LibraryItem {
            path: path.to_string(),
            kind: format!("{:?}", item.kind),
            name: item.name.clone(),
            lines: [line(start)?, line(item.at)?, line(end - 1)?],
            owner: item.owner.clone(),
        })
    }
}

impl Item {
    /// The item that a name defines.
    fn of(name: &SyntaxNode, tree: &FileTree) -> Option<Item> {
        let node = name.parent().filter(|node| suffix(node.kind()).is_some())?;
        let text = name.text().to_string();
        let (skipped, plain) = plain_name(&text);
        Some(Item {
            kind: node.kind(),
            name: plain.to_string(),
            at: u32::from(tree.range(name.text_range()).start()) + skipped,
            range: tree.range(node.text_range()),
            owner: Owner::of(&node),
        })
    }

    fn is_type(&self) -> bool {
        matches!(self.kind, SyntaxKind::STRUCT | SyntaxKind::ENUM | SyntaxKind::UNION | SyntaxKind::TRAIT)
    }
}

impl Owner {
    /// The type or the trait that has an item. An item in the body of a function has no owner.
    fn of(node: &SyntaxNode) -> Option<Owner> {
        let above = node.ancestors().skip(1);
        let owner = above
            .into_iter()
            .find(|node| matches!(node.kind(), SyntaxKind::IMPL | SyntaxKind::TRAIT | SyntaxKind::FN))?;
        match owner.kind() {
            SyntaxKind::TRAIT => Owner::of_trait(&owner),
            SyntaxKind::IMPL => Owner::of_impl(&owner),
            _ => None,
        }
    }

    fn of_trait(node: &SyntaxNode) -> Option<Owner> {
        let name = node.children().find(|child| child.kind() == SyntaxKind::NAME)?;
        Some(Owner {
            kind: "trait".to_string(),
            name: name.text().to_string(),
            header: String::new(),
        })
    }

    /// The owner is the last part of the path of the type, with no type parameters.
    fn of_impl(node: &SyntaxNode) -> Option<Owner> {
        let of = node.children().filter(|child| ast::Type::can_cast(child.kind())).last()?;
        let text = of.text().to_string();
        let path = text.split('<').next().unwrap_or_default();
        let name = path.rsplit("::").next().unwrap_or_default().trim();
        let is_head = |token: &SyntaxToken| token.kind() == SyntaxKind::IMPL_KW;
        let first = node.children_with_tokens().filter_map(SyntaxElement::into_token).find(is_head)?;
        let body = node.children().find(|child| child.kind() == SyntaxKind::ASSOC_ITEM_LIST)?;
        let start = node.text_range().start();
        let header = node
            .text()
            .slice(first.text_range().start() - start..body.text_range().start() - start)
            .to_string();
        Some(Owner {
            kind: "impl".to_string(),
            name: if name.is_empty() { text.clone() } else { name.to_string() },
            header: header.split_whitespace().collect::<Vec<_>>().join(" "),
        })
    }
}
