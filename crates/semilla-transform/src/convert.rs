//! The converter of the rule "a hole is context" (see "The converter" in `README.md`).
//!
//! - A statement with a hole over a change gets its FORM: for each site, the same change with
//!   the old code of the site and its new code written out (`replace { OLD } => { NEW }`).
//! - The rounds of `refine` then align the two sides top down: each element that is equal on
//!   the two sides becomes a `$keep` hole, and one old and one new element of the same kind
//!   between equal neighbors are a pair whose children align in turn. A changed element with no
//!   equal child stays written: a changed statement is a whole.
//! - The PROOF of a group of forms: the check accepts the file with the forms, after the rounds
//!   of `refine`; no statement of the forms has a hole over a change; and each token that a
//!   statement of the group changed (a token of a site that its local diff does not pair) is
//!   made or removed by a statement of the new file.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use crate::coarse::{Checked, Checker};
use crate::holes::Local;
use crate::intent::{Entry, Op, Parser, Stmt};
use crate::pattern::Pattern;
use crate::refine::Refine;
use crate::stmttokens::{At, StmtTokens};

/// True when the check refuses a statement with a hole over a change; else the statement
/// stays as it is and only `refine` and `convert` write its form.
pub(crate) const REFUSE_HOLE_OVER_CHANGE: bool = false;

/// True when the check refuses a whole added or removed thing that is more than
/// [`SIMILAR_PERCENT`] similar to a candidate (see "The similarity of a whole thing" in
/// `README.md`); else the measure refuses nothing.
pub(crate) const REFUSE_SIMILAR_WHOLE: bool = false;

/// The similarity in percent above which a whole added or removed thing is the same thing with
/// edits.
pub(crate) const SIMILAR_PERCENT: usize = 50;

/// The count of the texts that a `HOLE:` answer shows.
const SHOWN: usize = 2;

/// The count of the rounds of `refine` in the trial of a form.
const FORM_ROUNDS: usize = 8;

/// A form at the byte range of its statement in the intent text.
pub(crate) type Form = ((usize, usize), String);

/// The forms of one site of a statement, the smallest first (the last one writes the whole
/// site), or the one form of the sites with the same old code and the same new code; and the old
/// file and byte range of the site when the form has one site.
pub(crate) struct SiteForm {
    pub(crate) texts: Vec<String>,
    pub(crate) site: Option<(String, usize, usize)>,
}

/// The answer of the converter for one statement with a hole over a change.
#[derive(Clone, Debug)]
pub struct Converted {
    /// The number of the statement.
    pub stmt: usize,
    /// The kind of the statement (`replace`, `rewrite`, ...).
    pub kind: String,
    /// The count of the rounds of `refine` that the file with the form needs before the check
    /// accepts it (0: the form is accepted as it is); `None` when no form is accepted.
    pub rounds: Option<usize>,
    /// Why no form is accepted; empty when a form is accepted.
    pub why: String,
    /// The form, with one line for each line of its code; empty when the tool writes none.
    pub form: String,
}

impl Converted {
    /// The line of `convert`: the rounds of the accepted form, or why the tool has none.
    #[must_use]
    pub fn line(&self) -> String {
        let answer = self
            .rounds
            .map_or_else(|| format!("no form: {}", self.why), |rounds| format!("accepted after {rounds} rounds"));
        let lines = self.form.lines().count();
        format!("convert: statement {} {}: {answer}; form of {lines} lines", self.stmt, self.kind)
    }
}

impl Converted {
    /// The `HOLE:` answer of a statement: its holes over a change, then the converted form
    /// that the check accepts, or why the converter has none.
    fn hole_line(local: &Local, converted: &[Converted]) -> String {
        let shown: Vec<String> = (local.over.iter().take(SHOWN))
            .map(|hole| {
                let text: String = hole.text.chars().take(80).collect();
                let side = if hole.old { "old" } else { "new" };
                format!("{side} \"{}\" line {}: `{text}`", hole.at.0, hole.at.1)
            })
            .collect();
        let more = local.over.len().saturating_sub(SHOWN);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        let mine = converted.iter().find(|converted| converted.stmt == local.stmt);
        let tail = match mine {
            Some(converted) if converted.rounds.is_some() => format!(
                "; the form with the change written and each hole over code that stays (the check accepts it; `refine` writes it, with a `$keep` hole for each part that stays):\n{}",
                crate::coarse::Finer::indent(&converted.form)
            ),
            Some(converted) => format!("; no form that the check accepts ({}): write the change outside a hole", converted.why),
            None => "; write the change outside a hole".to_string(),
        };
        format!(
            "HOLE: a hole of the statement holds code that changes: {}{more}; a hole is context, the code under it stays{tail}",
            shown.join(", ")
        )
    }
}

/// The size of an intent text: its statements, its lines that are not blank, and its tokens.
#[derive(Clone, Copy, Debug)]
pub struct IntentSize {
    pub stmts: usize,
    pub lines: usize,
    pub tokens: usize,
}

impl std::fmt::Display for IntentSize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} statements, {} lines, {} tokens", self.stmts, self.lines, self.tokens)
    }
}

impl crate::Mapping<'_> {
    /// The size of the intent text.
    #[must_use]
    pub fn intent_size(&self) -> IntentSize {
        let entries = Parser::parse(self.text);
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        IntentSize {
            stmts: stmts.len(),
            lines: self.text.lines().filter(|line| !line.trim().is_empty()).count(),
            tokens: crate::source::Source::parse(self.text).tokens.toks.len(),
        }
    }
}

/// What the forms of a file must prove, by the span of each statement.
#[derive(Default)]
pub(crate) struct Proof {
    /// The tokens that each statement changes: true for an old token.
    pub(crate) changed: BTreeMap<(usize, usize), Vec<(bool, At)>>,
    /// The text of each statement with a hole over a change.
    pub(crate) over: BTreeMap<(usize, usize), String>,
    /// For each form: the same form in the scopes of the items around its site, the narrowest
    /// first. A form whose written site fits more than one site gets the next of them.
    pub(crate) wider: BTreeMap<(usize, usize), Vec<String>>,
}

/// The forms that a trial accepts with their rounds, and the reason for each form that it does
/// not accept.
pub(crate) type Trials = (Vec<(Form, usize)>, Vec<((usize, usize), String)>);

/// A trial that the check does not accept: the first answer, and the answer that names each
/// form of the group (by its index), when an answer names one.
struct Refusal {
    why: String,
    named: BTreeMap<usize, String>,
}

/// The words of the answers of a report that refuse a statement or the file.
const REFUSALS: [&str; 5] = ["ERROR", "DIFFERS", "FALSE", "COARSE", "MIXED"];

impl Proof {
    /// The proof of the statements of a file: their changed tokens and the texts of the
    /// statements with a hole over a change.
    pub(crate) fn of(locals: &[Local], stmts: &[&Stmt], text: &str) -> Proof {
        let spans: BTreeMap<usize, (usize, usize)> = stmts.iter().map(|stmt| (stmt.id, stmt.span)).collect();
        let span = |local: &Local| spans.get(&local.stmt).copied();
        Proof {
            changed: locals.iter().filter_map(|local| Some((span(local)?, local.changed.clone()))).collect(),
            over: locals
                .iter()
                .filter(|local| !local.over.is_empty())
                .filter_map(|local| span(local).map(|(lo, hi)| ((lo, hi), text[lo..hi].to_string())))
                .collect(),
            wider: BTreeMap::new(),
        }
    }

    /// The form in the next wider scope than `form`, if there is one.
    fn wider_of(&self, (span, form): &Form) -> Option<Form> {
        let all = self.wider.get(span)?;
        let next = all.iter().position(|wide| wide == form).map_or(0, |k| k + 1);
        all.get(next).map(|wide| (*span, wide.clone()))
    }
}

impl Refusal {
    /// The refusal of a trial whose text `text` has a marker comment before and after each form
    /// of the group (`/* form K */` and `/* form K end */`): each answer of `report` that names a
    /// statement or an intent line inside the markers of a form names that form.
    fn of(text: &str, report: &str) -> Refusal {
        let marks = text.lines().enumerate().flat_map(|(k, line)| {
            let found = line.match_indices("/* form ").filter_map(|(at, _)| {
                let words: Vec<&str> = line[at..].split(' ').take(4).collect();
                match words.as_slice() {
                    [_, _, n, "*/", ..] => Some((n.parse::<usize>().ok()?, false)),
                    [_, _, n, "end"] => Some((n.parse::<usize>().ok()?, true)),
                    _ => None,
                }
            });
            found.map(move |(form, end)| (form, end, k + 1))
        });
        let regions = marks.fold(BTreeMap::new(), |mut regions: BTreeMap<usize, (usize, usize)>, (form, end, line)| {
            let region = regions.entry(form).or_insert((line, line));
            if end {
                region.1 = line;
            }
            regions
        });
        let entries = Parser::parse(text);
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let line_of = |at: usize| text[..at.min(text.len())].matches('\n').count() + 1;
        let stmt_lines: BTreeMap<usize, usize> = stmts.iter().map(|stmt| (stmt.id, line_of(stmt.span.0))).collect();
        let answers = report.lines().filter(|line| REFUSALS.iter().any(|word| line.contains(word)));
        let named = answers.fold(BTreeMap::new(), |mut named: BTreeMap<usize, String>, line| {
            let stmts = Refusal::numbers(line, "statement ").filter_map(|id| stmt_lines.get(&id).copied());
            let lines: Vec<usize> = stmts.chain(Refusal::numbers(line, "intent line ")).collect();
            let forms = regions.iter().filter(|(_, (a, b))| lines.iter().any(|at| a <= at && at <= b));
            forms.for_each(|(form, _)| {
                named.entry(*form).or_insert_with(|| Checker::short(line));
            });
            named
        });
        Refusal {
            why: Checker::why(report),
            named,
        }
    }

    /// The numbers right after each `word` of a line.
    fn numbers<'l>(line: &'l str, word: &'l str) -> impl Iterator<Item = usize> + 'l {
        line.match_indices(word).filter_map(move |(at, _)| {
            let rest = &line[at + word.len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
    }
}

impl Checker<'_> {
    /// The answer of the converter for each statement with a hole over a change, and the forms
    /// that the check accepts.
    pub(crate) fn convert(
        &self,
        stmt_tokens: &StmtTokens,
        (locals, all): (&[Local], &[&Stmt]),
        made: &BTreeMap<usize, Vec<At>>,
        trials: &Cell<usize>,
    ) -> (Vec<Form>, Vec<Converted>) {
        let over: BTreeSet<usize> = locals.iter().filter(|local| !local.over.is_empty()).map(|local| local.stmt).collect();
        let none = Vec::new();
        let stmts: Vec<&Stmt> = all.iter().filter(|stmt| over.contains(&stmt.id)).copied().collect();
        let sites: Vec<(&Stmt, Result<Vec<SiteForm>, String>)> = stmts
            .iter()
            .map(|stmt| (*stmt, stmt_tokens.site_forms(stmt, made.get(&stmt.id).unwrap_or(&none))))
            .collect();
        let chains = Entry::scope_texts(&Parser::parse(self.text));
        let wider: BTreeMap<(usize, usize), Vec<String>> = (sites.iter())
            .filter_map(|(stmt, forms)| Some((stmt, forms.as_ref().ok()?)))
            .map(|(stmt, forms)| {
                (
                    stmt.span,
                    stmt_tokens.variants(forms, chains.get(&stmt.id).map_or(&[][..], Vec::as_slice)),
                )
            })
            .collect();
        let first = |stmt: &Stmt| wider.get(&stmt.span).and_then(|all| all.first()).cloned().unwrap_or_default();
        let written: Vec<(&Stmt, Result<String, String>)> = sites
            .iter()
            .map(|(stmt, forms)| (*stmt, forms.as_ref().map(|_| first(stmt)).map_err(Clone::clone)))
            .collect();
        let forms: Vec<Form> = written
            .iter()
            .filter_map(|(stmt, form)| form.as_ref().ok().map(|form| (stmt.span, form.clone())))
            .collect();
        let proof = Proof {
            wider,
            ..Proof::of(locals, all, self.text)
        };
        let (accepted, refused) = self.proved_forms((&forms, &[]), &proof, trials);
        let answers = written
            .into_iter()
            .map(|(stmt, form)| {
                let kind = stmt.op.two_sided().unwrap_or("statement").to_string();
                let found = accepted.iter().find(|((span, _), _)| *span == stmt.span);
                let rounds = found.map(|(_, rounds)| *rounds);
                let why = match &form {
                    Err(why) => why.clone(),
                    Ok(_) => refused
                        .iter()
                        .find(|(span, _)| *span == stmt.span)
                        .map_or_else(String::new, |(_, why)| why.clone()),
                };
                Converted {
                    stmt: stmt.id,
                    kind,
                    rounds,
                    why,
                    form: found.map_or_else(|| form.unwrap_or_default(), |((_, form), _)| form.clone()),
                }
            })
            .collect();
        (accepted.into_iter().map(|(form, _)| form).collect(), answers)
    }

    /// The forms of `forms` that the check accepts with their proof, on top of the accepted
    /// forms `base`, and the reason for each form that it does not accept. A group whose file
    /// the check accepts is accepted whole. Else each form that an answer of the refusal names
    /// goes out of the group (a form whose written site fits more than one site goes back in a
    /// wider scope), and the rest is tried again. When no answer names a form of the group, the
    /// accepted forms of the first half are found, then those of the second half on top of
    /// them. So the accepted forms are accepted together, and each form is tried.
    pub(crate) fn proved_forms(&self, (forms, base): (&[Form], &[Form]), proof: &Proof, trials: &Cell<usize>) -> Trials {
        if forms.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let refusal = match self.proof_trial((forms, base), proof, trials) {
            Ok(rounds) => return (forms.iter().map(|form| (form.clone(), rounds)).collect(), Vec::new()),
            Err(refusal) => refusal,
        };
        let half = forms.len() / 2;
        if refusal.named.is_empty() && half == 0 {
            return (Vec::new(), forms.iter().map(|(span, _)| (*span, refusal.why.clone())).collect());
        }
        if refusal.named.is_empty() {
            let (a, b) = forms.split_at(half);
            let a = self.proved_forms((a, base), proof, trials);
            let more: Vec<Form> = base.iter().cloned().chain(a.0.iter().map(|(form, _)| form.clone())).collect();
            let b = self.proved_forms((b, &more), proof, trials);
            return ([a.0, b.0].concat(), [a.1, b.1].concat());
        }
        let named = |k: &usize| refusal.named.get(k);
        let wider = |(k, form): (usize, &Form)| {
            let fits = named(&k).is_some_and(|why| why.contains(" fits "));
            fits.then(|| proof.wider_of(form)).flatten()
        };
        let widened: Vec<Form> = forms.iter().enumerate().filter_map(wider).collect();
        let kept = (forms.iter().enumerate())
            .filter(|(k, _)| named(k).is_none())
            .map(|(_, form)| form.clone());
        let next: Vec<Form> = kept.chain(widened.iter().cloned()).collect();
        let out = (forms.iter().enumerate())
            .filter(|(_, (span, _))| !widened.iter().any(|(wide, _)| wide == span))
            .filter_map(|(k, (span, _))| Some((*span, named(&k)?.clone())));
        let out: Vec<((usize, usize), String)> = out.collect();
        let (accepted, refused) = self.proved_forms((&next, base), proof, trials);
        (accepted, [out, refused].concat())
    }

    /// The count of the rounds of `refine` after which the check accepts the file with each
    /// form in place of its statement, and the proof holds; else the refusal. Each form of the
    /// group stands between two marker comments in the trial text, so an answer names it.
    fn proof_trial(&self, (forms, base): (&[Form], &[Form]), proof: &Proof, trials: &Cell<usize>) -> Result<usize, Refusal> {
        let marked = forms
            .iter()
            .enumerate()
            .map(|(k, (span, form))| (*span, format!("/* form {k} */\n{form}\n/* form {k} end */")));
        let first = Refine { text: self.text }.apply(&base.iter().cloned().chain(marked).collect::<Vec<Form>>());
        (0..FORM_ROUNDS)
            .try_fold(first, |text, round| {
                let checked = Checker {
                    old: self.old,
                    new: self.new,
                    text: &text,
                }
                .run_with(crate::coarse::Forms::Trial);
                trials.set(trials.get() + checked.applies);
                if checked.accepted {
                    return Err(self.proves((&checked, &text), forms, proof).map(|()| round));
                }
                if checked.refined.is_empty() {
                    return Err(Err(Refusal::of(&text, &checked.text)));
                }
                Ok(Refine { text: &text }.apply(&checked.refined))
            })
            .err()
            .unwrap_or_else(|| {
                Err(Refusal {
                    why: format!("not accepted after {FORM_ROUNDS} rounds of `refine`"),
                    named: BTreeMap::new(),
                })
            })
    }

    /// The first answer of a report that the check does not accept.
    fn why(report: &str) -> String {
        let found = report
            .lines()
            .find_map(|line| REFUSALS.iter().find(|word| line.contains(*word)).map(|word| (*word, line)));
        found.map_or_else(
            || "the check does not accept the form".to_string(),
            |(word, line)| format!("{word}: {}", Checker::short(line)),
        )
    }

    /// The first 160 characters of a line of a report, with no white space at the ends.
    fn short(line: &str) -> String {
        line.trim().chars().take(160).collect()
    }

    /// True when the accepted file `text` proves the forms: no statement of the forms has a
    /// hole over a change, and the file states each token that a statement of the forms
    /// changed. Else the refusal names the forms that do not hold.
    fn proves(&self, (checked, text): (&Checked, &str), forms: &[Form], proof: &Proof) -> Result<(), Refusal> {
        let pairs = checked.pairs.as_ref().ok_or_else(|| Refusal {
            why: "the result is not the new tree".to_string(),
            named: BTreeMap::new(),
        })?;
        let stmt_tokens = StmtTokens {
            pairs,
            trees: (self.old, self.new),
            text,
        };
        let sides = stmt_tokens.sides();
        let locals = stmt_tokens.locals(&sides);
        let entries = Parser::parse(text);
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let texts: BTreeMap<usize, &str> = stmts.iter().map(|stmt| (stmt.id, &text[stmt.span.0..stmt.span.1])).collect();
        let group: BTreeSet<(usize, usize)> = forms.iter().map(|(span, _)| *span).collect();
        let others: BTreeSet<&str> = proof
            .over
            .iter()
            .filter(|(span, _)| !group.contains(span))
            .map(|(_, text)| text.as_str())
            .collect();
        let stays = (locals.iter())
            .filter(|local| !local.over.is_empty())
            .filter(|local| texts.get(&local.stmt).is_none_or(|text| !others.contains(text)))
            .map(|local| format!("statement {} of the form keeps a hole over a change", local.stmt));
        let stated: BTreeSet<(bool, &At)> = (sides.removed.values().flatten().map(|at| (true, at)))
            .chain(sides.made.values().flatten().map(|at| (false, at)))
            .collect();
        let less = |span: &(usize, usize)| {
            let changed = proof.changed.get(span).map_or(&[][..], Vec::as_slice);
            changed.iter().filter(|(old, at)| !stated.contains(&(*old, at))).count()
        };
        let report: Vec<String> = stays.collect();
        let mut refusal = Refusal::of(
            text,
            &report.iter().map(|line| format!("FALSE: {line}")).collect::<Vec<String>>().join("\n"),
        );
        (forms.iter().enumerate())
            .filter(|(_, (span, _))| less(span) > 0)
            .for_each(|(k, (span, _))| {
                refusal
                    .named
                    .insert(k, format!("the form states {} changed token(s) as kept", less(span)));
            });
        let first = report.first().cloned().or_else(|| refusal.named.values().next().cloned());
        match first {
            None => Ok(()),
            Some(why) => Err(Refusal { why, ..refusal }),
        }
    }
}

impl StmtTokens<'_> {
    /// The `HOLE:` and `SIMILAR:` answers of the switches that are on, by statement.
    pub(crate) fn refusals(&self, (locals, converted): (&[Local], &[Converted]), sides: &crate::mapcount::Sides) -> BTreeMap<usize, Vec<String>> {
        let holes = (locals.iter())
            .filter(|local| REFUSE_HOLE_OVER_CHANGE && !local.over.is_empty())
            .map(|local| (local.stmt, Converted::hole_line(local, converted)));
        let similar = if REFUSE_SIMILAR_WHOLE { self.similar(sides) } else { Vec::new() };
        let similar = similar.iter().filter_map(|thing| Some((thing.stmt, self.similar_line(thing)?)));
        holes.chain(similar).fold(BTreeMap::new(), |mut map, (stmt, line)| {
            map.entry(stmt).or_insert_with(Vec::new).push(line);
            map
        })
    }

    /// The forms of the sites of a statement in the scopes of the items around each site, the
    /// narrowest first: with `n` from 1, the `n` innermost items around the site. The scopes
    /// that hold the statement in the intent file (`chain`) and the items around them are
    /// left out. A form of more than one site (a `rewrite`) gets no scope.
    pub(crate) fn scoped(&self, forms: &[SiteForm], chain: &[String]) -> Vec<String> {
        let flat = |text: &str| text.split_whitespace().collect::<String>();
        let chain: BTreeSet<String> = chain.iter().map(|scope| flat(scope)).collect();
        let labels = |form: &SiteForm| -> Vec<String> {
            let Some((src, (lo, hi))) = form.site.as_ref().and_then(|(file, lo, hi)| Some((self.source(true, file)?, (*lo, *hi)))) else {
                return Vec::new();
            };
            let around = |item: &&crate::scope::ItemScope| {
                let range = item.node.text_range();
                usize::from(range.start()) <= lo && hi <= usize::from(range.end())
            };
            let all: Vec<String> = src.items().iter().filter(around).map(crate::scope::ItemScope::label).collect();
            let inside = all.iter().rposition(|label| chain.contains(&flat(label))).map_or(0, |k| k + 1);
            all[inside..].to_vec()
        };
        let labels: Vec<Vec<String>> = forms.iter().map(labels).collect();
        let wrap = |text: String, label: &String| {
            let body: Vec<String> = text
                .lines()
                .map(|line| if line.is_empty() { String::new() } else { format!("        {line}") })
                .collect();
            format!("{label} {{\n{}\n}}", body.join("\n"))
        };
        let most = labels.iter().map(Vec::len).max().unwrap_or_default();
        let variant = |n: usize| {
            let scoped = forms.iter().zip(&labels).map(|(form, labels)| {
                let from = labels.len().saturating_sub(n);
                labels[from..].iter().rev().fold(form.whole().to_string(), wrap)
            });
            scoped.collect::<Vec<String>>().join("\n")
        };
        (1..=most).map(variant).collect()
    }

    /// The forms of a statement from the forms of its sites, the smallest first: with `n` from
    /// 0, each site with its form `n` (or its last form), then the forms in the scopes of
    /// [`StmtTokens::scoped`].
    pub(crate) fn variants(&self, forms: &[SiteForm], chain: &[String]) -> Vec<String> {
        let most = forms.iter().map(|form| form.texts.len()).max().unwrap_or_default();
        let step = |n: usize| {
            let texts = forms
                .iter()
                .map(|form| form.texts.get(n).or(form.texts.last()).map_or("", String::as_str));
            texts.collect::<Vec<&str>>().join("\n")
        };
        (0..most).map(step).chain(self.scoped(forms, chain)).collect()
    }

    /// The form of a `replace` or a `rewrite`: for each site of the statement, a `replace`
    /// with the old code of the site and its new code written out (a `remove` for a site with
    /// no new code), one after the other. Sites with the same old code and the same new code
    /// are one `rewrite` of that code: one written pattern names each of them.
    pub(crate) fn site_forms(&self, stmt: &Stmt, made: &[At]) -> Result<Vec<SiteForm>, String> {
        if !stmt.op.inner().is_empty() {
            return Err("the statement has inner statements".to_string());
        }
        if !matches!(stmt.op, Op::Replace { .. } | Op::Rewrite { .. }) {
            return Err(format!("no form of a `{}` is built", stmt.op.two_sided().unwrap_or(&stmt.word)));
        }
        let edits: Vec<(&String, (usize, usize))> = (self.pairs.map.edits.iter())
            .flat_map(|(file, edits)| edits.iter().filter(|edit| edit.2 == stmt.id).map(move |edit| (file, (edit.0, edit.1))))
            .collect();
        let one = edits.len() == 1;
        let codes = edits.iter().map(|(file, range)| self.site_code((file, *range), (stmt.id, made), one));
        let codes = codes.collect::<Result<Vec<SiteCode>, String>>()?;
        let sides: Vec<Vec<(String, String)>> = codes.iter().map(|code| self.site_sides(code)).collect();
        let whole = |sides: &Vec<(String, String)>| sides.last().cloned().unwrap_or_default();
        let mut seen = BTreeSet::new();
        let unique = sides.iter().zip(&codes).filter(|(sides, _)| seen.insert(whole(sides)));
        let lines = unique.map(|(own, code)| {
            let count = sides.iter().filter(|other| whole(other) == whole(own)).count();
            let form = |(old, new): &(String, String)| {
                let (old_block, new_block) = (Pattern::side_block(old), Pattern::side_block(new));
                let form = match (count, new.is_empty()) {
                    (1, true) => format!("remove {old_block}"),
                    (1, false) => format!("replace {old_block} => {new_block}"),
                    _ => format!("rewrite {old_block} => {new_block}"),
                };
                Checker::layout(&form)
            };
            let texts = if count == 1 {
                own.iter().map(form).collect()
            } else {
                vec![form(&whole(own))]
            };
            SiteForm {
                texts,
                site: (count == 1).then(|| (code.file.clone(), code.old.0, code.old.1)),
            }
        });
        Ok(lines.collect())
    }

    /// The code of one site of the form: the old code of the edit, and the new code between
    /// its first and its last token that the statement makes there or that an old token of the
    /// edit becomes (none for a site with no such new token).
    /// With `one` false, the made tokens of the site are the made tokens between the images of
    /// the kept old tokens before and after the edit.
    fn site_code(&self, (file, (lo, hi)): (&str, (usize, usize)), (stmt, made): (usize, &[At]), one: bool) -> Result<SiteCode, String> {
        let text = self.trees.0.text(file).ok_or_else(|| format!("no old file \"{file}\""))?;
        if text[lo..hi].trim().is_empty() {
            return Err("an edit of the statement has no old code".to_string());
        }
        let bounds = (!one)
            .then(|| self.pairs.map.old.get(file))
            .flatten()
            .and_then(|src| self.new_bounds(file, src.tokens.range_of(lo, hi)));
        let in_site = |at: &&At| bounds.as_ref().is_none_or(|(to, a, b)| &at.0 == to && *a <= at.1 && at.1 < *b);
        let mine: Vec<At> = made.iter().filter(in_site).cloned().collect();
        let new = self.new_span(Some((file, lo, hi)), (stmt, &mine));
        if new.is_none() && !mine.is_empty() {
            return Err("the new code of a site is in more than one file".to_string());
        }
        Ok(SiteCode {
            file: file.to_string(),
            old: (lo, hi),
            new,
        })
    }

    /// The two sides of the forms of a site, the smallest first: each pair of an old node and a
    /// new node of the same kind that holds each difference of the two sides (the code outside
    /// the pair is equal token for token on the two sides), then the whole site. A pair whose
    /// old tokens are in the old file more than one time is left out: its written site fits
    /// more than one site. A new site that starts or ends with a plain comment gives only the
    /// pairs that start or end with it.
    fn site_sides(&self, site: &SiteCode) -> Vec<(String, String)> {
        let old_src = self.source(true, &site.file);
        let new_src = site.new.as_ref().and_then(|(file, _, _)| self.source(false, file));
        let text =
            |src: Option<&crate::source::Source>, (lo, hi): (usize, usize)| src.map_or_else(String::new, |src| src.tokens.text[lo..hi].to_string());
        let whole_new = site.new.as_ref().map_or((0, 0), |(_, lo, hi)| (*lo, *hi));
        let whole = (text(old_src, site.old), text(new_src, whole_new));
        let (Some(old_src), Some(new_src)) = (old_src, new_src) else {
            return vec![whole];
        };
        let (oa, ob) = old_src.tokens.range_of(site.old.0, site.old.1);
        let (na, nb) = new_src.tokens.range_of(whole_new.0, whole_new.1);
        let texts = SiteCode::texts;
        let (old, new) = (texts(old_src, (oa, ob)), texts(new_src, (na, nb)));
        let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let suffix = (old.iter().rev().zip(new.iter().rev()))
            .take_while(|(a, b)| a == b)
            .count()
            .min(old.len().min(new.len()) - prefix);
        let lead = new_src.tokens.toks.get(na).is_some_and(|tok| whole_new.0 < tok.start);
        let tail = nb
            .checked_sub(1)
            .and_then(|last| new_src.tokens.toks.get(last))
            .is_some_and(|tok| tok.end < whole_new.1);
        let all_old = texts(old_src, (0, old_src.tokens.toks.len()));
        let once = |(a, b): (usize, usize)| all_old.windows(b - a).filter(|window| *window == &all_old[a..b]).count() == 1;
        let starts = (oa..=oa + prefix).flat_map(|a| old_src.nodes_at(a).iter().map(move |(b, kind)| (a, *b, *kind)));
        let mut pairs: Vec<((usize, usize), (usize, usize))> = starts
            .filter(|(a, b, _)| a < b && *b <= ob && *b + suffix >= ob && (!lead || *a == oa) && (!tail || *b == ob))
            .filter_map(|(a, b, kind)| {
                let (x, y) = (na + (a - oa), nb - (ob - b));
                let node = x < y && new_src.nodes_at(x).iter().any(|(end, other)| *end == y && *other == kind);
                (node && (a, b) != (oa, ob) && once((a, b))).then_some(((a, b), (x, y)))
            })
            .collect();
        pairs.sort_by_key(|((a, b), _)| b - a);
        let bytes = |src: &crate::source::Source, (lo, hi): (usize, usize), (start, end): (usize, usize)| {
            let (from, to) = src.tokens.bytes(lo, hi);
            src.tokens.text[if lo == start { whole_new.0.min(from) } else { from }..if hi == end { whole_new.1.max(to) } else { to }].to_string()
        };
        let small = pairs.into_iter().map(|((a, b), (x, y))| {
            let (from, to) = old_src.tokens.bytes(a, b);
            (old_src.tokens.text[from..to].to_string(), bytes(new_src, (x, y), (na, nb)))
        });
        small.chain(std::iter::once(whole)).collect()
    }
}

impl SiteCode {
    /// The texts of the tokens `lo..hi` of a source.
    fn texts(src: &crate::source::Source, (lo, hi): (usize, usize)) -> Vec<&str> {
        src.tokens.toks[lo..hi].iter().map(|tok| tok.text.as_str()).collect()
    }
}

impl SiteForm {
    /// The form that writes the whole site.
    fn whole(&self) -> &str {
        self.texts.last().map_or("", String::as_str)
    }
}

/// The code of one site of a form: the old file and its byte range, and the new file and its
/// byte range (none for a site with no new code).
pub(crate) struct SiteCode {
    file: String,
    old: (usize, usize),
    new: Option<(String, usize, usize)>,
}
