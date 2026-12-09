use super::{Build, Map};

impl Build<'_> {
    // An extraction can join separate comment units. Their text stays, but only one
    // unit can have an image. The import owns each other unit in the joined comment.
    pub(super) fn comment_joins(&self, map: &mut Map) {
        let joins: Vec<_> = map
            .old
            .iter()
            .flat_map(|(file, src)| {
                src.tokens
                    .comment_units()
                    .into_iter()
                    .enumerate()
                    .filter(|(index, _)| map.images[file].1[*index].is_none())
                    .filter_map(|(index, range)| {
                        let first = map.hole_owner(file, index, true);
                        let mut parents = std::iter::successors(Some(first), |stmt| self.outcome.parents.get(stmt).copied());
                        let stmt = parents.find(|stmt| self.outcome.traces.get(file).is_some_and(|trace| trace.exports.contains_key(stmt)))?;
                        Some((file.clone(), range, stmt))
                    })
            })
            .collect();
        joins
            .into_iter()
            .map(|(file, range, stmt)| (self.outcome.renames.get(&file).cloned().unwrap_or(file), range, stmt))
            .for_each(|(new, (lo, hi), stmt)| map.free.entry(new).or_default().joined.push((lo, hi, stmt)));
    }
}
