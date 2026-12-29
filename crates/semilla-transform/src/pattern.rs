//! A pattern with holes in the style of `macro_rules!`, and its match on the tokens of a tree.
//!
//! - A literal token fits a token with the same text.
//! - `$x` fits one syntax node of the old tree or one token tree. `$x:KIND` asks for a node of
//!   that kind (`expr`, `ty`, `pat`, `stmt`, `item`, `path`, `block`, `literal`, `lifetime`) or
//!   for one `tt` or one `ident`.
//! - `$..x` fits a run of zero or more token trees inside one group. `$..` (and `…`) with no
//!   name is a run that binds nothing.
//! - A pattern that ends with `;` fits only whole list elements (statements, items).
//! - A pattern that starts or ends with `…` fits only one whole node or whole list elements.
//! - A plain comment of a pattern must be a comment of the site, in the same order.
//! - A hole that occurs again fits only the same tokens.
//! - `$$` is one literal `$`, for the text of a macro.
//! - `${x}` is the hole `$x`; on a NEW side it can be part of a name: `${f}_impl`.
//!
//! The match tries the shortest binding first and backtracks. A site of a pattern is a node
//! of the tree (or a run of whole children of one node) that fits it. A fit that holds a
//! different fit is no site, unless that fit lies inside one hole of it: then both are sites,
//! also when they start at one token (`x + y` and `x + y + z` of `$a + $b`).

use semilla_syntax::lang::{Lang, Layout, marks};

use crate::lex::Class;
use crate::source::{HoleKind, Source};

/// The name prefix of a run that the tool writes into a pattern to mark a point: it binds no
/// token and records its place.
pub(crate) const MARK: &str = "semilla_mark";

/// The name of the run that the tool writes before a pattern that starts with a path, to find
/// each site where the pattern fits the end of a longer path (`$..NAME :: PATTERN`).
pub(crate) const LONGER_PATH: &str = "semilla_path";

/// One element of a pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Elem {
    Tok(String),
    Hole(String, HoleKind),
    Run(String),
}

/// The elements of a text, each with its token range.
type Walked = Vec<(Elem, (usize, usize))>;

/// A parsed pattern.
#[derive(Clone, Debug)]
pub(crate) struct Pattern {
    pub(crate) conditions: Vec<crate::conditions::Condition>,
    pub(crate) elems: Vec<Elem>,
    /// The plain comments of the pattern, with their spaces cut to one.
    pub(crate) comments: Vec<String>,
    /// True if the last token at the top level is `;`.
    pub(crate) stmt: bool,
}

/// What a whole site must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Accept {
    /// One node or a run of whole children of one node.
    Node,
    /// A run of whole elements of a list (items, statements, fields, variants, arms).
    Elem,
    /// A run of whole elements of a list whose last element the pattern names by its first
    /// tokens: the site grows to the end of that element.
    Head,
}

/// How a `$` of a text reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holes {
    /// `$x` is a hole; a `$` with no name is an error.
    Strict,
    /// `$x` is a hole; a `$` with no name is text, as in `$(`.
    Text,
    /// Only `$..` is a hole; each other `$` is text.
    RunsOnly,
}

/// The binding of one hole: its name and its token range in the old tree.
#[derive(Clone, Debug)]
pub(crate) struct Bind {
    pub(crate) name: String,
    pub(crate) lo: usize,
    pub(crate) hi: usize,
    /// True for a later place of a hole that occurs again: the tokens there have the text of
    /// the first binding of the name, which is the binding that a NEW text takes.
    pub(crate) again: bool,
}

/// One site where a pattern fits.
#[derive(Clone, Debug)]
pub(crate) struct Site {
    pub(crate) lo: usize,
    pub(crate) hi: usize,
    pub(crate) binds: Vec<Bind>,
}

/// The nearest fit when a pattern fits nowhere: the count of elements that fit and the
/// token where the next element does not fit.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Near {
    pub(crate) fit: usize,
    pub(crate) start: usize,
    pub(crate) at: usize,
}

impl Pattern {
    /// Parses a pattern from the tokens of a text. An error names the problem.
    pub(crate) fn parse(text: &str, lang: Lang, holes: Holes) -> Result<Pattern, String> {
        let src = Source::part(text, lang);
        let elems: Vec<Elem> = Pattern::walk(&src, holes)?.into_iter().map(|(elem, _)| elem).collect();
        let comments = src.tokens.comments.iter().map(|comment| Pattern::normal(&comment.text)).collect();
        let top = src.tokens.toks.len().checked_sub(1).filter(|last| src.tokens.toks[*last].text == ";");
        let stmt = top.is_some_and(|last| Pattern::depth(&src, last) == 0);
        Ok(Pattern {
            elems,
            comments,
            stmt,
            conditions: Vec::new(),
        })
    }

    /// The text of a statement side that the parser reads back as `code`: `$$` for each `$`
    /// token. A `$` inside a literal or a comment is no token: it stays as it is.
    /// The marks of the layout give the line breaks and the indents of the text. A line comment at
    /// the end of the code takes the rest of its line, so a line break follows it.
    pub(crate) fn side_text(code: &str, lang: Lang) -> String {
        let code = marks::render(lang, code);
        let src = Source::part(&code, lang);
        let dollars = src.tokens.toks.iter().filter(|tok| tok.text == "$" && tok.class == Class::Punct);
        let (mut text, at) = dollars.fold((String::new(), 0), |(mut text, at), tok| {
            text.push_str(&code[at..tok.start]);
            text.push('$');
            (text, tok.start)
        });
        text.push_str(&code[at..]);
        let docs = (src.tokens.toks.iter())
            .filter(|tok| tok.class == Class::Doc)
            .map(|tok| (tok.text.as_str(), tok.end));
        let plain = src.tokens.comments.iter().map(|comment| (comment.text.as_str(), comment.end));
        let open = docs
            .chain(plain)
            .any(|(comment, end)| crate::lex::Comment::is_line(comment) && end == code.len());
        if open { text + "\n" } else { text }
    }

    /// The block `{ CODE }` of a statement side that the parser reads back as `code` (see
    /// [`Pattern::side_text`]).
    pub(crate) fn side_block(code: &str, lang: Lang) -> String {
        let text = Pattern::side_text(marks::render(lang, code).trim(), lang);
        match text.chars().last() {
            None => "{ }".to_string(),
            Some('\n') => format!("{{ {text}}}"),
            Some(_) => format!("{{ {text} }}"),
        }
    }

    /// The count of open groups at token `at`.
    fn depth(src: &Source, at: usize) -> usize {
        let toks = &src.tokens.toks[..at];
        let opens = toks.iter().filter(|tok| matches!(tok.text.as_str(), "(" | "[" | "{")).count();
        let closes = toks.iter().filter(|tok| matches!(tok.text.as_str(), ")" | "]" | "}")).count();
        opens.saturating_sub(closes)
    }

    /// A comment text with each run of spaces cut to one space.
    pub(crate) fn normal(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The byte range and the name of each hole of a text. An escape `$$` is a hole with
    /// the name `$`.
    pub(crate) fn spans(text: &str, lang: Lang) -> Result<Vec<(usize, usize, String)>, String> {
        let src = Source::part(text, lang);
        let toks = &src.tokens.toks;
        let range = |lo: usize, hi: usize| (toks[lo].start, toks[hi - 1].end);
        let spans = Pattern::walk(&src, Holes::Text)?.into_iter().flat_map(|(elem, (lo, hi))| match elem {
            Elem::Hole(name, _) | Elem::Run(name) => vec![(range(lo, hi), name)],
            // Each two `$` of `$$$$scope` are the escape of one `$` of the name.
            Elem::Tok(text) if hi - lo > 1 => {
                let escapes = text.chars().take_while(|ch| *ch == '$').count();
                (0..escapes).map(|k| (range(lo + 2 * k, lo + 2 * k + 2), "$".to_string())).collect()
            }
            Elem::Tok(_) => Vec::new(),
        });
        let spans = spans.map(|((start, end), name)| (start, end, name));
        Ok(spans.collect())
    }

    /// Each element of a text with its token range. In a pattern (`strict`), a `$` must
    /// start a hole; in a new text, a `$` with no name after it is text, as in `$(`.
    fn walk(src: &Source, holes: Holes) -> Result<Walked, String> {
        let mut elems = Vec::new();
        let mut i = 0;
        while i < src.tokens.toks.len() {
            let (elem, next) = Pattern::elem(src, i, holes)?;
            elems.push((elem, (i, next)));
            i = next;
        }
        Ok(elems)
    }

    fn elem(src: &Source, i: usize, holes: Holes) -> Result<(Elem, usize), String> {
        let toks = &src.tokens.toks;
        let glued = |a: usize| toks.get(a + 1).is_some_and(|next| next.start == toks[a].end);
        let word = |a: usize| toks.get(a).is_some_and(|tok| tok.class != Class::Punct);
        if toks[i].text != "$" || !glued(i) {
            return Ok((Elem::Tok(toks[i].text.clone()), i + 1));
        }
        // A `$` is a letter of a JavaScript name: `$$scope` is the name `$scope`, and `$$$$scope`
        // is the name `$$scope`.
        let letter = src.lang.words().dollar;
        if toks[i + 1].text == "$" {
            let end = (i + 1..toks.len()).find(|k| toks[*k].text != "$" || !glued(*k - 1)).unwrap_or(toks.len());
            let count = end - i;
            let is_name = letter && count.is_multiple_of(2) && glued(end - 1) && word(end);
            return Ok(if is_name {
                (Elem::Tok("$".repeat(count / 2) + &toks[end].text), end + 1)
            } else {
                (Elem::Tok("$".to_string()), i + 2)
            });
        }
        let braced =
            holes != Holes::RunsOnly && toks[i + 1].text == "{" && glued(i + 1) && word(i + 2) && toks.get(i + 3).is_some_and(|tok| tok.text == "}");
        if braced {
            return Ok((Elem::Hole(toks[i + 2].text.clone(), HoleKind::Any), i + 4));
        }
        let run = toks[i + 1].text == "." && glued(i + 1) && toks.get(i + 2).is_some_and(|tok| tok.text == ".");
        if run && word(i + 3) && glued(i + 2) {
            return Ok((Elem::Run(toks[i + 3].text.clone()), i + 4));
        }
        if run {
            return Ok((Elem::Run(format!("..{i}")), i + 3));
        }
        if holes == Holes::RunsOnly && letter && word(i + 1) {
            return Ok((Elem::Tok(format!("${}", toks[i + 1].text)), i + 2));
        }
        if holes == Holes::RunsOnly || (!word(i + 1) && (letter || holes == Holes::Text)) {
            return Ok((Elem::Tok("$".to_string()), i + 1));
        }
        if !word(i + 1) {
            return Err(format!(
                "a `$` must start a hole `$name`, `$name:kind`, or `$..name` (write `$$` for a `$` of a macro), at `{}`",
                toks[i + 1].text
            ));
        }
        let name = toks[i + 1].text.clone();
        let kinded = glued(i + 1) && toks.get(i + 2).is_some_and(|tok| tok.text == ":") && glued(i + 2) && word(i + 3);
        match kinded.then(|| HoleKind::parse(&toks[i + 3].text)) {
            Some(Some(kind)) => Ok((Elem::Hole(name, kind), i + 4)),
            Some(None) => Err(format!("the hole kind `{}` is not known", toks[i + 3].text)),
            None => Ok((Elem::Hole(name, HoleKind::Any), i + 2)),
        }
    }
}

/// What a failed (element index, token) pair says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Mark {
    /// The elements from the index do not fit at the token.
    At,
    /// The run at the index ends at no token tree from the token on with a fit of the rest.
    Tail,
}

/// The search of a pattern in a token range of a source.
pub(crate) struct Matcher<'a> {
    src: &'a Source,
    elems: &'a [Elem],
    pattern: &'a Pattern,
    accept: Accept,
    limit: usize,
    pub(crate) near: Near,
    start: usize,
    /// The end that a fit must have: a site from the current start that is longer than its
    /// shortest fit.
    want: Option<usize>,
    /// For each element index: true when no hole name of the rest of the pattern occurs
    /// before it, so the fit of the rest from a token depends only on the two indexes.
    free: Vec<bool>,
    /// The marks whose fit failed from the current start.
    failed: std::collections::HashSet<(Mark, usize, usize)>,
    /// The marks from which the rest of the pattern fits no tokens at all: this holds for
    /// each start.
    dead: std::collections::HashSet<(Mark, usize, usize)>,
    /// The count of the fits of the whole pattern, before the check of the site shape.
    fits: usize,
    /// The count of the calls of `go`: each pair of indexes fails at most once for a start.
    pub(crate) steps: usize,
}

impl<'a> Matcher<'a> {
    pub(crate) fn new(src: &'a Source, pattern: &'a Pattern, (limit, accept): (usize, Accept)) -> Matcher<'a> {
        Matcher {
            src,
            elems: &pattern.elems,
            pattern,
            accept,
            limit,
            near: Near::default(),
            start: 0,
            want: None,
            free: if pattern.conditions.iter().any(|condition| condition.peer.is_some()) {
                vec![false; pattern.elems.len() + 1]
            } else {
                Matcher::free(&pattern.elems)
            },
            failed: std::collections::HashSet::new(),
            dead: std::collections::HashSet::new(),
            fits: 0,
            steps: 0,
        }
    }

    /// For each element index, true when no name of a hole at or after it occurs before it.
    fn free(elems: &[Elem]) -> Vec<bool> {
        let name = |elem: &Elem| match elem {
            Elem::Hole(name, _) | Elem::Run(name) => Some(name.clone()),
            Elem::Tok(_) => None,
        };
        (0..=elems.len())
            .map(|k| {
                let before: std::collections::HashSet<String> = elems[..k].iter().filter_map(name).collect();
                !elems[k..].iter().filter_map(name).any(|name| before.contains(&name))
            })
            .collect()
    }

    /// Each site in `lo..limit`. The fits of each start are its shortest fit and each longer
    /// node from that start whose fit holds the shortest fit in a named hole, the outer one
    /// first. A fit that holds a different fit is no site, unless that fit lies inside one hole
    /// of it (then it is code of the hole). Of two sites that overlap, the earlier one stays,
    /// unless the later one lies inside one named hole of each site that holds it: a site in the
    /// code of a hole is a site too (`f(f(1))` has two sites of `f($a)`, and `f($..a)` changes
    /// both calls of `f(f(1), 2)`). A run `…` binds nothing, so its code holds no site.
    pub(crate) fn sites(&mut self, lo: usize) -> Vec<Site> {
        let fits: Vec<Site> = (lo..self.limit).flat_map(|at| self.fits_at(at)).collect();
        // `-1` is a value of its own: when it fits one, it does not fit the end of `a - 1`.
        let (ends, values): (Vec<Site>, Vec<Site>) = fits.into_iter().partition(|fit| self.src.is_operator(fit.lo));
        let is_value = values.iter().any(|fit| self.src.is_one_node(fit.lo, fit.hi));
        let mut fits = if is_value { values } else { [values, ends].concat() };
        fits.sort_by_key(|fit| fit.lo);
        let mut kept: Vec<Site> = Vec::new();
        fits.iter().filter(|fit| !Matcher::holds_other(fit, &fits)).for_each(|fit| {
            if kept.iter().filter(|site| site.hi > fit.lo).all(|site| site.named_hole_holds(fit)) {
                kept.push(fit.clone());
            }
        });
        kept
    }

    /// The fits from token `at`: each longer node from `at` whose fit holds the shortest fit
    /// in a named hole, the outer one first, then the shortest fit. A pattern that a whole list
    /// element ends (`Accept::Head`) grows to the end of that element, so it has one fit.
    fn fits_at(&mut self, at: usize) -> Vec<Site> {
        let Some(first) = self.shortest(at) else {
            return Vec::new();
        };
        let ends = match self.accept {
            Accept::Head => Vec::new(),
            Accept::Node | Accept::Elem => self.src.hole_ends(at, HoleKind::Any, self.limit),
        };
        let longer: Vec<Site> = ends
            .into_iter()
            .rev()
            .filter(|end| *end > first.hi)
            .filter_map(|end| self.fit_to(at, end))
            .filter(|fit| fit.named_hole_holds(&first))
            .collect();
        longer.into_iter().chain([first]).collect()
    }

    /// The fit from token `at` that ends at token `end`.
    fn fit_to(&mut self, at: usize, end: usize) -> Option<Site> {
        self.want = Some(end);
        let fit = self.shortest(at);
        self.want = None;
        fit
    }

    /// The fit from token `at` where each run and hole takes as little as it can.
    fn shortest(&mut self, at: usize) -> Option<Site> {
        if self.src.tokens.cuts(at) {
            return None;
        }
        self.start = at;
        self.failed.clear();
        let mut binds = Vec::new();
        self.go(0, at, &mut binds).filter(|hi| *hi > at).map(|hi| Site { lo: at, hi, binds })
    }

    /// True if `fit` holds a different fit of `fits` (in the order of their starts) that lies
    /// in no one hole of `fit`. A fit from the same start is a different fit when its end
    /// differs.
    fn holds_other(fit: &Site, fits: &[Site]) -> bool {
        let first = fits.partition_point(|other| other.lo < fit.lo);
        let last = fits.partition_point(|other| other.lo < fit.hi);
        fits[first..last].iter().any(|other| {
            other.hi <= fit.hi && (other.lo, other.hi) != (fit.lo, fit.hi) && !fit.binds.iter().any(|bind| bind.lo <= other.lo && other.hi <= bind.hi)
        })
    }

    fn note(&mut self, k: usize, at: usize) {
        if k > self.near.fit {
            self.near = Near {
                fit: k,
                start: self.start,
                at,
            };
        }
    }

    /// The end of the fit of the elements from `k` at token `at`. When the rest has no hole
    /// that is bound already, a failed pair of indexes is not tried again: from the same
    /// start, or from any start when the rest fit no tokens at all (the shape of the site was
    /// not the cause). Then each pair is tried about once, and the time grows with the size
    /// of the scope, not with its power.
    fn go(&mut self, k: usize, at: usize, binds: &mut Vec<Bind>) -> Option<usize> {
        self.steps += 1;
        self.note(k, at);
        if self.free[k] && self.marked((Mark::At, k, at)) {
            return None;
        }
        let fits = self.fits;
        let found = self.fit(k, at, binds);
        if found.is_none() && self.free[k] {
            let set = if self.fits == fits { &mut self.dead } else { &mut self.failed };
            set.insert((Mark::At, k, at));
        }
        found
    }

    fn fit(&mut self, k: usize, at: usize, binds: &mut Vec<Bind>) -> Option<usize> {
        let Some(elem) = self.elems.get(k) else {
            if !self.pattern.conditions.iter().all(|condition| condition.peers_match(self.src, binds)) {
                return None;
            }
            self.fits += 1;
            return self.accepts(self.start, at);
        };
        match elem {
            Elem::Tok(text) => {
                // A joined token of the tree needs the next character in the pattern too.
                let whole = |tok: &crate::lex::Tok| !tok.joined || matches!(self.elems.get(k + 1), Some(Elem::Tok(_)));
                let here = self
                    .src
                    .tokens
                    .toks
                    .get(at)
                    .filter(|tok| at < self.limit && tok.text == *text && whole(tok));
                here.and_then(|_| self.go(k + 1, at + 1, binds))
                    .or_else(|| self.trailing(k, (text.as_str(), at), binds))
            }
            Elem::Hole(name, kind) => self.bind(k, at, binds, (name, self.src.hole_ends(at, *kind, self.limit))),
            Elem::Run(name) if name.starts_with(MARK) => self.bind(k, at, binds, (name, vec![at])),
            Elem::Run(name) if self.free[k + 1] && !self.pattern.conditions.iter().any(|condition| condition.name == *name) => {
                self.bind_run(k, at, binds, name)
            }
            Elem::Run(name) => self.bind(k, at, binds, (name, self.run_ends_of(k, at, name))),
        }
    }

    /// A trailing `,` does not count in the fit: a `,` of the pattern before a close bracket
    /// or at its end may be missing in the tree, and a `,` of the tree before a close bracket
    /// may be missing in the pattern when the compare does not count it (not in a token tree). The
    /// `;` that the layout gives before a `}` of JavaScript does not count in the same way. Each
    /// statement of Python has its end, also in a pattern, so there it counts.
    fn trailing(&mut self, k: usize, (text, at): (&str, usize), binds: &mut Vec<Bind>) -> Option<usize> {
        let close = |text: &str| matches!(text, ")" | "]" | "}");
        let toks = &self.src.tokens.toks;
        let before_close = self.elems.get(k + 1).is_none_or(|elem| matches!(elem, Elem::Tok(next) if close(next)));
        if text == "," && before_close {
            return self.go(k + 1, at, binds);
        }
        // A run takes the `;` of its last statement with it, so NEW writes it again. NEW gets the mark
        // of a line break by itself.
        let after_run = k.checked_sub(1).is_some_and(|before| matches!(self.elems[before], Elem::Run(_))) && !self.src.tokens.is_mark(at);
        // The token tests come first: the syntax test is for a `,` that the pattern skips only.
        let tree_comma = at + 1 < self.limit
            && (toks[at].text == "," || (toks[at].text == ";" && self.src.lang.layout() == Layout::Ends && !after_run))
            && text == toks[at + 1].text
            && crate::check::FileDiff::trailing_comma(self.src, at);
        tree_comma.then(|| self.go(k, at + 1, binds)).flatten()
    }

    fn bind(&mut self, k: usize, at: usize, binds: &mut Vec<Bind>, (name, ends): (&String, Vec<usize>)) -> Option<usize> {
        let old = binds.iter().find(|bind| bind.name == *name).cloned();
        let (ends, again) = match old {
            Some(old) => (self.same(&old, at).into_iter().collect(), true),
            None => (ends, false),
        };
        ends.into_iter().filter(|end| !self.src.tokens.cuts(*end)).find_map(|end| {
            binds.push(Bind {
                name: name.clone(),
                lo: at,
                hi: end,
                again,
            });
            let allowed = self.pattern.conditions.iter().all(|condition| condition.allows(name, self.src, at, end));
            let found = allowed.then(|| self.go(k + 1, end, binds)).flatten();
            if found.is_none() {
                binds.pop();
            }
            found
        })
    }

    /// True if a mark failed before, for each start or for this start.
    fn marked(&self, mark: (Mark, usize, usize)) -> bool {
        self.dead.contains(&mark) || self.failed.contains(&mark)
    }

    /// The fit of a run `k` whose rest does not depend on the binds. The ends of a run are
    /// the token trees of one group in order, so the ends of a run at a later token are a
    /// tail of these ends: when each end from token `e` on fails, no run reaches a fit from
    /// `e` on, and a later search stops there. Each end is then tried about once.
    fn bind_run(&mut self, k: usize, at: usize, binds: &mut Vec<Bind>, name: &String) -> Option<usize> {
        let fits = self.fits;
        let mut seen = Vec::new();
        let found = self
            .run_ends_of(k, at, name)
            .into_iter()
            .map_while(|end| {
                if self.marked((Mark::Tail, k, end)) {
                    return None;
                }
                seen.push(end);
                Some(self.bind(k, at, binds, (name, vec![end])))
            })
            .flatten()
            .next();
        if found.is_none() {
            let set = if self.fits == fits { &mut self.dead } else { &mut self.failed };
            set.extend(seen.into_iter().map(|end| (Mark::Tail, k, end)));
        }
        found
    }

    /// The end of the site when the tokens `lo..hi` can be a site: a node or a run of nodes, a run of list
    /// elements for a statement pattern or for `Accept::Elem`, and the comments of the
    /// pattern in the site.
    fn accepts(&self, lo: usize, hi: usize) -> Option<usize> {
        if self.want.is_some_and(|want| want != hi) {
            return None;
        }
        let start = self.src.snap_start(lo, hi);
        if self.accept == Accept::Head {
            return self
                .src
                .grow_end(start, hi)
                .filter(|end| self.has_comments(self.src.lead(start), self.src.tokens.bytes(lo, *end).1));
        }
        let end = self.src.snap_end(start, hi);
        let open = [
            self.elems.iter().find(|elem| !elem.is_mark()),
            self.elems.iter().rev().find(|elem| !elem.is_mark()),
        ]
        .into_iter()
        .flatten()
        .any(|elem| matches!(elem, Elem::Run(name) if name.starts_with("..")));
        // A pattern of an expression fits no declaration: a site that starts at the name of an
        // item and holds its parameters or its fields is the head of a declaration, so a call
        // (`run($a)`) fits no `fn run(a: A)` and a struct expression fits no struct. A type
        // with generics (`Gauge<T>`) names its declaration and fits it.
        if self.src.declaration_head(lo, hi) {
            return None;
        }
        let elem = || self.src.list_of(start, end).is_some();
        // A site in an element of a macro input that parses is a node of that parse, or a run
        // of elements of the input (between `,`, or the alternatives of `A | B`).
        if let Some(node) = self.src.macro_node(lo, hi) {
            return ((node || self.input_run(lo, hi)) && self.has_comments(self.src.lead(start), self.src.tokens.bytes(lo, hi).1)).then_some(hi);
        }
        let whole = || elem() || (self.accept == Accept::Node && self.src.is_one_node(lo, hi));
        let shape = if open {
            whole() && !self.src.chain_part(lo, hi)
        } else if self.pattern.stmt || self.accept == Accept::Elem {
            self.src.list_of(start, end).is_some()
        } else {
            let ends = [hi, self.src.statement_end(lo, hi), self.src.optional_end(hi)];
            ends.into_iter().any(|end| self.src.is_node_run(lo, end))
        };
        // The leaf of a `use` tree with no braces is a list element (`B as X` in `use a::B as X;`).
        let shape = shape || self.src.is_bare_use_leaf(lo, hi);
        (shape && self.has_comments(self.src.lead(start), self.src.tokens.bytes(lo, hi).1)).then_some(hi)
    }

    /// True if the tokens `lo..hi` of a macro input are a run of its elements: the run starts
    /// after an open bracket, a `,`, or a `|`, or at a `|`, and it ends before a close bracket,
    /// a `,`, a `|`, or the end.
    fn input_run(&self, lo: usize, hi: usize) -> bool {
        let text = |at: usize| self.src.tokens.toks.get(at).map(|tok| tok.text.as_str());
        let starts = matches!(lo.checked_sub(1).and_then(text), Some("(" | "[" | "{" | "," | "|")) || text(lo) == Some("|");
        starts && matches!(text(hi), None | Some(")" | "]" | "}" | "," | "|"))
    }

    /// True if each comment of the pattern is a comment in the byte range, in order.
    fn has_comments(&self, start: usize, end: usize) -> bool {
        let mut found = self
            .src
            .tokens
            .comments
            .iter()
            .filter(|comment| comment.start >= start && comment.end <= end)
            .map(|comment| Pattern::normal(&comment.text));
        self.pattern.comments.iter().all(|wanted| found.any(|text| text == *wanted))
    }

    /// The end of a run at `at` with the same token texts as the binding `old`.
    fn same(&self, old: &Bind, at: usize) -> Option<usize> {
        let end = at + (old.hi - old.lo);
        let toks = &self.src.tokens.toks;
        (end <= self.limit && !self.src.tokens.cuts(end) && toks[old.lo..old.hi].iter().zip(&toks[at..end]).all(|(a, b)| a.text == b.text))
            .then_some(end)
    }

    /// The ends of each run of whole token trees at `at`, shortest first. A run stays inside
    /// the brackets where it starts, and it can leave the item or statement where it starts.
    /// The ends of run `k` from `at`. A `…` at the end of a pattern after other elements
    /// binds one token tree or more: an empty `…` there would say nothing, and the smallest
    /// fit would leave out the code that the writer means (`move { let s = 0; … }`). A named
    /// end run outside a macro input ends only at the end of a list element (before `,`, `;`,
    /// a close bracket, the next element, or the end): else it could stop before the `else`
    /// of `if x { $..b } $..c`, or after it.
    fn run_ends_of(&self, k: usize, at: usize, name: &str) -> Vec<usize> {
        let mut ends = self.run_ends(at);
        if k == 0 || !self.elems[k + 1..].iter().all(Elem::is_mark) {
            return ends;
        }
        if name.starts_with("..") {
            ends.retain(|end| *end > at);
        } else if !self.src.in_macro_input(at) {
            ends.retain(|end| self.elem_end(*end));
        }
        ends
    }

    /// True if token `at` ends a list element: it is the end, a close bracket, `,`, `;`, or
    /// the start of the next element.
    fn elem_end(&self, at: usize) -> bool {
        let next_elem = || self.src.nodes_at(at).iter().any(|(end, _)| self.src.list_of(at, *end).is_some());
        at >= self.limit || self.src.tokens.is_close(at) || matches!(self.src.tokens.toks[at].text.as_str(), "," | ";") || next_elem()
    }

    fn run_ends(&self, at: usize) -> Vec<usize> {
        let tokens = &self.src.tokens;
        std::iter::successors(Some(at), |i| (*i < self.limit && !tokens.is_close(*i)).then(|| tokens.tree_end[*i]))
            .take_while(|end| *end <= self.limit)
            .collect()
    }
}

impl Site {
    /// True if `inner` lies inside one named hole of this site: a hole with a name, not a run
    /// `…` and not a mark.
    fn named_hole_holds(&self, inner: &Site) -> bool {
        self.binds
            .iter()
            .filter(|bind| !bind.name.starts_with("..") && !bind.name.starts_with(MARK))
            .any(|bind| bind.lo <= inner.lo && inner.hi <= bind.hi)
    }
}

impl Elem {
    fn is_mark(&self) -> bool {
        matches!(self, Elem::Run(name) if name.starts_with(MARK))
    }

    pub(crate) fn show(&self) -> String {
        match self {
            Elem::Tok(text) => format!("`{text}`"),
            Elem::Hole(name, _) => format!("the hole `${name}`"),
            Elem::Run(name) if name.starts_with("..") => "the run `…`".to_string(),
            Elem::Run(name) => format!("the run `$..{name}`"),
        }
    }
}
