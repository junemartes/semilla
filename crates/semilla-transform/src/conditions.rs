//! Conditions select old-tree matches by the token text of a named hole.

use crate::lex::Class;
use crate::pattern::{Elem, Pattern};
use crate::source::Source;

/// One finite set of allowed or forbidden token sequences.
#[derive(Clone, Debug)]
pub(crate) struct Condition {
    pub(crate) name: String,
    pub(crate) peer: Option<String>,
    pub(crate) values: Vec<Vec<String>>,
    pub(crate) positive: bool,
}

impl Condition {
    pub(crate) fn allows(&self, name: &str, src: &Source, lo: usize, hi: usize) -> bool {
        if self.peer.is_some() || self.name != name {
            return true;
        }
        let tokens = &src.tokens.toks[lo..hi];
        let member = self.values.iter().any(|value| tokens.iter().map(|tok| &tok.text).eq(value));
        member == self.positive
    }

    pub(crate) fn peers_match(&self, src: &Source, binds: &[crate::pattern::Bind]) -> bool {
        let Some(peer) = &self.peer else { return true };
        let tokens = |name: &str| {
            binds
                .iter()
                .find(|bind| bind.name == name)
                .map(|bind| src.tokens.toks[bind.lo..bind.hi].iter().map(|tok| &tok.text))
        };
        tokens(&self.name)
            .zip(tokens(peer))
            .is_some_and(|(left, right)| left.eq(right) == self.positive)
    }

    pub(crate) fn validate(&self, pattern: &Pattern) -> Result<(), String> {
        self.peer.iter().chain([&self.name]).try_for_each(|wanted| {
            if pattern.names().any(|name| name == wanted) {
                Ok(())
            } else {
                Err(format!("the condition names `${wanted}`, but the old pattern has no such hole"))
            }
        })
    }
}

impl Pattern {
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.elems.iter().filter_map(|elem| match elem {
            Elem::Hole(name, _) | Elem::Run(name) if !name.starts_with("..") => Some(name.as_str()),
            _ => None,
        })
    }
}

/// A cursor over a `where` clause. Conditions are joined by `and`.
pub(crate) struct Clause<'a> {
    src: &'a Source,
    at: usize,
}

impl<'a> Clause<'a> {
    pub(crate) fn parse(src: &'a Source, at: usize) -> Result<(Vec<Condition>, usize), String> {
        let mut clause = Self { src, at };
        if !clause.take("where") {
            return Ok((Vec::new(), at));
        }
        let first = clause.condition()?;
        let mut conditions = vec![first];
        while clause.take("and") {
            conditions.push(clause.condition()?);
        }
        Ok((conditions, clause.at))
    }

    /// Binding bodies retain the outer search scope, so their patterns are file keys too.
    pub(crate) fn binding_bodies(src: &'a Source) -> Vec<usize> {
        src.tokens
            .toks
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| pair[0].text == "bind" && pair[1].text == "{")
            .filter_map(|(at, _)| {
                let start = at.checked_add(1)?;
                Self::parse(src, src.tokens.tree_end[start]).ok().map(|(_, end)| end)
            })
            .collect()
    }

    fn take(&mut self, word: &str) -> bool {
        let matches = self.src.tokens.toks.get(self.at).is_some_and(|tok| tok.text == word);
        if matches {
            self.at = self.at.checked_add(1).expect("a token index fits usize");
        }
        matches
    }

    fn need(&mut self, word: &str) -> Result<(), String> {
        if self.take(word) {
            Ok(())
        } else {
            Err(format!("`{word}` expected in a condition, found {}", self.src.tokens.tok_or_end(self.at)))
        }
    }

    fn hole(&mut self) -> Result<String, String> {
        self.need("$")?;
        let name = self
            .src
            .tokens
            .toks
            .get(self.at)
            .filter(|tok| matches!(tok.class, Class::Ident | Class::Word))
            .ok_or_else(|| "a condition needs a hole name after `$`".to_string())?
            .text
            .clone();
        self.at = self.at.checked_add(1).expect("a token index fits usize");
        Ok(name)
    }

    fn condition(&mut self) -> Result<Condition, String> {
        let name = self.hole()?;
        let (positive, set) = if self.take("in") {
            (true, true)
        } else if self.take("not") {
            self.need("in")?;
            (false, true)
        } else if self.take("!") {
            self.need("=")?;
            (false, false)
        } else {
            self.need("=")?;
            self.need("=")?;
            (true, false)
        };
        if !set && self.src.tokens.toks.get(self.at).is_some_and(|tok| tok.text == "$") {
            return Ok(Condition {
                name,
                peer: Some(self.hole()?),
                values: Vec::new(),
                positive,
            });
        }
        let (lo, hi) = self.block()?;
        let values = if set { self.values(lo, hi)? } else { vec![self.value(lo, hi)?] };
        if values.is_empty() {
            return Err("a condition set must have at least one value".to_string());
        }
        Ok(Condition {
            name,
            values,
            positive,
            peer: None,
        })
    }

    fn block(&mut self) -> Result<(usize, usize), String> {
        let start = self.at;
        self.need("{")?;
        let end = self.src.tokens.tree_end[start];
        let close = end
            .checked_sub(1)
            .filter(|end| *end > start && self.src.tokens.toks[*end].text == "}")
            .ok_or_else(|| "the value of a condition needs a closing `}`".to_string())?;
        self.at = end;
        Ok((start.checked_add(1).expect("a token index fits usize"), close))
    }

    fn values(&self, lo: usize, hi: usize) -> Result<Vec<Vec<String>>, String> {
        let next = |at: &usize| self.src.tokens.tree_end.get(*at).copied().filter(|end| end > at);
        let commas = std::iter::successors(Some(lo), next)
            .take_while(|at| *at < hi)
            .filter(|at| self.src.tokens.toks[*at].text == ",");
        let mut start = lo;
        commas
            .chain([hi])
            .filter_map(|end| {
                let old = start;
                start = end.checked_add(1).expect("a token index fits usize");
                (old != hi).then(|| {
                    if old == end {
                        Err("a condition set cannot have an empty value".to_string())
                    } else {
                        self.value(old, end)
                    }
                })
            })
            .collect()
    }

    fn value(&self, lo: usize, hi: usize) -> Result<Vec<String>, String> {
        let tokens = &self.src.tokens.toks[lo..hi];
        if tokens.iter().any(|tok| matches!(tok.text.as_str(), "$" | "…")) {
            return Err("a condition value is literal code; holes are not allowed".to_string());
        }
        if !crate::lex::Tokens::balanced(tokens) {
            return Err("the brackets of a condition value do not pair".to_string());
        }
        Ok(tokens.iter().map(|tok| tok.text.clone()).collect())
    }
}

impl crate::intent::Block {
    pub(crate) fn plain(text: String, (lang, line): (semilla_syntax::lang::Lang, usize)) -> Self {
        Self {
            text,
            lang,
            line,
            conditions: Box::default(),
        }
    }
}
