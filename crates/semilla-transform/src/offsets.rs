//! The byte offsets that a caller of the library reads and gives.
//!
//! The check reads a JavaScript, TypeScript, or Python file with the marks of its layout (see
//! [`semilla_syntax::lang::marks`]), and a mark has bytes. A caller has the file with no marks.
//! So each byte range that leaves the library counts the bytes of the file, and each byte that a
//! caller gives becomes a byte of the marked text. A Rust file has no marks.

use semilla_syntax::lang::marks;

use crate::files::Files;
use crate::imagemap::{Fate, Node, NodeMap, Origin};
use crate::origins::{RangeOrigin, Token, TokenFate, TokenOrigin};
use crate::pairlist::{Pair, Place};
use crate::treetext::TreeText;

/// The bytes of a mark.
const MARK: usize = marks::END.len_utf8();

/// The two trees, whose texts know the places of their marks.
pub(crate) struct Offsets<'a> {
    pub(crate) old: &'a Files,
    pub(crate) new: &'a Files,
}

impl Offsets<'_> {
    fn marks(&self, old: bool, file: &str) -> &[(usize, usize)] {
        let side = if old { self.old } else { self.new };
        side.texts.get(file).map_or(&[], TreeText::marks)
    }

    /// The byte of the marked text for a byte of the file: the byte after each mark at its place.
    pub(crate) fn start(&self, (old, file): (bool, &str), byte: usize) -> usize {
        byte + MARK * self.marks(old, file).partition_point(|(_, at)| *at <= byte)
    }

    /// The end of a range of the marked text for the end of a range of the file: the byte before
    /// each mark at its place.
    pub(crate) fn end(&self, (old, file): (bool, &str), byte: usize) -> usize {
        byte + MARK * self.marks(old, file).partition_point(|(_, at)| *at < byte)
    }

    /// The range of the file for a range of the marked text.
    fn plain(&self, (old, file): (bool, &str), (lo, hi): (usize, usize)) -> (usize, usize) {
        let marks = self.marks(old, file);
        let byte = |byte: usize| byte - MARK * marks.partition_point(|(at, _)| *at < byte);
        (byte(lo), byte(hi))
    }

    pub(crate) fn token(&self, old: bool, token: Token) -> Token {
        Token {
            bytes: self.plain((old, &token.file), token.bytes),
            ..token
        }
    }

    pub(crate) fn token_origin(&self, origin: TokenOrigin) -> TokenOrigin {
        match origin {
            TokenOrigin::Old { token, carrier, file_move } => TokenOrigin::Old {
                token: self.token(true, token),
                carrier,
                file_move,
            },
            origin => origin,
        }
    }

    pub(crate) fn token_fate(&self, fate: TokenFate) -> TokenFate {
        match fate {
            TokenFate::New { token, carrier, file_move } => TokenFate::New {
                token: self.token(false, token),
                carrier,
                file_move,
            },
            fate => fate,
        }
    }

    /// The origin of a range with no token that is only a mark: the file does not have it.
    pub(crate) fn range_origin(&self, range: RangeOrigin) -> RangeOrigin {
        let tokens = range
            .tokens
            .into_iter()
            .map(|(token, origin)| (self.token(false, token), self.token_origin(origin)));
        RangeOrigin {
            tokens: tokens.filter(|(token, _)| token.bytes.0 < token.bytes.1).collect(),
            old: range.old.map(|(file, bytes)| {
                let bytes = self.plain((true, &file), bytes);
                (file, bytes)
            }),
            statements: range.statements,
        }
    }

    fn node(&self, old: bool, node: &Node) -> Node {
        Node {
            bytes: self.plain((old, &node.file), node.bytes),
            ..node.clone()
        }
    }

    pub(crate) fn nodes(&self, map: &NodeMap) -> NodeMap {
        let fate = |fate: &Fate| match fate {
            Fate::Image(node) => Fate::Image(self.node(false, node)),
            Fate::Removed(stmts) => Fate::Removed(stmts.clone()),
            Fate::Inlined { into, statement } => Fate::Inlined {
                into: self.node(false, into),
                statement: *statement,
            },
        };
        let origin = |origin: &Origin| match origin {
            Origin::Image(node) => Origin::Image(self.node(true, node)),
            Origin::Added(stmts) => Origin::Added(stmts.clone()),
            Origin::Copy { source, statement } => Origin::Copy {
                source: self.node(true, source),
                statement: *statement,
            },
            Origin::Extracted { from, statement } => Origin::Extracted {
                from: self.node(true, from),
                statement: *statement,
            },
        };
        NodeMap {
            old: map.old.iter().map(|(node, to)| (self.node(true, node), fate(to))).collect(),
            new: map.new.iter().map(|(node, from)| (self.node(false, node), origin(from))).collect(),
        }
    }

    pub(crate) fn pair(&self, pair: Pair) -> Pair {
        let place = |old: bool| {
            move |place: Place| Place {
                bytes: self.plain((old, &place.file), place.bytes),
                ..place
            }
        };
        Pair {
            old: pair.old.into_iter().map(place(true)).collect(),
            new: pair.new.into_iter().map(place(false)).collect(),
            ..pair
        }
    }

    /// A pair of a caller with the ranges of the marked texts.
    pub(crate) fn marked_pair(&self, pair: &Pair) -> Pair {
        let place = |old: bool| {
            move |place: &Place| {
                let side = (old, place.file.as_str());
                Place {
                    bytes: (self.start(side, place.bytes.0), self.end(side, place.bytes.1)),
                    ..place.clone()
                }
            }
        };
        Pair {
            old: pair.old.iter().map(place(true)).collect(),
            new: pair.new.iter().map(place(false)).collect(),
            ..pair.clone()
        }
    }
}
