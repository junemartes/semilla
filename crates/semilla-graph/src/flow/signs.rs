//! The signs of the definitions and of the patterns of a file.

use std::collections::HashMap;

use semilla_syntax::lang::Reading;
use semilla_syntax::rs::{AstNode as _, SyntaxElement, SyntaxKind, SyntaxNode, TextRange, TextSize, ast};

use super::FileFlow;
use super::boxes::ClosureUse;
use super::code::Code;
use super::marks::{Mark, Marks};
use super::source::{NodeExt as _, Part};

/// Type parameters with fewer bytes go in the title of the card.
const SHORT_PARAMETERS: u32 = 30;

/// All signs of a file, for the whole text.
pub(super) struct Signs<'a> {
    pub(super) code: &'a Code<'a>,
    pub(super) marks: Marks,
    /// The closures in the calls of a chain with lanes.
    pub(super) closures: HashMap<SyntaxNode, ClosureUse>,
}

impl Signs<'_> {
    /// Adds the signs of the language to the marks of the boxes.
    pub(super) fn add(&mut self) {
        match self.code.lang.reading() {
            Reading::Signs => self.add_all(),
            Reading::Code => self.add_frames(),
        }
    }

    /// The order is important: a later sign can replace the sign before it, or depends on it.
    fn add_all(&mut self) {
        let nodes: Vec<SyntaxNode> = self.code.root.descendants().collect();
        for node in &nodes {
            self.definition(node);
        }
        self.quiet_code(&nodes);
        let tokens = self.words(&nodes);
        self.closure_words(&nodes);
        self.short_rows(&tokens);
    }

    /// The signs of a language whose code shows as it is.
    fn add_frames(&mut self) {
        for node in self.code.root.descendants() {
            match node.kind() {
                SyntaxKind::FN => self.head(&node),
                SyntaxKind::STMT_LIST | SyntaxKind::MATCH_ARM_LIST => {
                    let [open, _] = node.braces();
                    self.marks.set(Some(open).filter(|open| self.code.source.is_brace(*open)), &Mark::Brace);
                }
                _ => {}
            }
        }
    }

    /// The words of the head of a function that the title of its card shows: its name and the words
    /// before it. A head with a type before its name stays whole.
    fn head(&mut self, function: &SyntaxNode) {
        let kids = function.solid().filter(|kid| Self::is_code(kid) && kid.kind() != SyntaxKind::VISIBILITY);
        let words: Vec<SyntaxElement> = kids
            .take_while(|kid| kid.kind() == SyntaxKind::NAME || kid.as_token().is_some())
            .collect();
        let name = words.iter().position(|word| word.kind() == SyntaxKind::NAME);
        self.marks
            .set_free(name.into_iter().flat_map(|name| words[..=name].to_vec()), &Mark::Title);
    }

    /// The part of the flow that has no box.
    pub(super) fn file(&self) -> FileFlow {
        let signs = FileFlow {
            signs: self.marks.signs(&self.code.source),
            patterns: self.marks.patterns(&self.code.source),
            ..FileFlow::default()
        };
        match self.code.lang.reading() {
            Reading::Code => FileFlow {
                types: self.code.types(),
                ..signs
            },
            Reading::Signs => FileFlow {
                strings: self.code.strings(),
                types: self.code.types(),
                captures: self.code.captures(),
                ..signs
            },
        }
    }

    fn definition(&mut self, node: &SyntaxNode) {
        match node.kind() {
            SyntaxKind::FN => self.function(node),
            SyntaxKind::RET_TYPE => self.marks.set(node.place_of(SyntaxKind::THIN_ARROW), &Mark::Result),
            SyntaxKind::ATTR => self.attribute(node),
            SyntaxKind::STRUCT | SyntaxKind::ENUM | SyntaxKind::UNION => self.shape(node),
            SyntaxKind::TRAIT => {
                self.type_parameters(node);
                self.title(node);
            }
            SyntaxKind::LET_STMT | SyntaxKind::LET_EXPR => self.binding(node),
            SyntaxKind::RECORD_PAT_FIELD => self.marks.set(node.place_of(SyntaxKind::COLON), &Mark::FieldPattern),
            SyntaxKind::RECORD_PAT_FIELD_LIST => self.last_comma_of_pattern(node),
            SyntaxKind::PARAM_LIST if node.parent().is_some_and(|parent| parent.kind() == SyntaxKind::CLOSURE_EXPR) => {
                self.marks.keep_row(node.text_range());
            }
            SyntaxKind::RECORD_EXPR_FIELD_LIST => self.short_fields(node),
            kind if ast::Pat::can_cast(kind) => self.pattern(node),
            _ => {}
        }
    }

    fn function(&mut self, node: &SyntaxNode) {
        let head = node.children_with_tokens().take_while(|kid| {
            let kind = kid.kind();
            !matches!(
                kind,
                SyntaxKind::PARAM_LIST | SyntaxKind::RET_TYPE | SyntaxKind::BLOCK_EXPR | SyntaxKind::GENERIC_PARAM_LIST
            )
        });
        // An inner function has its name in its box, so its word `fn` keeps its sign.
        self.marks.set_free(head.filter(Self::is_code), &Mark::Title);
        if let Some(parameters) = node.kid(SyntaxKind::PARAM_LIST) {
            self.parameters(node, &parameters);
        }
        let owner = node
            .parent()
            .filter(|list| list.kind() == SyntaxKind::ASSOC_ITEM_LIST)
            .and_then(|list| list.parent());
        if owner.is_some_and(|owner| owner.kind() == SyntaxKind::TRAIT) {
            // The list of a trait shows no body: the method has its own card.
            self.marks.set(node.place_of(SyntaxKind::BLOCK_EXPR), &Mark::TraitBody);
        }
    }

    /// The arguments and the result go in one line.
    fn parameters(&mut self, function: &SyntaxNode, list: &SyntaxNode) {
        if !function.has(SyntaxKind::GENERIC_PARAM_LIST) {
            self.marks.set(list.brackets(), &Mark::Parameters);
        }
        self.marks.set(Self::last_comma(list), &Mark::Comma);
        let result = function.place_of(SyntaxKind::RET_TYPE);
        self.marks
            .keep_row(Part::new(list.text_range().start(), result.unwrap_or(list.text_range()).end()));
    }

    /// The comma before the closing bracket of a list.
    fn last_comma(list: &SyntaxNode) -> Option<TextRange> {
        let kids: Vec<SyntaxElement> = list.solid().collect();
        let before = kids.iter().rev().nth(1).filter(|kid| kid.kind() == SyntaxKind::COMMA);
        before.map(SyntaxElement::text_range)
    }

    /// True for a child that is not a comment and not an attribute.
    fn is_code(kid: &SyntaxElement) -> bool {
        !kid.kind().is_trivia() && !matches!(kid.kind(), SyntaxKind::DOC_COMMENT | SyntaxKind::ATTR)
    }

    /// `#[test]` is the label `test`. The names in a `derive` go to the list of the
    /// implementations.
    fn attribute(&mut self, node: &SyntaxNode) {
        let signs = node.children_with_tokens().filter(|kid| {
            matches!(
                kid.kind(),
                SyntaxKind::POUND | SyntaxKind::BANG | SyntaxKind::L_BRACK | SyntaxKind::R_BRACK
            )
        });
        self.marks.set(signs, &Mark::Attribute);
        let meta = ast::Attr::cast(node.clone()).and_then(|attribute| attribute.meta());
        let parts = meta.and_then(|meta| meta.syntax().kid(SyntaxKind::PATH).zip(meta.syntax().kid(SyntaxKind::TOKEN_TREE)));
        if let Some((path, tree)) = parts.filter(|(path, _)| self.code.source.text(path.text_range()) == "derive") {
            self.marks.set([path], &Mark::Derive);
            self.marks.set(tree.brackets(), &Mark::Attribute);
        }
        self.marks.keep_row(node.text_range());
        if !self.code.source.one_line(node) {
            self.last_commas(node); // `#[derive(` … `,` `)]` on its own lines.
        }
    }

    /// Hides each comma directly before a closing bracket.
    fn last_commas(&mut self, node: &SyntaxNode) {
        let commas = node.descendants().flat_map(|list| {
            let kids: Vec<SyntaxElement> = list.solid().collect();
            let last = |pair: &[SyntaxElement]| {
                let closes = matches!(
                    pair[1].kind(),
                    SyntaxKind::R_PAREN | SyntaxKind::R_BRACK | SyntaxKind::R_CURLY | SyntaxKind::R_ANGLE
                );
                (pair[0].kind() == SyntaxKind::COMMA && closes).then(|| pair[0].text_range())
            };
            kids.windows(2).filter_map(last).collect::<Vec<_>>()
        });
        self.marks.set(commas, &Mark::Comma);
    }

    fn binding(&mut self, node: &SyntaxNode) {
        let Some(equal) = node.place_of(SyntaxKind::EQ) else {
            return;
        };
        self.marks.set(node.place_of(SyntaxKind::LET_KW), &Mark::Let);
        self.marks.set([equal], &Mark::Value);
        let closure = node.kid(SyntaxKind::CLOSURE_EXPR).filter(|_| node.kind() == SyntaxKind::LET_STMT);
        let head = closure.and_then(|closure| {
            closure
                .place_of(SyntaxKind::RET_TYPE)
                .or_else(|| closure.place_of(SyntaxKind::PARAM_LIST))
        });
        if let Some(head) = head {
            // `let name = |args|` is one line.
            self.marks.keep_row(Part::new(node.text_range().start(), head.end()));
        }
    }

    fn pattern(&mut self, node: &SyntaxNode) {
        let in_pattern = node.parent().is_some_and(|parent| {
            ast::Pat::can_cast(parent.kind()) || matches!(parent.kind(), SyntaxKind::RECORD_PAT_FIELD | SyntaxKind::RECORD_PAT_FIELD_LIST)
        });
        if !in_pattern {
            self.marks.keep_row(node.text_range());
        }
        if matches!(node.kind(), SyntaxKind::TUPLE_STRUCT_PAT | SyntaxKind::TUPLE_PAT | SyntaxKind::SLICE_PAT) {
            self.last_comma_of_pattern(node);
        }
    }

    /// `a, b,` on its own lines is `a, b` in one line.
    fn last_comma_of_pattern(&mut self, node: &SyntaxNode) {
        let comma = Self::last_comma(node).filter(|_| !self.code.source.one_line(node));
        self.marks.set(comma, &Mark::Comma);
    }

    /// The short fields `a, b, c` go in one line.
    fn short_fields(&mut self, list: &SyntaxNode) {
        let fields: Vec<SyntaxNode> = list.children().collect();
        let is_short = |field: &SyntaxNode| field.kind() == SyntaxKind::RECORD_EXPR_FIELD && !field.has(SyntaxKind::COLON);
        fields.windows(2).filter(|pair| pair.iter().all(is_short)).for_each(|pair| {
            self.marks.keep_row(Part::new(pair[0].text_range().start(), pair[1].text_range().end()));
        });
    }

    /// The type parameters that are short go in the title.
    fn has_short_parameters(&self, parameters: &SyntaxNode) -> bool {
        self.code.source.one_line(parameters) && parameters.text_range().len() < TextSize::new(SHORT_PARAMETERS)
    }

    /// The type parameters that are too long for the title have a sign on their first and last
    /// bracket.
    fn type_parameters(&mut self, node: &SyntaxNode) {
        let long = node
            .kid(SyntaxKind::GENERIC_PARAM_LIST)
            .filter(|parameters| !self.has_short_parameters(parameters));
        if let Some(parameters) = long {
            self.marks.keep_row(parameters.text_range());
            self.last_commas(&parameters);
            self.marks.set(parameters.brackets(), &Mark::TypeParameters);
        }
    }

    /// The part of the head of a type or a trait that the title of the card shows.
    fn title(&mut self, node: &SyntaxNode) {
        let parts = node.children_with_tokens().filter(|kid| match kid {
            SyntaxElement::Node(kid) if kid.kind() == SyntaxKind::GENERIC_PARAM_LIST => self.has_short_parameters(kid),
            _ => matches!(
                kid.kind(),
                SyntaxKind::VISIBILITY
                    | SyntaxKind::NAME
                    | SyntaxKind::STRUCT_KW
                    | SyntaxKind::ENUM_KW
                    | SyntaxKind::UNION_KW
                    | SyntaxKind::TRAIT_KW
                    | SyntaxKind::UNSAFE_KW
                    | SyntaxKind::CONST_KW
                    | SyntaxKind::AUTO_KW
            ),
        });
        self.marks.set(parts.collect::<Vec<_>>(), &Mark::Title);
    }

    /// A type: the title shows its head, and each field is a name, a type, and a visibility.
    fn shape(&mut self, node: &SyntaxNode) {
        self.title(node);
        self.type_parameters(node);
        node.descendants().for_each(|part| match part.kind() {
            SyntaxKind::RECORD_FIELD_LIST | SyntaxKind::VARIANT_LIST => {
                let commas = part.children_with_tokens().filter(|kid| kid.kind() == SyntaxKind::COMMA);
                self.marks.set(commas, &Mark::Comma);
            }
            SyntaxKind::RECORD_FIELD | SyntaxKind::TUPLE_FIELD | SyntaxKind::VARIANT => self.field(node, &part),
            _ => {}
        });
    }

    /// A field or a variant of the type `owner`.
    fn field(&mut self, owner: &SyntaxNode, part: &SyntaxNode) {
        let code: Vec<TextRange> = part.children_with_tokens().filter(Self::is_code).map(|kid| kid.text_range()).collect();
        let colon = part.place_of(SyntaxKind::COLON).filter(|_| part.kind() == SyntaxKind::RECORD_FIELD);
        self.marks.set(colon, &Mark::Field);
        // A field of a variant has the visibility of its type.
        let is_direct = part.ancestors().nth(2).as_ref() == Some(owner);
        if part.kind() != SyntaxKind::VARIANT && is_direct {
            let (place, mark) = match part.place_of(SyntaxKind::VISIBILITY) {
                Some(visibility) => (Some(visibility), Mark::Visible),
                None => (code.first().copied(), Mark::Private),
            };
            self.marks.set(place, &mark);
        }
        let has_note = part.tokens().any(|token| token.kind() == SyntaxKind::COMMENT);
        let one_row = part.kind() != SyntaxKind::TUPLE_FIELD && !part.has(SyntaxKind::RECORD_FIELD_LIST) && !has_note;
        if let Some((first, last)) = code.first().zip(code.last()).filter(|_| one_row) {
            self.marks.keep_row(first.cover(*last));
        }
    }
}
