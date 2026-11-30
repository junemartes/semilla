//! [R121-3] A statement of an intent file with an error is alone with its error: the compile of
//! the intent crate runs again without it, so each other statement keeps its compiled form.

use semilla_normal::intent::{Compiled, Diagnostic, Source};

use super::{claim_units, with_claims};

/// The places of one statement in its file: the lines of its attribute statement
/// (`start..end`), and for a file of the method form the lines of its call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    file: String,
    lines: (usize, usize),
    call: Option<(usize, usize)>,
}

impl Place {
    /// True if a line of the file is a line of the statement.
    pub(crate) fn has(&self, file: &str, line: usize) -> bool {
        self.file == file && ((self.lines.0..self.lines.1).contains(&line) || self.call.is_some_and(|(first, last)| (first..=last).contains(&line)))
    }
}

/// The state of the compiles of [`Statements::isolate`].
struct Rounds {
    /// The statements with an error.
    dropped: Vec<usize>,
    /// The error messages of each compile.
    messages: Vec<Diagnostic>,
    /// The last compile without the statements with an error.
    last: Option<Compiled>,
    /// True when the last compile gives no error at another statement, or gives no answer.
    done: bool,
}

/// The statements of the intent files of one compile.
pub(crate) struct Statements<'a> {
    files: &'a [Source],
    units: Vec<(usize, usize, usize, String)>,
    places: Vec<Place>,
    /// The byte range of the call of each statement in a file of the method form.
    calls: Vec<Option<(usize, usize)>>,
}

impl<'a> Statements<'a> {
    pub(crate) fn new(files: &'a [Source], heads: &[(String, Vec<semilla_intent::heads::Head>)]) -> Statements<'a> {
        let units = claim_units(heads, files);
        let lowered: Vec<Option<semilla_intent::methods::Lowered>> =
            files.iter().map(|file| semilla_intent::methods::lower(&file.path, &file.text)).collect();
        let call = |unit: &(usize, usize, usize, String)| {
            lowered[unit.0]
                .as_ref()
                .and_then(|lowered| semilla_intent::methods::call_of(&lowered.calls, &unit.3).cloned())
        };
        let places = units
            .iter()
            .map(|unit| Place {
                file: files[unit.0].path.clone(),
                lines: (unit.1, unit.2),
                call: call(unit).map(|call| (call.line, call.end_line)),
            })
            .collect();
        let calls = units.iter().map(|unit| call(unit).map(|call| (call.start, call.end))).collect();
        Statements { files, units, places, calls }
    }

    /// The statements with an error of rustc or of Semilla at one of their lines.
    fn with_errors(&self, diagnostics: &[Diagnostic], findings: &[semilla_intent::heads::Finding]) -> Vec<usize> {
        let errors: Vec<(&str, usize)> = diagnostics
            .iter()
            .filter(|d| d.level == "error")
            .filter_map(|d| Some((d.file.as_deref()?, d.line)))
            .chain(findings.iter().filter(|f| f.error).map(|f| (f.file.as_str(), f.line)))
            .collect();
        (0..self.places.len())
            .filter(|unit| errors.iter().any(|(file, line)| self.places[*unit].has(file, *line)))
            .collect()
    }

    /// The files with only the statements `kept`: each other statement is blank (its attribute
    /// statement, and the text of its call in a file of the method form), so no line moves.
    fn without(&self, kept: &[usize]) -> Vec<Source> {
        let files: Vec<Source> = self
            .files
            .iter()
            .enumerate()
            .map(|(at, file)| {
                let ranges: Vec<(usize, usize)> = (0..self.units.len())
                    .filter(|unit| self.units[*unit].0 == at && !kept.contains(unit))
                    .filter_map(|unit| self.calls[unit])
                    .collect();
                let text = file
                    .text
                    .char_indices()
                    .map(|(byte, c)| {
                        if c != '\n' && ranges.iter().any(|(start, end)| (*start..*end).contains(&byte)) {
                            ' '
                        } else {
                            c
                        }
                    })
                    .collect();
                Source {
                    path: file.path.clone(),
                    text,
                }
            })
            .collect();
        with_claims(&files, &self.units, kept)
    }

    /// One compile without the statements with an error: the statements with a new error join
    /// them, and each new message joins the messages.
    fn round(&self, rounds: &mut Rounds, again: &impl Fn(&[Source]) -> Option<Compiled>) {
        let kept: Vec<usize> = (0..self.units.len()).filter(|unit| !rounds.dropped.contains(unit)).collect();
        let Some(found) = again(&self.without(&kept)) else {
            rounds.done = true;
            return;
        };
        let more: Vec<usize> = self
            .with_errors(&found.diagnostics, &[])
            .into_iter()
            .filter(|unit| !rounds.dropped.contains(unit))
            .collect();
        let new: Vec<Diagnostic> = found
            .diagnostics
            .iter()
            .filter(|d| d.level == "error" && !rounds.messages.contains(d))
            .cloned()
            .collect();
        rounds.messages.extend(new);
        rounds.done = more.is_empty();
        rounds.dropped.extend(more);
        rounds.last = Some(found);
    }

    /// [R121-3] Each statement with an error is alone with it: the compile runs again without the
    /// statements with an error, until no other statement has one (an error can hide the errors
    /// that come after it). The compiled data are the data of the last compile; the messages are
    /// each message of each compile. The result is the place of each statement with an error.
    /// With no error at a statement, or with an error at each statement, the compile stays.
    pub(crate) fn isolate(
        &self,
        compiled: &mut Compiled,
        findings: &[semilla_intent::heads::Finding],
        again: impl Fn(&[Source]) -> Option<Compiled>,
    ) -> Vec<Place> {
        let mut rounds = Rounds {
            dropped: self.with_errors(&compiled.diagnostics, findings),
            messages: compiled.diagnostics.clone(),
            last: None,
            done: false,
        };
        while !rounds.done && !rounds.dropped.is_empty() && rounds.dropped.len() < self.units.len() {
            self.round(&mut rounds, &again);
        }
        if let Some(found) = rounds.last {
            *compiled = Compiled {
                diagnostics: rounds.messages,
                ok: false,
                took: compiled.took + found.took,
                ..found
            };
        }
        let dropped = rounds.dropped;
        dropped.iter().map(|unit| self.places[*unit].clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A compile of the test: an error at each line with `shop::gone`, and a count of the compiles.
    fn fake(sources: &[Source], count: &std::cell::Cell<usize>) -> Compiled {
        count.set(count.get() + 1);
        let diagnostics: Vec<Diagnostic> = sources
            .iter()
            .flat_map(|source| {
                source
                    .text
                    .lines()
                    .enumerate()
                    .filter(|(_, line)| line.contains("shop::gone"))
                    .map(|(at, _)| Diagnostic {
                        level: "error".into(),
                        code: Some("E0425".into()),
                        message: "cannot find value `gone`".into(),
                        file: Some(source.path.clone()),
                        line: at + 1,
                        column: 1,
                        rendered: String::new(),
                        fixes: Vec::new(),
                    })
            })
            .collect();
        Compiled {
            ok: diagnostics.is_empty(),
            diagnostics,
            ..Default::default()
        }
    }

    fn run(text: &str) -> (Vec<Place>, Compiled, usize) {
        let files = vec![Source {
            path: "i.rs".into(),
            text: text.into(),
        }];
        let (heads, _) = semilla_intent::heads::check("i.rs", text);
        let count = std::cell::Cell::new(0);
        let mut compiled = fake(&files, &count);
        let places = Statements::new(&files, &[("i.rs".to_string(), heads)]).isolate(&mut compiled, &[], |sources| Some(fake(sources, &count)));
        (places, compiled, count.get())
    }

    #[test]
    fn a_statement_with_an_error_is_alone_with_it_and_the_others_compile_again() {
        let text = "use semilla_intent::prelude::*;\n\n#[same(shop::a)]\nfn a_same() {}\n\n#[same(shop::gone)]\nfn gone_same() {}\n\n#[same(shop::c)]\nfn c_same() {}\n";
        let (places, compiled, count) = run(text);
        assert_eq!(count, 2, "one more compile without the statement");
        assert_eq!(places.len(), 1);
        assert!(
            places[0].has("i.rs", 6) && !places[0].has("i.rs", 3) && !places[0].has("i.rs", 9),
            "{places:?}"
        );
        // The message of the first compile stays.
        assert_eq!(compiled.diagnostics.iter().map(|d| d.line).collect::<Vec<_>>(), [6]);
        // The negative cases: an error at each statement, and an error of the file, keep the
        // first compile.
        let each = text.replace("shop::a", "shop::gone").replace("shop::c", "shop::gone");
        let (places, _, count) = run(&each);
        assert_eq!((places.len(), count), (3, 1));
        let file = text.replace("shop::gone", "shop::b").replace("prelude::*", "shop::gone");
        let (places, compiled, count) = run(&file);
        assert_eq!((places.len(), count, compiled.diagnostics.len()), (0, 1, 1));
    }
}
