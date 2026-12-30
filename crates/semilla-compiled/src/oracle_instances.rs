//! The instance lines of a step: the instances of each generic body with their resolved
//! callees, and the candidates of the calls through a trait object.

use std::collections::{BTreeMap, BTreeSet};

use semilla_verify::equiv::{InstanceLine, type_names};

/// The instances by the root, the generic body (the names of the new tree), and the source body
/// of the root: its file, if the root name has more than one source body (two packages can each
/// have a target with one kind and one name, R61.14-1).
pub(super) type Instances = BTreeMap<(String, String, String), BTreeMap<String, Vec<(String, String)>>>;

/// The instances of the records, with each name through `map`.
pub(super) fn collect_instances(records: &[semilla_normal::BodyRecord], map: impl Fn(&str) -> String) -> Instances {
    let file_of = |record: &semilla_normal::BodyRecord| record.span.as_ref().map_or_default(|span| span.file.clone());
    let mut files: BTreeMap<&str, std::collections::BTreeSet<String>> = BTreeMap::new();
    for record in records.iter().filter(|record| !record.inst.is_empty()) {
        files.entry(record.name.as_str()).or_default().insert(file_of(record));
    }
    let mut found: Instances = BTreeMap::new();
    for record in records {
        let file = if files.get(record.name.as_str()).is_some_and(|set| set.len() > 1) {
            file_of(record)
        } else {
            String::new()
        };
        // [R111.4-1] A closure, an `async` block, or a coroutine of an instance text has its
        // number in the record, not its place.
        let places = Places::of(&record.inst);
        let name = |text: &str| map(&places.apply(text));
        for instance in &record.inst {
            found
                .entry((map(&record.name), file.clone(), name(&instance.g)))
                .or_default()
                .insert(name(&instance.t), instance.c.iter().map(|(a, b)| (name(a), name(b))).collect());
        }
    }
    found
}

/// [R111.4-1] The compiler names a closure, an `async` block, or a coroutine type by its place
/// (`{closure@src/lib.rs:12:5: 12:9}`), so a line shift above a body changes the name. The
/// identity of such a type in the instance texts of one record is its number in the order of
/// the places of the record (the file, then the line and the column): `{closure#0}`. The order
/// of the places is the order of the definitions, so a shift of the lines keeps each number.
struct Places {
    /// Each place text of the record and its number.
    numbers: BTreeMap<String, usize>,
}

impl Places {
    /// The places of each instance text of the instances of one record.
    fn of(instances: &[semilla_normal::InstanceUse]) -> Places {
        let texts = instances.iter().flat_map(|instance| {
            std::iter::once(&instance.g)
                .chain([&instance.t])
                .chain(instance.c.iter().flat_map(|(a, b)| [a, b]))
        });
        let mut found: Vec<(String, (String, u64, u64), String)> = texts
            .flat_map(|text| Self::tokens(text))
            .map(|token| (Self::kind(&token).to_string(), Self::position(&token), token))
            .collect();
        found.sort();
        found.dedup();
        let numbers = found
            .into_iter()
            .scan(BTreeMap::<String, usize>::new(), |counts, (kind, _, token)| {
                let count = counts.entry(kind).or_default();
                let number = *count;
                *count += 1;
                Some((token, number))
            })
            .collect();
        Places { numbers }
    }

    /// Each text `{KIND@PLACE}` of `text`.
    fn tokens(text: &str) -> Vec<String> {
        text.match_indices('{')
            .filter_map(|(start, _)| {
                let rest = &text[start..];
                let close = rest.find('}')?;
                let token = &rest[..=close];
                let (kind, _) = token[1..].split_once('@')?;
                (!kind.is_empty() && kind.chars().all(|c| c.is_ascii_alphabetic() || c == ' ' || c == '-')).then(|| token.to_string())
            })
            .collect()
    }

    /// The kind of a token: `closure`, `async block`, `coroutine`.
    fn kind(token: &str) -> &str {
        token[1..].split_once('@').map_or("", |(kind, _)| kind)
    }

    /// The file, the line, and the column of a token `{KIND@FILE:LINE:COLUMN…}`. A place that does
    /// not read sorts by its text.
    fn position(token: &str) -> (String, u64, u64) {
        let place = token[1..token.len() - 1].split_once('@').map_or("", |(_, place)| place);
        let mut parts = place.split(':');
        let file = parts.next().unwrap_or_default().to_string();
        let mut number = || parts.next().and_then(|part| part.trim().parse::<u64>().ok()).unwrap_or(u64::MAX);
        let line = number();
        (file, line, number())
    }

    /// `text` with the number of each place in place of the place.
    fn apply(&self, text: &str) -> String {
        self.numbers.iter().fold(text.to_string(), |text, (token, number)| {
            text.replace(token.as_str(), &format!("{{{}#{number}}}", Self::kind(token)))
        })
    }
}

/// The types that the records convert to each trait object type, with each name through `map`.
pub(super) fn collect_casts(records: &[semilla_normal::BodyRecord], map: impl Fn(&str) -> String) -> BTreeMap<String, BTreeSet<String>> {
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for record in records {
        for (name, ty) in &record.dyn_casts {
            found.entry(map(name)).or_default().insert(map(ty));
        }
    }
    found
}

/// The short text of an instance: the last part of its path, with its generic arguments.
fn short(text: &str) -> String {
    text.rsplit_once("::<").map_or(text.to_string(), |(path, args)| {
        format!("{}::<{args}", path.rsplit("::").next().unwrap_or(path))
    })
}

/// The instance lines of a step, each text one time.
#[derive(Default)]
pub(super) struct InstanceLines {
    pub(super) out: Vec<InstanceLine>,
}

impl InstanceLines {
    fn push(&mut self, line: InstanceLine) {
        if !self.out.iter().any(|known| known.text == line.text) {
            self.out.push(line);
        }
    }

    /// The lines of the instances that change between `a` (before) and `b` (after): a changed
    /// resolved callee, one instance in place of another, an instance that goes or comes.
    pub(super) fn instance_changes(&mut self, a: &Instances, b: &Instances) {
        let keys: BTreeSet<&(String, String, String)> = a.keys().chain(b.keys()).collect();
        let empty_map = BTreeMap::new();
        for key in keys {
            let (x, y) = (a.get(key).unwrap_or(&empty_map), b.get(key).unwrap_or(&empty_map));
            let generic = &key.2;
            // An instance on the two sides with a changed resolved callee.
            for (text, calls) in y {
                if let Some(before) = x.get(text)
                    && before != calls
                {
                    for (call, target) in calls.iter().filter(|call| !before.contains(call)) {
                        let was = before
                            .iter()
                            .find(|(other, _)| other == call)
                            .map_or_default(|(_, target)| format!(" (before: `{target}`)"));
                        self.push(InstanceLine {
                            body: generic.clone(),
                            text: format!("instance {}: call `{call}` resolves to `{target}`{was}", short(text)),
                            names: [
                                type_names(&before.iter().map(|(_, b)| b.as_str()).collect::<Vec<_>>().join(" ")),
                                type_names(target),
                            ],
                        });
                    }
                }
            }
            let removed: Vec<&String> = x.keys().filter(|text| !y.contains_key(*text)).collect();
            let added: Vec<&String> = y.keys().filter(|text| !x.contains_key(*text)).collect();
            if removed.len() == 1 && added.len() == 1 {
                // The instance of one root changes: name the old instance.
                let (was, now) = (removed[0], added[0]);
                let names = [
                    type_names(was).into_iter().filter(|name| !type_names(now).contains(name)).collect(),
                    type_names(now).into_iter().filter(|name| !type_names(was).contains(name)).collect(),
                ];
                let calls = &y[now];
                if calls.is_empty() {
                    self.push(InstanceLine {
                        body: generic.clone(),
                        text: format!("instance {} (before: the instance {})", short(now), short(was)),
                        names: names.clone(),
                    });
                }
                for (call, target) in calls {
                    self.push(InstanceLine {
                        body: generic.clone(),
                        text: format!(
                            "instance {}: call `{call}` resolves to `{target}` (before: the instance {})",
                            short(now),
                            short(was)
                        ),
                        names: names.clone(),
                    });
                }
            } else {
                for text in removed {
                    self.push(InstanceLine {
                        body: generic.clone(),
                        text: format!("− instance {}", short(text)),
                        names: [type_names(text), Vec::new()],
                    });
                }
                for text in added {
                    self.push(InstanceLine {
                        body: generic.clone(),
                        text: format!("+ instance {}", short(text)),
                        names: [Vec::new(), type_names(text)],
                    });
                }
            }
        }
    }

    /// The lines of the candidates of the calls through a trait object that change.
    pub(super) fn cast_changes(&mut self, a: &BTreeMap<String, BTreeSet<String>>, b: &BTreeMap<String, BTreeSet<String>>) {
        let traits: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        let none = BTreeSet::new();
        for name in traits {
            let (x, y) = (a.get(name).unwrap_or(&none), b.get(name).unwrap_or(&none));
            if x == y {
                continue;
            }
            let mut parts: Vec<String> = y.difference(x).map(|ty| format!("+`{ty}`")).collect();
            parts.extend(x.difference(y).map(|ty| format!("−`{ty}`")));
            let names = [
                x.difference(y).flat_map(|ty| type_names(ty)).collect(),
                y.difference(x).flat_map(|ty| type_names(ty)).collect(),
            ];
            self.push(InstanceLine {
                body: format!("dyn {name}"),
                text: format!("the candidates of a call through `dyn {name}`: {}", parts.join(", ")),
                names,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Places;
    use semilla_normal::InstanceUse;

    fn instance(text: &str) -> InstanceUse {
        InstanceUse {
            g: "core::iter::Iterator::find".into(),
            t: text.into(),
            c: vec![("f(x)".into(), text.into())],
        }
    }

    fn names(texts: &[&str]) -> Vec<String> {
        let instances: Vec<InstanceUse> = texts.iter().map(|text| instance(text)).collect();
        let places = Places::of(&instances);
        instances.iter().map(|instance| places.apply(&instance.t)).collect()
    }

    #[test]
    fn a_closure_that_only_moves_to_another_line_keeps_its_name() {
        let old = names(&["find::<{closure@src/lib.rs:12:5: 12:9}>", "map::<{closure@src/lib.rs:14:9: 14:20}>"]);
        let new = names(&["find::<{closure@src/lib.rs:2:5: 2:9}>", "map::<{closure@src/lib.rs:4:9: 4:20}>"]);
        assert_eq!(old, ["find::<{closure#0}>", "map::<{closure#1}>"]);
        assert_eq!(old, new);
    }

    #[test]
    fn two_closures_of_one_record_keep_two_names_and_a_text_with_no_place_stays() {
        let found = names(&[
            "find::<{closure@src/lib.rs:3:5: 3:9}>",
            "find::<{closure@src/lib.rs:3:12: 3:20}>",
            "spawn::<{async block@src/lib.rs:9:1: 9:8}>",
            "sum::<u32>",
        ]);
        assert_eq!(
            found,
            ["find::<{closure#0}>", "find::<{closure#1}>", "spawn::<{async block#0}>", "sum::<u32>"]
        );
    }
}
