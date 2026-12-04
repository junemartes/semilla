//! The origin of each token of a file whose result equals the new tree, as data: for a token
//! of the new tree its old token or the statement that writes it, for a token of the old tree
//! its new token or the statement that removes it, and for a byte range of the new tree its
//! one old range and its statements. See "The origin of a token" in `README.md`.

use std::collections::{BTreeMap, BTreeSet};

use crate::files::Files;
use crate::pairs::{At, Kind, Pairs};
use crate::source::Source;
use crate::trace::{Carry, Map, Prov};

/// A token or a plain comment unit of one tree.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Token {
    /// The path of the file, relative to the root of the tree.
    pub file: String,
    /// The byte range of the token in the text of the file.
    pub bytes: (usize, usize),
    /// True for a plain comment unit: a plain comment, or `//` comments on lines that follow
    /// each other. A doc comment is a token.
    pub comment: bool,
}

/// How an old token gets to its new place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carrier {
    /// The token stays in its file (also in a hole of an edit that changes the code around it).
    Kept,
    /// A statement moves the token: a `move`, an extract, or a hole of an edit that takes it
    /// to a different place.
    Moved(usize),
    /// A `copy` repeats the token: the old token also stays at its own image.
    Copied(usize),
}

/// The origin of a token of the new tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenOrigin {
    /// An old token: its place, the statement that carries it, and the statement that gives its
    /// file a new path (`file "A" => "B"` or `folder "A" => "B"`).
    Old {
        token: Token,
        carrier: Carrier,
        file_move: Option<usize>,
    },
    /// Text that a statement writes, by its number: a `replace`, an `add`, a `rename`, the
    /// text of an extract, or the `add file` of a new file. It has no old place.
    Made(usize),
    /// A trailing `,` that the result does not have: the compare does not count it.
    Free,
}

/// The fate of a token of the old tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenFate {
    /// The new token that it becomes, as in [`TokenOrigin::Old`].
    New {
        token: Token,
        carrier: Carrier,
        file_move: Option<usize>,
    },
    /// The statement that removes the token, by its number.
    Removed(usize),
    /// A `,` that becomes a trailing `,` of the result, or a trailing `,` that the result keeps,
    /// when the new tree does not have it: the compare does not count it.
    Free,
}

/// The origin of a byte range of the new tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangeOrigin {
    /// Each token and each plain comment unit inside the range, with its origin.
    pub tokens: Vec<(Token, TokenOrigin)>,
    /// The one old range whose tokens are the tokens of the range in the same order (a free
    /// `,` does not count; comments do not count), with its file. `None` when a statement
    /// writes a token of the range, when the old tokens are in two files or not in the old
    /// order, or when the old range has a counted token that is not in the range.
    pub old: Option<(String, (usize, usize))>,
    /// The statements that write, move, or copy a token or a comment of the range, and the
    /// statements that remove or move away an old token between the first and the last old
    /// token of the range. A statement that only renames the file is not one of them.
    pub statements: Vec<usize>,
}

/// A token or a comment unit by its side index: true for a comment unit, and the index.
pub(crate) type Unit = (bool, usize);

/// The token map of a file whose result equals the new tree, read as origins.
pub(crate) struct Origins<'a> {
    pub(crate) pairs: &'a Pairs,
    /// The two trees, for a file that the check does not read.
    pub(crate) trees: (&'a Files, &'a Files),
    pub(crate) index: &'a OriginIndex,
}

/// The byte range of each comment unit of each file of one side.
type UnitRanges = BTreeMap<String, Vec<(usize, usize)>>;

/// The values that the answers read many times: they are computed one time for a verdict.
pub(crate) struct OriginIndex {
    /// The comment units of each file of the two sides.
    units: (UnitRanges, UnitRanges),
    /// The new trailing `,` of each old `,` that the result keeps as a trailing `,`.
    free_back: BTreeMap<(String, usize), (String, usize)>,
    /// Each old `,` that is a trailing `,` of a result that the new tree does not have.
    dropped: BTreeSet<(String, usize)>,
    /// The statement of each old token that no statement carries, in an element whose pair is
    /// "moved" (see `held_tokens`).
    pub(crate) held: BTreeMap<(String, usize), usize>,
}

impl OriginIndex {
    pub(crate) fn of(pairs: &Pairs) -> OriginIndex {
        let units = |sources: &BTreeMap<String, Source>| sources.iter().map(|(path, src)| (path.clone(), src.tokens.comment_units())).collect();
        let free_back = pairs
            .map
            .free
            .iter()
            .flat_map(|(path, free)| free.kept.iter().map(move |(n, prov)| (path, n, prov)))
            .filter_map(|(path, n, prov)| match prov {
                Prov::Old { file, index, carry } if !matches!(carry, Carry::Copy(_)) => Some(((file.clone(), *index), (path.clone(), *n))),
                _ => None,
            })
            .collect();
        let dropped = (pairs.map.free.values().flat_map(|free| &free.dropped))
            .filter_map(|prov| match prov {
                Prov::Old { file, index, .. } => Some((file.clone(), *index)),
                Prov::Made(_) | Prov::Free => None,
            })
            .collect();
        OriginIndex {
            units: (units(&pairs.map.old), units(&pairs.map.new)),
            free_back,
            dropped,
            held: OriginIndex::held_tokens(pairs),
        }
    }

    /// A token that a pair "moved" takes to its new element is moved by a statement of that
    /// pair, also when no statement carries its text: the code goes into new code (a hole of an
    /// edit inside a new block), or a new item takes an old doc run that stays at its lines.
    /// The statement is the one whose hole holds the old element, else the first one of the
    /// pair. The smallest such element decides.
    fn held_tokens(pairs: &Pairs) -> BTreeMap<(String, usize), usize> {
        let mut moved: Vec<(usize, &At, &At, usize)> = pairs
            .records
            .iter()
            // A unit that moves with its file keeps its tokens: the file statement is no carrier.
            .filter(|record| record.kind == Kind::Moved && record.with_file.is_none())
            .filter_map(|record| {
                let ([o], [f]) = (record.old.as_slice(), record.new.as_slice()) else {
                    return None;
                };
                let stmt = pairs.hole_stmt(o).or_else(|| record.stmts.first().copied())?;
                let el = &pairs.old_els[&o.0].list[o.1];
                Some((el.hi - el.lo, o, f, stmt))
            })
            .collect();
        moved.sort_by_key(|(size, ..)| std::cmp::Reverse(*size));
        let mut held = BTreeMap::new();
        for (_, (ofile, o), (nfile, n), stmt) in moved {
            let (el, new) = (&pairs.old_els[ofile].list[*o], &pairs.new_els[nfile].list[*n]);
            let kept = |t: &usize| match &pairs.map.images[ofile].0[*t] {
                Some((file, k)) => {
                    file == nfile && new.lo <= *k && *k < new.hi && matches!(pairs.map.toks[file].0[*k], Prov::Old { carry: Carry::None, .. })
                }
                None => false,
            };
            held.extend((el.lo..el.hi).filter(kept).map(|t| ((ofile.clone(), t), stmt)));
        }
        held
    }
}

impl<'a> Origins<'a> {
    pub(crate) fn map(&self) -> &'a Map {
        &self.pairs.map
    }

    /// The source of a file of one side (`true`: old) that the check reads.
    pub(crate) fn source(&self, old: bool, file: &str) -> Option<&'a Source> {
        if old { self.map().old.get(file) } else { self.map().new.get(file) }
    }

    /// The comment units of a file of one side that the check reads.
    pub(crate) fn units(&self, old: bool, file: &str) -> &[(usize, usize)] {
        let units = if old { &self.index.units.0 } else { &self.index.units.1 };
        units.get(file).map_or(&[], Vec::as_slice)
    }

    /// The token or the comment unit of a source that holds a byte.
    pub(crate) fn unit_at(src: &Source, units: &[(usize, usize)], byte: usize) -> Option<Unit> {
        let toks = &src.tokens.toks;
        let tok = toks
            .partition_point(|tok| tok.start <= byte)
            .checked_sub(1)
            .filter(|i| byte < toks[*i].end);
        tok.map(|i| (false, i))
            .or_else(|| units.iter().position(|(start, end)| *start <= byte && byte < *end).map(|u| (true, u)))
    }

    /// The token value of a unit of a file of one side.
    pub(crate) fn token(&self, old: bool, file: &str, (comment, i): Unit) -> Token {
        let bytes = if comment {
            self.units(old, file)[i]
        } else {
            let tok = &self.source(old, file).map(|src| &src.tokens.toks[i]);
            tok.map_or((0, 0), |tok| (tok.start, tok.end))
        };
        Token {
            file: file.to_string(),
            bytes,
            comment,
        }
    }

    /// The source of a new unit, with the source of a trailing `,` that the result keeps.
    pub(crate) fn prov(&self, file: &str, (comment, i): Unit) -> Prov {
        let (toks, units) = &self.map().toks[file];
        match if comment { &units[i] } else { &toks[i] } {
            Prov::Free => self.map().free[file].kept.get(&i).cloned().unwrap_or(Prov::Free),
            prov => prov.clone(),
        }
    }

    /// The carrier of old unit `unit` of `file` whose text `carry` carries: a token that a pair
    /// "moved" takes to its new element is moved by the statement of that pair.
    pub(crate) fn carrier(&self, file: &str, (comment, i): Unit, carry: Carry) -> Carrier {
        let held = (!comment && carry == Carry::None)
            .then(|| self.index.held.get(&(file.to_string(), i)))
            .flatten();
        held.map_or(Carrier::of(carry), |stmt| Carrier::Moved(*stmt))
    }

    /// The new file and unit of an old unit, with the image of a trailing `,` that the result keeps.
    pub(crate) fn image(&self, file: &str, (comment, i): Unit) -> Option<(String, usize)> {
        let (toks, units) = &self.map().images[file];
        let image = if comment { &units[i] } else { &toks[i] };
        image
            .clone()
            .or_else(|| self.index.free_back.get(&(file.to_string(), i)).filter(|_| !comment).cloned())
    }

    /// The statement that moves an old file to a new path, when the new path is `new`.
    fn file_move(&self, old: &str, new: &str) -> Option<usize> {
        let renamed = self.pairs.renames.get(old).is_some_and(|path| path == new);
        self.pairs.file_moves.get(old).copied().filter(|_| renamed)
    }

    /// The origin of a unit of a new file that the check reads.
    pub(crate) fn origin(&self, file: &str, unit: Unit) -> TokenOrigin {
        match self.prov(file, unit) {
            Prov::Old { file: old, index, carry } => TokenOrigin::Old {
                token: self.token(true, &old, (unit.0, index)),
                carrier: self.carrier(&old, (unit.0, index), carry),
                file_move: self.file_move(&old, file),
            },
            Prov::Made(stmt) => TokenOrigin::Made(stmt),
            Prov::Free => TokenOrigin::Free,
        }
    }

    /// The fate of a unit of an old file that the check reads.
    pub(crate) fn fate(&self, file: &str, unit: Unit) -> TokenFate {
        if let Some((new, n)) = self.image(file, unit) {
            let carrier = match self.prov(&new, (unit.0, n)) {
                Prov::Old { carry, .. } => self.carrier(file, unit, carry),
                Prov::Made(_) | Prov::Free => Carrier::Kept,
            };
            return TokenFate::New {
                token: self.token(false, &new, (unit.0, n)),
                carrier,
                file_move: self.file_move(file, &new),
            };
        }
        let (toks, units) = &self.map().deleters[file];
        let deleter = if unit.0 { units[unit.1] } else { toks[unit.1] };
        let dropped = !unit.0 && self.index.dropped.contains(&(file.to_string(), unit.1));
        match deleter.filter(|_| !dropped) {
            Some(0) => TokenFate::Removed(self.joined(file, unit)),
            deleter => deleter.map_or(TokenFate::Free, TokenFate::Removed),
        }
    }

    /// The text of a file that the check does not read, when the two trees have it with an
    /// equal text: each of its tokens is its own image.
    fn unread(&self, file: &str) -> Option<Source> {
        let (old, new) = (self.trees.0.texts.get(file)?, self.trees.1.texts.get(file)?);
        (old == new && !self.map().new.contains_key(file) && !self.map().old.contains_key(file)).then(|| Source::parse(new))
    }

    /// The statement that writes a unit of the result that takes the text of an old unit (0
    /// when none does).
    fn joined(&self, file: &str, unit: Unit) -> usize {
        let token = self.token(true, file, unit);
        let (start, end) = token.bytes;
        let new = self.pairs.renames.get(file).map_or(file, String::as_str);
        let joined = self.map().free.get(new).map_or(&[][..], |free| free.joined.as_slice());
        joined.iter().find(|(lo, hi, _)| *lo < end && start < *hi).map_or(0, |(_, _, stmt)| *stmt)
    }

    /// The token of a byte of a file that the check does not read, when the two trees have the
    /// file with an equal text: its old token and its new token are the token at the same place.
    fn unread_at(&self, file: &str, byte: usize) -> Option<Token> {
        let src = self.unread(file)?;
        let units = src.tokens.comment_units();
        let (comment, i) = Origins::unit_at(&src, &units, byte)?;
        let bytes = if comment {
            units[i]
        } else {
            (src.tokens.toks[i].start, src.tokens.toks[i].end)
        };
        Some(Token {
            file: file.to_string(),
            bytes,
            comment,
        })
    }

    /// The token of a byte of a new file, with its origin.
    pub(crate) fn origin_at(&self, file: &str, byte: usize) -> Option<(Token, TokenOrigin)> {
        let Some(src) = self.source(false, file) else {
            return self.unread_at(file, byte).map(|token| (token.clone(), TokenOrigin::kept(token)));
        };
        let unit = Origins::unit_at(src, self.units(false, file), byte)?;
        Some((self.token(false, file, unit), self.origin(file, unit)))
    }

    /// The token of a byte of an old file, with its fate.
    pub(crate) fn fate_at(&self, file: &str, byte: usize) -> Option<(Token, TokenFate)> {
        let Some(src) = self.source(true, file) else {
            return self.unread_at(file, byte).map(|token| (token.clone(), TokenFate::kept(token)));
        };
        let unit = Origins::unit_at(src, self.units(true, file), byte)?;
        Some((self.token(true, file, unit), self.fate(file, unit)))
    }

    /// The origin of a byte range of a new file.
    pub(crate) fn range(&self, file: &str, (start, end): (usize, usize)) -> Option<RangeOrigin> {
        let Some(src) = self.map().new.get(file) else {
            let src = self.unread(file)?;
            let (lo, hi) = Origins::inside(&src, (start, end));
            let old = (lo < hi).then(|| (file.to_string(), src.tokens.bytes(lo, hi)));
            let tokens = (lo..hi)
                .map(|i| {
                    let tok = &src.tokens.toks[i];
                    let token = Token {
                        file: file.to_string(),
                        bytes: (tok.start, tok.end),
                        comment: false,
                    };
                    (token.clone(), TokenOrigin::kept(token))
                })
                .collect();
            return Some(RangeOrigin {
                tokens,
                old,
                statements: Vec::new(),
            });
        };
        let (lo, hi) = Origins::inside(src, (start, end));
        let toks = (lo..hi).map(|i| (false, i));
        let units = self.units(false, file).iter().enumerate();
        let comments = units.filter(|(_, (a, b))| start <= *a && *b <= end).map(|(u, _)| (true, u));
        let tokens: Vec<(Token, TokenOrigin)> = toks
            .chain(comments)
            .map(|unit| (self.token(false, file, unit), self.origin(file, unit)))
            .collect();
        let old = self.one_old_range(&tokens);
        let statements = self.range_statements(file, &tokens, (lo, hi));
        Some(RangeOrigin { tokens, old, statements })
    }

    /// The tokens that lie whole inside a byte range.
    fn inside(src: &Source, (start, end): (usize, usize)) -> (usize, usize) {
        let toks = &src.tokens.toks;
        (toks.partition_point(|tok| tok.start < start), toks.partition_point(|tok| tok.end <= end))
    }

    /// The one old range of the tokens of a range: each counted token is an old token of one
    /// file, in the old order, with no other counted old token between two of them.
    fn one_old_range(&self, tokens: &[(Token, TokenOrigin)]) -> Option<(String, (usize, usize))> {
        let olds: Vec<&Token> = tokens
            .iter()
            .filter(|(token, origin)| !token.comment && *origin != TokenOrigin::Free)
            .map(|(_, origin)| match origin {
                TokenOrigin::Old { token, .. } => Some(token),
                TokenOrigin::Made(_) | TokenOrigin::Free => None,
            })
            .collect::<Option<_>>()?;
        let (first, last) = (olds.first()?, olds.last()?);
        let src = self.map().old.get(&first.file)?;
        let index = |token: &Token| src.tokens.index_at(token.bytes.0);
        let next = |i: usize| (i + 1..src.tokens.toks.len()).find(|k| !crate::check::FileDiff::trailing_comma(src, *k));
        let order = olds
            .windows(2)
            .all(|two| two[1].file == first.file && Some(index(two[1])) == next(index(two[0])));
        order.then(|| (first.file.clone(), (first.bytes.0, last.bytes.1)))
    }

    /// The statements of a range: each statement that writes or carries a unit of it, and each
    /// statement that removes an old token between the first and the last old token of the
    /// range in its file, or moves it out of the range.
    fn range_statements(&self, file: &str, tokens: &[(Token, TokenOrigin)], (lo, hi): (usize, usize)) -> Vec<usize> {
        let own = tokens.iter().filter_map(|(_, origin)| match origin {
            TokenOrigin::Made(stmt)
            | TokenOrigin::Old {
                carrier: Carrier::Moved(stmt) | Carrier::Copied(stmt),
                ..
            } => Some(*stmt),
            TokenOrigin::Old { .. } | TokenOrigin::Free => None,
        });
        let spans = tokens
            .iter()
            .filter_map(|(_, origin)| match origin {
                TokenOrigin::Old { token, .. } if !token.comment => Some(token),
                _ => None,
            })
            .fold(BTreeMap::new(), |mut spans: BTreeMap<&str, (usize, usize)>, token| {
                let span = spans.entry(token.file.as_str()).or_insert(token.bytes);
                *span = (span.0.min(token.bytes.0), span.1.max(token.bytes.1));
                spans
            });
        let away = spans.iter().flat_map(|(old, (start, end))| {
            let range = self.map().old[*old].tokens.range_of(*start, *end);
            (range.0..range.1).filter_map(move |i| match self.fate(old, (false, i)) {
                TokenFate::Removed(stmt) => Some(stmt),
                TokenFate::New {
                    token,
                    carrier: Carrier::Moved(stmt),
                    ..
                } if token.file != file || !(lo..hi).contains(&self.map().new[file].tokens.index_at(token.bytes.0)) => Some(stmt),
                TokenFate::New { .. } | TokenFate::Free => None,
            })
        });
        let all: BTreeSet<usize> = own.chain(away).filter(|stmt| *stmt != 0).collect();
        all.into_iter().collect()
    }
}

impl TokenOrigin {
    fn kept(token: Token) -> TokenOrigin {
        TokenOrigin::Old {
            token,
            carrier: Carrier::Kept,
            file_move: None,
        }
    }
}

impl TokenFate {
    fn kept(token: Token) -> TokenFate {
        TokenFate::New {
            token,
            carrier: Carrier::Kept,
            file_move: None,
        }
    }
}

impl Carrier {
    /// The statement that moves or copies the token.
    #[must_use]
    pub fn statement(self) -> Option<usize> {
        match self {
            Carrier::Kept => None,
            Carrier::Moved(stmt) | Carrier::Copied(stmt) => Some(stmt),
        }
    }

    pub(crate) fn of(carry: Carry) -> Carrier {
        match carry {
            Carry::None => Carrier::Kept,
            Carry::Move(stmt) => Carrier::Moved(stmt),
            Carry::Copy(stmt) => Carrier::Copied(stmt),
        }
    }
}
