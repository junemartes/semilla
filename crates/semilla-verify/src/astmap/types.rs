//! [R106.20-1] The site of a stated pair of types in pass A (design 106): the statement
//! `#[relation]` (also `reshaped` of the method form) names the old type and the new type, and
//! its body gives the map of the fields. The syntax relates the changed nodes to the statement:
//! the declarations of the two types, and each node whose new code is its old code under the
//! map (a path of the type, a constructor, a pattern). A node that needs the type of an
//! expression (a field access on a value) is no part of the site: pass B gives it a label.
//! Pass A needs no compiled code. Pass B checks the pair; it changes no site.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Anchor, IntentFile};
use semilla_syntax::{Edit, ItemKind, Workspace};

use super::fit::{Tok, file_heads};
use super::moved::tokens_at;
use super::syntax::SyntaxClaims;

/// The old type of a pair: a type with a path, or a tuple (its element types as tokens).
enum Shape {
    Named(String),
    Tuple(Vec<Tok>),
}

/// One stated pair of types: the old type, the path of the new type, the names of the generic
/// parameters of the statement, and the old field of each new field (by the name or the
/// position). A new field with no plain old field (a computed value) has no map.
struct Pair {
    /// The intent file and the function of the statement.
    name: (String, String),
    old: Shape,
    new: String,
    generics: BTreeSet<String>,
    fields: BTreeMap<String, String>,
    /// The tokens of the body of the conversion.
    body: Vec<Tok>,
    /// [R134-5] A conversion from the new value to the old value (a view, R106.3-3): its site
    /// is the declarations of the two types only.
    view: bool,
}

/// [R106.20-1] The site of one stated pair of types in pass A.
pub(crate) struct TypeSite {
    /// The intent file and the function of the statement.
    pub(crate) name: (String, String),
    /// The path of the new type in the new tree.
    pub(crate) new: String,
    /// The indices of the nodes of the site in `edits` of the step (empty: the syntax relates no
    /// changed node to the two types), or the cause when the conversion does not fit the
    /// declaration of the new type.
    pub(crate) nodes: Result<BTreeSet<usize>, String>,
}

/// The path of a type with no version (`after::shop::Pos`: `shop::Pos`).
fn own_path(segments: &[String]) -> String {
    let skip = usize::from(segments.first().is_some_and(|first| matches!(first.as_str(), "before" | "after")));
    segments[skip..].join("::")
}

/// The last name of a path.
fn last_name(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// The parts of a list of tokens between the top commas.
fn parts(tokens: &[Tok]) -> Vec<&[Tok]> {
    tokens
        .split(|token| matches!(token, Tok::Word(mark) if mark == ","))
        .filter(|part| !part.is_empty())
        .collect()
}

/// The tokens of the parts with a comma between two parts.
fn joined(list: Vec<Vec<Tok>>) -> Vec<Tok> {
    let mut out = Vec::new();
    for (at, part) in list.into_iter().enumerate() {
        if at > 0 {
            out.push(Tok::Word(",".to_string()));
        }
        out.extend(part);
    }
    out
}

impl Pair {
    /// [R106.20-1] The pairs of types of the files, in the order of the statements. A
    /// conversion from the new value to the old value (a view, R106.3-3) has the declarations of
    /// the two types as its site (R134-5).
    /// The item tree resolves each type path to its definition; a type with no item (a `cfg`
    /// condition, a name through a macro) waits for pass B (R106.15-1).
    fn of_files(files: &[IntentFile], resolver: &SyntaxClaims<'_>) -> Vec<Result<Pair, (String, String)>> {
        let texts: Vec<String> = files
            .iter()
            .map(|file| {
                if semilla_intent::methods::is_method_form(&file.text) {
                    semilla_intent::methods::full_text(&file.path, &file.text)
                } else {
                    file.text.clone()
                }
            })
            .collect();
        files
            .iter()
            .flat_map(|file| file_heads(file).into_iter().map(|head| (file.path.clone(), head)))
            .filter(|(_, head)| head.conversion)
            .filter_map(|(file, head)| {
                let pair = texts.iter().find_map(|text| Self::of_text(text, &head.function))?;
                Some(Pair {
                    name: (file, head.function.clone()),
                    ..pair
                })
            })
            .map(|pair| pair.resolved(resolver))
            .collect()
    }

    /// The pair with the path of the definition of each type in its version (also behind a
    /// `cfg` condition, R110.2-1), or the name of the statement when the item tree does not
    /// resolve a type.
    fn resolved(self, resolver: &SyntaxClaims<'_>) -> Result<Pair, (String, String)> {
        let find = |path: String, side: usize| resolver.scope_items_of_each_configuration(&path).and_then(|items| items[side].clone());
        let Some(new) = find(format!("after::{}", self.new), 1) else {
            return Err(self.name);
        };
        let old = match &self.old {
            Shape::Named(path) => match find(format!("before::{path}"), 0) {
                Some(found) => Shape::Named(found),
                None => return Err(self.name),
            },
            Shape::Tuple(tuple) => Shape::Tuple(tuple.clone()),
        };
        Ok(Pair { old, new, ..self })
    }

    /// The pair of the conversion function `name` of a text: `fn NAME<G>(old: OLD) -> NEW { BODY }`.
    fn of_text(text: &str, name: &str) -> Option<Pair> {
        let start = [format!("fn {name}("), format!("fn {name}<")]
            .iter()
            .find_map(|head| text.find(head.as_str()))?;
        let tokens = Tok::list(&text[start..])?;
        let open = tokens.iter().position(|token| matches!(token, Tok::Group('(', _)))?;
        // A generic parameter: the name after `<` or `,` of the list after the function name.
        let generics: BTreeSet<String> = tokens[2..open]
            .windows(2)
            .filter_map(|pair| match pair {
                [Tok::Word(mark), Tok::Word(word)] if (mark == "<" || mark == ",") && word.starts_with(char::is_alphabetic) => Some(word.clone()),
                _ => None,
            })
            .collect();
        let Tok::Group(_, param) = &tokens[open] else { return None };
        let colon = param.iter().position(|token| matches!(token, Tok::Word(mark) if mark == ":"))?;
        let body = tokens[open..].iter().position(|token| matches!(token, Tok::Group('{', _)))? + open;
        let result = match &tokens[open + 1..body] {
            [Tok::Word(arrow), Tok::Path(segments), ..] if arrow == "->" => Some(segments),
            _ => None,
        }?;
        let version = |segments: &[String], name: &str| segments.first().is_some_and(|first| first == name);
        // [R134-5] A view: the parameter is the new type (or a reference to it), and the result
        // is the old type.
        let referenced = param[colon + 1..].iter().find_map(|token| match token {
            Tok::Path(segments) => Some(segments),
            _ => None,
        });
        if let Some(segments) = referenced.filter(|segments| version(segments, "after") && version(result, "before")) {
            return Some(Pair {
                name: (String::new(), name.to_string()),
                old: Shape::Named(own_path(result)),
                new: own_path(segments),
                generics,
                fields: BTreeMap::new(),
                body: Vec::new(),
                view: true,
            });
        }
        let old = match &param[colon + 1..] {
            [Tok::Group('(', inner)] => Shape::Tuple(inner.clone()),
            [Tok::Path(segments), ..] if version(segments, "before") => Shape::Named(own_path(segments)),
            _ => return None,
        };
        if !version(result, "after") {
            return None;
        }
        let new = own_path(result);
        let Tok::Group(_, inner) = &tokens[body] else { return None };
        let fields = Self::field_map(inner, &param[..colon]);
        Some(Pair {
            name: (String::new(), name.to_string()),
            old,
            new,
            generics,
            fields,
            body: inner.clone(),
            view: false,
        })
    }

    /// The old field of each new field of a constructor body (`Pos { row: old.line }`,
    /// `Bits(old.0, old.1)`): only a plain field of the parameter maps.
    fn field_map(body: &[Tok], param: &[Tok]) -> BTreeMap<String, String> {
        let Some(Tok::Word(param)) = param.last() else {
            return BTreeMap::new();
        };
        let plain = |value: &[Tok]| match value {
            [Tok::Word(root), Tok::Word(dot), Tok::Word(field)] if root == param && dot == "." => Some(field.clone()),
            _ => None,
        };
        match body {
            [Tok::Path(_), Tok::Group('{', inner)] => parts(inner)
                .into_iter()
                .filter_map(|part| match part {
                    [Tok::Word(name), Tok::Word(colon), value @ ..] if colon == ":" => Some((name.clone(), plain(value)?)),
                    _ => None,
                })
                .collect(),
            [Tok::Path(_), Tok::Group('(', inner)] => parts(inner)
                .into_iter()
                .enumerate()
                .filter_map(|(at, part)| Some((at.to_string(), plain(part)?)))
                .collect(),
            _ => BTreeMap::new(),
        }
    }

    /// [R110.1-3] The cause when the conversion does not fit the declaration of the new type in
    /// the new tree: the body is a call (a path and a group) whose path names no struct and no
    /// variant of the new type (R103.2-1), or a named field of the body is no field of the
    /// declaration. A body of another shape (a `match`) gives no cause here.
    fn misfit(&self, tree: &Workspace) -> Option<String> {
        let function = &self.name.1;
        let (segments, inner) = match self.body.as_slice() {
            [Tok::Path(segments), Tok::Group('{', inner)] => (segments, Some(inner)),
            [Tok::Path(segments), Tok::Group('(', _)] => (segments, None),
            _ => return None,
        };
        let last = segments.last().map_or("", String::as_str);
        let owner = if last == last_name(&self.new) {
            self.new.clone()
        } else {
            format!("{}::{last}", self.new)
        };
        if !tree
            .items
            .get(&owner)
            .is_some_and(|item| matches!(item.kind, ItemKind::Struct | ItemKind::Variant))
        {
            return Some(format!(
                "the result of `fn {function}` is no struct or variant expression of `{}`: Semilla reads the fields of a struct or a variant expression (R103.2-1, {})",
                self.new,
                crate::typepair::RULE_SYNTAX
            ));
        }
        let missing: Vec<String> = parts(inner?)
            .into_iter()
            .filter_map(|part| match part {
                [Tok::Word(name), Tok::Word(colon), ..] if colon == ":" => Some(name.clone()),
                [Tok::Word(name)] if name != ".." => Some(name.clone()),
                _ => None,
            })
            .filter(|name| !tree.items.contains_key(&format!("{owner}.{name}")))
            .collect();
        (!missing.is_empty()).then(|| {
            format!(
                "the body of `fn {function}` sets the field(s) `{}`, and `{owner}` of the new tree has no such field ({})",
                missing.join("`, `"),
                crate::typepair::RULE_SYNTAX
            )
        })
    }

    /// The path of the old type (`None` for a tuple).
    fn old_path(&self) -> Option<&str> {
        match &self.old {
            Shape::Named(path) => Some(path),
            Shape::Tuple(_) => None,
        }
    }

    /// True when a token names the new type: its name, or a path whose parts end the path of the
    /// new type (after `crate`, `self`, `super`).
    fn names_new(&self, token: &Tok) -> bool {
        match token {
            Tok::Word(word) => word == last_name(&self.new),
            Tok::Path(segments) => {
                let own: Vec<&str> = segments
                    .iter()
                    .map(String::as_str)
                    .skip_while(|segment| matches!(*segment, "crate" | "self" | "super"))
                    .collect();
                !own.is_empty() && self.new.split("::").collect::<Vec<&str>>().ends_with(&own)
            }
            Tok::Group(..) => false,
        }
    }

    /// The token of the old type in the form of a token of the new type (the name, or the path
    /// with the old last name).
    fn old_name(&self, token: &Tok) -> Option<Tok> {
        let name = last_name(self.old_path()?).to_string();
        Some(match token {
            Tok::Path(segments) => Tok::Path(segments[..segments.len() - 1].iter().cloned().chain(std::iter::once(name)).collect()),
            _ => Tok::Word(name),
        })
    }

    /// The fields of a constructor or a pattern of the new type in the old names, with each
    /// short field (`row`) as `NAME: row`. `None` when a field has no plain old field.
    fn fields_back(&self, inner: &[Tok]) -> Option<Vec<Tok>> {
        let list = parts(inner)
            .into_iter()
            .map(|part| match part {
                [Tok::Word(name), Tok::Word(colon), value @ ..] if colon == ":" => {
                    let old = self.fields.get(name)?;
                    Some(
                        [Tok::Word(old.clone()), Tok::Word(":".to_string())]
                            .into_iter()
                            .chain(self.back(value)?.0)
                            .collect(),
                    )
                }
                [Tok::Word(name)] if name != ".." => Some(vec![
                    Tok::Word(self.fields.get(name)?.clone()),
                    Tok::Word(":".to_string()),
                    Tok::Word(name.clone()),
                ]),
                other => Some(self.back(other)?.0),
            })
            .collect::<Option<Vec<Vec<Tok>>>>()?;
        Some(joined(list))
    }

    /// The fields of a constructor or a pattern of a struct with names whose old type is a
    /// tuple, as the old tuple: each value at the position of its old field. `None` when a
    /// field has no position or a position has no field.
    fn tuple_back(&self, inner: &[Tok]) -> Option<Tok> {
        let mut values: BTreeMap<usize, Vec<Tok>> = BTreeMap::new();
        for part in parts(inner) {
            let (name, value) = match part {
                [Tok::Word(name), Tok::Word(colon), value @ ..] if colon == ":" => (name, self.back(value)?.0),
                [Tok::Word(name)] => (name, vec![Tok::Word(name.clone())]),
                _ => return None,
            };
            let at: usize = self.fields.get(name)?.parse().ok()?;
            values.insert(at, value).is_none().then_some(())?;
        }
        values.keys().copied().eq(0..values.len()).then_some(())?;
        Some(Tok::Group('(', joined(values.into_values().collect())))
    }

    /// True when the positions of a tuple constructor keep their order (field `N` maps `N`).
    fn positions_kept(&self) -> bool {
        self.fields.iter().all(|(new, old)| new == old)
    }

    /// The old tuple type with each generic argument bound (`G<u8>` of `(T, usize)`: `(u8, usize)`).
    fn tuple_with(&self, inner: &[Tok], args: &[Vec<Tok>]) -> Option<Tok> {
        let names: Vec<&String> = self.generics.iter().collect();
        if args.len() != names.len() {
            return None;
        }
        let bound: BTreeMap<&String, &Vec<Tok>> = names.into_iter().zip(args).collect();
        let out = inner
            .iter()
            .flat_map(|token| match token {
                Tok::Word(word) if bound.contains_key(word) => bound[word].clone(),
                other => vec![other.clone()],
            })
            .collect();
        Some(Tok::Group('(', out))
    }

    /// The generic arguments after a name (`< A , B >`) and the count of their tokens.
    fn generic_args(rest: &[Tok]) -> Option<(Vec<Vec<Tok>>, usize)> {
        if !matches!(rest.first(), Some(Tok::Word(mark)) if mark == "<") {
            return Some((Vec::new(), 0));
        }
        let close = rest.iter().position(|token| matches!(token, Tok::Word(mark) if mark == ">"))?;
        let args = parts(&rest[1..close]).into_iter().map(<[Tok]>::to_vec).collect();
        Some((args, close + 1))
    }

    /// One use of the new type at the start of `tokens` in the old form: the tokens of the
    /// old form and the count of the new tokens that it replaces.
    fn use_back(&self, tokens: &[Tok]) -> Option<(Vec<Tok>, usize)> {
        let head = &tokens[0];
        let (args, count) = Self::generic_args(&tokens[1..])?;
        let next = tokens.get(1 + count);
        match (&self.old, next) {
            (Shape::Named(_), Some(Tok::Group('{', inner))) => {
                Some((vec![self.old_name(head)?, Tok::Group('{', self.fields_back(inner)?)], 2 + count))
            }
            (Shape::Named(_), Some(Tok::Group('(', inner))) if self.positions_kept() => {
                Some((vec![self.old_name(head)?, Tok::Group('(', self.back(inner)?.0)], 2 + count))
            }
            (Shape::Tuple(_), Some(Tok::Group('(', inner))) if self.positions_kept() && count == 0 => {
                Some((vec![Tok::Group('(', self.back(inner)?.0)], 2))
            }
            (Shape::Tuple(_), Some(Tok::Group('{', inner))) if count == 0 => Some((vec![self.tuple_back(inner)?], 2)),
            (Shape::Tuple(old), _) => Some((vec![self.tuple_with(old, &args)?], 1 + count)),
            (Shape::Named(_), _) => {
                let mut out = vec![self.old_name(head)?];
                out.extend(tokens[1..=count].iter().cloned());
                Some((out, 1 + count))
            }
        }
    }

    /// The tokens of new code in the old form under the map of the pair, and true when a use of
    /// the new type changed. `None` when a use has no old form (a field with no plain map).
    fn back(&self, tokens: &[Tok]) -> Option<(Vec<Tok>, bool)> {
        let mut out = Vec::new();
        let mut changed = false;
        let mut at = 0;
        while at < tokens.len() {
            let after_dot = at > 0 && matches!(&tokens[at - 1], Tok::Word(mark) if mark == ".");
            if !after_dot && self.names_new(&tokens[at]) {
                let (old, count) = self.use_back(&tokens[at..])?;
                out.extend(old);
                at += count;
                changed = true;
                continue;
            }
            match &tokens[at] {
                Tok::Group(open, inner) => {
                    let (inner, more) = self.back(inner)?;
                    changed |= more;
                    out.push(Tok::Group(*open, inner));
                }
                other => out.push(other.clone()),
            }
            at += 1;
        }
        Some((out, changed))
    }

    /// Old code with each short field of a constructor or a pattern of the old type as
    /// `NAME: NAME`, to compare with the new code in the old form.
    fn plain_old(&self, tokens: &[Tok]) -> Vec<Tok> {
        let old = self.old_path().map(last_name);
        let mut out: Vec<Tok> = Vec::new();
        for token in tokens {
            let follows_name = match out.last() {
                Some(Tok::Word(word)) => Some(word.as_str()) == old,
                Some(Tok::Path(segments)) => segments.last().map(String::as_str) == old,
                _ => false,
            };
            out.push(match token {
                Tok::Group('{', inner) if follows_name => Tok::Group(
                    '{',
                    joined(
                        parts(inner)
                            .into_iter()
                            .map(|part| match part {
                                [Tok::Word(name)] if name != ".." => {
                                    vec![Tok::Word(name.clone()), Tok::Word(":".to_string()), Tok::Word(name.clone())]
                                }
                                other => self.plain_old(other),
                            })
                            .collect(),
                    ),
                ),
                Tok::Group(open, inner) => Tok::Group(*open, self.plain_old(inner)),
                other => other.clone(),
            });
        }
        out
    }

    /// True when an item is the type of the pair or a member of it (a field, a variant).
    fn declares(&self, item: &str) -> bool {
        let of = |ty: &str| item == ty || crate::typepair::member_of_type(item, ty);
        of(&self.new) || self.old_path().is_some_and(of)
    }

    /// True when a node is a node of a declaration of the two types.
    fn declared(&self, edit: &Edit) -> bool {
        [&edit.before, &edit.after]
            .into_iter()
            .flatten()
            .any(|anchor| self.declares(&anchor.item))
    }

    /// [R106.20-1] True when the new code of a place names the new type and is its old code
    /// under the map.
    fn follows(&self, trees: [&Workspace; 2], old: &Anchor, new: &Anchor) -> bool {
        let (Some(old), Some(new)) = (tokens_at(trees[0], old), tokens_at(trees[1], new)) else {
            return false;
        };
        self.back(&new)
            .is_some_and(|(back, changed)| changed && Tok::text(&back) == Tok::text(&self.plain_old(&old)))
    }

    /// [R106.20-1] The nodes of the site among `open`: each node of a declaration of the two
    /// types, each changed node whose code follows, and each removed node and added node of one
    /// place (one item and one path) whose code follows.
    fn nodes(&self, trees: [&Workspace; 2], edits: &[Edit], open: &[usize]) -> BTreeSet<usize> {
        let mut found: BTreeSet<usize> = open.iter().copied().filter(|index| self.declared(&edits[*index])).collect();
        if self.view {
            return found;
        }
        for index in open {
            let edit = &edits[*index];
            if edit.text_before.is_some() && edit.text_before == edit.text_after {
                continue;
            }
            match (&edit.before, &edit.after) {
                (Some(old), Some(new)) if self.follows(trees, old, new) => {
                    found.insert(*index);
                }
                (Some(old), None) => {
                    let added = open.iter().find(|other| {
                        let other = &edits[**other];
                        other.before.is_none() && other.after.as_ref().is_some_and(|new| new.item == old.item && new.path == old.path)
                    });
                    if let Some(added) = added.filter(|added| edits[**added].after.as_ref().is_some_and(|new| self.follows(trees, old, new))) {
                        found.extend([*index, *added]);
                    }
                }
                _ => {}
            }
        }
        found
    }
}

/// True when the node is a part of the signature of its item.
fn in_signature(edit: &Edit) -> bool {
    [&edit.before, &edit.after]
        .into_iter()
        .flatten()
        .any(|anchor| matches!(anchor.path.first(), Some(semilla_core::Segment::Role(role)) if role == "sig"))
}

/// The item of a node (its new side first).
fn item_of(edit: &Edit) -> Option<&str> {
    edit.after.as_ref().or(edit.before.as_ref()).map(|anchor| anchor.item.as_str())
}

/// [R106.20-1] The sites of the stated pairs of types of the intent files by their syntax (pass
/// A): one site for each statement whose two types the item tree resolves, with its name (the
/// intent file and the function) and the indices of its nodes in `edits` of the step (empty:
/// the syntax relates no changed node to the two types; an error: the conversion does not fit
/// the declaration of the new type). A statement with no entry here names a type that the item
/// tree does not resolve. A node in `taken` (the site of another statement) and a node
/// of an earlier pair are no part of a site. A changed signature is a part only when each other changed node of its item is a
/// part too: else the body does more than the map (R103.3-3), and the signature keeps its
/// entry.
pub(super) fn sites(files: &[IntentFile], trees: [&Workspace; 2], edits: &[Edit], indices: &[usize], taken: &BTreeSet<usize>) -> Vec<TypeSite> {
    let mut taken = taken.clone();
    Pair::of_files(files, &SyntaxClaims::new(trees))
        .into_iter()
        .map(|pair| {
            let pair = match pair {
                Ok(pair) => pair,
                Err(name) => {
                    return TypeSite {
                        name,
                        new: String::new(),
                        nodes: Err(crate::typepair::NOT_PLACED.to_string()),
                    };
                }
            };
            let site = |nodes| TypeSite {
                name: pair.name.clone(),
                new: pair.new.clone(),
                nodes,
            };
            if let Some(cause) = pair.misfit(trees[1]) {
                return site(Err(cause));
            }
            let open: Vec<usize> = indices.iter().copied().filter(|index| !taken.contains(index)).collect();
            let found = pair.nodes(trees, edits, &open);
            let more: BTreeSet<&str> = open
                .iter()
                .filter(|index| !found.contains(*index))
                .filter_map(|index| item_of(&edits[*index]))
                .collect();
            let found: BTreeSet<usize> = found
                .into_iter()
                .filter(|index| !in_signature(&edits[*index]) || item_of(&edits[*index]).is_none_or(|item| !more.contains(item)))
                .collect();
            taken.extend(found.iter().copied());
            site(Ok(found))
        })
        .collect()
}
