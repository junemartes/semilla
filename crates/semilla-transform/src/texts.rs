//! The statements on text that is not a syntax node: a text edit in a comment or a doc
//! comment, a changed file that is not source code, and the scopes that a rewrite leaves out.

use semilla_syntax::lang::JSX_TEXT;
use semilla_syntax::rs::SyntaxKind;

use crate::check::FileDiff;
use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval, FileOp, SiteLine};
use crate::intent::{Anchor, Block, Entry, ScopeName};
use crate::lex::Class;
use crate::ops::Found;
use crate::scope::{Place, Scope};
use crate::shown::Shown as _;
use crate::source::Source;

/// The place index and the byte range of each plain comment that a statement names.
type CommentHits = Vec<(usize, (usize, usize))>;

impl Eval<'_> {
    /// `text "A" => "B"`: each `A` in a plain comment, a doc comment, or the text of a string
    /// literal of the scope becomes `B`.
    pub(crate) fn text(&self, id: usize, (from, to): (&String, &String), ctx: &[Place]) -> Result<Done, String> {
        if from.is_empty() {
            return Err("`text \"\" => …` needs a text to find".to_string());
        }
        // A FROM and a TO that both end with a line end keep it: the text fits at the end of
        // a line, and the edit stops there (the line end is not a part of the edit).
        let mut hits = match (from.strip_suffix('\n'), to.strip_suffix('\n')) {
            (Some(head), Some(new)) if !head.is_empty() => {
                let line_end = |k: usize, end: usize| self.old_src(&ctx[k]).tokens.text[end..].starts_with(['\n', '\r']);
                let hits = self.text_sites((head, new), ctx);
                hits.into_iter().filter(|(k, (_, end, _))| line_end(*k, *end)).collect()
            }
            _ => self.text_sites((from, to), ctx),
        };
        // A docstring is a run of lines and a string: a text can fit it in the same way in both.
        hits.sort_unstable();
        hits.dedup();
        if hits.is_empty() {
            return Err(format!(
                "no comment, doc comment, or string literal in the scope holds the text {}",
                from.quoted()
            ));
        }
        let edits = hits
            .iter()
            .map(|(k, (start, end, text))| Edit {
                file: ctx[*k].file.clone(),
                start: *start,
                end: *end,
                stmt: id,
                parts: vec![Part::Text(text.clone())],
                order: None,
                origin: None,
                claim: None,
            })
            .collect();
        let sites: Vec<SiteLine> = hits
            .iter()
            .map(|(k, (at, _, _))| (ctx[*k].file.clone(), self.old_src(&ctx[*k]).tokens.line(*at)))
            .collect();
        Ok((edits, sites))
    }

    /// The place index, the old byte range, and the new text of each fit of `from`. A text
    /// over more than one line fits a run of comment lines (see `line_hits`).
    fn text_sites(&self, (from, to): (&str, &str), ctx: &[Place]) -> Vec<(usize, (usize, usize, String))> {
        ctx.iter()
            .enumerate()
            .flat_map(|(k, place)| {
                let mut hits = if from.contains('\n') {
                    self.line_hits(place, (from, to))
                } else {
                    self.text_hits(place, from)
                        .into_iter()
                        .map(|(at, gap)| (at, at + from.len(), Eval::broken(to, &gap)))
                        .collect()
                };
                hits.extend(self.string_hits(place, (from, to)));
                hits.into_iter().map(move |hit| (k, hit))
            })
            .collect()
    }

    /// The byte of each `from` in the comments and the doc comments of a place, with the text
    /// of a line break there: the end of the line, then the indent, the marker, and the spaces
    /// of the comment line, so a line break of TO starts a new comment line of the same kind.
    fn text_hits(&self, place: &Place, from: &str) -> Vec<(usize, String)> {
        let src = self.old_src(place);
        let (start, end) = place.old.outer;
        let docs = src
            .tokens
            .toks
            .iter()
            .filter(|tok| tok.class == Class::Doc)
            .map(|tok| (tok.start, tok.end));
        let plain = src.tokens.comments.iter().map(|comment| (comment.start, comment.end));
        let text = &src.tokens.text;
        docs.chain(plain)
            .filter(|(lo, hi)| *lo >= start && *hi <= end)
            .flat_map(|(lo, hi)| {
                text[lo..hi]
                    .match_indices(from)
                    .map(move |(at, _)| (lo + at, src.line_gap(lo, lo + at)))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The old byte range and the new text of each `from` in the text of a string literal of a
    /// place: the bytes between its first `"` and its last `"`. A line break is a line break of
    /// the text.
    fn string_hits(&self, place: &Place, (from, to): (&str, &str)) -> Vec<(usize, usize, String)> {
        let src = self.old_src(place);
        let (start, end) = place.old.outer;
        if src.lang.is_lowered() {
            return Eval::literal_hits(src, (start, end), (from, to));
        }
        src.tokens
            .toks
            .iter()
            .filter(|tok| tok.class == Class::Word && tok.start >= start && tok.end <= end)
            .filter_map(|tok| Some((tok.start, tok.text.find('"')? + 1, tok.text.rfind('"')?, tok.text.as_str())))
            .filter(|(_, open, close, _)| open <= close)
            .flat_map(|(at, open, close, text)| {
                text[open..close]
                    .match_indices(from)
                    .map(move |(k, _)| (at + open + k, at + open + k + from.len(), to.to_string()))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The hits of [`Eval::string_hits`] in a language other than Rust: in a string of each kind
    /// of quotes, in the text parts of a template, and in the text of a JSX element.
    fn literal_hits(src: &Source, (start, end): (usize, usize), (from, to): (&str, &str)) -> Vec<(usize, usize, String)> {
        let literals = src.root.descendants_with_tokens().filter_map(semilla_syntax::rs::NodeOrToken::into_token);
        literals
            .filter(|token| token.kind() == SyntaxKind::STRING || token.kind() == JSX_TEXT)
            .map(|token| (usize::from(token.text_range().start()), token))
            .filter(|(at, token)| *at >= start && at + token.text().len() <= end)
            .flat_map(|(at, token)| {
                let hits = token
                    .text()
                    .match_indices(from)
                    .map(|(k, _)| (at + k, at + k + from.len(), to.to_string()));
                hits.collect::<Vec<_>>()
            })
            .collect()
    }

    /// The text of `to` with each line break as `gap`: the end of a comment line, the indent,
    /// and the marker of the next line with its spaces. A line of `to` after a line break is
    /// the comment line as written: a line that starts with the marker of `gap` keeps its
    /// marker and its spaces as written, after the indent of the line; a line with no marker
    /// gets the marker and the spaces of `gap`, and an empty line only the marker. FROM follows the same rule (see `line_hits`).
    fn broken(to: &str, gap: &str) -> String {
        let marker = gap.trim();
        let after_break = gap.trim_start_matches('\n');
        let indent = &after_break[..after_break.len() - after_break.trim_start().len()];
        let line = |piece: &str| {
            let rest = piece.trim_start_matches([' ', '\t']);
            if !marker.is_empty() && rest.starts_with(marker) {
                format!("\n{indent}{rest}")
            } else {
                format!("{gap}{piece}")
            }
        };
        let mut pieces = to.split('\n').peekable();
        let mut text = pieces.next().unwrap_or_default().to_string();
        while let Some(piece) = pieces.next() {
            // Old text can follow the last line; each other empty line ends at its marker.
            let empty = piece.is_empty() && pieces.peek().is_some();
            let line = if empty { format!("\n{}", after_break.trim_end()) } else { line(piece) };
            text.push_str(&line);
        }
        text
    }

    /// The text of FROM to find in the joined lines of a run (`line_hits`), and for each line
    /// after a line break the marker and the spaces that FROM writes for it: a line that starts
    /// with the marker of the run is the comment line as written, so its marker and its spaces
    /// must be the ones of the old line; a line with no marker is the text after them.
    fn from_lines<'f>(from: &'f str, marker: &str) -> (String, Vec<Option<&'f str>>) {
        let mut pieces = from.split('\n');
        let first = pieces.next().unwrap_or_default().to_string();
        pieces.fold((first, Vec::new()), |(text, mut heads), piece| {
            let rest = piece.trim_start_matches([' ', '\t']);
            let head = rest.strip_prefix(marker).filter(|_| !marker.is_empty()).map(|after| {
                let body = after.trim_start_matches(' ');
                &rest[..rest.len() - body.len()]
            });
            let body = head.map_or(piece, |head| &rest[head.len()..]);
            heads.push(head);
            (text + "\n" + body, heads)
        })
    }

    /// The edits of a text with line breaks in the runs of comment lines of a place: a run
    /// is a series of doc comments of one kind (`///` or `//!`) on adjacent lines, or the
    /// lines of one plain comment (see [`Source::comment_runs`]). A line break of FROM is the end of one line and the marker
    /// and the spaces at the start of the next one; in TO it becomes the same old text. The
    /// old byte range and the new text of each fit.
    fn line_hits(&self, place: &Place, (from, to): (&str, &str)) -> Vec<(usize, usize, String)> {
        let src = self.old_src(place);
        let (start, end) = place.old.outer;
        let text = &src.tokens.text;
        src.comment_runs()
            .into_iter()
            .filter(|run| run.first().is_some_and(|line| line.0 >= start) && run.last().is_some_and(|line| line.1 <= end))
            .flat_map(|run| {
                let joined: Vec<&str> = run.iter().map(|(lo, hi)| &text[*lo..*hi]).collect();
                let joined = joined.join("\n");
                // The start of each line in the joined text: each line adds its length and one break.
                let starts: Vec<usize> = run
                    .iter()
                    .scan(0, |at, (lo, hi)| {
                        let start = *at;
                        *at += hi - lo + 1;
                        Some(start)
                    })
                    .collect();
                let byte = |at: usize| {
                    let line = starts.partition_point(|start| *start <= at) - 1;
                    (line, run[line].0 + at - starts[line])
                };
                let gap_of = |line: usize| text.get(run.get(line)?.1..run.get(line + 1)?.0);
                let marker = gap_of(0).map_or("", str::trim);
                let (body, heads) = Eval::from_lines(from, marker);
                // A line of FROM with its marker fits only an old line with that marker and those spaces.
                let heads_fit = |line: usize| {
                    heads.iter().enumerate().all(|(k, head)| {
                        head.is_none_or(|head| gap_of(line + k).is_some_and(|gap| gap.trim_start_matches(['\n', ' ', '\t']) == head))
                    })
                };
                let hits: Vec<(usize, usize, String)> = joined
                    .match_indices(body.as_str())
                    .filter_map(|(at, _)| {
                        let ((line, lo), (_, hi)) = (byte(at), byte(at + body.len()));
                        // The gap before an empty line has no spaces: a line with a text has them.
                        let texts = (line..run.len()).filter(|k| run.get(k + 1).is_some_and(|(lo, hi)| lo < hi));
                        let gap = texts.map(gap_of).next().unwrap_or_else(|| gap_of(line))?;
                        heads_fit(line).then(|| (lo, hi, Eval::broken(to, gap)))
                    })
                    .collect();
                hits
            })
            .collect()
    }

    pub(crate) fn comment(&self, id: usize, (from, to): (&String, &String), ctx: &[Place]) -> Result<Done, String> {
        let hits = self.comment_hits(from, ctx)?;
        let edits = hits
            .iter()
            .map(|(k, range)| Edit {
                parts: vec![Part::Text(to.clone())],
                ..Eval::cut(&ctx[*k], *range, id)
            })
            .collect();
        let sites = hits
            .iter()
            .map(|(k, range)| (ctx[*k].file.clone(), self.old_src(&ctx[*k]).tokens.line(range.0)))
            .collect();
        Ok((edits, sites))
    }

    /// `move comment "PART" to ANCHOR { inner }`: the one plain comment that holds PART leaves
    /// its place, and goes to the anchor as with `add comment`. The moved comment is a hole of
    /// the old text: the inner `text` and `comment` statements change it there, so its new text
    /// is the old text with their edits.
    pub(crate) fn move_comment(
        &mut self,
        id: usize,
        (from, at, line): (&String, &Anchor, usize),
        inner: &[Entry],
        ctx: &[Place],
    ) -> Result<Done, String> {
        // A doc is a comment of its item: the run of `///` lines that holds PART moves as a
        // plain comment does.
        let mut hits = self.comment_hits(from, ctx).unwrap_or_default();
        let docs = self.doc_hits(from, ctx);
        hits.extend(docs.iter().copied());
        if let ([_], [(k, (lo, hi))]) = (hits.as_slice(), docs.as_slice()) {
            // The doc lines are tokens of their item: they move as `move { /// … }` moves them.
            let old = Block {
                conditions: Box::default(),
                text: format!("{}\n", &self.old_src(&ctx[*k]).tokens.text[*lo..*hi]),
                lang: self.old_src(&ctx[*k]).lang,
                line,
            };
            let mv = crate::relocate::Move {
                old: &old,
                to: at,
                file: None,
                inner,
            };
            return self.move_edits(id, &mv, ctx);
        }
        let [(k, (lo, hi))] = hits.as_slice() else {
            let at = |(k, (lo, _)): &(usize, (usize, usize))| {
                let src = self.old_src(&ctx[*k]);
                format!("\"{}\" line {}", ctx[*k].file, src.tokens.line(*lo))
            };
            let lines: Vec<String> = hits.iter().map(at).collect();
            let scope = if hits.is_empty() {
                ""
            } else {
                ": name a scope that holds one of them (`in fn x { move comment … }`)"
            };
            return Err(format!(
                "{} plain comments or runs of doc lines hold the text {}{}{}; one is needed{scope}",
                hits.len(),
                from.quoted(),
                if lines.is_empty() { "" } else { " at " },
                lines.join(", ")
            ));
        };
        let place = ctx[*k].clone();
        let (lo, hi) = (*lo, *hi);
        let first = self.edits.len();
        if !inner.is_empty() {
            let comment = Place {
                old: Scope {
                    outer: (lo, hi),
                    ..place.old
                },
                new: None,
                ..place.clone()
            };
            self.entries(inner, &[comment]);
        }
        let old = &self.old_src(&place).tokens.text;
        let mut changes: Vec<&Edit> = self.edits[first..]
            .iter()
            .filter(|edit| edit.file == place.file && lo <= edit.start && edit.end <= hi)
            .collect();
        changes.sort_by_key(|edit| edit.start);
        let mut text = String::new();
        let mut at_byte = lo;
        for edit in changes {
            text.push_str(&old[at_byte..edit.start]);
            text.extend(edit.parts.iter().filter_map(|part| match part {
                Part::Text(text) => Some(text.as_str()),
                _ => None,
            }));
            at_byte = edit.end;
        }
        text.push_str(&old[at_byte..hi]);
        let new = Block {
            conditions: Box::default(),
            text: format!("{text}\n"),
            lang: self.old_src(&place).lang,
            line,
        };
        let (mut edits, mut sites) = self.add(id, &new, (Some(at), &[]), ctx)?;
        // The moved text is the old comment with the edits of the inner statements.
        for edit in &mut edits {
            edit.parts = std::mem::take(&mut edit.parts)
                .into_iter()
                .flat_map(|part| Eval::hole_of(part, &text, (lo, hi)))
                .collect();
        }
        edits.push(Edit {
            parts: Vec::new(),
            ..Eval::cut(&place, (lo, hi), id)
        });
        sites.insert(0, (place.file.clone(), self.old_src(&place).tokens.line(lo)));
        Ok((edits, sites))
    }

    /// A text part that holds the text of a moved comment, as the old range of the comment
    /// between the text before it and the text after it.
    fn hole_of(part: Part, text: &str, (lo, hi): (usize, usize)) -> Vec<Part> {
        match part {
            Part::Text(whole) => match whole.split_once(text) {
                Some((before, after)) => [Part::Text(before.to_string()), Part::Old(lo, hi), Part::Text(after.to_string())]
                    .into_iter()
                    .filter(|part| !matches!(part, Part::Text(text) if text.is_empty()))
                    .collect(),
                None => vec![Part::Text(whole)],
            },
            other => vec![other],
        }
    }

    /// The place index and the byte range of each plain comment of the scope that holds `from`.
    /// The runs of outer doc lines (`///` on adjacent lines, one run for each item) and the
    /// docs `/** … */` of JavaScript whose text holds `from`, by their byte ranges.
    fn doc_hits(&self, from: &str, ctx: &[Place]) -> CommentHits {
        ctx.iter()
            .enumerate()
            .flat_map(|(k, place)| {
                let src = self.old_src(place);
                let toks = &src.tokens.toks;
                let (start, end) = place.old.outer;
                let doc = |i: &usize| toks[*i].class == Class::Doc && (src.lang.is_lowered() || toks[*i].text.starts_with("///"));
                let docs: Vec<usize> = (0..toks.len()).filter(doc).collect();
                docs.chunk_by(|a, b| b == &(a + 1))
                    .map(|run| (toks[run[0]].start, toks[run[run.len() - 1]].end))
                    .filter(|(lo, hi)| *lo >= start && *hi <= end && src.tokens.text[*lo..*hi].contains(from))
                    .map(|unit| (k, unit))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn comment_hits(&self, from: &str, ctx: &[Place]) -> Result<CommentHits, String> {
        let hits: CommentHits = ctx
            .iter()
            .enumerate()
            .flat_map(|(k, place)| {
                let src = self.old_src(place);
                let (start, end) = place.old.outer;
                src.tokens
                    .comment_units()
                    .into_iter()
                    .filter(move |(lo, hi)| *lo >= start && *hi <= end && src.tokens.text[*lo..*hi].contains(from))
                    .map(move |unit| (k, unit))
            })
            .collect();
        if hits.is_empty() {
            return Err(format!("no plain comment with the text {} in the scope", from.quoted()));
        }
        Ok(hits)
    }

    /// `file "PATH" changed`: a file that is not Rust, in the two trees, with other bytes.
    pub(crate) fn change_file(&mut self, path: &str) -> Result<Done, String> {
        if FileDiff::is_rust(path) {
            return Err(format!("\"{path}\" is a Rust file: its statements explain its tree"));
        }
        let old = self.trees.old_path(path);
        let new = self.trees.renames.get(old).map_or(old, String::as_str);
        if !self.trees.old_files.contains(old) || !self.trees.new_files.contains(new) {
            return Err(format!(
                "`file \"{path}\" changed`: the old tree and the new tree must both have the file"
            ));
        }
        self.file_ops.push(FileOp::Change(new.to_string()));
        Ok((Vec::new(), vec![(path.to_string(), 1)]))
    }

    /// The sites that are not in a scope of `except`.
    pub(crate) fn except(&self, found: Vec<Found>, ctx: &[Place], except: &[ScopeName]) -> Result<Vec<Found>, String> {
        let scopes: Vec<(usize, Place)> = except
            .iter()
            .map(|name| {
                let places: Vec<(usize, Place)> = ctx
                    .iter()
                    .enumerate()
                    .flat_map(|(k, place)| self.items_of(place, name).into_iter().map(move |item| (k, item)))
                    .collect();
                if places.is_empty() {
                    Err(format!("the scope `except in {} {}` is not found", name.kind, name.name.trim()))
                } else {
                    Ok(places)
                }
            })
            .collect::<Result<Vec<_>, String>>()?
            .into_iter()
            .flatten()
            .collect();
        let kept: Vec<Found> = found
            .into_iter()
            .filter(|f| {
                !scopes
                    .iter()
                    .any(|(k, item)| *k == f.place && item.old.lo <= f.site.lo && f.site.hi <= item.old.hi)
            })
            .collect();
        if kept.is_empty() {
            return Err("each site is in a scope of `except`".to_string());
        }
        Ok(kept)
    }
}
