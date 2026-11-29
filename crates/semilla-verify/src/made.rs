//! The items that a macro call makes (batch 6b, part 2; design 34.2).
//!
//! The syntax tree does not expand a macro call, so the text of a call does not show the items
//! that it makes. The compiler gives each item of the expanded code with the place of the
//! outermost macro call. An item belongs to a call if its place is in the source range of the
//! call. The report then uses the rules of an item with no macro: the fact text lists the items,
//! the public API list has the reachable items, and the spotlight has an attribute that can
//! change the behavior, `unsafe` code, and an impl that the compiler calls with no call in the
//! text.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_syntax::{Item, ItemKind, Workspace};

mod calls;

pub(crate) use calls::apply;

/// One item of the expanded code, from the compiler.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct MadeItem {
    /// The file of the place, relative to the workspace root.
    pub file: String,
    /// The line (from 1) and the column (from 0, in characters) of the place: the start of the
    /// outermost macro call, or the start of the item for an item with no macro.
    pub line: usize,
    pub col: usize,
    /// The module path of the item in the crate (empty for the crate root).
    pub module: String,
    /// The source text of the item after the expansion.
    pub text: String,
    /// True if the item is a `#[test]` function.
    pub test: bool,
    /// True if a different crate can reach the item, by the compiler.
    pub public: bool,
    /// For an associated item that a macro call in an impl or a trait makes: the self type or
    /// the trait (batch 10c, R63.4-2). The label of the item has it: `pub fn Cart::total`.
    pub owner: String,
}

/// The expanded code of one tree, in each checked configuration.
#[derive(Clone, Debug, Default)]
pub struct Made {
    pub items: Vec<MadeItem>,
    /// The name of a body from a macro → the file, the line, and the column of the outermost
    /// macro call.
    pub sites: BTreeMap<String, (String, usize, usize)>,
}

/// One made item in the form of the report.
#[derive(Clone, Debug)]
struct Shown {
    /// The text for the list: `impl PartialEq for AsKebabCase<&str>`, or the name of a test.
    label: String,
    /// The identity of the item for the compare of the two trees: the module and the text.
    key: (String, String),
    public: bool,
    /// The attributes that can change the behavior (the rule of a new item).
    attributes: Vec<String>,
    /// True if the text has the word `unsafe`.
    has_unsafe: bool,
    /// The trait of an impl that the compiler calls with no call in the text.
    implicit: Option<String>,
}

/// The result of the pass for the later steps of the verifier.
#[derive(Default)]
pub(crate) struct Outcome {
    /// The facts whose text lists the made items already.
    pub listed: BTreeSet<usize>,
    /// The lines for the list of the public API changes.
    pub major: Vec<String>,
    pub minor: Vec<String>,
    /// The lines for the spotlight list of the step.
    pub spotlight: Vec<String>,
}

/// True for the item of a macro call (not a `macro_rules!` definition).
pub(crate) fn is_call(item: &Item) -> bool {
    item.kind == ItemKind::Macro && !crate::owners::is_macro_definition(item)
}

/// True if a place is in the source range of an item.
pub(crate) fn in_range(item: &Item, place: (&str, usize, usize)) -> bool {
    let (file, line, col) = place;
    if item.file != file || line < item.line_start || line > item.line_end {
        return false;
    }
    // A workspace from a stored snapshot has no columns: the lines decide.
    if item.col_start == 0 && item.col_end == 0 {
        return true;
    }
    (line > item.line_start || col >= item.col_start) && (line < item.line_end || col < item.col_end)
}

/// The text of a macro call for a fact: `same!(&str)`. The text is the tokens of the call
/// (design 57.2): the path, the `!`, the delimiters, and the full input. It is not a filter of
/// the source lines. The outer attributes and the docs of the call item are not in the text.
pub(crate) fn call_text(item: &Item) -> String {
    item.display.signature.clone()
}

/// The name of a macro definition: `same` for `m::same!` and for `m::same!#1`.///
/// The rule of the compiled mode for a call of a macro with the name of a standard macro
/// (R65.4-2): the expansion record names the definition of each call.
const STD_MACRO_RULE: &str =
    " (the macros of the standard prelude); the compiled mode reads the definition of each call from its expansion record (R65.2-1)";

/// The most call sites that the text of a standard macro name names one by one.
const STD_CALL_NAMES: usize = 6;

/// The text for a local macro with the name of a standard macro (design 38.7): " (it replaces
/// the standard macro `matches!` for each call in its scope: `a::f`, `a::g`)". The scope is
/// the module of the definition and its inner modules, after the definition in its own file.
/// A call with a path (`std::matches!`) is not in the list. An empty text for each other name.
fn std_macro_text(name: &str, definition: &Item, ws: &Workspace, added: bool) -> String {
    // R65.4-2: the shared list of the macros of the standard prelude decides it.
    if !semilla_core::names::is_std_macro(name) {
        return String::new();
    }
    let module = definition.path.rsplit_once("::").map_or("", |(module, _)| module);
    let calls = |source: &str| -> bool {
        let pattern = format!("{name}!");
        source.match_indices(&pattern).any(|(at, _)| {
            let before = source[..at].chars().last();
            !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ':')
        })
    };
    let mut sites: Vec<&str> = ws
        .items
        .values()
        .filter(|item| {
            item.crate_name == definition.crate_name && item.kind != ItemKind::Macro && item.kind != ItemKind::Mod && item.kind != ItemKind::Impl
        })
        .filter(|item| item.path.starts_with(&format!("{module}::")) && (item.file != definition.file || item.line_start > definition.line_end))
        .filter(|item| calls(&item.source))
        .map(|item| item.path.as_str())
        .collect();
    sites.sort_unstable();
    let count = sites.len();
    let mut names: Vec<String> = sites.iter().take(STD_CALL_NAMES).map(|site| format!("`{site}`")).collect();
    if count > STD_CALL_NAMES {
        names.push(format!("and {} more", count - STD_CALL_NAMES));
    }
    let list = if count == 0 {
        "no call in its scope".to_string()
    } else {
        format!("each call in its scope: {}", names.join(", "))
    };
    if added {
        format!(
            " (it replaces the standard macro `{name}!`; {list}; {}{STD_MACRO_RULE})",
            semilla_core::names::NAME_LIST
        )
    } else {
        format!(
            " (the standard macro `{name}!` is used again; {list}; {}{STD_MACRO_RULE})",
            semilla_core::names::NAME_LIST
        )
    }
}

fn definition_name(item: &Item) -> String {
    item.path.rsplit("::").next().unwrap_or("").split('!').next().unwrap_or("").to_string()
}

/// The text of a token stream with no space that a reader does not write.
fn tidy(tokens: &semilla_syntax::tt::TokenStream) -> String {
    let text = tokens.to_string();
    let word = |part: &str| part.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '\'');
    let word_end = |part: &str| part.chars().last().is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::new();
    let mut last = "";
    for part in text.split_whitespace() {
        let space = match (last, part) {
            ("", _) => false,
            ("," | "+" | "=" | "->" | ":", _) | (_, "+" | "=" | "->") => true,
            // `pub(crate)` has no space.
            ("pub", next) => !next.starts_with('('),
            ("for" | "as" | "dyn" | "mut" | "const" | "impl" | "where" | "in" | "unsafe", next) => next != "<" && next != "(",
            (before, next) => (word_end(before) || before == ">") && word(next),
        };
        if space {
            out.push(' ');
        }
        out.push_str(part);
        last = part;
    }
    out
}

/// Reads one made item from its expanded text. `None`: Semilla cannot read the text.
fn shown(item: &MadeItem) -> Option<Shown> {
    use ast::{HasName, HasVisibility};
    use semilla_syntax::rs::{AstNode, SyntaxNode, ast};
    use semilla_syntax::tt::TokenStream;
    // The compiler prints the crate of a macro as `$crate`.
    let text = item.text.replace("$crate", "crate");
    let parsed = semilla_syntax::rs::parse_item(&text)?;
    let vis = |vis: Option<ast::Visibility>| match vis {
        None => String::new(),
        Some(other) => format!("{} ", tidy(&TokenStream::from_node(other.syntax()))),
    };
    let name = |name: Option<ast::Name>| name.map_or_default(|name| name.text().to_string());
    let attrs_of = |node: &SyntaxNode| semilla_syntax::load::attribute_texts(node);
    let mut implicit = None;
    let mut inner_attrs: Vec<(String, String)> = Vec::new();
    let label = match &parsed {
        ast::Item::Fn(value) if item.test => name(value.name()),
        ast::Item::Fn(value) if !item.owner.is_empty() => format!("{}fn {}::{}", vis(value.visibility()), item.owner, name(value.name())),
        ast::Item::Fn(value) => format!("{}fn {}", vis(value.visibility()), name(value.name())),
        ast::Item::Impl(value) => impl_label(value, &mut implicit, &mut inner_attrs)?,
        ast::Item::Struct(value) => format!("{}struct {}", vis(value.visibility()), name(value.name())),
        ast::Item::Enum(value) => format!("{}enum {}", vis(value.visibility()), name(value.name())),
        ast::Item::Union(value) => format!("{}union {}", vis(value.visibility()), name(value.name())),
        ast::Item::Trait(value) => format!("{}trait {}", vis(value.visibility()), name(value.name())),
        ast::Item::TypeAlias(value) => format!("{}type {}", vis(value.visibility()), name(value.name())),
        ast::Item::Const(value) => format!(
            "{}const {}",
            vis(value.visibility()),
            value.name().map_or_else(|| "_".into(), |name| name.text().to_string())
        ),
        ast::Item::Static(value) => format!("{}static {}", vis(value.visibility()), name(value.name())),
        ast::Item::Module(value) => format!("{}mod {}", vis(value.visibility()), name(value.name())),
        ast::Item::Use(value) => format!(
            "{}use {}",
            vis(value.visibility()),
            tidy(&TokenStream::from_node(value.use_tree()?.syntax()))
        ),
        ast::Item::ExternCrate(value) => format!("extern crate {}", value.name_ref()?.text()),
        ast::Item::ExternBlock(value) => {
            let abi = value
                .abi()
                .and_then(|abi| abi.abi_string())
                .and_then(|text| text.value().ok().map(std::borrow::Cow::into_owned));
            format!("extern {} block", abi.unwrap_or_else(|| "C".into()))
        }
        ast::Item::MacroRules(value) => format!("macro_rules! {}", name(value.name())),
        _ => return None,
    };
    let attrs = attrs_of(parsed.syntax());
    // The impls of a derive have the attributes of the compiler. A derive is not in the
    // spotlight on an item with no macro, so it is not in the spotlight here.
    let derived = attrs.iter().any(|(path, _)| path == "automatically_derived");
    let texts: Vec<String> = if derived {
        Vec::new()
    } else {
        attrs.into_iter().chain(inner_attrs).map(|(_, text)| text).collect()
    };
    let attributes = if item.test { Vec::new() } else { crate::facts::new_attributes(&texts) };
    let has_unsafe = !derived && text.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == "unsafe");
    let label = match parsed {
        ast::Item::Fn(_) | ast::Item::Impl(_) => label,
        _ if !item.owner.is_empty() => match label.rsplit_once(' ') {
            Some((head, name)) => format!("{head} {}::{name}", item.owner),
            None => label,
        },
        _ => label,
    };
    let module = if item.owner.is_empty() {
        item.module.clone()
    } else {
        format!("{}::{}", item.module, item.owner)
    };
    Some(Shown {
        label,
        key: (module, item.text.clone()),
        public: item.public,
        attributes,
        has_unsafe,
        implicit,
    })
}

/// The label of a made impl: its header with no attribute and no item. It also gives the
/// implicit trait of the impl and the attributes of its functions and constants.
fn impl_label(value: &semilla_syntax::rs::ast::Impl, implicit: &mut Option<String>, inner_attrs: &mut Vec<(String, String)>) -> Option<String> {
    use semilla_syntax::rs::{AstNode, ast};
    if let Some(path) = value.trait_() {
        let last = path
            .syntax()
            .descendants()
            .filter_map(ast::NameRef::cast)
            .filter(|name| {
                name.syntax()
                    .ancestors()
                    .all(|ancestor| ancestor.kind() != semilla_syntax::rs::SyntaxKind::GENERIC_ARG_LIST)
            })
            .last();
        *implicit = last
            .map(|name| name.text().to_string())
            .filter(|name| semilla_core::names::is_implicit_trait(name));
    }
    inner_attrs.extend(
        value
            .assoc_item_list()
            .into_iter()
            .flat_map(|list| list.assoc_items())
            .flat_map(|inner| match inner {
                ast::AssocItem::Fn(inner) => semilla_syntax::load::attribute_texts(inner.syntax()),
                ast::AssocItem::Const(inner) => semilla_syntax::load::attribute_texts(inner.syntax()),
                _ => Vec::new(),
            }),
    );
    let mut skip: Vec<semilla_syntax::rs::TextRange> = value
        .syntax()
        .children()
        .filter(|child| {
            matches!(
                child.kind(),
                semilla_syntax::rs::SyntaxKind::ATTR | semilla_syntax::rs::SyntaxKind::DOC_COMMENT
            )
        })
        .map(|child| child.text_range())
        .collect();
    skip.extend(value.assoc_item_list().map(|list| list.syntax().text_range()));
    let header = semilla_syntax::tt::text_without(value.syntax(), &skip);
    Some(tidy(&header.parse().ok()?))
}

/// The items that a macro call makes, in the order of the place and then of the text (the same
/// order in each run). `None`: Semilla cannot list them.
fn items_of(call: &Item, made: Option<&Made>) -> Option<Vec<Shown>> {
    let made = made?;
    let mut found: Vec<&MadeItem> = made
        .items
        .iter()
        .filter(|item| in_range(call, (&item.file, item.line, item.col)))
        .collect();
    found.sort();
    let mut out: Vec<Shown> = Vec::new();
    for item in found {
        let shown = shown(item)?;
        // A unit of a different configuration can give the same item again.
        match out.iter_mut().find(|known| known.key == shown.key) {
            Some(known) => known.public |= shown.public,
            None => out.push(shown),
        }
    }
    Some(out)
}

/// The list of the made items for a fact text, with the word `makes` or `made`.
fn list_text(items: Option<&[Shown]>, word: &str) -> String {
    let Some(items) = items else {
        return format!("{word} items that Semilla cannot list");
    };
    let mut labels: Vec<&str> = Vec::new();
    for item in items {
        if !labels.contains(&item.label.as_str()) {
            labels.push(&item.label);
        }
    }
    if labels.is_empty() {
        return format!("{word} no item in the checked configurations");
    }
    let mut text = labels.iter().take(5).map(|label| format!("`{label}`")).collect::<Vec<_>>().join(", ");
    if labels.len() > 5 {
        let _ = write!(text, ", and {} more", labels.len() - 5);
    }
    format!("{word}: {text}")
}
