//! [R129-2] The nearest place of a closure that fits no node (design 129): the tokens of the
//! closure in order against the tokens of each candidate node of the code. The cause names the
//! candidate where the most tokens of the closure fit, and the first token of the closure that
//! does not fit, with the token of the code at that place. The text only names a place: the fit
//! of the nodes (design 116) gives the result.

use std::collections::BTreeMap;

use semilla_core::Anchor;
use semilla_syntax::rs::{NodeOrToken, SyntaxElement, SyntaxKind, SyntaxNode, T};
use semilla_syntax::tt::compare_text;

use super::node::{Code, Pattern};
use super::{Pair, Versions, place};

/// [R129-2] The nearest place of a closure with no fit.
pub(super) const RULE_NEAREST: &str = "R129-2";
/// The count of the candidates with an equal fit that a cause names.
const NAMED: usize = 2;
/// A candidate node with more tokens than this factor times the tokens of the closure (and
/// [`SLACK`] more) is no candidate: a node that holds much more code is never the nearest.
const FACTOR: usize = 4;
/// See [`FACTOR`].
const SLACK: usize = 8;
/// The words of a candidate whose tokens fit: the nodes decide (a hole that binds two nodes, a
/// path of another definition, a precedence).
const FIT: &str = "the tokens of the closure fit in order, and its nodes do not fit";

/// One token for the compare: a path is one token. Two tokens fit by their text (with no
/// facade) or by the definition that the records of the compiler give for the two paths;
/// `text` is the text that a cause shows.
#[derive(Clone)]
struct Word {
    text: String,
    definition: Option<String>,
    hole: bool,
}

/// The source of the tokens: the pattern of a closure, or the code of an item, with the
/// records of the version.
#[derive(Clone, Copy)]
enum Source<'a> {
    Closure(&'a Pattern, &'a Code<'a>),
    Code(&'a Code<'a>, &'a str),
}

impl Word {
    /// The tokens of an element in order, with no trivia and no separator (R116-2). A path is
    /// one token; a path that names a hole of the pattern is a hole.
    fn of(element: SyntaxElement, source: Source<'_>) -> Vec<Word> {
        match element {
            NodeOrToken::Node(node) if node.kind() == SyntaxKind::PATH => vec![Word::path(&node, source)],
            NodeOrToken::Node(node) => node.children_with_tokens().flat_map(|child| Word::of(child, source)).collect(),
            NodeOrToken::Token(token) if meaning(token.kind()) => vec![Word {
                text: token.text().to_string(),
                definition: None,
                hole: false,
            }],
            NodeOrToken::Token(_) => Vec::new(),
        }
    }

    fn path(node: &SyntaxNode, source: Source<'_>) -> Word {
        let text = compare_text(node).replace(' ', "");
        match source {
            Source::Closure(pattern, code) => Word {
                hole: node.parent().is_some_and(|parent| pattern.hole(&parent).is_some()),
                definition: code.definition_of(None, node),
                text,
            },
            Source::Code(code, item) => Word {
                definition: code.definition_of(Some(item), node),
                text,
                hole: false,
            },
        }
    }
}

/// One candidate: the count of the tokens that do not fit (the tokens of the closure that are
/// no hole and the tokens of the code that no token and no hole of the closure covers), the
/// count of the tokens of the closure that fit a token of the code, the count of the tokens of
/// the node, its place, and the words of the first token that does not fit. The order: the
/// nearest first.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Near {
    miss: usize,
    fit: std::cmp::Reverse<usize>,
    size: usize,
    place: String,
    words: String,
}

/// One pair of tokens in the compare: the index in the closure, the index in the code, and true
/// for two equal tokens (false: a hole of the closure at a token of the code).
type Paired = (usize, usize, bool);

/// The tokens between two pairs: the start and the end in the closure and in the code, and true
/// when a hole of the closure is just before the gap.
struct Gap {
    closure: std::ops::Range<usize>,
    code: std::ops::Range<usize>,
    after_hole: bool,
}

/// The compare of the tokens of a closure with the tokens of one node of the code.
struct Alignment<'w> {
    closure: &'w [Word],
    code: Vec<Word>,
}

impl Alignment<'_> {
    /// The weight of a pair: 2 for two equal tokens, 1 for a hole at a token, else 0.
    fn weight(&self, row: usize, column: usize) -> usize {
        let (own, code) = (&self.closure[row], &self.code[column]);
        if own.hole {
            1
        } else {
            2 * usize::from(own.text == code.text || (own.definition.is_some() && own.definition == code.definition))
        }
    }

    /// The pairs of the tokens of the closure and of the code in order with the most weight.
    fn pairs(&self) -> Vec<Paired> {
        let (rows, columns) = (self.closure.len(), self.code.len());
        let width = columns + 1;
        let mut table = vec![0usize; (rows + 1) * width];
        (0..rows * columns).rev().for_each(|at| {
            let (row, column) = (at / columns, at % columns);
            // With no weight the diagonal is never more than a skip: the table falls to the
            // bottom and to the right.
            let skip = table[(row + 1) * width + column].max(table[row * width + column + 1]);
            table[row * width + column] = skip.max(self.weight(row, column) + table[(row + 1) * width + column + 1]);
        });
        let step = |&(row, column, _, _): &(usize, usize, bool, bool)| {
            (row < rows && column < columns).then(|| {
                // A token just after a hole pairs with the last code token that keeps the weight:
                // the code before it extends the hole. Each other token pairs with the first one.
                let weight = self.weight(row, column);
                let after_hole = row > 0 && self.closure[row - 1].hole;
                let later = after_hole && weight == 2 && table[row * width + column + 1] == table[row * width + column];
                if weight > 0 && !later && table[row * width + column] == weight + table[(row + 1) * width + column + 1] {
                    (row + 1, column + 1, true, weight == 2)
                } else if table[(row + 1) * width + column] >= table[row * width + column + 1] {
                    (row + 1, column, false, false)
                } else {
                    (row, column + 1, false, false)
                }
            })
        };
        std::iter::successors(step(&(0, 0, false, false)), step)
            .filter(|(_, _, paired, _)| *paired)
            .map(|(row, column, _, exact)| (row - 1, column - 1, exact))
            .collect()
    }

    /// The gaps between the pairs, and after the last pair.
    fn gaps(&self, pairs: &[Paired]) -> Vec<Gap> {
        let starts = std::iter::once((0, 0, true)).chain(pairs.iter().map(|(row, column, exact)| (row + 1, column + 1, *exact)));
        let ends = pairs
            .iter()
            .map(|(row, column, _)| (*row, *column))
            .chain(std::iter::once((self.closure.len(), self.code.len())));
        starts
            .zip(ends)
            .map(|((row, column, exact), (end_row, end_column))| Gap {
                closure: row..end_row,
                code: column..end_column,
                after_hole: !exact,
            })
            .collect()
    }

    /// True when the gap holds no token that does not fit: code that extends a hole just before
    /// it, or holes of the closure for code that is not empty.
    fn free(&self, gap: &Gap) -> bool {
        let own = &self.closure[gap.closure.clone()];
        (own.is_empty() && (gap.code.is_empty() || gap.after_hole)) || (!own.is_empty() && own.iter().all(|word| word.hole) && !gap.code.is_empty())
    }

    /// True for code before the first token or after the last token of the closure: the node
    /// holds more code than the closure.
    fn edge(&self, gap: &Gap) -> bool {
        gap.closure.is_empty() && (gap.code.start == 0 || gap.code.end == self.code.len())
    }

    /// The candidate of this compare at a place. The words name the first gap inside the
    /// closure that does not fit, else the code around it.
    fn near(&self, place: &str) -> Near {
        let pairs = self.pairs();
        let gaps = self.gaps(&pairs);
        let open: Vec<&Gap> = gaps.iter().filter(|gap| !self.free(gap)).collect();
        let miss = open
            .iter()
            .map(|gap| gap.code.len() + self.closure[gap.closure.clone()].iter().filter(|word| !word.hole).count())
            .sum();
        let first = open.iter().find(|gap| !self.edge(gap)).or_else(|| open.first());
        Near {
            miss,
            fit: std::cmp::Reverse(pairs.iter().filter(|(_, _, exact)| *exact).count()),
            size: self.code.len(),
            place: place.to_string(),
            words: first.map_or_else(|| FIT.to_string(), |gap| self.words(gap)),
        }
    }

    /// The words of a gap that is not free: the first token of the closure in the gap that is
    /// no hole (else the next token of the closure), and the token of the code at that place.
    fn words(&self, gap: &Gap) -> String {
        let own = self.closure[gap.closure.clone()]
            .iter()
            .find(|word| !word.hole)
            .or_else(|| self.closure.get(gap.closure.end))
            .map(|word| word.text.clone());
        let code = self.code[gap.code.clone()]
            .first()
            .or_else(|| self.code.get(gap.code.end))
            .map(|word| word.text.clone());
        match (own, code) {
            (Some(own), Some(code)) => format!("the closure has `{own}` where the code has `{code}`"),
            (Some(own), None) => format!("the closure has `{own}` where the code ends"),
            (None, Some(code)) => format!("the closure ends where the code has `{code}`"),
            (None, None) => FIT.to_string(),
        }
    }
}

/// [R116-2] True for a kind of element that carries meaning: no trivia and no separator.
pub(super) fn meaning(kind: SyntaxKind) -> bool {
    !kind.is_trivia() && !matches!(kind, T![,] | T![;])
}

impl Pair {
    /// [R129-2] The nearest place of the closure of a side among the nodes of the anchors and the
    /// nodes that hold them: the place and the words
    /// of each best candidate (at most [`NAMED`], then the count of the others). `None`: no node.
    pub(super) fn nearest<'e>(&self, versions: &Versions<'_>, side: usize, anchors: impl Iterator<Item = &'e Anchor>) -> Option<String> {
        let pattern = &self.patterns[side];
        // [R129-1] The `unsafe` body of a closure is no token: the unsafe context reads.
        let reading = pattern.context().unwrap_or(pattern);
        let closure: Vec<Word> = reading
            .parts()
            .iter()
            .flat_map(|part| Word::of(NodeOrToken::Node(part.clone()), Source::Closure(reading, versions.code(side))))
            .collect();
        let most = closure.len() * FACTOR + SLACK;
        let nodes: BTreeMap<(String, usize, usize), (String, String, SyntaxNode)> = anchors
            .filter(|anchor| self.in_scope(side, &anchor.item))
            .flat_map(super::prefixes)
            .filter_map(|part| Some((semilla_syntax::resolve_node(versions.trees()[side], &part)?, part)))
            .flat_map(|(node, part)| {
                let at = place(versions.trees()[side], side, &part);
                let found = versions.code(side).at(&part.item, node).nodes();
                found.into_iter().map(move |code| {
                    let range = code.text_range();
                    (
                        (part.item.clone(), usize::from(range.start()), usize::from(range.end())),
                        (at.clone(), part.item.clone(), code),
                    )
                })
            })
            .collect();
        let mut found: Vec<Near> = nodes
            .values()
            .map(|(at, item, code)| (at, Word::of(NodeOrToken::Node(code.clone()), Source::Code(versions.code(side), item))))
            .filter(|(_, code)| code.len() <= most)
            .map(|(at, code)| Alignment { closure: &closure, code }.near(at))
            .collect();
        found.sort();
        found.dedup_by(|one, other| one.place == other.place && one.words == other.words);
        let best = found.first()?.clone();
        let equal: Vec<&Near> = found
            .iter()
            .filter(|near| (near.miss, near.fit, near.size) == (best.miss, best.fit, best.size))
            .collect();
        let named: Vec<String> = equal.iter().take(NAMED).map(|near| format!("{}: {}", near.place, near.words)).collect();
        let more = equal.len() - named.len();
        Some(format!(
            "{}{} ({RULE_NEAREST})",
            named.join("; "),
            if more > 0 {
                format!("; and {more} more place(s) of equal fit")
            } else {
                String::new()
            }
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Alignment, Word};

    /// The words of a text split at each space; a word that starts with `$` is a hole.
    fn words(text: &str) -> Vec<Word> {
        text.split(' ')
            .map(|word| Word {
                text: word.trim_start_matches('$').to_string(),
                definition: None,
                hole: word.starts_with('$'),
            })
            .collect()
    }

    fn near(closure: &str, code: &str) -> (usize, String) {
        let closure = words(closure);
        let found = Alignment {
            closure: &closure,
            code: words(code),
        }
        .near("P");
        (found.miss, found.words)
    }

    #[test]
    fn the_nearest_place_names_the_first_token_of_the_closure_that_does_not_fit() {
        // [R129-2] A wrong literal, an extra wrapper, a wrong name, and a missing token.
        assert_eq!(
            near("$x * 4 + 1", "a * 3 + 1"),
            (2, "the closure has `4` where the code has `3`".to_string())
        );
        assert_eq!(
            near("Some ( $x + 1 )", "a + 1"),
            (3, "the closure has `Some` where the code has `a`".to_string())
        );
        assert_eq!(
            near("$v . capacity ( )", "v . len ( )"),
            (2, "the closure has `capacity` where the code has `len`".to_string())
        );
        assert_eq!(near("$x > 10", "a >"), (1, "the closure has `10` where the code ends".to_string()));
        // A hole covers the tokens of a node, and the code around the closure is free: the
        // tokens fit, and only the nodes decide.
        assert_eq!(near("f ( $x )", "f ( a . b ( ) )"), (0, super::FIT.to_string()));
        // Code around the closure counts, and the words name it only when the closure fits inside.
        assert_eq!(
            near("f ( $x )", "let v = f ( a . b ( ) ) ;"),
            (4, "the closure has `f` where the code has `let`".to_string())
        );
        assert_eq!(
            near("g ( $x + 1 )", "{ g ( a + 2 ) }"),
            (4, "the closure has `1` where the code has `2`".to_string())
        );
        // Negative: code inside the closure that the closure does not have counts.
        assert_eq!(near("f ( $x ) + 1", "f ( a ) * 2 + 1").0, 2);
    }
}
