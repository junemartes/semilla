//! Spike: rust-analyzer as the front end of pass A. The commands:
//!
//! - `fit OLD NEW OLD_CLOSURE NEW_CLOSURE`: the sites of a pair of code on nodes.
//! - `ssr OLD NEW OLD_PATTERN NEW_PATTERN`: the same question through the structural search.
//! - `expand DIR`: each expansion with its chain and the origin of each token.
//! - `names DIR FILE…`: the definition of each path of the files.
//! - `load DIR`: only the load, for the time and the memory.
//!
//! The options `--no-build-scripts`, `--no-proc-macros`, and `--all-features` change the load.

mod expand;
mod fit;
mod load;
mod names;
mod origin;
mod pattern;
mod sites;
mod ssr;

use std::path::PathBuf;

use ra_ap_hir::Semantics;

use load::{LoadOptions, Version};
use pattern::Pattern;
use sites::{Site, Walk};

/// The command line: the command, its free arguments, and the load options.
struct Command {
    name: String,
    args: Vec<String>,
    options: LoadOptions,
}

impl Command {
    fn parse() -> Command {
        let all: Vec<String> = std::env::args().skip(1).collect();
        let options = LoadOptions {
            build_scripts: !all.iter().any(|arg| arg == "--no-build-scripts"),
            proc_macros: !all.iter().any(|arg| arg == "--no-proc-macros"),
            all_features: all.iter().any(|arg| arg == "--all-features"),
        };
        let mut free = all.into_iter().filter(|arg| !arg.starts_with("--"));
        Command {
            name: free.next().unwrap_or_default(),
            args: free.collect(),
            options,
        }
    }

    fn arg(&self, at: usize) -> anyhow::Result<&str> {
        self.args.get(at).map(String::as_str).ok_or_else(|| anyhow::anyhow!("argument {} is missing", at + 1))
    }

    fn version(&self, at: usize) -> anyhow::Result<Version> {
        Version::load(&PathBuf::from(self.arg(at)?), self.options)
    }

    fn run(&self) -> anyhow::Result<()> {
        match self.name.as_str() {
            "fit" => self.fit(),
            "ssr" => ssr::Ssr::run(&self.version(0)?, &self.version(1)?, self.arg(2)?, self.arg(3)?),
            "expand" => expand::Expand::run(&self.version(0)?),
            "names" => names::Names::run(&self.version(0)?, &self.args[1..]),
            "load" => self.version(0).map(|version| eprintln!("files: {}", version.local_files().len())),
            _ => anyhow::bail!("usage: ra-front fit|ssr|expand|names|load …"),
        }
    }

    /// Prints the sites of each side, then the pairs: an old site and a new site of one item
    /// with equal values of the holes.
    fn fit(&self) -> anyhow::Result<()> {
        let patterns = [Pattern::parse(self.arg(2)?)?, Pattern::parse(self.arg(3)?)?];
        let versions = [self.version(0)?, self.version(1)?];
        let sites: Vec<Vec<Site>> = versions
            .iter()
            .zip(&patterns)
            .map(|(version, pattern)| {
                ra_ap_hir::attach_db(&version.db, || {
                    let sema = Semantics::new(&version.db);
                    let walk = Walk { version, sema: &sema };
                    walk.sites(pattern, &walk.crate_name())
                })
            })
            .collect();
        sites.iter().zip(["old", "new"]).for_each(|(list, side)| list.iter().for_each(|site| site.print(side)));
        let pairs: Vec<(&Site, &Site)> = sites[0]
            .iter()
            .flat_map(|old| sites[1].iter().map(move |new| (old, new)))
            .filter(|(old, new)| old.item == new.item && old.binds.holes == new.binds.holes && old.text != new.text)
            .collect();
        pairs.iter().for_each(|(old, new)| println!("pair: {} | {} -> {} | {:?}", old.item, old.place, new.place, old.binds.holes));
        match pairs.len() {
            0 => println!("result: false: no site where the two patterns fit with one binding of each hole"),
            count => println!("result: holds: {count} site(s)"),
        }
        Ok(())
    }
}

impl Site {
    fn print(&self, side: &str) {
        println!(
            "{side} site: {} at {}: `{}` holes {:?} locals {:?} by-text paths {}",
            self.item, self.place, self.text, self.binds.holes, self.binds.locals, self.binds.by_text
        );
        self.origins.iter().for_each(|origin| println!("    {origin}"));
    }
}

fn main() -> anyhow::Result<()> {
    Command::parse().run()
}
