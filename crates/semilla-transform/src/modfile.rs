//! A module file that becomes an inline module, and the reverse.
//!
//! The definitions:
//! - The file of a module declaration `mod NAME;` in file F is `D/NAME.rs` or `D/NAME/mod.rs`.
//!   D is the folder of F when F is `lib.rs`, `main.rs`, or `mod.rs`, else the folder of F with
//!   the stem of F; each inline module around the declaration adds its name to D.
//! - `file "P" => mod NAME { inner }`: the declaration `mod NAME;` whose file is P becomes
//!   `mod NAME { TEXT }`, where TEXT is the text of P with the edits of the inner statements,
//!   and P goes away. The code of the file is the code of the block: it moves with the
//!   statement, so each node of it is a pair with its image.
//! - `mod NAME => file "P" { inner }`: the reverse. The inline module `mod NAME { TEXT }` whose
//!   file would be P becomes `mod NAME;`, and the new file P is TEXT with the edits of the
//!   inner statements.
//! - The inner statements apply in TEXT: the old scope is the old file (or the block), and
//!   the new scope is the new block (or the new file).

use semilla_syntax::rs::ast::HasName as _;
use semilla_syntax::rs::{AstNode as _, SyntaxNode, ast};

use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval, FileOp};
use crate::intent::Entry;
use crate::scope::{ItemScope, Place, Scope};
use crate::source::Source;

/// A module declaration of a file: its file, its node, and the two paths of its module file.
struct Decl {
    file: String,
    node: ast::Module,
    paths: [String; 2],
}

impl Decl {
    /// Each module named `name` in a source, with the paths of its module file.
    fn all(file: &str, src: &Source, name: &str) -> Vec<Decl> {
        src.root
            .descendants()
            .filter_map(ast::Module::cast)
            .filter(|module| module.name().is_some_and(|n| n.text() == name))
            .map(|node| Decl {
                file: file.to_string(),
                paths: Decl::paths(file, &node, name),
                node,
            })
            .collect()
    }

    /// The two paths of the module file of a declaration.
    fn paths(file: &str, node: &ast::Module, name: &str) -> [String; 2] {
        let (folder, leaf) = file.rsplit_once('/').unwrap_or(("", file));
        let stem = leaf.trim_end_matches(".rs");
        let mut dir: Vec<String> = folder.split('/').filter(|part| !part.is_empty()).map(str::to_string).collect();
        if !matches!(leaf, "lib.rs" | "main.rs" | "mod.rs") {
            dir.push(stem.to_string());
        }
        let outer: Vec<String> = node
            .syntax()
            .ancestors()
            .skip(1)
            .filter_map(ast::Module::cast)
            .filter_map(|up| Some(up.name()?.text().to_string()))
            .collect();
        dir.extend(outer.into_iter().rev());
        let base = dir.join("/");
        let join = |tail: String| if base.is_empty() { tail } else { format!("{base}/{tail}") };
        [join(format!("{name}.rs")), join(format!("{name}/mod.rs"))]
    }
}

impl Eval<'_> {
    /// The one declaration of module `name` with module file `path` in the old tree, with an
    /// item list (`inline`) or with none.
    fn module_decl(&self, path: &str, name: &str, inline: bool) -> Result<Decl, String> {
        let form = if inline {
            format!("mod {name} {{ … }}")
        } else {
            format!("mod {name};")
        };
        let mut found: Vec<Decl> = (self.trees.old.iter())
            .flat_map(|(file, src)| Decl::all(file, src, name))
            .filter(|decl| decl.node.item_list().is_some() == inline && decl.paths.iter().any(|p| p == path))
            .collect();
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(format!(
                "the old tree has no `{form}` whose module file is \"{path}\": the file of `mod {name};` in F is `D/{name}.rs` or `D/{name}/mod.rs`, where D is the folder of F for `lib.rs`, `main.rs`, and `mod.rs`, else that folder with the stem of F"
            )),
            n => Err(format!("{n} declarations `{form}` have the module file \"{path}\"")),
        }
    }

    /// The item list of the one module `name` of a new source with an item list.
    fn new_block(&self, file: &str, name: &str) -> Option<(ItemScope, Scope)> {
        let src = self.trees.new.get(file)?;
        let mut blocks = ItemScope::all(src)
            .into_iter()
            .filter(|item| item.kind == "mod" && item.name == name)
            .filter(|item| ast::Module::cast(item.node.clone()).is_some_and(|m| m.item_list().is_some()));
        let one = blocks.next()?;
        let scope = Scope::of_item(src, &one);
        blocks.next().is_none().then_some((one, scope))
    }

    /// `file "P" => mod NAME { inner }`.
    pub(crate) fn file_to_module(&mut self, id: usize, (path, name): (&str, &str), inner: &[Entry]) -> Result<Done, String> {
        let src = self.trees.old.get(path).ok_or_else(|| format!("no old Rust file \"{path}\""))?;
        if self.trees.new_files.contains(path) {
            return Err(format!("the new tree still has \"{path}\": the file of an inline module goes away"));
        }
        let decl = self.module_decl(path, name, false)?;
        let semi = decl.node.semicolon_token().ok_or_else(|| format!("`mod {name}` has no `;`"))?;
        let new_file = self.trees.renames.get(&decl.file).cloned().unwrap_or_else(|| decl.file.clone());
        let (_, scope) = self
            .new_block(&new_file, name)
            .ok_or_else(|| format!("the new file \"{new_file}\" has no one inline module `mod {name} {{ … }}`"))?;
        let len = src.tokens.text.len();
        let (start, end) = (usize::from(semi.text_range().start()), usize::from(semi.text_range().end()));
        let export = Edit::whole(path, (0, len), id, vec![Part::Export(0, len)]);
        let import = Edit::whole(
            &decl.file,
            (start, end),
            id,
            vec![Part::Text(" {\n".into()), Part::Import(id), Part::Text("\n}".into())],
        );
        let place = Place {
            file: path.to_string(),
            new_file,
            old: Scope::file(src),
            new: Some(scope),
        };
        self.entries(inner, &[place]);
        self.file_ops.push(FileOp::Remove(path.to_string()));
        let line = self.trees.old[&decl.file].tokens.line(start);
        Ok((vec![export, import], vec![(path.to_string(), 1), (decl.file, line)]))
    }

    /// `mod NAME => file "P" { inner }`.
    pub(crate) fn module_to_file(&mut self, id: usize, (name, path): (&str, &str), inner: &[Entry]) -> Result<Done, String> {
        if self.trees.old_files.contains(path) || !self.trees.new_files.contains(path) {
            return Err(format!(
                "the new tree must have \"{path}\" and the old tree must not: it is the new file of the module"
            ));
        }
        let decl = self.module_decl(path, name, true)?;
        let list = decl.node.item_list().ok_or_else(|| format!("`mod {name}` has no block"))?;
        let (open, close) = (list.l_curly_token(), list.r_curly_token());
        let (Some(open), Some(close)) = (open, close) else {
            return Err(format!("the block of `mod {name}` has no braces"));
        };
        let (start, end) = (usize::from(open.text_range().start()), usize::from(close.text_range().end()));
        let (lo, hi) = (usize::from(open.text_range().end()), usize::from(close.text_range().start()));
        let src = &self.trees.old[&decl.file];
        let new_src = self.trees.new.get(path).ok_or_else(|| format!("\"{path}\" is not Rust code"))?;
        let export = Edit::whole(&decl.file, (start, end), id, vec![Part::Export(lo, hi), Part::Text(";".into())]);
        let import = Edit::whole(path, (0, 0), id, vec![Part::Import(id)]);
        let item: SyntaxNode = decl.node.syntax().clone();
        let range = src.tok_range(&semilla_syntax::rs::NodeOrToken::Node(item));
        let mut old = Scope::of_range(src, range.0, range.1);
        old.outer = (lo, hi);
        let place = Place {
            file: decl.file.clone(),
            new_file: path.to_string(),
            old,
            new: Some(Scope::file(new_src)),
        };
        self.entries(inner, &[place]);
        let line = src.tokens.line(start);
        Ok((vec![export, import], vec![(decl.file, line), (path.to_string(), 1)]))
    }
}

impl Edit {
    /// An edit of a statement with no place in the new tree.
    pub(crate) fn whole(file: &str, (start, end): (usize, usize), stmt: usize, parts: Vec<Part>) -> Edit {
        Edit {
            file: file.to_string(),
            start,
            end,
            stmt,
            parts,
            order: None,
            origin: None,
            claim: None,
        }
    }
}
