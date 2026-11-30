//! The command `ssr`: the fit through the structural search engine of rust-analyzer
//! (`ra_ap_ide_ssr`). The public `Match` gives only its text, so the command reads each match
//! through a replace rule: the template is a tuple of the placeholders, and the edit of a
//! match gives its range and the text of each placeholder value.

use ra_ap_base_db::SourceDatabase;
use ra_ap_ide_db::text_edit::TextEdit;
use ra_ap_ide_ssr::{MatchFinder, SsrRule};
use ra_ap_syntax::{AstNode, TextSize, algo::find_node_at_offset, ast, ast::HasName};

use crate::load::Version;

pub(crate) struct Ssr;

/// One match: the function that holds it, its line, and the values of the placeholders.
#[derive(Debug, PartialEq)]
struct Found {
    item: String,
    line: usize,
    values: String,
}

impl Ssr {
    pub(crate) fn run(old: &Version, new: &Version, old_pattern: &str, new_pattern: &str) -> anyhow::Result<()> {
        let sides = [Self::side(old, old_pattern)?, Self::side(new, new_pattern)?];
        sides.iter().zip(["old", "new"]).for_each(|(list, side)| list.iter().for_each(|found| println!("{side} match: {found:?}")));
        let pairs = sides[0].iter().filter(|old| sides[1].iter().any(|new| new.item == old.item && new.values == old.values)).count();
        match pairs {
            0 => println!("result: false: no pair of matches"),
            count => println!("result: holds: {count} site(s)"),
        }
        Ok(())
    }

    /// The template of a pattern: a tuple of its placeholders, in their order.
    fn template(pattern: &str) -> String {
        let names: Vec<&str> = pattern
            .split('$')
            .skip(1)
            .map(|rest| rest.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or(""))
            .collect();
        format!("({},)", names.iter().map(|name| format!("${name}")).collect::<Vec<_>>().join(", "))
    }

    fn side(version: &Version, pattern: &str) -> anyhow::Result<Vec<Found>> {
        ra_ap_hir::attach_db(&version.db, || {
            let rule: SsrRule = format!("{pattern} ==>> {}", Self::template(pattern)).parse().map_err(|e| anyhow::anyhow!("{e}"))?;
            let mut finder = MatchFinder::at_first_file(&version.db).map_err(|e| anyhow::anyhow!("{e}"))?;
            finder.add_rule(rule).map_err(|e| anyhow::anyhow!("{e}"))?;
            Ok(finder.edits().into_iter().flat_map(|(file, edit)| Self::found(version, file, &edit)).collect())
        })
    }

    fn found(version: &Version, file: ra_ap_vfs::FileId, edit: &TextEdit) -> Vec<Found> {
        let text = version.db.file_text(file).text(&version.db).clone();
        let tree = ra_ap_syntax::SourceFile::parse(&text, ra_ap_syntax::Edition::CURRENT).tree();
        edit.iter()
            .map(|indel| {
                let start: TextSize = indel.delete.start();
                let item = find_node_at_offset::<ast::Fn>(tree.syntax(), start)
                    .and_then(|func| func.name())
                    .map_or_else(|| "(no function)".to_string(), |name| name.text().to_string());
                let line = text[..usize::from(start)].matches('\n').count() + 1;
                Found {
                    item: format!("{}::{item}", version.file_name(file)),
                    line,
                    values: indel.insert.clone(),
                }
            })
            .collect()
    }
}
