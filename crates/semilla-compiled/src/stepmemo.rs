//! The step results that a check keeps: the results of one process ([`StepMemo`]) and the results
//! in the database of the cache folder ([`StoredSteps`]). A second check of an equal step with
//! equal inputs reads its result, and does no compare.

use std::collections::BTreeMap;

use semilla_core::Step;
use semilla_verify::StepOutcome;

/// The step results of one process.
pub struct StepMemo {
    /// The result of each step that this process checked, by the key of the step and the inputs.
    pub results: BTreeMap<String, StepOutcome>,
    /// The inputs of a step check that the step does not have: the mode, the phase, and the
    /// build code state.
    pub inputs: String,
    /// [R93.1-1] The stored step results of the database (design 93.1), or `None`.
    pub stored: Option<StoredSteps>,
}

/// [R93.1-1] The stored step results of the database of the cache folder.
pub struct StoredSteps {
    /// The database of the cache folder.
    pub db: std::sync::Arc<semilla_repo::db::Db>,
    /// The inputs of the check of each step (by its index) that the step does not have: the
    /// mode, the phase, the build code state of its two trees, the tools, and the settings.
    pub inputs: BTreeMap<usize, String>,
    /// The log of the configurations of the oracle (the output reads it).
    pub log: crate::oracle::ConfigLog,
    /// The start of the list of the read records folders for the check that runs now.
    pub noted: usize,
}

/// [R93.1-1] The stored form of a step result: the result, the configurations of the step (the
/// log of the oracle), and the records folders that the check read (their warnings).
#[derive(serde::Deserialize)]
struct StoredStep {
    outcome: StepOutcome,
    configs: Option<crate::oracle::StepConfigs>,
    folders: Vec<std::path::PathBuf>,
}

/// [R93.7-1] The write form of [`StoredStep`]: it borrows the result (no copy in memory).
#[derive(serde::Serialize)]
struct StoredStepRef<'a> {
    outcome: &'a StepOutcome,
    configs: Option<crate::oracle::StepConfigs>,
    folders: Vec<std::path::PathBuf>,
}

/// [R93.6-1] The phase name of the stored step results in the timing lines.
pub(crate) const STEP_STORE_PHASE: &str = "the stored step results (design 93)";

impl StoredSteps {
    /// The key text of the result of a step, or `None` (a step with no inputs).
    fn key(&self, step: &Step) -> Option<String> {
        let inputs = self.inputs.get(&step.index)?;
        // The result of the build check is not an input of the check (as in the memo). The
        // syntax state of a step is not in its JSON.
        let plain = step.with_no_check();
        let text = format!("{}\nsyntax only {}\n{inputs}", serde_json::to_string(&plain).ok()?, step.syntax_only);
        Some(crate::recstore::step_key(&step.tree_before, &step.tree_after, &text))
    }

    /// [R96.1-1] True if the store has a result of the step (no read of the result).
    fn has(&self, step: &Step) -> bool {
        let Some(key) = self.key(step) else { return false };
        self.db
            .get(semilla_repo::db::Kind::Step, &key, crate::recstore::STEP_FORMAT, |_| Some(()))
            .is_some()
    }

    fn get(&mut self, step: &Step) -> Option<StepOutcome> {
        let key = self.key(step)?;
        let started = std::time::Instant::now();
        let found = self.db.get(semilla_repo::db::Kind::Step, &key, crate::recstore::STEP_FORMAT, |payload| {
            serde_json::from_slice::<StoredStep>(payload).ok()
        });
        semilla_core::timing::add(STEP_STORE_PHASE, started);
        let Some(found) = found else {
            semilla_core::timing::count(STEP_STORE_PHASE, "step results computed", 1);
            self.noted = crate::oracle::noted_count();
            return None;
        };
        semilla_core::timing::count(STEP_STORE_PHASE, "step results from the store", 1);
        // The output reads the configurations of the step and the warnings of its folders.
        if let Some(configs) = found.configs
            && let Ok(mut all) = self.log.lock()
        {
            all.insert((step.tree_before.clone(), step.tree_after.clone()), configs);
        }
        crate::oracle::note_folders(&found.folders);
        Some(found.outcome)
    }

    fn put(&mut self, step: &Step, outcome: &StepOutcome) {
        let Some(key) = self.key(step) else { return };
        let configs = self
            .log
            .lock()
            .ok()
            .and_then(|all| all.get(&(step.tree_before.clone(), step.tree_after.clone())).cloned());
        let stored = StoredStepRef {
            outcome,
            configs,
            folders: crate::oracle::noted_since(self.noted),
        };
        let started = std::time::Instant::now();
        if let Ok(payload) = semilla_core::stored::lossless(|| serde_json::to_vec(&stored)) {
            semilla_core::timing::count(STEP_STORE_PHASE, "bytes written", payload.len() as u64);
            let _ = self.db.put(&[(semilla_repo::db::Kind::Step, key, crate::recstore::STEP_FORMAT, payload)]);
        }
        semilla_core::timing::add(STEP_STORE_PHASE, started);
    }
}

impl StepMemo {
    /// [R96.1-1] True if the memo or the store has the result of the step. The check reads no
    /// result and counts nothing.
    #[must_use]
    pub fn has(&self, step: &Step) -> bool {
        self.results.contains_key(&self.key(step)) || self.stored.as_ref().is_some_and(|stored| stored.has(step))
    }

    fn key(&self, step: &Step) -> String {
        // The result of the build check (design 53) is not an input of the step check. The
        // record gets it after the check, and the stored step must find the result of the check.
        let step = step.with_no_check();
        format!("{}\n{}", serde_json::to_string(&step).unwrap_or_default(), self.inputs)
    }
}

impl semilla_verify::StepCache for StepMemo {
    fn get(&mut self, step: &Step) -> Option<StepOutcome> {
        if let Some(found) = self.results.get(&self.key(step)) {
            return Some(found.clone());
        }
        // [R93.1-1] A result of an earlier command, from the store.
        let found = self.stored.as_mut()?.get(step)?;
        self.results.insert(self.key(step), found.clone());
        Some(found)
    }

    fn put(&mut self, step: &Step, outcome: &StepOutcome) {
        // A step with an error of the build can give a different result on the next run.
        if outcome.report.shown.errors.is_empty() {
            self.results.insert(self.key(step), outcome.clone());
            if let Some(stored) = self.stored.as_mut() {
                stored.put(step, outcome);
            }
        }
    }
}

#[cfg(test)]
mod store_tests {
    fn stored(inputs: &str) -> super::StoredSteps {
        let dir = tempfile::tempdir().unwrap().keep();
        let db = semilla_repo::db::open_database(&dir).unwrap();
        super::StoredSteps {
            db,
            inputs: [(0, inputs.to_string())].into_iter().collect(),
            log: std::sync::Arc::default(),
            noted: 0,
        }
    }

    fn step() -> semilla_core::Step {
        semilla_core::Step {
            index: 0,
            intent: "the step".into(),
            claims: Vec::new(),
            tree_before: "a".into(),
            tree_after: "b".into(),
            reasons: super::BTreeMap::default(),
            syntax_only: false,
            build_check: None,
            type_checks: Vec::new(),
            agent: semilla_core::AgentFacts::default(),
            tags: Vec::new(),
            configurations: None,
        }
    }

    // [R93.1-2] The key of a stored step result has each input of the check: an equal step
    // with equal inputs has the same key, and the result of the build check is not an input.
    // rule+ R93.1-4
    #[test]
    fn an_equal_step_with_equal_inputs_has_the_same_key() {
        let store = stored("mode Run");
        let mut checked = step();
        checked.build_check = Some(semilla_core::BuildCheck::Passes);
        assert_eq!(store.key(&step()), store.key(&checked));
        assert!(store.key(&step()).is_some());
    }

    // [R93.1-2] The negative case: a change of each input gives another key (the pair of trees,
    // the intent files, the configuration list, the claims, the syntax state, and the inputs
    // outside the step: the options, the tools, the build code state).
    // rule- R93.1-4
    #[test]
    fn a_change_of_an_input_gives_another_key() {
        let store = stored("mode Run");
        let key = store.key(&step()).unwrap();
        let mut changes: Vec<semilla_core::Step> = vec![
            semilla_core::Step {
                tree_before: "c".into(),
                ..step()
            },
            semilla_core::Step {
                tree_after: "c".into(),
                ..step()
            },
            semilla_core::Step {
                configurations: Some(vec!["release".into()]),
                ..step()
            },
            semilla_core::Step { syntax_only: true, ..step() },
            semilla_core::Step {
                intent: "another".into(),
                ..step()
            },
        ];
        let mut intent = step();
        intent.agent.tree_intent = Some(semilla_core::IntentFile {
            path: "step.intent".into(),
            text: "pairs".into(),
        });
        changes.push(intent.clone());
        let mut other_text = intent;
        other_text.agent.tree_intent = Some(semilla_core::IntentFile {
            path: "step.intent".into(),
            text: "pairs 2".into(),
        });
        changes.push(other_text);
        for change in &changes {
            assert_ne!(store.key(change).unwrap(), key, "{change:?}");
        }
        assert_ne!(stored("mode NoBuildCode").key(&step()).unwrap(), key);
        // A step with no inputs has no key.
        assert!(store.key(&semilla_core::Step { index: 1, ..step() }).is_none());
    }
}
