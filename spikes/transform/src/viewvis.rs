//! The effective visibility of an element for the flags of the review view.
//!
//! - Each parent of a public element must be public: a module, a struct, an enum, a union, a
//!   trait. A function body ends the visibility.
//! - A `pub` item of an inherent impl block is public: it has the visibility of its type, and
//!   the view takes each type as public. An item of a trait impl has no visibility of its own.
//! - An item at the top level of a file is public when the file is `src/lib.rs` of a package,
//!   or when the parent file of its module has a `pub` line `mod NAME;` for the module and the
//!   parent file makes it public in the same way, or when the parent file re-exports the item
//!   (`pub use NAME::item`, `pub use NAME::{a, item}`, `pub use NAME::*`).
//! - Test code is never public: an item with the attribute `test` or `cfg(test)`, an item
//!   inside one, and the files under `tests/`, `benches/`, and `examples/`.

use semilla_syntax::rs::SyntaxKind;

use crate::pairs::At;
use crate::viewflags::Flags;

/// How far the public visibility of an element reaches in its file.
enum Reach {
    /// To the top level of the file, through the top item of this name.
    Top(String),
    /// To an inherent impl block.
    Impl,
    /// It is not public.
    No,
}

impl Flags<'_> {
    /// True if an element is public API.
    pub(crate) fn public(&self, at: &At, old: bool) -> bool {
        let test_file = at.0.split('/').any(|part| matches!(part, "tests" | "benches" | "examples"));
        match self.reach(at, old) {
            _ if test_file => false,
            Reach::Impl => true,
            Reach::Top(name) => self.exposes(&at.0, &name, old),
            Reach::No => false,
        }
    }

    /// How far the visibility of an element and of its parents reaches.
    fn reach(&self, (file, i): &At, old: bool) -> Reach {
        let els = self.els(old, file);
        let el = &els.list[*i];
        let parent_word = el.parent.map_or("", |p| els.list[p].label.split(' ').next().unwrap_or_default());
        let at = (file.clone(), *i);
        let own = match el.kind {
            SyntaxKind::VARIANT => true,
            SyntaxKind::RECORD_FIELD | SyntaxKind::TUPLE_FIELD => self.vis_pub(&at, old),
            _ if el.node.as_ref().is_some_and(crate::source::Source::is_item) => {
                parent_word == "trait" || self.vis_pub(&at, old) || self.attr_is(&at, old, |text| text == "#[macro_export]")
            }
            _ => false,
        };
        let test = self.attr_is(&at, old, |text| Flags::is_test_attr(text) || text == "#[cfg(test)]");
        match el.parent {
            _ if !own || test => Reach::No,
            None => Reach::Top(el.label.split(' ').nth(1).unwrap_or_default().to_string()),
            Some(p) if parent_word == "impl" => {
                let parent = (file.clone(), p);
                let inherent = !els.list[p].label.contains(" for ");
                if inherent && !self.attr_is(&parent, old, |text| text == "#[cfg(test)]") {
                    Reach::Impl
                } else {
                    Reach::No
                }
            }
            Some(p) if matches!(parent_word, "mod" | "struct" | "enum" | "union" | "trait") => self.reach(&(file.clone(), p), old),
            Some(_) => Reach::No,
        }
    }

    /// True if the visibility of an element is exactly `pub`.
    fn vis_pub(&self, (file, i): &At, old: bool) -> bool {
        let node = self.els(old, file).list[*i].node.as_ref();
        node.and_then(|node| node.children().find(|child| child.kind() == SyntaxKind::VISIBILITY))
            .is_some_and(|vis| vis.text() == "pub")
    }

    /// True if the top item `name` of a file is public outside the crate.
    fn exposes(&self, file: &str, name: &str, old: bool) -> bool {
        let Some((root, rest)) = file.rsplit_once("src/") else {
            return false;
        };
        if rest == "lib.rs" {
            return true;
        }
        let rest = rest.strip_suffix("/mod.rs").or_else(|| rest.strip_suffix(".rs")).unwrap_or(rest);
        let (dir, module) = rest.rsplit_once('/').unwrap_or(("", rest));
        let parents = if dir.is_empty() {
            vec![format!("{root}src/lib.rs")]
        } else {
            vec![format!("{root}src/{dir}.rs"), format!("{root}src/{dir}/mod.rs")]
        };
        let sides = if old { &self.pairs.old_els } else { &self.pairs.new_els };
        let Some(parent) = parents.into_iter().find(|parent| sides.contains_key(parent.as_str())) else {
            return false;
        };
        let els = &sides[parent.as_str()];
        let label = format!("mod {module}");
        let decl = els.list.iter().position(|el| el.label == label && el.parent.is_none());
        let through_mod = decl.is_some_and(|i| matches!(self.reach(&(parent.clone(), i), old), Reach::Top(_)));
        let reexport = (0..els.list.len()).any(|i| {
            let at = (parent.clone(), i);
            els.list[i].parent.is_none() && self.vis_pub(&at, old) && self.reexports(&at, old, (module, name))
        });
        (through_mod && self.exposes(&parent, module, old)) || (reexport && self.exposes(&parent, name, old))
    }

    /// True if a `use` item re-exports item `name` of module `module`.
    fn reexports(&self, (file, i): &At, old: bool, names: (&str, &str)) -> bool {
        let node = self.els(old, file).list[*i].node.as_ref();
        let tree = node.and_then(|node| node.children().find(|child| child.kind() == SyntaxKind::USE_TREE));
        let text = |tree: &semilla_syntax::rs::SyntaxNode| {
            let words = tree.text().to_string().split_whitespace().collect::<Vec<_>>().join(" ");
            [" ::", ":: ", " ,", ", ", "{ ", " {", " }", "} "]
                .iter()
                .fold(words, |text, gap| text.replace(gap, gap.trim()))
        };
        tree.is_some_and(|tree| Flags::tree_names(&text(&tree), names))
    }

    /// True if a use tree text (with no spaces around `::`, `,`, and braces) names `module::name`, `module::*`, or holds
    /// one of them in a group.
    fn tree_names(tree: &str, (module, name): (&str, &str)) -> bool {
        let tree = tree.trim_start_matches("::").trim_start_matches("crate::").trim_start_matches("self::");
        if let Some(group) = tree.strip_prefix('{').and_then(|tree| tree.strip_suffix('}')) {
            return Flags::split_group(group).iter().any(|part| Flags::tree_names(part, (module, name)));
        }
        let Some(rest) = tree.strip_prefix(module).and_then(|rest| rest.strip_prefix("::")) else {
            return false;
        };
        let first = |part: &str| {
            part.split("::")
                .next()
                .unwrap_or_default()
                .split(" as ")
                .next()
                .unwrap_or_default()
                .to_string()
        };
        match rest.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')) {
            Some(group) => Flags::split_group(group).iter().any(|part| part == "*" || first(part) == name),
            None => rest == "*" || first(rest) == name,
        }
    }

    /// The parts of a group of a use tree, split at the commas outside braces.
    fn split_group(group: &str) -> Vec<String> {
        let (mut parts, last, _) = group
            .chars()
            .fold((Vec::new(), String::new(), 0usize), |(mut parts, mut part, depth), c| {
                let depth = match c {
                    '{' => depth + 1,
                    '}' => depth - 1,
                    _ => depth,
                };
                if c == ',' && depth == 0 {
                    parts.push(std::mem::take(&mut part));
                } else {
                    part.push(c);
                }
                (parts, part, depth)
            });
        parts.push(last);
        parts
    }
}
