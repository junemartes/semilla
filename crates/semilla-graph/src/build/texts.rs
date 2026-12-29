//! The text that a tap on a name shows: the signature with links to its types, and the comment.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use semilla_syntax::lang::{Docs, Lang};

use super::Flows;
use super::cards::Sources;
use super::moves::Move;
use super::project::MemberKind;
use super::row::{Class, Row, Side, Target};
use super::text::SourceText;
use crate::facts::Meaning;

/// The member of each type in a text.
type Types<'t> = HashMap<&'t str, usize>;

/// A text with links to the types in it.
trait Linked {
    /// Puts the member behind each name of a type: `&Place` is `&Place\x01 7 \x02` with no
    /// spaces.
    fn with_links(&self, types: &Types<'_>) -> String;
    /// The text with the name of each link and with no address: `[name](https://…)` is `name`.
    fn without_addresses(&self) -> String;
}

impl Linked for str {
    fn with_links(&self, types: &Types<'_>) -> String {
        let runs = self.runs().flat_map(|run| {
            let link = types.get(run).map(|member| format!("\x01{member}\x02"));
            [run.to_string(), link.unwrap_or_default()]
        });
        runs.collect()
    }

    fn without_addresses(&self) -> String {
        let mut rest = self;
        let links = std::iter::from_fn(|| {
            let (before, name, after) = rest.next_link()?;
            rest = after;
            Some([before, name])
        });
        let text: String = links.flatten().collect();
        text + rest
    }
}

/// The next link of a Markdown text.
trait MarkdownLink {
    /// The text before the link, the text of the link, and the text after it.
    fn next_link(&self) -> Option<(&str, &str, &str)>;
}

impl MarkdownLink for str {
    fn next_link(&self) -> Option<(&str, &str, &str)> {
        self.match_indices('[').find_map(|(at, _)| {
            let (name, after) = self[at + 1..].split_once(']')?;
            let address = after.strip_prefix("(http")?;
            let address = address.strip_prefix('s').unwrap_or(address).strip_prefix(':')?;
            let (_, after) = address.split_once(')')?;
            (!name.is_empty()).then_some((&self[..at], name, after))
        })
    }
}

/// The texts of the names of the page.
pub(super) struct NameTexts {
    /// The comment of a library name that has no comment in its own text, by the letter of the
    /// name (`g`: a member, `f`: a part) and its number.
    pub(super) notes: BTreeMap<String, String>,
    /// The signature of each member.
    pub(super) heads: BTreeMap<usize, String>,
    /// The signature of each part.
    pub(super) parts: Vec<String>,
}

impl<'a> Sources<'a, '_> {
    /// The most lines of the head of a function with no body.
    const HEAD: u32 = 12;

    /// The text with the type of each variable of a member.
    pub(super) fn variables(self, member: usize, rows: &[Row], moves: &[Move<'a>]) -> BTreeMap<u32, String> {
        let path = self.project.path(member);
        let ends = rows.iter().filter_map(|row| match row.class {
            Class::Move(number) => moves[number].0.iter().find(|end| end.side == Side::New && end.member == member),
            _ => None,
        });
        let rows = rows.iter().chain(ends.flat_map(|end| &end.rows));
        let variables: BTreeSet<u32> = rows
            .flat_map(|row| row.code.links())
            .filter_map(|(link, _)| match link.target {
                Target::Variable(number) => Some(number),
                _ => None,
            })
            .collect();
        variables.into_iter().map(|number| (number, self.variable(path, number))).collect()
    }

    fn variable(self, path: &str, number: u32) -> String {
        let Some(local) = self.names.local(path, number) else {
            return String::new();
        };
        let types = local.types.iter().filter_map(|home| {
            let member = self.names.lines.named(&home.place.path, &home.name, home.place.line)?;
            Some((home.name.as_str(), member))
        });
        // The name of the variable can be equal to the name of a type.
        let (name, text) = local.text.split_at(local.text.find(':').map_or(local.text.len(), |at| at + 1));
        name.to_string() + &text.with_links(&types.collect())
    }

    pub(super) fn texts(self, flows: &Flows) -> NameTexts {
        let mut heads = BTreeMap::new();
        self.names
            .defined
            .iter()
            .filter_map(|&symbol| Some((symbol, self.names.member(symbol)?)))
            .for_each(|(symbol, member)| {
                heads
                    .entry(member)
                    .or_insert_with(|| self.signature(symbol, &self.head_lines(member, flows)));
            });
        let parts = self.names.parts.iter().map(|part| {
            let place: Vec<(&str, u32)> = part.place.into_iter().collect();
            self.signature(part.symbol, &place)
        });
        NameTexts {
            notes: self.notes(),
            heads,
            parts: parts.collect(),
        }
    }

    /// The lines of the head of a function.
    fn head_lines(self, member: usize, flows: &Flows) -> Vec<(&'a str, u32)> {
        let path = self.project.path(member);
        let shown = &self.project.members[member];
        if shown.kind != MemberKind::Function || shown.line == 0 {
            return Vec::new();
        }
        let body = flows
            .new
            .get(path)
            .and_then(|flow| flow.functions.get(&shown.line))
            .map(|function| function.body.line);
        let last = body.unwrap_or_else(|| shown.lines[1].min(shown.line.saturating_add(Self::HEAD)));
        (shown.line..=last).map(|line| (path, line)).collect()
    }

    /// The signature of a symbol. The names on the lines of its definition give the types.
    fn signature(self, symbol: u32, lines: &[(&str, u32)]) -> String {
        let symbol = self.names.symbol(symbol);
        let words: HashSet<&str> = symbol.signature.runs().words().collect();
        let mut types = Types::new();
        lines
            .iter()
            .flat_map(|&(path, line)| self.types_on(path, line))
            .for_each(|(name, member)| {
                if words.contains(name) {
                    types.entry(name).or_insert(member);
                }
            });
        types.remove(symbol.id.last_word());
        symbol.signature.with_links(&types)
    }

    /// The names of a line that are not a function, with their members.
    fn types_on(self, path: &str, line: u32) -> impl Iterator<Item = (&'a str, usize)> {
        let text = self.trees.line(Side::New, path, line);
        self.names.uses.at(path, line).iter().filter_map(move |name| {
            let Meaning::Item(symbol) = name.meaning else { return None };
            let member = self.names.member(symbol)?;
            let is_type = self.project.members[member].kind != MemberKind::Function;
            let word = text?.get(name.first as usize..name.last as usize)?;
            is_type.then_some((word, member))
        })
    }

    /// The comments that the cards do not have: a method of an `impl` has the comment of the
    /// trait, and a name with no source text has only the comment.
    fn notes(self) -> BTreeMap<String, String> {
        let unlisted: HashSet<u32> = self.names.parts[self.names.first_unlisted..].iter().map(|part| part.symbol).collect();
        let docs = (0..)
            .zip(&self.names.facts.symbols)
            .filter_map(|(symbol, facts)| Some((symbol, facts.docs.as_deref()?)));
        docs.fold(BTreeMap::new(), |mut notes, (symbol, docs)| {
            match self.names.member(symbol).filter(|&member| self.project.in_library(member)) {
                Some(member) if !self.has_comment(member) => {
                    notes.entry(format!("g{member}")).or_insert_with(|| docs.without_addresses());
                }
                None if unlisted.contains(&symbol) => {
                    let part = self.names.part(symbol);
                    notes.extend(part.map(|part| (format!("f{part}"), docs.without_addresses())));
                }
                _ => {}
            }
            notes
        })
    }

    /// True when the text of a member starts with its comment.
    fn has_comment(self, member: usize) -> bool {
        let lang = Lang::of_path(self.project.path(member)).unwrap_or_default();
        let text = self.trees.member(self.project, member);
        let first = text.and_then(|text| text.0.first().map(|&(_, line)| line.trim_start()));
        first.is_some_and(|line| lang.is_doc(line) || lang.comments().docs == Docs::Plain && lang.is_comment(line))
    }
}

#[cfg(test)]
mod tests {
    use super::{Linked, Types};

    #[test]
    fn a_type_in_a_signature_has_its_member() {
        let types = Types::from([("Place", 7)]);
        assert_eq!(
            "fn at(place: &Place) -> Places".with_links(&types),
            "fn at(place: &Place\x017\x02) -> Places"
        );
    }

    #[test]
    fn a_link_of_a_comment_shows_only_its_name() {
        let text = "See [`a`](https://x.y/a) and [b], or [c](http://x/c).";
        assert_eq!(text.without_addresses(), "See `a` and [b], or c.");
    }
}
