//! [R142-7] The changed definitions with no compiled difference of their own (a type, a field, a
//! variant, a constant, a static) that the compiled differences of a step with a tree intent file
//! name, with their places from the records of the compiler. The judgment gives such a definition
//! the statements of the pairs at its places: no fact of the syntax diff of Semilla carries a
//! cause.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::causes::{CompiledDifference, Definition};
use semilla_core::namerec::Target;
use semilla_core::treejudge::Lines;
use semilla_syntax::rs;

use super::Causes;

impl Causes<'_> {
    /// The changed definitions that a body names: the links and the symbols of its changed
    /// elements, the constants, the statics, the layouts, and the drop glue that its graph records
    /// read with a change, and those that its equal-MIR check finds.
    pub(super) fn all_named(&self, body: &str, compared: &[crate::BodyComparison], named: Vec<String>) -> Vec<String> {
        let read = compared
            .iter()
            .filter(|other| other.name == body)
            .flat_map(|other| &other.graphs)
            .flat_map(|pair| {
                [&pair.consts, &pair.statics, &pair.layouts, &pair.glue]
                    .into_iter()
                    .flatten()
                    .map(|(path, _, _)| path.clone())
            });
        let all: BTreeSet<String> = named
            .into_iter()
            .chain(read)
            .chain(self.verdict_names(body, crate::equiv::CHANGED_CONSTANT))
            .chain(self.verdict_names(body, crate::equiv::CHANGED_LAYOUT))
            .chain(self.verdict_names(body, crate::equiv::CHANGED_GLUE))
            .chain(self.held_by_cfg(body, compared))
            .chain(self.macro_holders(body).into_iter().map(|(name, _)| name))
            .chain(Self::holder_body(body, compared))
            .chain(self.harness_tests(body))
            .filter(|name| name != body)
            .collect();
        all.into_iter().collect()
    }

    /// The tests that the main function of a test harness adds to its list or removes from it:
    /// each definition of its crate whose type is `TestDescAndFn` (the descriptor that `#[test]`
    /// makes) on one side only, by the record of the compiler of each side. The list is the
    /// only code of the harness main that a step changes.
    fn harness_tests(&self, body: &str) -> Vec<String> {
        let Some(krate) = body.strip_suffix(crate::TEST_HARNESS_MAIN) else {
            return Vec::new();
        };
        let [old, new] = self.sides.map(|ws| -> BTreeSet<String> {
            ws.names
                .get()
                .iter()
                .flat_map(|names| &names.defs)
                .filter(|def| def.path.starts_with(krate) && def.value_type.as_deref().is_some_and(|found| found.ends_with("TestDescAndFn")))
                .map(|def| def.path.clone())
                .collect()
        });
        old.symmetric_difference(&new).cloned().collect()
    }

    /// The body that defines a nested body (a closure, a coroutine): the longest path prefix of
    /// the nested body that is a compared body. The nested body is a part of it.
    fn holder_body(body: &str, compared: &[crate::BodyComparison]) -> Option<String> {
        let nested = body.rsplit("::").next().is_some_and(|last| last.starts_with('{'));
        super::parents(body)
            .into_iter()
            .rev()
            .filter(|_| nested)
            .find(|parent| compared.iter().any(|other| other.name == *parent))
    }

    /// The names `cfg of PATH` of the items with a `cfg` attribute that hold a body.
    fn held_by_cfg(&self, body: &str, compared: &[crate::BodyComparison]) -> Vec<String> {
        compared
            .iter()
            .filter(|other| other.name == body)
            .flat_map(|other| {
                let found = CompiledDifference {
                    places: other.places.clone(),
                    ..CompiledDifference::default()
                };
                self.cfg_holders(&found).into_iter().map(|(name, _)| name)
            })
            .collect()
    }

    /// The places of each named definition that is not a compared body, on each side where the
    /// record of the compiler has it, and the definitions that the names in its places resolve
    /// to (each of them too, to the end of the walk).
    pub(super) fn definitions(&self, differences: &[CompiledDifference]) -> BTreeMap<String, Definition> {
        let bodies: BTreeSet<&str> = differences.iter().map(|found| found.body.as_str()).collect();
        let mut work: Vec<String> = differences
            .iter()
            .flat_map(|found| found.named.iter().cloned())
            .filter(|name| !bodies.contains(name.as_str()))
            .collect();
        let mut out: BTreeMap<String, Definition> = BTreeMap::new();
        while let Some(name) = work.pop() {
            let names = out.entry(name).or_insert_with_key(|name| self.definition(name)).names.clone();
            work.extend(
                names
                    .into_iter()
                    .filter(|other| !bodies.contains(other.as_str()) && !out.contains_key(other)),
            );
        }
        differences
            .iter()
            .flat_map(|found| found.named.iter().map(move |name| (name, self.imports(name, &found.places))))
            .filter(|(_, places)| !places.is_empty())
            .for_each(|(name, places)| {
                let known = &mut out.entry(name.clone()).or_default().places;
                let new: Vec<Lines> = places.into_iter().filter(|place| !known.contains(place)).collect();
                known.extend(new);
            });
        out.retain(|_, found| !found.places.is_empty());
        out.extend(differences.iter().flat_map(|found| self.cfg_holders(found)));
        out.extend(differences.iter().flat_map(|found| self.macro_holders(&found.body)));
        out
    }

    /// [R143-2] The `macro_rules!` definitions of the workspace that hold the tokens of a changed
    /// graph point of a body (the expansion of a call of the macro makes the point), and the
    /// macros of the changed calls in the body. Each one is a definition with the name
    /// `macro PATH` and the lines of the definition on its side.
    fn macro_holders(&self, body: &str) -> Vec<(String, Definition)> {
        let by_tokens = self
            .bodies
            .iter()
            .filter(|changes| changes.name == body)
            .flat_map(|changes| &changes.elements)
            .flat_map(|element| &element.anchor.macro_tokens)
            .filter_map(|(side, (file, start, end))| {
                let ws = self.sides[*side];
                let item = ws.items.values().find(|item| {
                    item.macro_definition
                        && item.file == *file
                        && crate::macros::Lines::item(ws, item).is_some_and(|(from, to)| from <= *start && *end <= to)
                })?;
                Some((*side, item))
            });
        let holders: BTreeMap<String, Definition> = by_tokens
            .chain(self.expanded_macros(body))
            .map(|(side, item)| {
                let place = Lines {
                    old: side == 0,
                    file: item.file.clone(),
                    first: item.line_start,
                    last: item.line_end,
                };
                (format!("macro {}", item.path), place)
            })
            .fold(BTreeMap::new(), |mut out, (name, place)| {
                let found: &mut Definition = out.entry(name).or_default();
                if !found.places.contains(&place) {
                    found.places.push(place);
                }
                out
            });
        holders.into_iter().collect()
    }

    /// The `macro_rules!` definitions of the workspace, on each side, of each changed call whose
    /// expansion is in a body with a changed MIR text: the macro of the call, by its file and its
    /// name (the line of the expansion record `macro_rules! NAME (FILE:LINE)`).
    fn expanded_macros<'s>(&'s self, body: &str) -> impl Iterator<Item = (usize, &'s semilla_syntax::Item)> + 's {
        let prefix = format!("{body} (");
        let differs = self.texts_differ.contains(body);
        let macros: BTreeSet<(String, String)> = self
            .flow
            .expansions
            .iter()
            .filter(|site| differs && site.result == "expansion changed" && site.bodies.iter().any(|line| line.starts_with(&prefix)))
            .filter_map(|site| {
                let (name, rest) = site.definition.strip_prefix("`macro_rules! ")?.split_once("` (")?;
                let (file, _) = rest.strip_suffix(')')?.rsplit_once(':')?;
                Some((name.to_string(), file.to_string()))
            })
            .collect();
        self.sides.iter().enumerate().flat_map(move |(side, ws)| {
            let macros = macros.clone();
            ws.items
                .values()
                .filter(move |item| {
                    item.macro_definition
                        && macros
                            .iter()
                            .any(|(name, file)| item.file == *file && item.path.rsplit("::").next() == Some(name))
                })
                .map(move |item| (side, item))
        })
    }

    /// [R142-7] The `cfg` attributes of the items that hold the places of a body (the declarations
    /// of the module of its file and of each module around it too), before the first `{` or `;`
    /// of each item, that the compiler evaluated. Each one is a definition with the name
    /// `cfg of PATH`, and the body names it.
    /// [R143-4] An item gives its `cfg` attributes only when the values that the compiler gives
    /// them differ between the two sides (an item with no `cfg` attribute has the value true, an
    /// item that one side does not have differs): only then does a checked configuration compile
    /// the item on one side and not on the other. An unchanged condition, and a new condition
    /// that is true in each checked configuration, change no compiled code.
    pub(super) fn cfg_holders(&self, found: &CompiledDifference) -> Vec<(String, Definition)> {
        found
            .places
            .iter()
            .flat_map(|place| {
                let side = usize::from(!place.old);
                let ws = self.sides[side];
                // The modules of the file: the declaration `mod NAME;` of each one and of each
                // module around it holds each body of the file.
                let modules: Vec<&String> = ws
                    .module_files
                    .iter()
                    .filter(|(_, file)| **file == place.file)
                    .map(|(path, _)| path)
                    .collect();
                let around = |path: &str| modules.iter().any(|module| *module == path || module.starts_with(&format!("{path}::")));
                ws.items
                    .values()
                    .filter(|item| {
                        let holds = item.file == place.file && item.line_start <= place.first && place.last <= item.line_end;
                        holds || item.kind == semilla_syntax::ItemKind::Mod && around(&item.path)
                    })
                    .filter_map(|item| {
                        let cfgs = Self::head_cfgs(ws, item)?;
                        let other = self.sides[1 - side]
                            .items
                            .get(&item.path)
                            .and_then(|other| Self::head_cfgs(self.sides[1 - side], other));
                        let values = |cfgs: &[Lines], with: &[bool]| -> BTreeSet<bool> {
                            if cfgs.is_empty() {
                                BTreeSet::from([true])
                            } else {
                                with.iter().copied().collect()
                            }
                        };
                        let changed = other.as_ref().is_none_or(|(other, with)| values(other, with) != values(&cfgs.0, &cfgs.1));
                        let theirs = other.map_or_default(|(other, _)| other);
                        let places: Vec<Lines> = cfgs
                            .0
                            .into_iter()
                            .map(|lines| Lines { old: place.old, ..lines })
                            .chain(theirs.into_iter().map(|lines| Lines { old: !place.old, ..lines }))
                            .collect();
                        (changed && !places.is_empty()).then(|| (format!("cfg of {}", item.path), Definition { places, names: Vec::new() }))
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The `cfg` and `cfg_attr` attributes of the head of an item that the compiler evaluated
    /// (before the first `{` or `;` of the item): their lines and their values.
    fn head_cfgs(ws: &semilla_syntax::Workspace, item: &semilla_syntax::Item) -> Option<(Vec<Lines>, Vec<bool>)> {
        let names = ws.names.get()?;
        let text = ws.rust_files.get(&item.file)?;
        let (_, start, end) = ws.item_place(item)?;
        let head = text.get(start..end)?.find(['{', ';']).map_or(end, |at| start + at);
        let lines = rs::Lines::new(text);
        Some(
            names
                .cfgs_in(&item.file, start, head)
                .map(|cfg| {
                    (
                        Lines {
                            old: true,
                            file: item.file.clone(),
                            first: lines.pos(cfg.start).0,
                            last: lines.pos(cfg.end).0,
                        },
                        cfg.value,
                    )
                })
                .unzip(),
        )
    }

    /// The `use` items in the files of the places of a body that give a name of the definition
    /// `path` or of an item that holds it (a trait of a method, a module, a type), by the record
    /// of the compiler of each side: a name of the body resolves through them, so a changed `use`
    /// item changes the definition that the body names.
    fn imports(&self, path: &str, places: &[Lines]) -> Vec<Lines> {
        let files: BTreeSet<(bool, &str)> = places.iter().map(|place| (place.old, place.file.as_str())).collect();
        files
            .into_iter()
            .filter_map(|(old, file)| {
                let ws = self.sides[usize::from(!old)];
                Some((old, file, ws.names.get()?, ws.rust_files.get(file)?))
            })
            .flat_map(|(old, file, names, text)| {
                let lines = rs::Lines::new(text);
                names
                    .given_in(file, 0, text.len())
                    .filter(|given| {
                        names
                            .defs
                            .get(given.def)
                            .is_some_and(|def| path == def.path || path.strip_prefix(def.path.as_str()).is_some_and(|rest| rest.starts_with("::")))
                    })
                    .map(|given| Lines {
                        old,
                        file: file.to_string(),
                        first: lines.pos(given.item.0).0,
                        last: lines.pos(given.item.1).0,
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The definitions with the path in the record of each side: their lines, and the
    /// definitions that the names in their places resolve to.
    fn definition(&self, path: &str) -> Definition {
        let found: Vec<(Lines, Vec<String>)> = self
            .sides
            .iter()
            .enumerate()
            .filter_map(|(side, ws)| ws.names.get().map(|names| (side, ws, names)))
            .flat_map(|(side, ws, names)| {
                names
                    .defs
                    .iter()
                    .filter(|def| def.path == path)
                    .filter_map(|def| {
                        let file = def.file.as_ref()?;
                        let (start, end) = def.span?;
                        let lines = rs::Lines::new(ws.rust_files.get(file)?);
                        let resolved = names
                            .targets_in(file, start, end)
                            .filter_map(|(_, _, target)| match target {
                                Target::Def(at) => names.defs.get(at).map(|other| other.path.clone()),
                                Target::Local => None,
                            })
                            .filter(|other| other != path)
                            .collect();
                        Some((
                            Lines {
                                old: side == 0,
                                file: file.clone(),
                                first: lines.pos(start).0,
                                last: lines.pos(end).0,
                            },
                            resolved,
                        ))
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let names: BTreeSet<String> = found.iter().flat_map(|(_, names)| names.iter().cloned()).collect();
        Definition {
            places: found.into_iter().map(|(place, _)| place).collect(),
            names: names.into_iter().collect(),
        }
    }
}
