//! The parts of the open folders of a pair of trees: the dependency links, the chosen members,
//! and the facade crate of each tree.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::{Libraries, Prepared, crate_hash, run, search_folders, tool};
use crate::cargo::Library;

/// A member in an open folder: the crate name, the file, true for a proc-macro crate, and the
/// count of its features.
pub(super) type Unit = (String, PathBuf, bool, usize);

/// The dependencies of the two trees: one link for each file name (one name is one unit).
pub(super) fn link_deps(deps: &Path, before: &Libraries, after: &Libraries, renamed: Option<&Libraries>) -> Result<()> {
    for library in before
        .deps
        .iter()
        .chain(&after.deps)
        .chain(renamed.into_iter().flat_map(|renamed| &renamed.deps))
    {
        let Some(name) = library.file.file_name() else { continue };
        let link = deps.join(name);
        if !link.exists() && library.file.exists() {
            std::os::unix::fs::symlink(&library.file, &link)?;
        }
    }
    Ok(())
}

/// The members of the new tree as they are; each old member that is not the same crate as a
/// new member, with a new identity if the two have one identity.
pub(super) fn choose_members(open: &[PathBuf; 2], before: &Libraries, after: &Libraries, renamed: Option<&Libraries>) -> Result<[Vec<Unit>; 2]> {
    let mut chosen: [Vec<Unit>; 2] = [Vec::new(), Vec::new()];
    for member in &after.members {
        let Some(name) = member.file.file_name() else { continue };
        let target = open[1].join(name);
        std::fs::copy(&member.file, &target)?;
        chosen[1].push((member.name.clone(), target, member.proc_macro, member.features.len()));
    }
    for member in &before.members {
        if let Some(unit) = old_member(open, member, after, renamed)? {
            chosen[0].push(unit);
        }
    }
    Ok(chosen)
}

/// The unit of one old member in the open folders. `None`: the file has no name.
///
/// [R126-1] A member that the second build renames is its copy of the second build: the
/// renamed library of the second build loads the crates of that build only.
fn old_member(open: &[PathBuf; 2], member: &Library, after: &Libraries, renamed: Option<&Libraries>) -> Result<Option<Unit>> {
    if let Some(copy) = renamed.and_then(|renamed| second_build_copy(member, renamed)) {
        let Some(name) = copy.file.file_name() else { return Ok(None) };
        let target = open[0].join(name);
        std::fs::copy(&copy.file, &target)?;
        return Ok(Some((member.name.clone(), target, member.proc_macro, member.features.len())));
    }
    let bytes = std::fs::read(&member.file).with_context(|| format!("cannot read {}", member.file.display()))?;
    let twin = after
        .members
        .iter()
        .find(|other| other.name == member.name && !member.identity.is_empty() && other.identity == member.identity);
    if let Some(twin) = twin {
        let other = std::fs::read(&twin.file)?;
        if crate_hash(&bytes).is_none() || crate_hash(&bytes) != crate_hash(&other) {
            bail!(
                "the old member `{}` has the crate identity of the new member and no copy of the second build",
                member.name
            );
        }
        // The same crate in the two trees: one crate for the two facades.
        let path = open[1].join(twin.file.file_name().unwrap_or_default());
        return Ok(Some((member.name.clone(), path, member.proc_macro, member.features.len())));
    }
    let Some(name) = member.file.file_name() else { return Ok(None) };
    let target = open[0].join(name);
    std::fs::write(&target, bytes)?;
    Ok(Some((member.name.clone(), target, member.proc_macro, member.features.len())))
}

/// [R78.1-2] [R126-1] The copy of the second build of a renamed member (its identity is new,
/// also the symbol of a proc-macro crate): the unit with the same features first.
fn second_build_copy<'a>(member: &Library, renamed: &'a Libraries) -> Option<&'a Library> {
    let same = |other: &&Library| other.name == member.name && other.proc_macro == member.proc_macro;
    renamed
        .members
        .iter()
        .find(|other| same(other) && other.features == member.features)
        .or_else(|| renamed.members.iter().find(same))
}

/// Builds the facade of one tree: a crate that names each chosen unit of the tree.
pub(super) fn build_facade(prepared: &Prepared, key: &str, side: &str, chosen: &[Unit]) -> Result<()> {
    let mut text = String::from("//! The facade of one tree (design 78, R78.1-1).\n");
    let mut command = tool("rustc")?;
    command.args([
        "--edition",
        "2021",
        "--crate-type",
        "lib",
        "--crate-name",
        side,
        "--emit",
        "metadata",
        "--cap-lints",
        "allow",
    ]);
    command.arg("-C").arg(format!("metadata=semilla-intent-{side}-{key}"));
    // One unit for each library name: a package can have two library units (two feature
    // sets). The facade names the unit with the most features; each unit stays in the open
    // folder for the lookups of the other crates.
    let mut units: Vec<&Unit> = chosen.iter().filter(|(_, _, proc_macro, _)| !proc_macro).collect();
    units.sort_by(|a, b| a.0.cmp(&b.0).then(b.3.cmp(&a.3)).then(a.1.cmp(&b.1)));
    units.dedup_by(|later, first| later.0 == first.0);
    for (name, path, _, _) in units {
        let _ = writeln!(text, "pub extern crate {name};");
        command.arg("--extern").arg(format!("{name}={}", path.display()));
    }
    let source = prepared.folder.join("facade").join(format!("{side}.rs"));
    std::fs::write(&source, text)?;
    for search in search_folders(prepared) {
        command.arg("-L").arg(format!("dependency={}", search.display()));
    }
    command
        .arg("-o")
        .arg(prepared.folder.join("facade").join(format!("lib{side}.rmeta")))
        .arg(&source);
    run(command, &format!("the facade `{side}`"))
}
