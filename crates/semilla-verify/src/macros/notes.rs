//! [R147-4] [R147-5] The changed pairs of macro calls of a step with a tree intent file, for the
//! judgment: one entry for each pair of calls whose expansion changes (R147-3), and for each
//! compiled difference of a body that a macro call makes, its call.
//!
//! The call of a made body is the pair of calls whose place on one side holds the outermost macro
//! call of the body in the records of the driver on that side: the driver gives the place of the
//! first call of the source in the chain of the body (for a derive, the path of the derive in the
//! list), and a call of the source is the first expansion of its chain (for a derive, the
//! `#[derive]` attribute that holds the list). The places of two calls of the source do not
//! overlap. One call of the source in two units (a library and its test unit) with equal data is
//! one entry.

use semilla_core::causes::{CallPlace, ChangedCall, CompiledCauses};

use super::{CallResult, DirectKind, Outcome};

impl Outcome {
    /// [R147-4] [R147-5] Gives the compiled causes the changed pairs of calls, and each compiled
    /// difference of a made body the index of its changed pair (none when its expansion is
    /// equal). `bodies` has the macro calls of each made body by its name.
    pub(crate) fn judge(&self, bodies: &[crate::BodyComparison], trees: [&semilla_syntax::Workspace; 2], compiled: &mut CompiledCauses) {
        let mut calls: Vec<ChangedCall> = Vec::new();
        let index: Vec<usize> = self
            .calls
            .iter()
            .map(|result| {
                let changed = result.changed_call(trees);
                calls.iter().position(|known| *known == changed).unwrap_or_else(|| {
                    calls.push(changed);
                    calls.len() - 1
                })
            })
            .collect();
        let places: std::collections::BTreeMap<&str, &[CallPlace]> = bodies.iter().map(|body| (body.name.as_str(), body.calls.as_slice())).collect();
        for difference in &mut compiled.differences {
            let Some(made) = difference.made.as_mut() else { continue };
            let own = places.get(difference.body.as_str()).copied().unwrap_or_default();
            made.call = self
                .calls
                .iter()
                .enumerate()
                .filter_map(|(at, result)| Some((at, own.iter().find_map(|place| result.holds(place))?)))
                .min_by_key(|(_, size)| *size)
                .map(|(at, _)| index[at]);
            if let Some(changed) = made.call.and_then(|at| calls.get_mut(at))
                && !changed.bodies.contains(&difference.body)
            {
                changed.bodies.push(difference.body.clone());
            }
        }
        compiled.calls = calls;
    }
}

impl CallResult {
    /// The size of the place of the call of this pair on one side, when it holds the outermost
    /// macro call of a made body.
    fn holds(&self, (old, file, (start, end)): &CallPlace) -> Option<usize> {
        self.ranges[usize::from(!*old)]
            .as_ref()
            .filter(|(at, from, to)| at == file && from <= start && end <= to)
            .map(|(_, from, to)| to - from)
    }

    /// [R147-5] The entry of the pair for the note of the judgment.
    fn changed_call(&self, trees: [&semilla_syntax::Workspace; 2]) -> ChangedCall {
        let (place, expansion) = match &self.places {
            [Some(old), Some(new)] if old == new => (new.clone(), "changed"),
            [Some(old), Some(new)] => (format!("{new} (old: {old})"), "changed"),
            [None, Some(new)] => (format!("{new} (added)"), "added"),
            [Some(old), None] => (format!("{old} (removed)"), "removed"),
            [None, None] => ("no place in the source".to_string(), "changed"),
        };
        // An old place is `FILE:-LINE` in the command (R63.5-1).
        let command = match &self.places {
            [_, Some(new)] => new.clone(),
            [Some(old), None] => old.rsplit_once(':').map_or_else(|| old.clone(), |(file, line)| format!("{file}:-{line}")),
            [None, None] => format!("{}!", self.name),
        };
        let context = self
            .context
            .clone()
            .or_else(|| self.moves.then(|| "only the position changes (R128-16)".to_string()));
        let lines = [0, 1]
            .into_iter()
            .filter_map(|side| {
                let (file, start, end) = self.ranges[side].as_ref()?;
                let text = trees[side].rust_files.get(file)?;
                Some(semilla_core::treejudge::Lines {
                    old: side == 0,
                    file: file.clone(),
                    first: super::Lines::pos(text, *start).0,
                    last: super::Lines::pos(text, *end).0,
                })
            })
            .collect();
        ChangedCall {
            call: self.form(),
            place,
            command,
            lines,
            expansion: expansion.to_string(),
            direct: self.direct.iter().map(|direct| (direct.statement, direct.kind.words())).collect(),
            items: self.items.kept + self.items.new.len(),
            new_items: self.items.new.clone(),
            removed_items: self.items.removed.clone(),
            record: self.definitions.clone(),
            context,
            bodies: Vec::new(),
        }
    }

    /// The call as the source writes it: `make!`, `#[derive(Named)]`, `#[test]`.
    pub(super) fn form(&self) -> String {
        match self.kind.as_str() {
            "bang" => format!("{}!", self.name),
            "derive" => format!("#[derive({})]", self.name),
            "attr" => format!("#[{}]", self.name),
            kind => format!("{kind} {}", self.name),
        }
    }
}

impl DirectKind {
    /// [R147-2] The kind of a direct change in words.
    pub(super) fn words(&self) -> String {
        match self {
            DirectKind::Definition(path) => format!("the definition of the macro `{path}` changes"),
            DirectKind::ProcCrate(name) => format!("the code of the proc macro crate `{name}` changes"),
            DirectKind::Input => "the input of the call changes".to_string(),
        }
    }
}
