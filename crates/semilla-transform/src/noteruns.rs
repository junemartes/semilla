//! Rules 3 and 4 of the quality notes: a run of old tokens that a statement writes again. The
//! token map gives the old tokens that a statement removes and the new tokens that it writes; a
//! hole keeps its old tokens, so they are no part of either side.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::intent::Op;
use crate::lex::Class;
use crate::notes::{Note, NoteRule, Notes};
use crate::source::Source;
use semilla_syntax::rs::ast;
use semilla_syntax::rs::{AstNode as _, SyntaxKind};

/// The least count of tokens of a run that a statement writes again (rule 3).
const PASTED_RUN: usize = 6;
/// The least share (in percent) of the written tokens of a statement that are old code (rule 3).
const PASTED_SHARE: usize = 50;
/// The least count of written tokens of a statement for rule 3.
const PASTED_SIZE: usize = 10;
/// The least count of tokens of an aligned block that counts as old code (rule 3).
const PASTED_BLOCK: usize = 3;
/// The most cells of the table of a common run alignment; a larger side takes the equal
/// windows of `PASTED_RUN` tokens.
const ALIGN_CELLS: usize = 4_000_000;
/// The least count of tokens of a run that two statements remove and write (rule 4).
const MOVED_RUN: usize = 7;
/// The most times that a run of rule 4 occurs in the files of one side: more is common code.
const COMMON: usize = 2;
/// The least count of words of a written comment that the old comment has too.
const PASTED_WORDS: usize = 8;
/// The least share (in percent) of the words of an old comment that a `comment` writes again.
const PASTED_KEPT: usize = 80;

/// A run of old code that one statement removes and a different statement writes again: the
/// code possibly moved (see [`crate::warnings`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Moved {
    pub(crate) writer: usize,
    /// The statement that removes the run and its intent line.
    pub(crate) remover: (usize, usize),
    /// The run as a short text.
    pub(crate) shown: String,
    /// The token texts of the run joined by one space.
    pub(crate) code: String,
    pub(crate) lang: semilla_syntax::lang::Lang,
    pub(crate) tokens: usize,
    /// The old file and line of the run.
    pub(crate) old: (String, usize),
    /// The new file and line of the run.
    pub(crate) new: (String, usize),
    /// The elements that the measure lists as possibly moved under the same two statements:
    /// each pair of an old and a new element.
    pub(crate) small: Vec<(crate::pairs::At, crate::pairs::At)>,
    /// The byte range of the run in the old file and in the new file.
    pub(crate) bytes: ((usize, usize), (usize, usize)),
}

/// One pair of elements that the measure lists as possibly moved: the writer and the remover,
/// the old and the new element, and the run when the old element is long enough.
type SmallMove = ((usize, usize), (crate::pairs::At, crate::pairs::At), Option<Moved>);

/// The token texts of one side of a statement in one file: each run of indexes that follow
/// each other.
struct Side<'a> {
    file: &'a str,
    src: &'a Source,
    runs: Vec<Vec<usize>>,
    members: HashSet<usize>,
}

/// A run that a statement writes again: the old start, the new start, and the length.
#[derive(Clone, Copy)]
struct Echo {
    old: usize,
    new: usize,
    len: usize,
}

impl<'a> Side<'a> {
    /// The byte range of the `len` tokens from token `at`.
    fn bytes(&self, at: usize, len: usize) -> (usize, usize) {
        let toks = &self.src.tokens.toks;
        (toks[at].start, toks[at + len - 1].end)
    }

    fn of(src: &'a Source, file: &'a str, indexes: &[usize]) -> Side<'a> {
        let runs = indexes.iter().fold(Vec::new(), |mut runs: Vec<Vec<usize>>, i| {
            match runs.last_mut() {
                Some(run) if run.last().is_some_and(|last| last + 1 == *i) => run.push(*i),
                _ => runs.push(vec![*i]),
            }
            runs
        });
        Side {
            file,
            src,
            runs,
            members: indexes.iter().copied().collect(),
        }
    }

    fn text(&self, i: usize) -> &'a str {
        self.src.tokens.toks[i].text.as_str()
    }

    fn window(&self, at: usize, len: usize) -> Vec<&'a str> {
        (at..at + len).map(|i| self.text(i)).collect()
    }

    /// Each window of `len` tokens inside one run, by its start.
    fn windows(&self, len: usize) -> impl Iterator<Item = (Vec<&'a str>, usize)> + '_ {
        let runs = self.runs.iter().filter(move |run| run.len() >= len);
        runs.flat_map(move |run| run[..=run.len() - len].iter().map(move |at| (self.window(*at, len), *at)))
    }

    fn inside(&self, i: usize) -> bool {
        self.members.contains(&i)
    }

    fn count(&self) -> usize {
        self.runs.iter().map(Vec::len).sum()
    }

    /// The longest run from `old` of `from` and `new` of this side with equal texts.
    fn echo(&self, from: &Side, (old, new): (usize, usize)) -> Echo {
        let most = (from.src.tokens.toks.len() - old).min(self.src.tokens.toks.len() - new);
        let len = (0..most)
            .take_while(|k| from.inside(old + k) && self.inside(new + k) && from.text(old + k) == self.text(new + k))
            .count();
        Echo { old, new, len }
    }

    /// The runs of this side that `from` holds, each at least `min` tokens, longest first per
    /// start, with no new token in two runs.
    fn echoes(&self, from: &Side, min: usize) -> Vec<Echo> {
        let starts: HashMap<Vec<&str>, Vec<usize>> = from.windows(min).fold(HashMap::new(), |mut map, (window, at)| {
            map.entry(window).or_default().push(at);
            map
        });
        let mut seen = BTreeSet::new();
        let found = self.windows(min).filter_map(|(window, at)| {
            let best = starts
                .get(&window)?
                .iter()
                .take(COMMON)
                .map(|old| self.echo(from, (*old, at)))
                .max_by_key(|echo| echo.len)?;
            (best.len >= min).then_some(best)
        });
        found.filter(|echo| (echo.new..echo.new + echo.len).all(|i| seen.insert(i))).collect()
    }

    /// True when a token of this side and a token of `from` are equal, or are both names: a
    /// name that changes in pasted code is one edit inside it.
    fn alike(&self, i: usize, from: &Side, j: usize) -> bool {
        let (a, b) = (&self.src.tokens.toks[i], &from.src.tokens.toks[j]);
        a.text == b.text || (a.class == Class::Ident && b.class == Class::Ident)
    }

    /// The tokens of the side in the order of the file.
    fn all(&self) -> Vec<usize> {
        self.runs.iter().flatten().copied().collect()
    }

    /// The blocks of at least `PASTED_BLOCK` tokens of one longest common run of the texts
    /// of `from` and of this side, each block whole in one run of each side.
    fn aligned(&self, from: &Side) -> Vec<Echo> {
        let (new, old) = (self.all(), from.all());
        if new.len().saturating_mul(old.len()) > ALIGN_CELLS {
            return self.echoes(from, PASTED_RUN);
        }
        let width = old.len() + 1;
        let mut table = vec![0u32; (new.len() + 1) * width];
        (0..new.len()).rev().for_each(|i| self.align_row((&new, &old, from), &mut table, i));
        let mut steps = Vec::new();
        let (mut i, mut j) = (0, 0);
        while i < new.len() && j < old.len() {
            (i, j) = Side::align_step((&new, &old), (&table, width), (i, j), &mut steps);
        }
        let blocks = steps.into_iter().fold(Vec::new(), |mut blocks: Vec<Echo>, (n, o)| {
            match blocks.last_mut() {
                Some(echo) if echo.new + echo.len == n && echo.old + echo.len == o => echo.len += 1,
                _ => blocks.push(Echo { old: o, new: n, len: 1 }),
            }
            blocks
        });
        blocks.into_iter().filter(|echo| echo.len >= PASTED_BLOCK).collect()
    }

    fn align_row(&self, (new, old, from): (&[usize], &[usize], &Side), table: &mut [u32], i: usize) {
        let width = old.len() + 1;
        (0..old.len()).rev().for_each(|j| {
            table[i * width + j] = if self.alike(new[i], from, old[j]) {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        });
    }

    /// One step of the walk of the alignment table: a match, or a step on one side.
    fn align_step(
        (new, old): (&[usize], &[usize]),
        (table, width): (&[u32], usize),
        (i, j): (usize, usize),
        steps: &mut Vec<(usize, usize)>,
    ) -> (usize, usize) {
        let cell = table[i * width + j];
        if cell > table[(i + 1) * width + j] && cell > table[i * width + j + 1] {
            steps.push((new[i], old[j]));
            (i + 1, j + 1)
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            (i + 1, j)
        } else {
            (i, j + 1)
        }
    }

    /// The largest expression, statement, or item of this (old) side inside the old run of an
    /// echo, with at least
    /// `MOVED_RUN` tokens, as an echo of its own.
    fn whole(&self, echo: Echo) -> Option<Echo> {
        let end = echo.old + echo.len;
        let nodes = (echo.old..end).flat_map(|at| self.src.nodes_at(at).iter().map(move |node| (at, *node)));
        let code = |kind: SyntaxKind| ast::Expr::can_cast(kind) || ast::Stmt::can_cast(kind) || ast::Item::can_cast(kind);
        let nodes = nodes.filter(|(_, (hi, kind))| *hi <= end && code(*kind)).map(|(lo, (hi, _))| (lo, hi));
        let (lo, hi) = nodes.max_by_key(|(lo, hi)| hi - lo)?;
        (hi - lo >= MOVED_RUN).then_some(Echo {
            old: lo,
            new: echo.new + (lo - echo.old),
            len: hi - lo,
        })
    }

    fn shown(&self, at: usize, len: usize) -> String {
        let (lo, hi) = (at, at + len);
        self.src.tokens.short(lo, hi, 12)
    }

    fn line(&self, at: usize) -> usize {
        self.src.tokens.line(self.src.tokens.toks[at].start)
    }
}

impl Notes<'_> {
    fn side(&self, old: bool, stmt: usize, file: &str) -> Option<Side<'_>> {
        let (sources, all) = if old {
            (&self.pairs.map.old, &self.effects.removed)
        } else {
            (&self.pairs.map.new, &self.effects.made)
        };
        let (path, src) = sources.get_key_value(file)?;
        Some(Side::of(src, path, all.get(&stmt)?.get(file)?))
    }

    /// The old path of a new file.
    fn old_path<'f>(&'f self, file: &'f str) -> &'f str {
        let renamed = self.pairs.renames.iter().find(|(_, new)| new.as_str() == file);
        renamed.map_or(file, |(old, _)| old.as_str())
    }

    /// Rule 3: a `replace`, a `rewrite`, or a `replace` of an item whose written tokens (no
    /// hole: a hole keeps its tokens) hold runs of at least `PASTED_RUN` tokens that the
    /// tokens it removes hold too, when those runs are at least `PASTED_SHARE` percent of at
    /// least `PASTED_SIZE` written tokens, with one block of at least `PASTED_RUN`. Two names count
    /// as equal tokens: a name that changes is one edit inside pasted code. A `comment` that
    /// writes `PASTED_KEPT` percent of the words of its old comment again (in one longest common
    /// run, at least `PASTED_WORDS`) and adds words is the same case.
    pub(crate) fn pasted(&self) -> Vec<Note> {
        let code = self
            .stmts
            .iter()
            .filter(|(_, stated)| matches!(stated.stmt.op, Op::Replace { .. } | Op::Rewrite { .. } | Op::ReplaceItem(_)));
        let comments = self
            .stmts
            .iter()
            .filter(|(_, stated)| matches!(&stated.stmt.op, Op::Comment { to, .. } if !to.is_empty()));
        let code = code.filter_map(|(id, _)| self.pasted_code(*id));
        code.chain(comments.filter_map(|(id, _)| self.pasted_comment(*id))).collect()
    }

    fn pasted_code(&self, stmt: usize) -> Option<Note> {
        let files = self.effects.made.get(&stmt)?.keys();
        let sides = files.filter_map(|file| Some((self.side(true, stmt, self.old_path(file))?, self.side(false, stmt, file)?)));
        let (old, new, echoes) = sides
            .map(|(old, new)| {
                let echoes = new.aligned(&old);
                (old, new, echoes)
            })
            .max_by_key(|(_, _, echoes)| echoes.iter().map(|echo| echo.len).sum::<usize>())?;
        let again: usize = echoes.iter().map(|echo| echo.len).sum();
        let total = new.count();
        let run = echoes.iter().map(|echo| echo.len).max().unwrap_or(0);
        (total >= PASTED_SIZE && run >= PASTED_RUN && again * 100 >= PASTED_SHARE * total).then(|| {
            let longest = echoes.iter().max_by_key(|echo| echo.len).copied().unwrap_or(Echo { old: 0, new: 0, len: 0 });
            let text = format!(
                "the new side writes {again} of its {total} tokens again from its old side ({} %); the longest run ({} tokens, old line {}, new {}:{}) is `{}`: keep the old code with a hole (`$a`, `$..a`), or state only the part that changes",
                again * 100 / total,
                longest.len,
                old.line(longest.old),
                new.file,
                new.line(longest.new),
                new.shown(longest.new, longest.len)
            );
            self.note(NoteRule::Pasted, stmt, text)
        })
    }

    fn pasted_comment(&self, stmt: usize) -> Option<Note> {
        let words = |old: bool, spots: Option<&Vec<crate::notes::Spot>>| -> Vec<String> {
            let units = spots.into_iter().flatten().map(|spot| self.unit_text(old, spot));
            let words: Vec<String> = units
                .flat_map(|text| text.split_whitespace().map(str::to_string).collect::<Vec<_>>())
                .collect();
            words.into_iter().filter(|word| word.chars().any(char::is_alphanumeric)).collect()
        };
        let old = words(true, self.effects.removed_units.get(&stmt));
        let new = words(false, self.effects.made_units.get(&stmt));
        let again = Notes::common_words(&old, &new);
        let added = new.len() - again;
        (again >= PASTED_WORDS && added > 0 && again * 100 >= PASTED_KEPT * old.len()).then(|| {
            let text = format!(
                "the new comment writes {again} of the {} words of the old comment again to add {added}: say only the new part (`text \"…\" => \"…\"`)",
                old.len()
            );
            self.note(NoteRule::Pasted, stmt, text)
        })
    }

    /// The length of one longest common run of two word lists.
    fn common_words(old: &[String], new: &[String]) -> usize {
        let row = vec![0usize; old.len() + 1];
        let last = new.iter().fold(row, |above, word| {
            let mut row = vec![0usize; old.len() + 1];
            (0..old.len()).for_each(|j| row[j + 1] = if old[j] == *word { above[j] + 1 } else { above[j + 1].max(row[j]) });
            row
        });
        last[old.len()]
    }

    /// Rule 4: a run of at least `MOVED_RUN` tokens that statement A removes and a different
    /// statement B writes, cut to the largest expression, statement, or item inside it, when the
    /// run occurs at most `COMMON` times on each side of the changed files. The elements
    /// that the measure lists as "possibly moved" are notes of
    /// this rule too. One note for each pair of statements, on B.
    pub(crate) fn possibly_moved(&self) -> Vec<Moved> {
        let olds: Vec<(usize, Side)> = (self.effects.removed.iter())
            .flat_map(|(stmt, files)| files.keys().filter_map(|file| Some((*stmt, self.side(true, *stmt, file)?))))
            .collect();
        let index = olds
            .iter()
            .enumerate()
            .flat_map(|(k, (_, side))| side.windows(MOVED_RUN).map(move |(window, at)| (window, (k, at))));
        let index: HashMap<Vec<&str>, Vec<(usize, usize)>> = index.fold(HashMap::new(), |mut map, (window, hit)| {
            map.entry(window).or_default().push(hit);
            map
        });
        let news: Vec<(usize, Side)> = (self.effects.made.iter())
            .flat_map(|(stmt, files)| files.keys().filter_map(|file| Some((*stmt, self.side(false, *stmt, file)?))))
            .collect();
        let olds = &olds;
        let hits = news.iter().flat_map(|(writer, new)| {
            // A window that more than `COMMON` removed places hold is common code.
            let starts = new
                .windows(MOVED_RUN)
                .filter_map(|(window, at)| Some((index.get(&window).filter(|hits| hits.len() <= COMMON)?, at)));
            let hits = starts.flat_map(|(hits, at)| hits.iter().map(move |hit| (hit, at)));
            let hits = hits.filter(move |((k, _), _)| olds[*k].0 != *writer);
            let echoes = hits.filter_map(move |((k, old), at)| Some((*k, olds[*k].1.whole(new.echo(&olds[*k].1, (*old, at)))?)));
            echoes.map(move |(k, echo)| ((*writer, olds[k].0), (k, new, echo)))
        });
        let longest = hits.fold(
            BTreeMap::new(),
            |mut best: BTreeMap<(usize, usize), (usize, &Side, Echo)>, (pair, hit)| {
                if best.get(&pair).is_none_or(|known| known.2.len < hit.2.len) {
                    best.insert(pair, hit);
                }
                best
            },
        );
        let map = &self.pairs.map;
        let changed = |path: &String| map.old.get(path).map(|src| &src.tokens.text) != map.new.get(path).map(|src| &src.tokens.text);
        let sources = [&map.old, &map.new].map(|side| side.iter().filter(|(path, _)| changed(path)).map(|(_, src)| src).collect::<Vec<_>>());
        let kept = longest
            .into_iter()
            .filter(|(_, (_, new, echo))| Self::rare(&sources, &new.window(echo.new, echo.len)));
        let mut moves: BTreeMap<(usize, usize), Moved> = kept
            .map(|(pair, (k, new, echo))| (pair, self.moved(pair, (&olds[k].1, new), echo)))
            .collect();
        let small = self.small_moves();
        small
            .iter()
            .filter_map(|(pair, _, moved)| Some((pair, moved.as_ref()?)))
            .for_each(|(pair, moved)| {
                moves.entry(*pair).or_insert_with(|| moved.clone());
            });
        let mut ats = small
            .into_iter()
            .fold(BTreeMap::new(), |mut map: BTreeMap<(usize, usize), Vec<_>>, (pair, at, _)| {
                map.entry(pair).or_default().push(at);
                map
            });
        for (pair, moved) in &mut moves {
            moved.small = ats.remove(pair).unwrap_or_default();
        }
        moves.into_values().collect()
    }

    /// The run that a statement removes and a different statement writes again.
    fn moved(&self, (writer, remover): (usize, usize), (old, new): (&Side, &Side), echo: Echo) -> Moved {
        let line = self.stmts.get(&remover).map_or(0, |stated| stated.stmt.line);
        Moved {
            writer,
            remover: (remover, line),
            shown: new.shown(echo.new, echo.len),
            code: new.window(echo.new, echo.len).join(" "),
            lang: semilla_syntax::lang::Lang::of_path(new.file).unwrap_or_default(),
            tokens: echo.len,
            old: (old.file.to_string(), old.line(echo.old)),
            new: (new.file.to_string(), new.line(echo.new)),
            small: Vec::new(),
            bytes: (old.bytes(echo.old, echo.len), new.bytes(echo.new, echo.len)),
        }
    }

    /// The elements that the measure lists as possibly moved (a removed element and an added
    /// element with equal tokens under two statements), by the writer and the remover: each
    /// pair of elements, and its run when the old element has `MOVED_RUN` tokens or more.
    fn small_moves(&self) -> Vec<SmallMove> {
        let of = |stmts: &BTreeMap<usize, BTreeMap<String, Vec<usize>>>, file: &str, at: usize| {
            stmts
                .iter()
                .find(|(_, files)| files.get(file).is_some_and(|list| list.binary_search(&at).is_ok()))
                .map(|(stmt, _)| *stmt)
        };
        let found = self.pairs.small.iter().filter_map(|((old_file, o), (new_file, n))| {
            let (el, new) = (
                self.pairs.old_els.get(old_file)?.list.get(*o)?,
                self.pairs.new_els.get(new_file)?.list.get(*n)?,
            );
            let (remover, writer) = (of(&self.effects.removed, old_file, el.lo)?, of(&self.effects.made, new_file, new.lo)?);
            let at = ((old_file.clone(), *o), (new_file.clone(), *n));
            let sides = (el.hi - el.lo >= MOVED_RUN)
                .then(|| Some((self.side(true, remover, old_file)?, self.side(false, writer, new_file)?)))
                .flatten();
            let moved = sides.map(|(old, new_side)| {
                let echo = Echo {
                    old: el.lo,
                    new: new.lo,
                    len: el.hi - el.lo,
                };
                self.moved((writer, remover), (&old, &new_side), echo)
            });
            Some(((writer, remover), at, moved))
        });
        found.collect()
    }

    /// Unchanged files that an intent selects for name lookup do not change the rarity of
    /// a run in the diff.
    fn rare(sources: &[Vec<&Source>; 2], run: &[&str]) -> bool {
        sources.iter().all(|side| {
            side.iter()
                .flat_map(|src| src.tokens.toks.windows(run.len()))
                .filter(|window| window.iter().zip(run).all(|(tok, text)| tok.text == *text))
                .nth(COMMON)
                .is_none()
        })
    }
}
