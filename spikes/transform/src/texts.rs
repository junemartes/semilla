//! The statements on text that is not a syntax node: a text edit in a comment or a doc
//! comment, a changed file that is not Rust, and the scopes that a rewrite leaves out.

use crate::check::FileDiff;
use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval, FileOp, SiteLine};
use crate::intent::ScopeName;
use crate::lex::Class;
use crate::ops::Found;
use crate::scope::Place;

impl Eval<'_> {
    /// `text "A" => "B"`: each `A` in a plain comment or a doc comment of the scope becomes `B`.
    pub(crate) fn text(&self, id: usize, (from, to): (&String, &String), ctx: &[Place]) -> Result<Done, String> {
        if from.is_empty() {
            return Err("`text \"\" => …` needs a text to find".to_string());
        }
        let mut hits: Vec<(usize, usize)> = ctx
            .iter()
            .enumerate()
            .flat_map(|(k, place)| self.text_hits(place, from).into_iter().map(move |at| (k, at)))
            .collect();
        hits.sort_unstable();
        if hits.is_empty() {
            return Err(format!("no comment or doc comment in the scope holds the text \"{from}\""));
        }
        let edits = hits
            .iter()
            .map(|(k, at)| Edit {
                file: ctx[*k].file.clone(),
                start: *at,
                end: at + from.len(),
                stmt: id,
                parts: vec![Part::Text(to.clone())],
                order: None,
                origin: None,
                claim: None,
            })
            .collect();
        let sites: Vec<SiteLine> = hits
            .iter()
            .map(|(k, at)| (ctx[*k].file.clone(), self.old_src(&ctx[*k]).tokens.line(*at)))
            .collect();
        Ok((edits, sites))
    }

    /// The byte of each `from` in the comments and the doc comments of a place.
    fn text_hits(&self, place: &Place, from: &str) -> Vec<usize> {
        let src = self.old_src(place);
        let (start, end) = place.old.outer;
        let docs = src
            .tokens
            .toks
            .iter()
            .filter(|tok| tok.class == Class::Doc)
            .map(|tok| (tok.start, tok.end));
        let plain = src.tokens.comments.iter().map(|comment| (comment.start, comment.end));
        docs.chain(plain)
            .filter(|(lo, hi)| *lo >= start && *hi <= end)
            .flat_map(|(lo, hi)| {
                src.tokens.text[lo..hi]
                    .match_indices(from)
                    .map(move |(at, _)| lo + at)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// `file "PATH" changed`: a file that is not Rust, in the two trees, with other bytes.
    pub(crate) fn change_file(&mut self, path: &str) -> Result<Done, String> {
        if FileDiff::is_rust(path) {
            return Err(format!("\"{path}\" is a Rust file: its statements explain its tree"));
        }
        if !self.trees.old_files.contains(path) || !self.trees.new_files.contains(path) {
            return Err(format!(
                "`file \"{path}\" changed`: the old tree and the new tree must both have the file"
            ));
        }
        self.file_ops.push(FileOp::Change(path.to_string()));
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
