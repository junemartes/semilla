//! The origin of each token of expanded code, and the chain of the expansions, from the public
//! interface of rust-analyzer: the span map of an expansion (`MacroCallId::expansion_span_map`,
//! `hir_expand::resolve_span`) and the location of each macro call (`MacroCallId::loc`).

use ra_ap_base_db::SourceDatabase;
use ra_ap_hir::{HirFileId, MacroCallId, Semantics};
use ra_ap_hir_expand::{MacroDefKind, resolve_span};
use ra_ap_ide_db::RootDatabase;
use ra_ap_syntax::{AstNode, NodeOrToken, SyntaxNode, TextRange, ast};
use ra_ap_vfs::FileId;

use crate::load::Version;

/// The origins in one version.
pub(crate) struct Origins<'a, 'db> {
    pub(crate) sema: &'a Semantics<'db, RootDatabase>,
    pub(crate) version: &'a Version,
}

impl Origins<'_, '_> {
    fn db(&self) -> &RootDatabase {
        self.sema.db
    }

    /// `file:line:column-line:column` of a range of a source file.
    pub(crate) fn range_text(&self, file: FileId, range: TextRange) -> String {
        let text = self.db().file_text(file).text(self.db()).clone();
        let at = |offset: usize| {
            let line = text[..offset].matches('\n').count() + 1;
            let column = offset - text[..offset].rfind('\n').map_or(0, |at| at + 1) + 1;
            format!("{line}:{column}")
        };
        format!("{}:{}-{}", self.version.file_name(file), at(range.start().into()), at(range.end().into()))
    }

    /// The source range of a node of the source or of an expansion (the call for a node that
    /// the macro made).
    fn original(&self, node: &SyntaxNode) -> (FileId, TextRange) {
        let range = self.sema.original_range(node);
        (range.file_id.file_id(self.db()), range.range)
    }

    /// The definition of the macro of one call: the kind, the place or the crate, and the arm.
    fn definition(&self, call: MacroCallId) -> String {
        let db = self.db();
        let loc = call.loc(db);
        let place = || {
            let range = loc.def.definition_range(db);
            match range.file_id {
                HirFileId::FileId(file) => self.range_text(file.file_id(db), range.value),
                HirFileId::MacroFile(_) => "a definition inside an expansion".to_string(),
            }
        };
        let krate = || {
            let data = loc.def.krate.extra_data(db);
            format!("crate `{}` {}", data.display_name.as_ref().map_or("?".to_string(), ToString::to_string), data.version.clone().unwrap_or_default())
        };
        let node = call.call_node(db);
        let arm = ast::MacroCall::cast(node.value.clone()).and_then(|mc| self.sema.resolve_macro_call_arm(&mc));
        let arm = arm.map_or(String::new(), |arm| format!(", arm {arm}"));
        let digest = || {
            let range = loc.def.definition_range(db);
            let text = match range.file_id {
                HirFileId::FileId(file) => self.db().file_text(file.file_id(db)).text(db)[range.value].to_string(),
                HirFileId::MacroFile(_) => String::new(),
            };
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&text, &mut hasher);
            format!("text digest {:016x}", std::hash::Hasher::finish(&hasher))
        };
        match &loc.def.kind {
            MacroDefKind::Declarative(..) => format!("macro_rules at {}{arm}, {}", place(), digest()),
            MacroDefKind::ProcMacro(_, _, kind) => format!("proc macro {kind:?} of {}", krate()),
            MacroDefKind::BuiltIn(..) | MacroDefKind::BuiltInEager(..) => format!("built-in fn-like at {}", place()),
            MacroDefKind::BuiltInAttr(..) => format!("built-in attribute at {}", place()),
            MacroDefKind::BuiltInDerive(..) => format!("built-in derive at {}", place()),
            MacroDefKind::UnimplementedBuiltIn(..) => format!("unimplemented built-in at {}", place()),
        }
    }

    /// The chain of the calls of an expansion, from the outside to the inside: for each call
    /// its place in the source and the definition of its macro.
    pub(crate) fn chain(&self, call: MacroCallId) -> Vec<String> {
        let db = self.db();
        let mut chain: Vec<String> = std::iter::successors(Some(call), |call| call.loc(db).kind.file_id().macro_file())
            .map(|call| {
                let node = call.call_node(db);
                let (file, range) = self.original(&node.value);
                let error = call.parse_macro_expansion_error(db).and_then(|e| e.err).map_or(String::new(), |e| format!(" [expansion error: {:?}]", e.kind()));
                format!("call at {} -> {}{error}", self.range_text(file, range), self.definition(call))
            })
            .collect();
        chain.reverse();
        chain
    }

    /// The origin of each token of a node of an expansion: the source range of the span that
    /// the expansion gives the token. Empty for a node of a source file.
    pub(crate) fn of_node(&self, node: &SyntaxNode) -> Vec<String> {
        let db = self.db();
        let Some(call) = self.sema.hir_file_for(node).macro_file() else {
            return Vec::new();
        };
        let map = call.expansion_span_map(db);
        let outermost = std::iter::successors(Some(call), |call| call.loc(db).kind.file_id().macro_file()).last().unwrap_or(call);
        let call_range = self.original(&outermost.call_node(db).value);
        let def_range = match call.loc(db).def.definition_range(db) {
            InDef { file_id: HirFileId::FileId(file), value } => Some((file.file_id(db), value)),
            _ => None,
        };
        let tokens = node
            .descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .filter(|token| !token.kind().is_trivia())
            .map(|token| {
                let span = map.span_at(token.text_range().start());
                let range = resolve_span(db, span);
                let file = range.file_id.file_id(db);
                let kind = if call_range.0 == file && range.range == call_range.1 {
                    "the whole outermost call: no source token"
                } else if call_range.0 == file && call_range.1.contains_range(range.range) {
                    "the outermost call"
                } else if def_range.is_some_and(|(f, r)| f == file && r.contains_range(range.range)) {
                    "the definition"
                } else {
                    "another place"
                };
                format!("`{}` <- {} ({kind})", token.text(), self.range_text(file, range.range))
            });
        std::iter::once(format!("chain: {}", self.chain(call).join(" | "))).chain(tokens).collect()
    }
}

type InDef = ra_ap_hir::InFile<TextRange>;
