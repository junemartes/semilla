//! What each word of a file defines, from the syntax tree of the file.
//!
//! A server says where the definition of a name is. The syntax tree at that place says what the
//! definition is: an item, a field, a variable, or an import.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use semilla_syntax::lang::{Lang, Scopes, marks};
use semilla_syntax::rs::{AstNode, NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken, TextRange, ast};

use super::items::{Syntax, suffix};
use super::text::Text;
use crate::tree::FileTree;

/// What a word defines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Defined {
    /// An item, a field, or a variant, with the end of its symbol text: `Box#get().`.
    Item(String),
    /// A use of a field of the own object, with the end of its symbol text. The first value of a
    /// field can be its definition, and only the server knows which use that is.
    Field(String),
    /// A variable, a parameter, or a type parameter. Only its own file can use it.
    Variable,
    /// A name that an import gives to the file, with the text of the import.
    Import(String),
    /// A second name for a package that the import names in a string, with the text of the import.
    /// The server says about the word in the string if it knows the package.
    Alias(String),
}

/// The syntax of a file, and the definition at each word that is one.
pub(super) struct Outline {
    pub(super) syntax: Syntax,
    /// By the offset of the word.
    defined: HashMap<u32, Defined>,
    /// The offset of the name in each longer definition: in `self.name`, by the offset of `self`,
    /// and in the string of an import, by the offset of the string.
    inner: HashMap<u32, u32>,
}

/// The kinds of the nodes that hold an expression with no name of its own.
const NAMELESS: [SyntaxKind; 2] = [SyntaxKind::CLOSURE_EXPR, SyntaxKind::RECORD_EXPR];

impl Outline {
    pub(super) fn read(path: &Path) -> Result<Outline> {
        let text = Text::read(path)?;
        let tree = FileTree::parse(path, &text.text);
        let defined = tree.words().filter_map(|word| {
            let found = tree.defined(&word)?;
            Some((tree.range(word.text_range()).start().into(), found))
        });
        let packages = || tree.packages().map(|(string, name)| (string, name.start().into()));
        let imports = packages().filter_map(|(string, name)| Some((name, Defined::Import(string.parent()?.import()))));
        let start = |range: TextRange| tree.range(range).start().into();
        let fields = tree.root.descendants().filter_map(|node| {
            let name = node.children().last().filter(|_| node.kind() == SyntaxKind::FIELD_EXPR)?;
            Some((start(node.text_range()), start(name.text_range())))
        });
        let strings = packages().map(|(string, name)| (start(string.text_range()), name));
        Ok(Outline {
            inner: fields.chain(strings).collect(),
            defined: defined.chain(imports).collect(),
            syntax: Syntax::of(text, &tree),
        })
    }

    /// The offset of the name in the definition at an offset. A server can give the place of
    /// `self.name` for the field `name`, and the place of `"a/shop"` for the package `shop`.
    pub(super) fn name_at(&self, offset: u32) -> u32 {
        let name = self.inner.get(&offset).copied();
        name.filter(|name| matches!(self.defined(*name), Some(Defined::Field(_) | Defined::Import(_))))
            .unwrap_or(offset)
    }

    /// What the word at an offset defines.
    pub(super) fn defined(&self, offset: u32) -> Option<&Defined> {
        self.defined.get(&offset)
    }
}

impl FileTree {
    /// What a word defines, or `None` for a use.
    fn defined(&self, word: &SyntaxToken) -> Option<Defined> {
        let node = word.parent()?;
        let above = |kind: SyntaxKind| node.ancestors().find(|node| node.kind() == kind);
        if above(SyntaxKind::USE_TREE).is_some() {
            let define = if self.has_package(&node) { Defined::Alias } else { Defined::Import };
            return Some(define(node.import()));
        }
        let parent = node.parent()?;
        match (node.kind(), parent.kind()) {
            (SyntaxKind::NAME, _) => Some(self.named(&parent, word.text())),
            (SyntaxKind::NAME_REF, SyntaxKind::FIELD_EXPR) => parent.own_field(word.text(), self.lang),
            _ if above(SyntaxKind::TYPE_PARAM).is_some_and(|parameter| parameter.first_word().as_ref() == Some(word)) => Some(Defined::Variable),
            _ => None,
        }
    }

    /// True for a name in an import whose string also names the package.
    fn has_package(&self, name: &SyntaxNode) -> bool {
        let tree = name.ancestors().find(|node| node.kind() == SyntaxKind::USE_TREE);
        let tokens = tree.into_iter().flat_map(|tree| tree.descendants_with_tokens());
        let mut strings = tokens
            .filter_map(NodeOrToken::into_token)
            .filter(|token| token.kind() == SyntaxKind::STRING);
        strings.any(|string| self.lang.import_name(string.text()).is_some())
    }

    /// The definition of `name` at the node `parent`.
    fn named(&self, parent: &SyntaxNode, name: &str) -> Defined {
        let item = parent.end(self.lang).or_else(|| parent.is_member().then(|| ".".to_string()));
        if let Some(end) = item {
            let owners = parent.parent().map_or(Some(String::new()), |above| above.path(self.lang));
            let receiver = parent.receiver().unwrap_or_default();
            return owners.map_or(Defined::Variable, |owners| Defined::Item(format!("{owners}{receiver}{name}{end}")));
        }
        if self.is_in_scope(parent) {
            Defined::Variable
        } else {
            Defined::Item(format!("{name}."))
        }
    }

    /// True for a place whose names have a meaning only in a function or in a block.
    fn is_in_scope(&self, node: &SyntaxNode) -> bool {
        let blocks = matches!(self.lang.flow().scopes, Scopes::Block { .. });
        node.ancestors().any(|node| match node.kind() {
            SyntaxKind::FN | SyntaxKind::CLOSURE_EXPR | SyntaxKind::PARAM_LIST | SyntaxKind::TYPE_PARAM => true,
            SyntaxKind::BLOCK_EXPR => blocks,
            _ => false,
        })
    }
}

/// The questions about a node of the common tree of the languages.
trait Definition {
    /// True for a part of a type that has a name: a field, a variant, or a parameter of the type
    /// itself, as in `record Box(int size)`.
    fn is_member(&self) -> bool;
    /// The names of the items around the start of this node, from the outer one: `Box#get().`.
    /// `None` for a place in an expression with no name: no other file can name an item there, and
    /// two such items can have the same name.
    fn path(&self, lang: Lang) -> Option<String>;
    /// The end of the symbol text of an item. The end of a function has the types of its parameters
    /// in a language where two functions can have one name.
    fn end(&self, lang: Lang) -> Option<String>;
    /// The part of [`Definition::path`] that this node gives.
    fn step(&self, lang: Lang) -> Option<String>;
    /// The type of a method that is not in the text of its type: `Row#` for `func (r *Row) Total()`.
    fn receiver(&self) -> Option<String>;
    /// The types of the parameters of a function: `int,List<T>`.
    fn types(&self) -> Option<String>;
    /// The text of the import around this node. An import of a list that names its own package has
    /// the text that it has alone.
    fn import(&self) -> String;
    /// The field `name` of the class around a node, when the node is a field of the own object:
    /// `self.name` or `this.name`.
    fn own_field(&self, name: &str, lang: Lang) -> Option<Defined>;
    fn first_word(&self) -> Option<SyntaxToken>;
    /// The text with one space in the place of each white space.
    fn one_line(&self) -> String;
}

impl Definition for SyntaxNode {
    fn is_member(&self) -> bool {
        let above: Vec<SyntaxKind> = self.ancestors().skip(1).take(3).map(|node| node.kind()).collect();
        let is_part = matches!(above[..], [SyntaxKind::PARAM, SyntaxKind::PARAM_LIST, owner] if suffix(owner) == Some("#"));
        is_part || matches!(self.kind(), SyntaxKind::RECORD_FIELD | SyntaxKind::VARIANT)
    }

    fn path(&self, lang: Lang) -> Option<String> {
        let nameless = self.ancestors().find(|node| NAMELESS.contains(&node.kind()));
        // `const api = { get() {} }`: the name of the object is a part of the path.
        let has_name = |node: SyntaxNode| node.parent().is_some_and(|parent| suffix(parent.kind()) == Some("."));
        if !nameless.is_none_or(has_name) {
            return None;
        }
        let steps: Vec<String> = self.ancestors().filter_map(|node| node.step(lang)).collect();
        Some(steps.into_iter().rev().collect())
    }

    fn end(&self, lang: Lang) -> Option<String> {
        let types = || self.types().filter(|_| lang.has_overloads());
        match self.kind() {
            SyntaxKind::MODULE => Some("/".to_string()),
            SyntaxKind::FN => Some(format!("({}).", types().unwrap_or_default())),
            kind => suffix(kind).map(str::to_string),
        }
    }

    fn step(&self, lang: Lang) -> Option<String> {
        // A constant of an enum can have methods of its own.
        let constant = || (self.kind() == SyntaxKind::VARIANT).then(|| ".".to_string());
        let end = self.end(lang).or_else(constant)?;
        let name = self.children().find(|child| child.kind() == SyntaxKind::NAME)?;
        Some(format!("{}{}{end}", self.receiver().unwrap_or_default(), name.text()))
    }

    fn receiver(&self) -> Option<String> {
        let parameter = self.children().find(|child| child.kind() == SyntaxKind::SELF_PARAM)?;
        let owner = parameter.descendants().find(|node| node.kind() == SyntaxKind::PATH)?;
        Some(format!("{}#", owner.text()))
    }

    fn types(&self) -> Option<String> {
        let list = self.children().find(|child| child.kind() == SyntaxKind::PARAM_LIST)?;
        let types = list.children().filter_map(|parameter| {
            let kind = parameter.children().find(|child| ast::Type::can_cast(child.kind()))?;
            let is_list = parameter.children_with_tokens().any(|part| part.kind() == SyntaxKind::DOT3);
            Some(format!("{}{}", kind.one_line().replace(' ', ""), if is_list { "..." } else { "" }))
        });
        Some(types.collect::<Vec<_>>().join(","))
    }

    fn import(&self) -> String {
        let above = |kind: SyntaxKind| self.ancestors().filter(move |node| node.kind() == kind).last();
        let Some(import) = above(SyntaxKind::USE) else {
            return String::new();
        };
        let is_string = |part: NodeOrToken<SyntaxNode, SyntaxToken>| part.kind() == SyntaxKind::STRING;
        let is_full = |tree: &SyntaxNode| tree.descendants_with_tokens().any(is_string);
        match (above(SyntaxKind::USE_TREE).filter(is_full), import.first_token()) {
            (Some(tree), Some(word)) => format!("{} {}", word.text(), tree.one_line()),
            _ => import.one_line(),
        }
    }

    fn own_field(&self, name: &str, lang: Lang) -> Option<Defined> {
        let own = self.first_child()?.text().to_string();
        let class = self.ancestors().find(|node| suffix(node.kind()) == Some("#"))?;
        let is_own = matches!(own.as_str(), "self" | "this" | "cls");
        is_own.then(|| Some(Defined::Field(format!("{}{name}.", class.path(lang)?))))?
    }

    fn first_word(&self) -> Option<SyntaxToken> {
        self.descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .find(|token| token.kind() == SyntaxKind::IDENT)
    }

    fn one_line(&self) -> String {
        let text = self.text().to_string();
        marks::strip(&text).split_whitespace().collect::<Vec<_>>().join(" ")
    }
}
