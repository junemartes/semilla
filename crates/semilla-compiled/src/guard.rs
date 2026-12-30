//! The oracle of a check that does not build each step.
//!
//! A command can leave a step with no body data: a step that the command does not check, a
//! syntax-only check, and a command with no normal oracle. [`Guard`] gives such a step the default
//! answers, or the records that the store has from an earlier build. Each other step gets the
//! answers of the normal oracle.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use semilla_core::Step;
use semilla_repo::buildcode::BuildCode;

use crate::oracle::NormalOracle;

/// Gives no body data for the steps that the command does not check (`--no-build-code`): these
/// steps get the answers of phase 1. With no normal oracle (`--no-bodies`), each step gets the
/// answers of an oracle with no data (`NoOracle`): the default answers of the trait.
pub struct Guard<'a> {
    /// The normal oracle of the command, or `None` for a command with no normal oracle.
    pub inner: Option<&'a NormalOracle>,
    /// [R112.2-6] The reader of the store of a command with no build: it gives the front end
    /// record and the name record of a version that an earlier build made.
    pub stored: &'a NormalOracle,
    /// The index of each step that the command does not check.
    pub skip: &'a BTreeSet<usize>,
    /// The build code state of the change set: it gives the build code files of a step.
    pub code: &'a BuildCode,
}

impl<'a> Guard<'a> {
    /// The oracle of a step that gets body data: `None` for a step that the command does not
    /// check, a syntax-only check (R83.1-3), and a command with no normal oracle.
    fn on(&self, step: &Step) -> Option<&'a NormalOracle> {
        if step.syntax_only || self.skip.contains(&step.index) {
            None
        } else {
            self.inner
        }
    }
}

impl semilla_verify::BodyOracle for Guard<'_> {
    type Store = crate::recstore::PhaseDb;

    fn phase_store(&self, step: &Step) -> Option<std::sync::Arc<crate::recstore::PhaseDb>> {
        self.inner.and_then(|inner| inner.phase_store(step))
    }

    /// [R127-7] A step that this command does not build reads the records of the expanded code
    /// from the store (R112.2-6), and the stored outcome of their compare too.
    fn macro_store(&self, step: &Step) -> Option<std::sync::Arc<crate::recstore::PhaseDb>> {
        self.on(step).unwrap_or(self.stored).phase_store(step)
    }

    fn compare(&self, step: &Step, renames: &BTreeMap<String, String>, added: &[String]) -> Result<Vec<semilla_verify::BodyComparison>> {
        self.on(step).map_or(Ok(Vec::new()), |inner| inner.compare(step, renames, added))
    }

    fn compare_with(
        &self,
        step: &Step,
        renames: &BTreeMap<String, String>,
        added: &[String],
        opaque: &(impl semilla_verify::OpaqueInputs + ?Sized),
    ) -> Result<Vec<semilla_verify::BodyComparison>> {
        self.on(step)
            .map_or(Ok(Vec::new()), |inner| inner.compare_with(step, renames, added, opaque))
    }

    fn facts(&self, step: &Step) -> Result<Option<Vec<semilla_verify::BodyFacts>>> {
        self.on(step).map_or(Ok(None), |inner| inner.facts(step))
    }

    fn truths(&self, step: &Step) -> Result<[Vec<semilla_verify::ConfigTruth>; 2]> {
        self.on(step).map_or_else(|| Ok(Default::default()), |inner| inner.truths(step))
    }

    fn truths_guess(&self, step: &Step) -> Option<[Vec<semilla_verify::ConfigTruth>; 2]> {
        self.on(step).and_then(|inner| inner.truths_guess(step))
    }

    fn defs(&self, step: &Step) -> Result<[semilla_verify::DefMap; 2]> {
        self.on(step).map_or_else(|| Ok(Default::default()), |inner| inner.defs(step))
    }

    fn build_code_files(&self, step: &Step) -> Vec<(String, String)> {
        self.code.host_files(step)
    }

    fn set_selections(&self, step: &Step, selections: &[semilla_verify::Selection]) -> Result<bool> {
        self.on(step).map_or(Ok(false), |inner| inner.set_selections(step, selections))
    }

    fn full_list(&self, step: &Step) -> bool {
        self.on(step).is_none_or(|inner| inner.full_list(step))
    }

    fn other_configs(&self, step: &Step) -> Vec<semilla_verify::OtherConfig> {
        self.on(step).map_or_else(Vec::new, |inner| inner.other_configs(step))
    }

    fn feature_table(&self, step: &Step) -> Option<semilla_verify::FeatureTable> {
        self.on(step).and_then(|inner| inner.feature_table(step))
    }

    fn equivalence(
        &self,
        step: &Step,
        renames: &BTreeMap<String, String>,
        queries: &[semilla_verify::equiv::Query],
    ) -> Vec<Option<semilla_verify::equiv::Answer>> {
        self.on(step)
            .map_or_else(|| vec![None; queries.len()], |inner| inner.equivalence(step, renames, queries))
    }

    fn instances(&self, step: &Step, renames: &BTreeMap<String, String>) -> Vec<semilla_verify::equiv::InstanceLine> {
        self.on(step).map_or_else(Vec::new, |inner| inner.instances(step, renames))
    }

    fn tree_renames(&self, step: &Step) -> Option<BTreeMap<String, String>> {
        self.on(step).and_then(|inner| inner.tree_renames(step))
    }

    fn tree_pairs(&self, step: &Step) -> Option<std::sync::Arc<Vec<semilla_core::places::PairPlaces>>> {
        self.on(step).and_then(|inner| inner.tree_pairs(step))
    }

    /// [R147-1] A step that this command does not build has the map of its tree intent file too.
    fn tree_map(&self, step: &Step) -> Option<semilla_verify::TreeMapData> {
        self.on(step).unwrap_or(self.stored).tree_map(step)
    }

    fn expansions(&self, step: &Step) -> Option<std::sync::Arc<[Vec<semilla_verify::expand::ExpansionUnit>; 2]>> {
        self.on(step).and_then(|inner| inner.expansions(step))
    }

    /// [R119-8] A step that this command does not build has the macro records of the store, by
    /// the same key and reader as its front end record (R112.2-6). With no stored record of a
    /// version, the fit on the expanded code waits.
    fn macro_units(&self, step: &Step) -> Option<std::sync::Arc<[Vec<semilla_verify::expand::ExpansionUnit>; 2]>> {
        match self.on(step) {
            Some(inner) => inner.expansions(step),
            None if step.syntax_only || self.skip.contains(&step.index) => None,
            None => match self.stored.stored_units(step) {
                [Some(old), Some(new)] => Some(std::sync::Arc::new([old, new])),
                _ => None,
            },
        }
    }

    /// [R112.2-1] A step that this command does not build (the fast run, the map of pass A
    /// before the build) has the front end record of each version that the store has
    /// (R112.2-6); each other version waits for the front end. A step whose build code the
    /// command does not run never gets the record: the cause says so (R113-2). The check of the
    /// virtual crate of an expansion compare has no compiler data.
    fn front(&self, step: &Step) -> Option<[semilla_core::front::FrontState; 2]> {
        use semilla_core::front::FrontState;
        match self.on(step) {
            Some(inner) => inner.front(step),
            None if step.syntax_only => None,
            None if self.skip.contains(&step.index) => {
                Some([(); 2].map(|()| FrontState::Gap("the command does not run the build code that the change set changes".to_string())))
            }
            None => Some(
                self.stored
                    .stored_units(step)
                    .map(|units| units.map_or(FrontState::Waits, |units| semilla_verify::expand::ExpansionUnit::front_state(&units))),
            ),
        }
    }

    /// [R123-12] A step that this command does not build has the doc test record of each
    /// version that the store has; each other version waits for the record.
    fn doc_tests(&self, step: &Step) -> Option<[semilla_core::doctests::DocTestState; 2]> {
        use semilla_core::doctests::DocTestState;
        match self.on(step) {
            Some(inner) => inner.doc_tests(step),
            None if step.syntax_only => None,
            None => Some(
                self.stored
                    .stored_units(step)
                    .map(|units| units.map_or(DocTestState::Waits, |units| semilla_verify::expand::ExpansionUnit::doc_test_state(&units))),
            ),
        }
    }

    /// [R112.2-6] A step that this command does not build has the name record of each version
    /// that the store has (the same reader as the front end record); each other version has no
    /// index, so its names wait.
    fn names(&self, step: &Step) -> semilla_verify::NameState {
        use semilla_verify::expand::ExpansionUnit;
        match self.on(step) {
            Some(inner) => inner.names(step),
            None if step.syntax_only || self.skip.contains(&step.index) => semilla_verify::NameState::None,
            None => semilla_verify::NameState::Stored(self.stored.stored_units(step).map(|units| {
                units
                    .filter(|units| ExpansionUnit::have_names(units))
                    .map(|units| ExpansionUnit::name_index(&units))
            })),
        }
    }

    fn code_maps(
        &self,
        step: &Step,
        renames: &BTreeMap<String, String>,
        queries: &[semilla_verify::MapQuery],
    ) -> Option<Vec<semilla_verify::MapAnswer>> {
        self.on(step).and_then(|inner| inner.code_maps(step, renames, queries))
    }

    fn equivalence_budget(&self, step: &Step) -> Option<String> {
        self.on(step).and_then(|inner| inner.equivalence_budget(step))
    }

    fn reach(&self, step: &Step, renames: &BTreeMap<String, String>) -> Option<semilla_verify::equiv::ReachReport> {
        self.on(step).and_then(|inner| inner.reach(step, renames))
    }
}
