//! The items and the words of one library file, from its syntax tree.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use semilla_syntax::rs::{AstNode, Edition, SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken, TextRange, ast};

use super::text::{Point, Text};
use super::{LibraryItem, Owner, Place};

/// One item that has a name.
#[derive(Clone, Debug)]
pub(super) struct Item {
    kind: SyntaxKind,
    name: String,
    /// The offset of the name.
    at: u32,
    range: TextRange,
    owner: Option<Owner>,
}

/// The syntax of a library file.
#[derive(Debug)]
pub(super) struct Syntax {
    pub(super) text: Text,
    /// The items in the order of their first byte. An item comes before the items in it.
    items: Vec<Item>,
    /// The place in `items` of the item whose name starts at an offset.
    names: HashMap<u32, usize>,
    /// The range of each identifier, in order.
    words: Vec<TextRange>,
}

/// The place of an item in [`Syntax`].
pub(super) type ItemNumber = usize;

/// The end of the symbol text of an item, in the SCIP format, or `None` for a node that is not an
/// item with a definition of its own.
fn suffix(kind: SyntaxKind) -> Option<&'static str> {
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
        let root = ast::SourceFile::parse(&text.text, Edition::Edition2021).syntax_node();
        let names = root.descendants().filter(|node| node.kind() == SyntaxKind::NAME);
        let items: Vec<Item> = names.filter_map(|name| Item::of(&name)).collect();
        let tokens = root.descendants_with_tokens().filter_map(SyntaxElement::into_token);
        let words = tokens.filter(|token| token.kind() == SyntaxKind::IDENT).map(|token| token.text_range());
        Ok(Syntax {
            names: items.iter().enumerate().map(|(number, item)| (item.at, number)).collect(),
            words: words.collect(),
            items,
            text,
        })
    }

    /// The offset of a place of this file.
    fn offset(&self, place: &Place) -> Option<u32> {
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

    /// The identifiers in an item: the first point, the last column, and the text of each one.
    pub(super) fn words(&self, item: ItemNumber) -> impl Iterator<Item = (Point, u32, &str)> {
        let range = self.items[item].range;
        let first = self.words.partition_point(|word| word.start() < range.start());
        let words = self.words[first..].iter().take_while(move |word| word.start() < range.end());
        words.map(|word| {
            let point = self.text.point(word.start().into());
            (point, point.column + u32::from(word.len()), &self.text.text[*word])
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
        let (start, end) = (item.range.start().into(), item.range.end().into());
        let line = |offset: u32| self.text.point(offset).line.checked_add(1).context("a line number is too large");
        Ok(LibraryItem {
            path: path.to_string(),
            kind: format!("{:?}", item.kind),
            name: item.name.clone(),
            lines: [line(start)?, line(item.at)?, line(end - 1)?],
            bytes: [start, end],
            owner: item.owner.clone(),
        })
    }
}

impl Item {
    /// The item that a name defines.
    fn of(name: &SyntaxNode) -> Option<Item> {
        let node = name.parent().filter(|node| suffix(node.kind()).is_some())?;
        let text = name.text().to_string();
        Some(Item {
            kind: node.kind(),
            name: text.strip_prefix("r#").unwrap_or(&text).to_string(),
            at: name.text_range().start().into(),
            range: node.text_range(),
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
