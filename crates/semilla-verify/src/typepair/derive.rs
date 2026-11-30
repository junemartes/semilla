//! [R103.5-1] [R103.5-2] The pairs of types that Semilla derives alone.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::{Item, ItemKind, Workspace};

use super::{
    Checked, MOST_TIE_TEMPLATES, RULE_TIE, TypeMap, fitting_maps, replace_words, signature_pairs, struct_fields, tuple_parts, type_path, typemap,
};
use crate::{StepInput, StepOutcome};

/// The fields of one type: the name and the type of each field.
type Fields = Vec<(String, String)>;

/// [R103.5-1] [R103.5-2] The pairs of types that Semilla derives alone: a tuple that becomes a
/// tuple struct with the same field types, and a struct whose fields get new names with the same
/// types. A pair with two fitting maps is a tie: a note with a template for each candidate.
pub(super) fn derive(input: &StepInput, outcome: &mut StepOutcome, stated: &BTreeSet<String>) -> Vec<(TypeMap, Checked)> {
    let trees = [input.before, input.after];
    let mut search = Search {
        trees,
        stated,
        seen: BTreeSet::new(),
        candidates: Vec::new(),
    };
    for (old, new) in signature_pairs(outcome) {
        search.signature_pair(old, new);
    }
    // A struct with a renamed field and no changed signature: the fields of each struct of the
    // two trees.
    for (path, item) in &trees[1].items {
        search.renamed_fields(path, item);
    }
    search
        .candidates
        .into_iter()
        .filter_map(|candidate| candidate.derive(input, outcome))
        .collect()
}

/// The search of the candidates of the pairs of types.
struct Search<'a> {
    trees: [&'a Workspace; 2],
    stated: &'a BTreeSet<String>,
    /// The new paths that have a candidate.
    seen: BTreeSet<String>,
    candidates: Vec<Candidate>,
}

impl Search<'_> {
    /// The candidate of a pair of types of a changed signature.
    fn signature_pair(&mut self, old: String, new: String) {
        let trees = self.trees;
        let Some((new_path, new_args)) = type_path(&new) else { return };
        if self.stated.contains(&old)
            || self.stated.iter().any(|known| type_path(known).is_some_and(|(path, _)| path == new_path))
            || !self.seen.insert(new_path.clone())
        {
            return;
        }
        let Some((fields, generics)) = struct_fields(trees[1], &new_path) else {
            return;
        };
        if generics.len() != new_args.len() {
            return;
        }
        // The new fields in the names of the arguments of the signature.
        let binding: BTreeMap<String, String> = generics.iter().cloned().zip(new_args.iter().cloned()).collect();
        let new_fields: Fields = fields.iter().map(|(name, ty)| (name.clone(), replace_words(ty, &binding))).collect();
        // A tuple that becomes a tuple struct.
        if let Some(parts) = tuple_parts(&old) {
            if trees[0].items.contains_key(&new_path) || fields.iter().any(|(name, _)| name.parse::<usize>().is_err()) {
                return;
            }
            let old_fields: Fields = parts.iter().enumerate().map(|(index, ty)| (index.to_string(), ty.clone())).collect();
            self.candidates.push(Candidate {
                old,
                new,
                old_fields,
                new_fields,
                generics,
            });
            return;
        }
        // A struct of the two trees whose fields get new names.
        if let Some((old_path, _)) = type_path(&old)
            && old_path == new_path
            && let Some((old_fields, _)) = struct_fields(trees[0], &old_path)
        {
            let old_fields: Fields = old_fields.into_iter().map(|(name, ty)| (name, replace_words(&ty, &binding))).collect();
            self.candidates.push(Candidate {
                old,
                new,
                old_fields,
                new_fields,
                generics,
            });
        }
    }

    /// The candidate of a struct of the two trees with a renamed field.
    fn renamed_fields(&mut self, path: &String, item: &Item) {
        let trees = self.trees;
        if item.kind != ItemKind::Struct
            || self.seen.contains(path)
            || self.stated.iter().any(|known| type_path(known).is_some_and(|(known, _)| known == *path))
        {
            return;
        }
        let (Some((old_fields, generics)), Some((new_fields, _))) = (struct_fields(trees[0], path), struct_fields(trees[1], path)) else {
            return;
        };
        let old_names: BTreeSet<&String> = old_fields.iter().map(|(name, _)| name).collect();
        let new_names: BTreeSet<&String> = new_fields.iter().map(|(name, _)| name).collect();
        if old_names == new_names
            || old_names.len() != new_names.len()
            || old_names.iter().chain(new_names.iter()).any(|name| name.parse::<usize>().is_ok())
        {
            return;
        }
        self.seen.insert(path.clone());
        let ty = if generics.is_empty() {
            path.clone()
        } else {
            format!("{path}<{}>", generics.join(", "))
        };
        self.candidates.push(Candidate {
            old: ty.clone(),
            new: ty,
            old_fields,
            new_fields,
            generics,
        });
    }
}

/// A candidate pair of types: the two types, the fields of each, and the generic parameters of
/// the new type.
struct Candidate {
    old: String,
    new: String,
    old_fields: Fields,
    new_fields: Fields,
    generics: Vec<String>,
}

impl Candidate {
    /// The pair that Semilla derives when exactly one field map fits; a note and the templates
    /// of a tie when more fit.
    fn derive(self, input: &StepInput, outcome: &mut StepOutcome) -> Option<(TypeMap, Checked)> {
        let tuple = tuple_parts(&self.old).is_some();
        let maps = self.field_maps(tuple);
        let (new_path, _) = type_path(&self.new)?;
        match maps.len() {
            0 => None,
            1 => Some(self.pair(&new_path, &maps[0], tuple)),
            _ => {
                self.tie(input, outcome, &new_path, &maps);
                None
            }
        }
    }

    /// The field maps that fit. The fields that keep their name and type stay: only the other
    /// fields need a map.
    fn field_maps(&self, tuple: bool) -> Vec<Fields> {
        let (old_fields, new_fields) = (&self.old_fields, &self.new_fields);
        let keep: Fields = new_fields.iter().filter(|field| old_fields.contains(field)).cloned().collect();
        let (rest_old, rest_new): (Fields, Fields) = if tuple {
            (old_fields.clone(), new_fields.clone())
        } else {
            (
                old_fields.iter().filter(|field| !keep.contains(field)).cloned().collect(),
                new_fields.iter().filter(|field| !keep.contains(field)).cloned().collect(),
            )
        };
        let mut maps = fitting_maps(&rest_old, &rest_new);
        for map in &mut maps {
            if !tuple {
                map.extend(keep.iter().map(|(name, _)| (name.clone(), name.clone())));
            }
        }
        maps
    }

    /// The pair of the one field map that fits.
    fn pair(&self, new_path: &String, fields: &[(String, String)], tuple: bool) -> (TypeMap, Checked) {
        let (old, new) = (&self.old, &self.new);
        // The holes: each generic parameter of the struct whose argument in the signature is a
        // bare name (a generic parameter of the body); the old type in their names.
        let new_args = type_path(new).map_or_default(|(_, args)| args);
        let rename: BTreeMap<String, String> = new_args
            .iter()
            .zip(&self.generics)
            .filter(|(arg, _)| arg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && arg.chars().next().is_some_and(char::is_uppercase))
            .map(|(arg, generic)| (arg.clone(), generic.clone()))
            .collect();
        let holes: Vec<String> = rename.values().cloned().collect();
        let pattern_new = if new_args.is_empty() {
            new_path.clone()
        } else {
            format!(
                "{new_path}<{}>",
                new_args
                    .iter()
                    .map(|arg| rename.get(arg).cloned().unwrap_or_else(|| arg.clone()))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let pattern_old = replace_words(old, &rename);
        let map = typemap(&pattern_old, &pattern_new, new_path, &holes, fields, tuple);
        let result = Checked {
            derived: true,
            old: old.clone(),
            new: new.clone(),
            ..Checked::default()
        };
        (map, result)
    }

    /// [R103.5-2] A tie: no pair, a note, and a template for each candidate (one note for each
    /// template: the gate writes its verdict in the note).
    fn tie(&self, input: &StepInput, outcome: &mut StepOutcome, new_path: &str, maps: &[Fields]) {
        let (old, new) = (&self.old, &self.new);
        outcome.report.notes.push(format!(
            "the pair of types `{old}` → `{new}` is a tie: {} field maps fit (two fields of one type); Semilla derives no pair ({RULE_TIE})",
            maps.len()
        ));
        for (at, map) in maps.iter().take(MOST_TIE_TEMPLATES).enumerate() {
            let text = match self.template(input, new_path, map, at + 1) {
                Ok(text) => {
                    outcome.templates.notes.push(text.clone());
                    crate::template::note_template(&text)
                }
                Err(cause) => format!("no template: {cause}"),
            };
            outcome.report.notes.push(format!(
                "the pair of types `{old}` → `{new}`: the statement of candidate {} ({RULE_TIE}): {text}",
                at + 1
            ));
        }
    }

    /// [R103.5-2] The statement `#[relation]` of one candidate map, in the names of the intent
    /// crate.
    fn template(&self, input: &StepInput, new_path: &str, fields: &[(String, String)], number: usize) -> Result<String, String> {
        let crates: BTreeSet<String> = input
            .before
            .crates
            .iter()
            .chain(&input.after.crates)
            .map(|info| info.name.replace('-', "_"))
            .collect();
        let old_type = crate::rewrites::intent_type(&self.old, 0, &crates)?;
        let new_type = crate::rewrites::intent_type(&self.new, 1, &crates)?;
        let path = crate::rewrites::intent_type(new_path, 1, &crates)?;
        let short = new_path.rsplit("::").next().unwrap_or("pair").to_lowercase();
        let generics = if self.generics.is_empty() {
            String::new()
        } else {
            format!("<{}>", self.generics.join(", "))
        };
        let new_tuple = fields.iter().all(|(name, _)| name.parse::<usize>().is_ok());
        let mut sorted: Vec<&(String, String)> = fields.iter().collect();
        sorted.sort_by_key(|(name, _)| name.parse::<usize>().unwrap_or(usize::MAX));
        let value = |old_field: &str| format!("old.{old_field}");
        let body = if new_tuple {
            format!(
                "{path}({})",
                sorted.iter().map(|(_, old_field)| value(old_field)).collect::<Vec<_>>().join(", ")
            )
        } else {
            format!(
                "{path} {{ {} }}",
                fields
                    .iter()
                    .map(|(new_field, old_field)| format!("{new_field}: {}", value(old_field)))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        Ok(format!(
            "#[relation] fn {short}_relation_{number}{generics}(old: {old_type}) -> {new_type} {{ {body} }}"
        ))
    }
}
