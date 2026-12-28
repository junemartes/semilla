//! The flow of each file of one step.

use std::collections::BTreeMap;
use std::path::Path;

use semilla_syntax::lang::Lang;
use semilla_transform::Files;

use crate::build::Flows;
use crate::facts::Facts;
use crate::flow::{FileFlow, FlowInput, ProjectFacts};

/// The path and the text of a file.
type Source<'a> = (&'a str, &'a str);

/// The files of the old tree that the step changes or removes.
pub fn changed_files<'a>(old: &'a Files, new: &Files) -> impl Iterator<Item = Source<'a>> {
    old.texts().filter(|(path, text)| new.text(path).as_deref() != Some(*text))
}

impl Flows {
    /// Makes the flow of each file on all threads of the computer.
    #[must_use]
    pub fn of(old: &Files, new: &Files, facts: &Facts) -> Flows {
        let project = ProjectFacts::new(facts);
        let library = facts.library.files.iter().map(|(path, file)| (path.as_str(), file.text.as_str()));
        let new_files: Vec<Source> = new.texts().chain(library).filter(|(path, _)| Lang::of_path(path).is_some()).collect();
        let old_files: Vec<Source> = changed_files(old, new).filter(|(path, _)| Lang::of_path(path).is_some()).collect();
        Flows {
            new: each(&new_files, |(path, text)| {
                let (facts, path) = (project.new_file(path), Path::new(path));
                FlowInput { path, text, facts }.flow()
            }),
            old: each(&old_files, |(path, text)| {
                let (facts, path) = (project.old_file(path), Path::new(path));
                FlowInput { path, text, facts }.old_flow()
            }),
        }
    }
}

fn each(files: &[Source], flow: impl Fn(Source) -> FileFlow + Sync) -> BTreeMap<String, FileFlow> {
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let flow = &flow;
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..workers)
            .map(|first| {
                scope.spawn(move || {
                    let part = files.iter().skip(first).step_by(workers);
                    part.map(|&file| (file.0.to_string(), flow(file))).collect::<Vec<_>>()
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|thread| thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    })
}
