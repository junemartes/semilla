//! The conditions of the build configuration in the source text (`cfg`, `cfg_attr`, `cfg!`),
//! and the ones that the checked configurations do not cover.
//!
//! Semilla checks a list of configurations. The compiler gives one record for each compile
//! unit of each checked build: the true `cfg` names and pairs, and the source files that the
//! unit reads. A condition at a place in a file is **covered** if these two rules hold:
//!
//! - each atom is a name (`test`) or a pair (`feature = "F"`);
//! - one checked unit that reads the file makes the condition true, and one makes it false.
//!
//! No atom has a special rule. A file that no unit reads has no covered condition. A tree with
//! a record file that has no unit record has no covered condition. A text that Semilla cannot
//! evaluate (`version(…)`, `accessible(…)`) is not covered.
//!
//! The note of the build configurations names each condition that is not covered. A condition
//! changes no result: a result of Semilla holds in each checked configuration, and only there.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::Workspace;
use semilla_syntax::tt::{Delimiter, TokenStream, TokenTree};

use crate::{ConfigTruth, Unit};

/// A condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pred {
    /// A name or a pair, in the form of the unit record: `unix`, `feature="std"`.
    Atom(String),
    All(Vec<Pred>),
    Any(Vec<Pred>),
    Not(Box<Pred>),
    /// A text that Semilla cannot evaluate.
    Other,
}

impl Pred {
    /// The set of the values of the condition in the units.
    fn values<'u>(&self, units: impl IntoIterator<Item = &'u Unit>) -> BTreeSet<Option<bool>> {
        units.into_iter().map(|unit| eval(self, &unit.cfg)).collect()
    }
}

fn is_punct(tree: Option<&TokenTree>, c: char) -> bool {
    matches!(tree, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

/// The parts of a token list between the commas of the top level.
pub(crate) fn parts(stream: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut out: Vec<Vec<TokenTree>> = vec![Vec::new()];
    for tree in stream {
        if is_punct(Some(&tree), ',') {
            out.push(Vec::new());
        } else if let Some(part) = out.last_mut() {
            part.push(tree);
        }
    }
    out.retain(|part| !part.is_empty());
    out
}

pub(crate) fn parse(trees: &[TokenTree]) -> Pred {
    let Some(TokenTree::Ident(name)) = trees.first() else {
        return Pred::Other;
    };
    let name = name.to_string();
    match (name.as_str(), trees.len()) {
        ("all" | "any" | "not", 2) => {
            let Some(TokenTree::Group(group)) = trees
                .get(1)
                .filter(|tree| matches!(tree, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis))
            else {
                return Pred::Other;
            };
            let mut inner: Vec<Pred> = parts(group.stream()).iter().map(|part| parse(part)).collect();
            match name.as_str() {
                "all" => Pred::All(inner),
                "any" => Pred::Any(inner),
                _ if inner.len() == 1 => Pred::Not(Box::new(inner.remove(0))),
                _ => Pred::Other,
            }
        }
        (_, 1) => Pred::Atom(name.strip_prefix("r#").unwrap_or(&name).to_string()),
        (_, 3) if is_punct(trees.get(1), '=') => match &trees[2] {
            // The value of the string, not its token text: `"a\u{62}"` is the value `ab`.
            TokenTree::Literal(literal) => match semilla_syntax::rs::string_value(&literal.to_string()) {
                Some(value) => Pred::Atom(format!("{name}=\"{value}\"")),
                None => Pred::Other,
            },
            _ => Pred::Other,
        },
        _ => Pred::Other,
    }
}

/// The value of a condition in a unit with the true set `cfg`. `None`: Semilla cannot
/// evaluate the condition.
pub(crate) fn eval(pred: &Pred, cfg: &BTreeSet<String>) -> Option<bool> {
    Some(match pred {
        Pred::Atom(atom) => cfg.contains(atom),
        Pred::All(inner) => {
            let mut all = true;
            for pred in inner {
                all &= eval(pred, cfg)?;
            }
            all
        }
        Pred::Any(inner) => {
            let mut any = false;
            for pred in inner {
                any |= eval(pred, cfg)?;
            }
            any
        }
        Pred::Not(inner) => !eval(inner, cfg)?,
        Pred::Other => return None,
    })
}

/// Each atom of a condition.
pub(crate) fn atoms(pred: &Pred, out: &mut BTreeSet<String>) {
    match pred {
        Pred::Atom(atom) => {
            out.insert(atom.clone());
        }
        Pred::All(inner) | Pred::Any(inner) => inner.iter().for_each(|pred| atoms(pred, out)),
        Pred::Not(inner) => atoms(inner, out),
        Pred::Other => {}
    }
}

/// The token text with no space next to a punctuation mark.
pub(crate) fn compact(text: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (index, c) in chars.iter().enumerate() {
        if *c == ' ' {
            let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == '"');
            if !(word(index.checked_sub(1).and_then(|i| chars.get(i))) && word(chars.get(index + 1))) {
                continue;
            }
        }
        out.push(*c);
    }
    out
}

/// The text of a condition for a message: `feature = "x"`, `all(unix, test)`.
#[must_use]
pub fn show(key: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    for c in key.chars() {
        match c {
            '"' => quoted = !quoted,
            '=' if !quoted => {
                out.push_str(" = ");
                continue;
            }
            ',' if !quoted => {
                out.push_str(", ");
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
    // A comma before a closing bracket has no meaning.
    out.replace(", )", ")")
}

/// The conditions of an attribute, from the tokens between its brackets.
fn attribute(content: &[TokenTree], out: &mut Vec<TokenStream>) {
    let Some(TokenTree::Ident(name)) = content.first() else { return };
    let Some(TokenTree::Group(group)) = content.get(1).filter(|_| content.len() == 2) else {
        return;
    };
    if group.delimiter() != Delimiter::Parenthesis {
        return;
    }
    match name.to_string().as_str() {
        "cfg" => out.push(group.stream()),
        "cfg_attr" => {
            let mut all = parts(group.stream()).into_iter();
            if let Some(first) = all.next() {
                out.push(first.into_iter().collect());
            }
            // The content can be a `cfg` or a `cfg_attr`.
            for part in all {
                attribute(&part, out);
            }
        }
        _ => {}
    }
}

/// Each condition in a token text: `#[cfg(P)]`, `#[cfg_attr(P, …)]`, and `cfg!(P)`.
fn scan(stream: TokenStream, out: &mut Vec<TokenStream>) {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    for (index, tree) in trees.iter().enumerate() {
        let before = |back: usize| index.checked_sub(back).and_then(|at| trees.get(at));
        match tree {
            TokenTree::Group(group) => {
                let attr =
                    group.delimiter() == Delimiter::Bracket && (is_punct(before(1), '#') || (is_punct(before(1), '!') && is_punct(before(2), '#')));
                if attr {
                    attribute(&group.stream().into_iter().collect::<Vec<_>>(), out);
                }
                scan(group.stream(), out);
            }
            TokenTree::Ident(ident) if ident == "cfg" && is_punct(trees.get(index + 1), '!') => {
                if let Some(TokenTree::Group(group)) = trees.get(index + 2) {
                    out.push(group.stream());
                }
            }
            _ => {}
        }
    }
}

/// The units of one tree.
struct Side<'a> {
    /// Each unit of each checked configuration.
    units: Vec<&'a Unit>,
    /// False if a record file of a checked configuration has no unit record.
    known: bool,
}

impl Side<'_> {
    /// True if the units that read `file` make the condition true and false.
    fn covers(&self, pred: &Pred, file: &str) -> bool {
        let values = pred.values(self.units.iter().copied().filter(|unit| unit.files.contains(file)));
        self.known && values == BTreeSet::from([Some(false), Some(true)])
    }

    /// The key of each condition of a file that the units do not cover. A text that is not a
    /// token list has no condition.
    fn open_conditions(&self, file: &str, text: &str) -> Vec<String> {
        let mut found = Vec::new();
        if let Ok(stream) = text.parse::<TokenStream>() {
            scan(stream, &mut found);
        }
        found
            .into_iter()
            .filter(|condition| !self.covers(&parse(&condition.clone().into_iter().collect::<Vec<_>>()), file))
            .map(|condition| compact(&condition.to_string()))
            .collect()
    }
}

/// The conditions of the source text that the checked configurations do not cover.
#[derive(Debug, Default, Clone)]
pub struct Cover {
    /// The key of each condition that is not covered at one place or more.
    pub not_covered: BTreeSet<String>,
}

impl Cover {
    /// Reads each Rust file of each tree. `sides`: a tree and the checked configurations of
    /// this tree. A condition at a place is covered only if each tree with the place covers it.
    pub fn new(sides: &[(&Workspace, &[ConfigTruth])]) -> Cover {
        let mut cover = Cover::default();
        for (workspace, truth) in sides {
            let side = Side {
                units: truth.iter().flat_map(|config| &config.units).collect(),
                known: !truth.is_empty() && truth.iter().all(|config| config.known),
            };
            // The fast path: most files have no condition.
            for (file, text) in workspace.rust_files.iter().filter(|(_, text)| text.contains("cfg")) {
                cover.not_covered.extend(side.open_conditions(file, text));
            }
        }
        cover
    }
}

/// [R85.4-1] The option that gives the other state of each condition that the checked
/// configurations do not cover (design 85): the first configuration outside the list whose
/// predicted units give a value of the condition that no checked unit gives. A condition with no
/// such configuration gets "not on this target" if its value depends on the target, else "no
/// option of Semilla switches it". `keys`: the key texts of `Cover::not_covered`. The result
/// is by the text of [`show`].
#[must_use]
pub fn other_state_options(keys: &BTreeSet<String>, truths: &[Vec<ConfigTruth>; 2], others: &[crate::OtherConfig]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if others.is_empty() {
        return out;
    }
    for key in keys {
        let Ok(stream) = key.parse::<TokenStream>() else { continue };
        let pred = parse(&stream.into_iter().collect::<Vec<_>>());
        let seen = pred.values(truths.iter().flatten().flat_map(|truth| &truth.units));
        // A feature that the condition names comes first: `--features x` for `feature = "x"`.
        let mut named = BTreeSet::new();
        atoms(&pred, &mut named);
        let first: Vec<String> = named
            .iter()
            .filter_map(|atom| {
                atom.strip_prefix("feature=\"")?
                    .strip_suffix('"')
                    .map(|name| format!("--features {name}"))
            })
            .collect();
        let gives = |other: &&crate::OtherConfig| {
            pred.values(other.truths.iter().flat_map(|truth| &truth.units))
                .iter()
                .any(|value| value.is_some() && !seen.contains(value))
        };
        let found = others
            .iter()
            .filter(|other| first.contains(&other.option))
            .find(gives)
            .or_else(|| others.iter().find(gives));
        let text = if let Some(other) = found {
            format!("`{}`", other.option)
        } else {
            let mut seen_names = BTreeSet::new();
            atoms(&pred, &mut seen_names);
            if seen_names.iter().any(|atom| crate::uncompiled::target_atom(atom)) {
                "not on this target".to_string()
            } else {
                "no option of Semilla switches it".to_string()
            }
        };
        out.insert(show(key), text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB: &str = "crates/a/src/lib.rs";

    fn unit(target: &str, cfg: &[&str], files: &[&str]) -> Unit {
        Unit {
            target: target.to_string(),
            package: "crates/a".to_string(),
            cfg: cfg.iter().map(std::string::ToString::to_string).collect(),
            files: files.iter().map(std::string::ToString::to_string).collect(),
            root: files.first().map_or_default(std::string::ToString::to_string),
        }
    }

    /// A build with a library unit and a test unit of the library.
    fn truth(name: &str, cfg: &[&str]) -> ConfigTruth {
        let with_test: Vec<&str> = cfg.iter().copied().chain(["test"]).collect();
        ConfigTruth {
            name: name.to_string(),
            units: vec![unit("a.lib", cfg, &[LIB]), unit("a.test", &with_test, &[LIB])],
            known: true,
        }
    }

    fn workspace(files: &[(&str, &str)]) -> Workspace {
        let mut workspace = Workspace::default();
        for (file, text) in files {
            workspace.rust_files.insert(file.to_string(), text.to_string());
        }
        workspace
    }

    #[test]
    fn a_condition_is_covered_only_with_a_true_unit_and_a_false_unit() {
        let text = r#"
            #[cfg(debug_assertions)] fn a() {}
            #[cfg(not(feature = "x"))] fn b() {}
            #[cfg(all(feature = "x", feature = "y"))] fn c() {}
            #[cfg(feature = "none")] fn d() {}
            #[cfg(target_os = "windows")] fn e() {}
            #[cfg(any(test, unix))] fn f() {}
            #[cfg_attr(feature = "y", cfg(miri))] fn g() {}
            fn h() -> bool { cfg!(test) && cfg!(panic = "abort") }
            #[cfg(any(debug_assertions, version("1.80")))] fn i() {}
            #[cfg(secret)] fn j() {}
        "#;
        let ws = workspace(&[(LIB, text)]);
        let both = [
            truth("dev", &["unix", "debug_assertions"]),
            truth("release", &["unix"]),
            truth("dev, all features", &["unix", "debug_assertions", "feature=\"x\"", "feature=\"y\""]),
        ];
        let cover = Cover::new(&[(&ws, &both)]);
        let open: Vec<&str> = cover.not_covered.iter().map(String::as_str).collect();
        assert_eq!(
            open,
            [
                "any(debug_assertions,version(\"1.80\"))",
                "any(test,unix)",
                "feature=\"none\"",
                "miri",
                "panic=\"abort\"",
                "secret",
                "target_os=\"windows\""
            ]
        );
        assert_eq!(show("all(feature=\"a,b\",not(unix))"), "all(feature = \"a,b\", not(unix))");
        assert_eq!(show("all(unix,not(test),)"), "all(unix, not(test))");
        // One profile: `debug_assertions` has one value.
        let cover = Cover::new(&[(&ws, &both[..1])]);
        assert!(
            cover.not_covered.contains("debug_assertions") && !cover.not_covered.contains("test"),
            "{cover:?}"
        );
        // The two trees must cover a condition.
        let cover = Cover::new(&[(&ws, &both), (&ws, &both[..2])]);
        assert!(
            cover.not_covered.contains("not(feature=\"x\")") && !cover.not_covered.contains("debug_assertions"),
            "{cover:?}"
        );
    }

    /// Batch 5t, part A: the values come from the units, with no rule for a name.
    #[test]
    fn the_units_that_read_the_file_decide() {
        let test_file = "crates/a/tests/it.rs";
        let ws = workspace(&[
            (
                LIB,
                "#[cfg(test)] mod t {}\n#[cfg(debug_assertions)] fn a() {}\n#[cfg(feature = \"x\")] fn b() {}",
            ),
            (test_file, "#[cfg(not(test))] fn a() {}\n#[cfg(test)] fn b() {}"),
        ]);
        let build = |name: &str, cfg: &[&str]| {
            let mut config = truth(name, cfg);
            let with_test: Vec<&str> = cfg.iter().copied().chain(["test"]).collect();
            config.units.push(unit("it.test", &with_test, &[test_file]));
            config
        };
        let list = [
            build("dev", &["debug_assertions"]),
            build("release", &[]),
            build("dev, all features", &["debug_assertions", "feature=\"x\""]),
        ];
        // `test` is true in each unit that reads the file of the test target. The other two
        // conditions are covered at each place.
        let open = |files: &[(&str, &str)]| Cover::new(&[(&workspace(files), &list)]).not_covered;
        assert_eq!(Cover::new(&[(&ws, &list)]).not_covered, ["not(test)", "test"].map(str::to_string).into());
        assert!(open(&[(LIB, "#[cfg(test)] mod t {}\n#[cfg(debug_assertions)] fn a() {}")]).is_empty());
        assert!(open(&[(test_file, "#[cfg(feature = \"x\")] fn a() {}")]).is_empty());
        // No unit reads the file.
        assert_eq!(
            open(&[("crates/a/src/none.rs", "#[cfg(debug_assertions)] fn a() {}")]),
            ["debug_assertions".to_string()].into()
        );
        // A flag of the compiler makes `debug_assertions` true in each unit, and `feature = "x"` also.
        let flags = [
            build("dev", &["debug_assertions", "feature=\"x\""]),
            build("release", &["debug_assertions", "feature=\"x\""]),
        ];
        let cover = Cover::new(&[(&ws, &flags)]);
        assert!(
            cover.not_covered.contains("debug_assertions") && cover.not_covered.contains("feature=\"x\""),
            "{cover:?}"
        );
        // A record file with no unit record: no condition is covered.
        let mut old = list.clone();
        old[1].known = false;
        for none in [old.as_slice(), &[]] {
            assert!(Cover::new(&[(&ws, none)]).not_covered.contains("debug_assertions"));
        }
        // The value of a string, not its text.
        assert_eq!(
            parse(&"feature = \"a\\u{62}\"".parse::<TokenStream>().unwrap().into_iter().collect::<Vec<_>>()),
            Pred::Atom("feature=\"ab\"".to_string())
        );
        assert_eq!(
            parse(&"version(\"1.0\")".parse::<TokenStream>().unwrap().into_iter().collect::<Vec<_>>()),
            Pred::Other
        );
    }
}
