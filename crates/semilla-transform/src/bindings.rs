//! A binding block shares old token values without copying code between sites.

use crate::conditions::Condition;
use crate::eval::Eval;
use crate::intent::{Block, Entry};
use crate::ops::Side;
use crate::pattern::{Accept, Holes, Pattern};
use crate::scope::Place;

impl Eval<'_> {
    /// A shared name restricts a local hole; the local hole keeps its own source range.
    pub(crate) fn conditioned(&self, block: &Block, holes: Holes) -> Result<Pattern, String> {
        let mut pattern = Pattern::parse(&block.text, block.lang, holes).map_err(|error| format!("the pattern of line {}: {error}", block.line))?;
        block.conditions.iter().try_for_each(|condition| condition.validate(&pattern))?;
        let shared = self
            .shared
            .iter()
            .filter(|condition| pattern.names().any(|name| name == condition.name))
            .cloned();
        pattern.conditions = block.conditions.iter().cloned().chain(shared).collect();
        Ok(pattern)
    }

    pub(crate) fn binding(&mut self, block: &Block, line: usize, body: &[Entry], ctx: &[Place]) {
        match self.capture(block, body, ctx) {
            Ok(values) => {
                let size = self.shared.len();
                self.shared.extend(values);
                self.entries(body, ctx);
                self.shared.truncate(size);
            }
            Err(error) => {
                let message = format!("bind at intent line {line}: {error}");
                self.fail_all(body, &message);
                self.errors.push(message);
            }
        }
    }

    fn capture(&self, block: &Block, body: &[Entry], ctx: &[Place]) -> Result<Vec<Condition>, String> {
        let (pattern, found) = self.search(block, ctx, (Side::Old, Holes::Strict, Accept::Node))?;
        if pattern.names().next().is_none() {
            return Err("a bind pattern needs at least one named hole".to_string());
        }
        if body.is_empty() {
            return Err("a bind block needs statements that use its holes".to_string());
        }
        if let Some(name) = pattern.names().find(|name| self.shared.iter().any(|condition| condition.name == *name)) {
            return Err(format!("`${name}` is already shared by an outer bind; use a different name"));
        }
        let [found] = found.as_slice() else {
            return Err(format!("the pattern fits {} sites; a bind needs exactly one old-tree site", found.len()));
        };
        let src = self.old_src(&ctx[found.place]);
        Ok(found
            .site
            .binds
            .iter()
            .filter(|bind| !bind.again && !bind.name.starts_with(".."))
            .map(|bind| Condition {
                name: bind.name.clone(),
                values: vec![src.tokens.toks[bind.lo..bind.hi].iter().map(|tok| tok.text.clone()).collect()],
                positive: true,
                peer: None,
            })
            .collect())
    }
}

/// A delayed file entry keeps the lexical bindings of its enclosing blocks.
pub(crate) struct Deferred {
    pub(crate) paths: Vec<String>,
    pub(crate) body: Vec<Entry>,
    pub(crate) shared: Vec<Condition>,
}

impl Deferred {
    pub(crate) fn run(self, eval: &mut Eval<'_>) {
        let made = eval.made.iter().filter(|place| self.paths.contains(&place.new_file)).cloned();
        let places: Vec<Place> = made.chain(self.paths.iter().filter_map(|path| eval.file_place(path))).collect();
        let outer = std::mem::replace(&mut eval.shared, self.shared);
        eval.entries(&self.body, &places);
        eval.shared = outer;
    }
}
