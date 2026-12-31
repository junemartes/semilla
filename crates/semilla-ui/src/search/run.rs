//! The run of a query: the graph terms, then the match of each entity.

use std::collections::BTreeSet;

use super::{
    Entity, Hit, MAX_RESULTS, Query, SearchResult, SiteKind, Term, changed, entities, fuzzy_score, has_site, kind_matches, kind_rank, parse,
    site_text,
};
use crate::ctx::Ctx;
use crate::graph;

/// Runs a query.
#[must_use]
pub fn search(ctx: &Ctx, text: &str) -> SearchResult {
    let mut run = Run {
        ctx,
        query: parse(text),
        paths: Vec::new(),
        truncated: false,
        allowed: None,
    };
    let only_paths = !run.query.terms.is_empty() && run.query.terms.iter().all(|term| matches!(term, Term::Path { .. }));
    // Resolve the graph terms first.
    for term in run.query.terms.clone() {
        run.graph_term(term);
    }
    let mut hits = if !only_paths && !run.query.terms.is_empty() {
        run.hits()
    } else {
        Vec::new()
    };
    hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(changed(b.status).cmp(&changed(a.status)))
            .then(kind_rank(&a.kind).cmp(&kind_rank(&b.kind)))
            .then(a.id.cmp(&b.id))
    });
    let total = hits.len();
    hits.truncate(MAX_RESULTS);
    SearchResult {
        query: run.query,
        total,
        results: hits,
        paths: run.paths,
        truncated: run.truncated || total > MAX_RESULTS,
    }
}

/// The state of one query run.
struct Run<'a> {
    ctx: &'a Ctx,
    query: Query,
    paths: Vec<Vec<String>>,
    truncated: bool,
    /// The entities that the graph terms allow. `None` if no graph term restricts them.
    allowed: Option<BTreeSet<String>>,
}

impl Run<'_> {
    /// Keeps only the allowed entities that are also in `set`.
    fn restrict(&mut self, set: BTreeSet<String>) {
        self.allowed = Some(match self.allowed.take() {
            Some(old) => old.intersection(&set).cloned().collect(),
            None => set,
        });
    }

    /// Applies one graph term: a path term adds call paths, a caller or a callee term
    /// restricts the entities.
    fn graph_term(&mut self, term: Term) {
        let ctx = self.ctx;
        let (callers, symbol) = match term {
            Term::Callers(symbol) => (true, symbol),
            Term::Callees(symbol) => (false, symbol),
            Term::Path { from, to } => {
                match (graph::resolve(ctx, &from), graph::resolve(ctx, &to)) {
                    (Some(from), Some(to)) => {
                        let (found, cut) = graph::call_paths(ctx, &from, &to);
                        self.paths.extend(found);
                        self.truncated |= cut;
                    }
                    (from_id, _) => {
                        let missing = if from_id.is_none() { from } else { to };
                        self.query.errors.push(format!("unknown symbol `{missing}`"));
                    }
                }
                return;
            }
            _ => return,
        };
        if let Some(id) = graph::resolve(ctx, &symbol) {
            let map = if callers { &ctx.callers } else { &ctx.callees };
            let set = map.get(&id).cloned().unwrap_or_default().into_iter().collect();
            self.restrict(set);
        } else {
            self.query.errors.push(format!("unknown symbol `{symbol}`"));
            self.restrict(BTreeSet::new());
        }
    }

    /// The hits of the entities that the graph terms allow and that each term matches.
    fn hits(&self) -> Vec<Hit> {
        let ctx = self.ctx;
        entities(ctx)
            .into_values()
            .filter(|entity| self.allowed.as_ref().is_none_or(|allowed| allowed.contains(&entity.id)))
            .filter_map(|entity| self.entity_hit(entity))
            .collect()
    }

    /// The hit of one entity, if each term matches it.
    fn entity_hit(&self, entity: Entity) -> Option<Hit> {
        let (score, mut matched) = {
            let mut found = Match::new(self.ctx, &entity);
            if !found.hit(&self.query.terms) {
                return None;
            }
            (found.score, found.matched)
        };
        matched.dedup();
        Some(Hit {
            id: entity.id,
            label: entity.label,
            kind: entity.kind,
            status: entity.status,
            score,
            matched,
        })
    }
}

/// The match state of one entity: the score and the matched parts of the terms.
struct Match<'a> {
    ctx: &'a Ctx,
    entity: &'a Entity,
    score: u32,
    matched: Vec<String>,
}

impl<'a> Match<'a> {
    fn new(ctx: &'a Ctx, entity: &'a Entity) -> Self {
        Match {
            ctx,
            entity,
            score: 0,
            matched: Vec::new(),
        }
    }

    /// True if each term matches. The check stops at the first term that does not match.
    fn hit(&mut self, terms: &[Term]) -> bool {
        terms.iter().all(|term| self.term(term))
    }

    /// True if one term matches. Adds to the score and to the matched parts.
    fn term(&mut self, term: &Term) -> bool {
        let entity = self.entity;
        match term {
            Term::Fuzzy(word) => {
                let value = if entity.id.contains('/') { 0 } else { fuzzy_score(word, &entity.id) };
                self.score += value;
                if value > 0 {
                    self.matched.push("name".to_string());
                }
                value > 0
            }
            Term::Text(needle) => self.text(needle),
            Term::Changed(kind) => changed(entity.status) && kind.as_deref().is_none_or(|kind| kind_matches(kind, &entity.kind)),
            Term::Kind(kind) => self.site_kind(*kind),
            Term::Callers(_) | Term::Callees(_) => {
                self.matched.push("graph".to_string());
                true
            }
            Term::Path { .. } => true,
        }
    }

    /// True if a label or a source side contains the text, with no case.
    fn text(&mut self, needle: &str) -> bool {
        let needle = needle.to_lowercase();
        let mut found = false;
        if self.entity.labels.iter().any(|label| label.to_lowercase().contains(&needle)) {
            found = true;
            self.matched.push("label".to_string());
        }
        if let Some(pair) = self.ctx.data.sources.get(&self.entity.id) {
            for (name, text) in [("source before", &pair.before), ("source after", &pair.after)] {
                if text.as_deref().is_some_and(|text| text.to_lowercase().contains(&needle)) {
                    found = true;
                    self.matched.push(name.to_string());
                }
            }
        }
        if found {
            self.score += 40;
        }
        found
    }

    /// True if a badge or a site of the entity has the kind.
    fn site_kind(&mut self, kind: SiteKind) -> bool {
        let badge = match kind {
            SiteKind::Panic => "never",
            SiteKind::Unsafe => "unsafe",
            SiteKind::Err => "err",
        };
        self.entity.badges.iter().any(|known| known == badge)
            || site_text(self.ctx, self.entity).iter().any(|(name, text)| {
                let hit = has_site(kind, text);
                if hit {
                    self.matched.push((*name).to_string());
                }
                hit
            })
    }
}
