//! [R103.2-1] The field table of a conversion from the old value to the new value.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::Workspace;

use super::{
    Agg, Chain, Class, Line, Proj, RULE_BORROW, RULE_FORM, RULE_TABLE, TypeMap, arm_variants, chain_text, classify, definitions, generic_names,
    old_text, parse_agg, reads, strip_projs, tree_fields, tuple_parts, type_path,
};
use crate::rewrites::{Mir, parse_mir, strip_facade};

/// The state of the read of the field table of a conversion.
pub(super) struct FieldTable {
    mir: Mir,
    /// The definition of each local of the conversion.
    defs: BTreeMap<usize, (usize, String)>,
    /// The old variant of each block of a match arm.
    arms: BTreeMap<usize, String>,
    /// The old type and the new type, with no facade.
    old: String,
    new: String,
    new_path: String,
    /// The fields of each variant of the new type.
    new_fields: BTreeMap<String, Vec<String>>,
    map: TypeMap,
    /// The variants (the empty key for a struct) that a result makes.
    produced: BTreeSet<String>,
    /// The old places that a new field maps.
    mapped_old: BTreeSet<Vec<Proj>>,
    lines: Vec<(Vec<Proj>, Line)>,
    /// For each made variant: the old variant of its arm, and true if each field maps.
    variant_ok: BTreeMap<String, (Option<String>, bool)>,
}

impl FieldTable {
    /// The types of a conversion and their fields, or the cause of a form that Semilla does
    /// not read.
    pub(super) fn new(text: &str, trees: [&Workspace; 2]) -> Result<Self, String> {
        let mir = parse_mir(text);
        if mir.args != 1 {
            return Err(format!(
                "the conversion has {} parameter(s): it has one, the old value ({RULE_FORM})",
                mir.args
            ));
        }
        let old = strip_facade(mir.locals.get(&1).map_or("", String::as_str));
        let new = strip_facade(&mir.ret);
        let Some((new_path, new_args)) = type_path(&new) else {
            return Err(format!("the new type `{new}` is not a struct or an enum of the new tree ({RULE_FORM})"));
        };
        if old.starts_with('&') || new.starts_with('&') {
            return Err(format!(
                "the old value `{old}` is a reference: the conversion takes the old value ({RULE_FORM})"
            ));
        }
        let holes = generic_names(text);
        let defs = definitions(&mir);
        let arms = arm_variants(&mir, &defs);
        let mut map = TypeMap {
            new_path: new_path.clone(),
            new_args,
            old: old.clone(),
            holes,
            ..TypeMap::default()
        };
        // The fields of the old type.
        if let Some(parts) = tuple_parts(&old) {
            map.old_fields
                .insert(String::new(), (0..parts.len()).map(|index| index.to_string()).collect());
        } else if let Some((old_path, _)) = type_path(&old) {
            match tree_fields(trees[0], &old_path) {
                Some(fields) => map.old_fields = fields,
                None => {
                    return Err(format!(
                        "the old type `{old}` is not a tuple, a struct, or an enum of the old tree ({RULE_FORM})"
                    ));
                }
            }
        } else {
            return Err(format!("the old type `{old}` is not a tuple, a struct, or an enum ({RULE_FORM})"));
        }
        let Some(new_fields) = tree_fields(trees[1], &new_path) else {
            return Err(format!("the new type `{new}` is not a struct or an enum of the new tree ({RULE_FORM})"));
        };
        Ok(FieldTable {
            mir,
            defs,
            arms,
            old,
            new,
            new_path,
            new_fields,
            map,
            produced: BTreeSet::new(),
            mapped_old: BTreeSet::new(),
            lines: Vec::new(),
            variant_ok: BTreeMap::new(),
        })
    }

    /// The results: each `_0 = …`.
    pub(super) fn results(&mut self) -> Result<(), String> {
        let elements = std::mem::take(&mut self.mir.elements);
        let found = elements.iter().try_for_each(|(element, block)| self.result(element, *block));
        self.mir.elements = elements;
        found?;
        if self.produced.is_empty() {
            return Err(format!(
                "the conversion makes no value of `{}`: each path of its code ends before a result ({RULE_TABLE})",
                self.new
            ));
        }
        Ok(())
    }

    /// The lines of one element of the conversion, if it is a result.
    fn result(&mut self, element: &str, block: usize) -> Result<(), String> {
        let Some(value) = element.strip_prefix("_0 = ") else {
            return Ok(());
        };
        let value = value.split(" -> [").next().unwrap_or(value);
        let agg = match parse_agg(value) {
            Some((agg, len)) if len == value.len() => Some(agg),
            _ => match classify(value, &self.defs, 0) {
                Class::Nested(agg) => Some(agg),
                _ => None,
            },
        };
        let Some(agg) = agg.filter(|agg| strip_facade(&agg.path) == self.new_path) else {
            return Err(format!(
                "the result of the conversion is not a value of `{}` made at its place (`_0 = {}`): Semilla reads the fields of a struct or a variant expression ({RULE_TABLE})",
                self.new,
                strip_facade(value)
            ));
        };
        let variant = agg.variant.as_ref().map(|variant| strip_facade(variant));
        let key = variant.clone().unwrap_or_default();
        if !self.produced.insert(key.clone()) {
            return Err(format!(
                "the conversion makes the variant `{key}` at two places: Semilla reads one place for each variant ({RULE_TABLE})"
            ));
        }
        let old_variant = self.arms.get(&block).cloned();
        let mut all = true;
        // The leaves of the aggregate (a nested struct expression gives a chain).
        let mut todo: Vec<(Vec<Proj>, Agg)> = vec![(variant.iter().map(|variant| Proj::Down(variant.clone())).collect(), agg)];
        while let Some((prefix, agg)) = todo.pop() {
            for (name, operand) in &agg.fields {
                let mut chain = prefix.clone();
                chain.push(Proj::Field(strip_facade(name), String::new()));
                if let Some(inner) = self.field(chain.clone(), operand, old_variant.as_ref(), &mut all) {
                    todo.push((chain, inner));
                }
            }
        }
        self.variant_ok.insert(key, (old_variant, all));
        Ok(())
    }

    /// The line of one new field, or the inner aggregate of a nested struct expression. `all`
    /// becomes false for a field that does not map.
    fn field(&mut self, chain: Vec<Proj>, operand: &str, old_variant: Option<&String>, all: &mut bool) -> Option<Agg> {
        let shown = chain_text(&chain);
        match classify(operand, &self.defs, 0) {
            Class::Nested(inner) => return Some(inner),
            Class::Maps(old_projs) => {
                let old_projs = strip_projs(&old_projs);
                // A second new field of one old field, or of a part of it, is no map.
                let overlap = self.overlaps(&old_projs);
                let down_ok = match (old_variant, old_projs.first()) {
                    (Some(arm), Some(Proj::Down(down))) => down == arm,
                    (Some(_), _) => old_projs.is_empty(),
                    (None, Some(Proj::Down(_))) => false,
                    (None, _) => true,
                };
                if overlap || !down_ok {
                    *all = false;
                    let detail = if overlap {
                        format!("a second copy of `{}`", old_text(&self.old, &old_projs))
                    } else {
                        format!("from `{}` in another arm", old_text(&self.old, &old_projs))
                    };
                    self.other(chain, shown, "computed", detail);
                } else {
                    self.maps(chain, shown, old_projs, String::new(), false);
                }
            }
            Class::Borrow(old_projs) => {
                // [R106.3-2] A field that is a reference to an old field maps through the
                // borrow; a second reference to the same old field is an alias: no map.
                let old_projs = strip_projs(&old_projs);
                let overlap = self.overlaps(&old_projs);
                if overlap || old_projs.is_empty() || matches!(old_projs.first(), Some(Proj::Down(_))) {
                    *all = false;
                    let detail = if overlap {
                        format!("a second reference to `{}`: an alias", old_text(&self.old, &old_projs))
                    } else {
                        "a reference to the whole old value".to_string()
                    };
                    self.other(chain, shown, "computed", detail);
                } else {
                    self.maps(chain, shown, old_projs, format!("through a borrow ({RULE_BORROW})"), true);
                }
            }
            Class::New(detail) => {
                *all = false;
                self.other(chain, shown, "new", detail);
            }
            Class::Computed(detail) => {
                *all = false;
                self.other(chain, shown, "computed", detail);
            }
        }
        None
    }

    /// True if an old place is a part of a mapped old place, or holds one.
    fn overlaps(&self, old_projs: &[Proj]) -> bool {
        self.mapped_old
            .iter()
            .any(|known| known.starts_with(old_projs) || old_projs.starts_with(known))
    }

    /// The line of a new field that maps an old place, and its chain.
    fn maps(&mut self, chain: Vec<Proj>, shown: String, old_projs: Vec<Proj>, detail: String, borrow: bool) {
        self.mapped_old.insert(old_projs.clone());
        self.lines.push((
            chain.clone(),
            Line {
                new: shown,
                old: old_text(&self.old, &old_projs),
                kind: "maps".into(),
                detail,
            },
        ));
        self.map.chains.push(Chain {
            new: chain,
            old: old_projs,
            borrow,
        });
    }

    /// The line of a new field that maps no old place.
    fn other(&mut self, chain: Vec<Proj>, shown: String, kind: &str, detail: String) {
        self.lines.push((
            chain,
            Line {
                new: shown,
                old: String::new(),
                kind: kind.into(),
                detail,
            },
        ));
    }

    /// A variant of the new type that no old value converts to.
    pub(super) fn unconverted(&mut self) {
        for variant in self
            .new_fields
            .keys()
            .filter(|variant| !variant.is_empty() && !self.produced.contains(*variant))
        {
            self.lines.push((
                vec![Proj::Down(variant.clone())],
                Line {
                    new: variant.clone(),
                    old: String::new(),
                    kind: "new".into(),
                    detail: "no old value converts to this variant".into(),
                },
            ));
        }
    }

    /// [R103.2-1] Each field of the old type that the conversion does not read is dropped.
    pub(super) fn dropped(&mut self) {
        let mut read = BTreeSet::new();
        let mut whole = false;
        for (element, _) in &self.mir.elements {
            reads(element, &BTreeMap::new(), 0, &mut read, &mut whole);
        }
        let read: Vec<Vec<Proj>> = read.iter().map(|projs| strip_projs(projs)).collect();
        if whole {
            return;
        }
        for (variant, fields) in &self.map.old_fields {
            for field in fields {
                let field_proj = Proj::Field(field.clone(), String::new());
                let is_read = read.iter().any(|projs| {
                    let skip = usize::from(matches!(projs.first(), Some(Proj::Down(down)) if down == variant));
                    (variant.is_empty() || skip == 1)
                        && projs
                            .get(skip)
                            .is_some_and(|proj| matches!((proj, &field_proj), (Proj::Field(a, _), Proj::Field(b, _)) if a == b))
                });
                if !is_read {
                    let shown = if variant.is_empty() {
                        old_text(&self.old, &[Proj::Field(field.clone(), String::new())])
                    } else {
                        field.clone()
                    };
                    self.lines.push((
                        Vec::new(),
                        Line {
                            new: String::new(),
                            old: shown,
                            kind: "dropped".into(),
                            detail: "the conversion does not read it".into(),
                        },
                    ));
                }
            }
        }
    }

    /// The variants that map, the blocked chains, and the lines of the table.
    pub(super) fn finish(mut self) -> Result<TypeMap, String> {
        let map = &mut self.map;
        // The variants that map: each field of the old variant and of the new variant maps.
        for (new_variant, (old_variant, all)) in &self.variant_ok {
            if new_variant.is_empty() || !*all {
                continue;
            }
            let Some(old_variant) = old_variant else { continue };
            let old_count = map.old_fields.get(old_variant).map_or(0, Vec::len);
            let mapped = map
                .chains
                .iter()
                .filter(|chain| chain.new.first() == Some(&Proj::Down(new_variant.clone())))
                .count();
            if old_count == mapped {
                map.variants.push((new_variant.clone(), old_variant.clone()));
            }
        }
        for (number, (chain, line)) in self.lines.iter().enumerate() {
            if line.kind != "maps" && !chain.is_empty() {
                map.blocked.push((chain.clone(), number));
            }
        }
        map.lines = self.lines.into_iter().map(|(_, line)| line).collect();
        if map.lines.is_empty() {
            return Err(format!("the conversion gives no field of `{}` ({RULE_TABLE})", self.new));
        }
        Ok(self.map)
    }
}
