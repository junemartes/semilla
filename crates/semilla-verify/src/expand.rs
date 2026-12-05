//! The facts of the expanded code (batch 10c, design 63, part B).
//!
//! Expanded code is code (the decision of the user). The driver gives the expansion of each
//! macro call as text (R63.1-1). For each call site, this pass pairs the expansion before the
//! step with the expansion after it. Two equal texts are `expansion equal`. Two different texts
//! give the changed part of the text (R63.9-8): no text of an expansion is parsed, and no check of
//! a step runs on it (R147-6). A step with a tree intent file has the result of each pair of
//! calls from the records of the driver instead (`macros`, R147-3).
//!
//! The owner of a changed expansion (R63.3-2): each changed macro definition of its chain, and
//! each fact with an edit in the input of the call (the tokens of a function-like call; the
//! item of a derive or of an attribute). The lines go under the facts of the owners
//! (R63.3-3). The step section lists each changed, added, and removed expansion (R63.3-5).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use semilla_core::Step;
use semilla_syntax::Workspace;

use crate::inputs::{self};
use semilla_core::matcher::{Key, Ladder, Thing};

/// One macro call and its expanded code, in the form of the driver (R63.1-1).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct Expansion {
    /// The place of the call: the file, the byte range, the first and the last line and
    /// column. A call inside an expansion has the place of its tokens, or no place.
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub r: [i64; 2],
    #[serde(default)]
    pub line: usize,
    #[serde(default)]
    pub col: usize,
    #[serde(default)]
    pub end_line: usize,
    #[serde(default)]
    pub end_col: usize,
    /// The index of the expansion that has this call in its code.
    #[serde(default)]
    pub outer: Option<usize>,
    pub name: String,
    /// `bang`, `attr`, or `derive`.
    pub kind: String,
    /// `src/lib.rs:2` for a macro of the workspace, else `crate NAME`.
    pub def: String,
    /// `expr`, `stmts`, `items`, `assoc`, `pat`, or `ty`.
    pub form: String,
    #[serde(default)]
    pub container: String,
    #[serde(default)]
    pub call: String,
    pub text: String,
    #[serde(default)]
    pub items: Vec<String>,
    #[serde(default)]
    pub uses: Vec<[String; 2]>,
    #[serde(default)]
    pub module: String,
    /// The source text of the call in a file that makes this call, for a call whose tokens
    /// come from a macro with no record (R63.9-3).
    #[serde(default)]
    pub via: String,
    /// The files that the code reads with `include_str!` or `include_bytes!` (R63.9-6).
    #[serde(default)]
    pub reads: Vec<String>,
    /// The text with a mark for each token of the context of the call (R65.1-1): a value that
    /// the compiler or a proc macro makes at the call. Empty if the code has no such token.
    #[serde(default)]
    pub placeless: String,
    /// The source and the value of each token of the context, in the order of the text
    /// (R65.1-2).
    #[serde(default)]
    pub context: Vec<[String; 2]>,
    /// The identity of each definition of the chain that no fact of the step can show: a
    /// macro of a crate outside the workspace and a proc macro, with the hash of its crate
    /// (R65.1-3).
    #[serde(default)]
    pub ids: Vec<String>,
}

impl Expansion {
    /// The place of the call: the file and the byte range. `None` for a call with no place.
    fn place(&self) -> Option<crate::MirPlace> {
        let [start, end] = self.r.map(|at| usize::try_from(at).ok());
        Some((self.file.clone(), start?, end?)).filter(|(file, ..)| !file.is_empty())
    }
}

/// The expansions of one compiled target in one checked configuration.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExpansionUnit {
    /// The name of the configuration (`dev`, `release`).
    pub config: String,
    /// The target of the unit record: `<crate>.<kind>.<hash>`.
    pub target: String,
    /// The package of the target.
    pub package: String,
    /// The root file of the crate (R63.9-1).
    pub root: String,
    /// Each true `cfg` name and pair of the unit (the features).
    pub cfg: Vec<String>,
    pub list: Vec<Expansion>,
    /// The name record of the unit (design 70, R70.1-1), or `None`.
    pub names: Option<std::sync::Arc<semilla_core::namerec::Record>>,
    /// [R112.2-1] The front end record of the unit (design 112), or `None`.
    pub front: Option<std::sync::Arc<semilla_core::front::Record>>,
    /// [R118-1] The index file of the macro record of the unit (design 117), or `None`.
    pub macros: Option<PathBuf>,
    /// [R123-12] The doc test record of rustdoc for a library unit, or `None`.
    pub doc_tests: Option<std::sync::Arc<semilla_core::doctests::Record>>,
}

impl ExpansionUnit {
    /// [R112.2-1] The front end state of the units of one version: the index of their front end
    /// records, or the cause when no unit has one.
    #[must_use]
    pub fn front_state(units: &[ExpansionUnit]) -> semilla_core::front::FrontState {
        use semilla_core::front::{FrontIndex, FrontState, NO_RECORD};
        let records: Vec<(&str, &semilla_core::front::Record)> = units
            .iter()
            .filter_map(|unit| unit.front.as_deref().map(|record| (unit.target.as_str(), record)))
            .collect();
        if records.is_empty() {
            FrontState::Gap(NO_RECORD.to_string())
        } else {
            FrontState::Index(FrontIndex::of_units(records))
        }
    }

    /// [R123-12] The doc test record of the units of one version: the doc tests of each library
    /// unit. A unit of a binary or of a test has no doc test (`cargo test --doc` tests the
    /// library of a package only).
    #[must_use]
    pub fn doc_test_state(units: &[ExpansionUnit]) -> semilla_core::doctests::DocTestState {
        semilla_core::doctests::DocTestState::of_units(
            units
                .iter()
                .filter(|unit| unit.target.split('.').nth(1).is_some_and(|kind| !matches!(kind, "bin" | "test")))
                .map(|unit| unit.doc_tests.as_deref()),
        )
    }

    /// [R70.1-1] True when a unit of one version has a name record.
    #[must_use]
    pub fn have_names(units: &[ExpansionUnit]) -> bool {
        units.iter().any(|unit| unit.names.is_some())
    }

    /// [R70.1-1] The index of the name records of the units of one version.
    #[must_use]
    pub fn name_index(units: &[ExpansionUnit]) -> std::sync::Arc<semilla_core::namerec::NameIndex> {
        std::sync::Arc::new(semilla_core::namerec::NameIndex::rooted(units.iter().filter_map(|unit| {
            unit.names.as_deref().map(|record| (unit.target.as_str(), unit.root.as_str(), record))
        })))
    }

    /// The crate name of the unit.
    #[must_use]
    pub fn crate_name(&self) -> &str {
        self.target.split('.').next().unwrap_or("")
    }

    /// True if two units are of one crate name and kind of one package in one configuration.
    /// The hash of the target is not a part: a changed manifest (a new version of a dependency)
    /// changes it.
    fn same_kind(&self, other: &ExpansionUnit) -> bool {
        let short = |target: &str| target.splitn(3, '.').take(2).collect::<Vec<_>>().join(".");
        self.config == other.config && self.package == other.package && short(&self.target) == short(&other.target)
    }

    /// True if two units are the same target in the same configuration (R63.9-1): the package,
    /// the crate name, the kind, and the root file. A test target and a bench target of one
    /// package can have one name and one kind (`tests/load.rs` and `benches/load.rs`, or the
    /// test builds of `src/lib.rs` and `src/main.rs`): only the root file tells them apart.
    #[must_use]
    pub fn same_target(&self, other: &ExpansionUnit) -> bool {
        self.same_kind(other) && self.root == other.root
    }
}

/// The pairs of the units of the two trees (R63.9-1 before batch 11d, now R72.1-1, part e): each
/// unit of the new tree gets at most one unit of the old tree, and each unit of the old tree is
/// in at most one pair. The one matcher pairs the units of one configuration, package, and kind
/// of target: the identity is the crate name of the target; the similarity gives 0.5 for the same
/// root file, 0.2 for the same features, and 0.3 times the share of the calls with the same place
/// and text. So two units of one target (a test and a bench of one name, a crate that the build
/// compiles two times) pair by their root file and their calls, a moved root file keeps its pair,
/// and a target with a new name and the same root file and calls pairs by similarity.
fn unit_pairs(old_units: &[ExpansionUnit], new_units: &[ExpansionUnit]) -> Vec<(Option<usize>, Option<usize>)> {
    let kind = |unit: &ExpansionUnit| unit.target.split('.').nth(1).unwrap_or("").to_string();
    let thing = |unit: &ExpansionUnit| Thing {
        group: format!("{}\u{0}{}\u{0}{}", unit.config, unit.package, kind(unit)),
        identity: Some(unit.crate_name().to_string()),
        content: None,
    };
    let (old_things, new_things): (Vec<Thing>, Vec<Thing>) = (old_units.iter().map(thing).collect(), new_units.iter().map(thing).collect());
    let place = |unit: &ExpansionUnit| -> BTreeSet<(String, usize, usize, String, String)> {
        unit.list
            .iter()
            .filter(|e| e.outer.is_none())
            .map(|e| (e.file.clone(), e.line, e.col, e.name.clone(), e.text.clone()))
            .collect()
    };
    let (old_places, new_places): (Vec<_>, Vec<_>) = (old_units.iter().map(place).collect(), new_units.iter().map(place).collect());
    let similarity = |a: usize, b: usize| {
        let (x, y) = (&old_places[a], &new_places[b]);
        let union = x.union(y).count();
        let calls = if union == 0 {
            1.0
        } else {
            crate::num::count_f64(x.intersection(y).count()) / crate::num::count_f64(union)
        };
        0.5 * f64::from(u8::from(old_units[a].root == new_units[b].root))
            + 0.2 * f64::from(u8::from(old_units[a].cfg == new_units[b].cfg))
            + 0.3 * calls
    };
    let ladder = Ladder {
        similarity: &similarity,
        threshold: UNIT_THRESHOLD,
        in_order: semilla_core::matcher::ListOrder,
    };
    let found = semilla_core::matcher::pair(&old_things, &new_things, &ladder);
    let mut partner: Vec<Option<usize>> = vec![None; new_units.len()];
    let mut used = vec![false; old_units.len()];
    for pair in found {
        partner[pair.new] = Some(pair.old);
        used[pair.old] = true;
    }
    let mut pairs: Vec<(Option<usize>, Option<usize>)> = partner.into_iter().enumerate().map(|(index, found)| (found, Some(index))).collect();
    pairs.extend((0..old_units.len()).filter(|at| !used[*at]).map(|at| (Some(at), None)));
    pairs
}

/// The smallest similarity of a pair of two units with two crate names (Decided by Claude, design
/// 72.4): the same root file, or the same features and most calls.
const UNIT_THRESHOLD: f64 = 0.5;

/// The smallest similarity of a pair of two calls by similarity (Decided by Claude, design 72.4).
const CALL_THRESHOLD: f64 = 0.6;

/// R72.1-1 (part e): the identity of the macro of a call, by the compiler: the definition of a
/// macro of another crate or of a proc macro (its crate and the hash of its definition in the
/// record, the same for `format!` and `alloc::format!`); for a macro of the workspace, the file of
/// its definition and its last name (the line moves with an edit above it).
fn macro_identity(expansion: &Expansion) -> String {
    let own = format!("{}: ", expansion.name);
    if let Some(found) = expansion.ids.iter().find_map(|id| id.strip_prefix(own.as_str())) {
        return found.to_string();
    }
    let last = expansion.name.rsplit("::").next().unwrap_or(&expansion.name);
    let file = expansion
        .def
        .rsplit_once(':')
        .filter(|(_, line)| !line.is_empty() && line.chars().all(|c| c.is_ascii_digit()))
        .map_or(expansion.def.as_str(), |(file, _)| file);
    format!("{file} {last}")
}

/// The tokens of the text of a call for its similarity: each name or number, and each other
/// character that is not a space.
fn call_tokens(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        if !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        if !c.is_whitespace() {
            out.push(c.to_string());
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// The result of one call site over each configuration.
struct Site<'a> {
    old: Option<&'a Expansion>,
    new: Option<&'a Expansion>,
    /// The anchor of the call on each side.
    at: [Option<semilla_core::Anchor>; 2],
    configs: Vec<String>,
}

/// The place of a call site in its tree: the anchor of the smallest node at the start.
fn anchor(index: &semilla_syntax::ItemIndex, expansion: &Expansion) -> Option<semilla_core::Anchor> {
    if expansion.file.is_empty() {
        return None;
    }
    index
        .anchor_at(&expansion.file, expansion.line, Some(expansion.col))
        .or_else(|| index.anchor_at(&expansion.file, expansion.line, None))
}

/// A fact text on one line: the pretty printer of the compiler breaks a long line, and the
/// fact text shows each line end as `⏎`. A line end in the expanded code is a layout of the
/// printer, not of the author.
fn one_line(text: &str) -> String {
    let mut out = text
        .replace("(⏎", "(")
        .replace("⏎)", ")")
        .replace("`⏎", "`")
        .replace("⏎`", "`")
        .replace("[⏎", "[")
        .replace("⏎]", "]")
        .replace("{⏎", "{ ")
        .replace("⏎}", " }")
        .replace('⏎', " ");
    while out.contains("  ") {
        out = out.replace("  ", " ");
    }
    out
}

/// The text of a definition for a line: `macro_rules! base` (src/lib.rs:1), `derive
/// PartialEq` (crate core).
fn definition_text(expansion: &Expansion) -> String {
    // A proc macro has an identity with the word (R65.1-3).
    let proc = expansion.ids.iter().any(|id| id.starts_with(&format!("{}: proc macro ", expansion.name)));
    let word = match expansion.kind.as_str() {
        "derive" => "derive",
        "attr" => "attribute macro",
        _ if proc => "proc macro",
        _ if expansion.def.starts_with("crate ") => "macro",
        _ => "macro_rules!",
    };
    format!("`{word} {}` ({})", expansion.name, expansion.def)
}

/// The lines of the input of a call on one side: the lines of the call for a function-like
/// call, the lines of the item for a derive or an attribute (its input is the item).
fn input_lines(ws: &Workspace, expansion: &Expansion, at: Option<&semilla_core::Anchor>) -> (String, usize, usize) {
    if expansion.kind != "bang"
        && let Some(item) = at.and_then(|at| ws.items.get(&at.item))
    {
        return (item.file.clone(), item.line_start, item.line_end);
    }
    (expansion.file.clone(), expansion.line, expansion.end_line.max(expansion.line))
}

/// A small line diff of two texts (R63.5-1): `  ` for an equal line, `- ` for a line of the
/// old text, `+ ` for a line of the new text. A text of more than 2000 lines gives the two
/// texts in full.
#[must_use]
pub fn line_diff(old: &str, new: &str) -> Vec<String> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    if a.len() * b.len() > 4_000_000 {
        return a
            .iter()
            .map(|line| format!("- {line}"))
            .chain(b.iter().map(|line| format!("+ {line}")))
            .collect();
    }
    let mut table = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i][j] = if a[i] == b[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(format!("  {}", a[i]));
            i += 1;
            j += 1;
        } else if i < a.len() && (j == b.len() || table[i + 1][j] >= table[i][j + 1]) {
            out.push(format!("- {}", a[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", b[j]));
            j += 1;
        }
    }
    out
}

/// One call of a unit for the pair of the two trees: the expansion, the anchor of the call, its
/// owner (the item that holds the call, the old path through the rename map of the step), and
/// true for a call in an expansion.
struct Call<'a> {
    expansion: &'a Expansion,
    at: Option<semilla_core::Anchor>,
    owner: String,
    nested: bool,
}

/// The calls of a unit for the pair (R72.1-1, part e): each outer call, and each call in an
/// expansion whose tokens have a place in a file (an attribute macro can give an item with a
/// derive to the compiler: the derive is then a call in the expansion). In source order.
fn calls<'a>(list: &'a [Expansion], index: &semilla_syntax::ItemIndex, map: &impl Fn(&str) -> String) -> Vec<Call<'a>> {
    let mut found: Vec<Call<'a>> = list
        .iter()
        .filter(|expansion| expansion.outer.is_none() || !expansion.file.is_empty())
        .map(|expansion| {
            let at = anchor(index, expansion);
            let owner = at
                .as_ref()
                .map_or_else(|| format!("{}:{}", expansion.file, expansion.module), |at| map(&at.item));
            Call {
                expansion,
                at,
                owner,
                nested: expansion.outer.is_some(),
            }
        })
        .collect();
    found.sort_by(|a, b| {
        (a.expansion.file.as_str(), a.expansion.line, a.expansion.col, a.expansion.r, a.nested).cmp(&(
            b.expansion.file.as_str(),
            b.expansion.line,
            b.expansion.col,
            b.expansion.r,
            b.nested,
        ))
    });
    found
}

/// The pairs of the call sites of the two trees (R72.1-1, part e; before batch 11d: R63.3-1 and
/// R63.9-2), joined over the units: one site for each pair of texts, with the configurations.
/// The second list has the pairs with equal texts (with `keep_equal`, also joined; else one entry
/// for each pair).
///
/// The one matcher pairs the calls of each pair of units. The identity of a call: in a file that
/// the step does not change, its place (the file, the line, the column), its macro, and its kind:
/// only the call and its place make this key, so no edit in a different file can change it; in
/// each other file, the item that holds it, the definition of its macro (not the text of its
/// path: `format!` and `alloc::format!` are one macro), and its kind. Then equal call texts in one
/// item, then the best similarity of the call texts in one item (the threshold
/// [`CALL_THRESHOLD`]), then the source order. A call in an expansion takes part, so that the call
/// pairs with the call of the other tree when it moves out of an expansion or into one; a pair of
/// two such calls and such a call with no pair give no line: the text of the outer call has them.
fn pair_sites<'a>(
    units: [&'a [ExpansionUnit]; 2],
    trees: [&Workspace; 2],
    map: &impl Fn(&str) -> String,
    keep_equal: bool,
) -> (Vec<Site<'a>>, Vec<Site<'a>>) {
    let [old_units, new_units] = units;
    let same = |path: &str| path.to_string();
    let mut sites: Vec<Site> = Vec::new();
    let mut equal: Vec<Site> = Vec::new();
    // The files with the same text in the two trees.
    let unchanged: BTreeSet<&str> = trees[0]
        .rust_files
        .iter()
        .filter(|(path, text)| trees[1].rust_files.get(*path) == Some(*text))
        .map(|(path, _)| path.as_str())
        .collect();
    // R86.1-5: one index of the items of each tree for each anchor of the calls.
    let index = [semilla_syntax::ItemIndex::new(trees[0]), semilla_syntax::ItemIndex::new(trees[1])];
    for (a, b) in unit_pairs(old_units, new_units) {
        let unit = b.map(|b| &new_units[b]).or(a.map(|a| &old_units[a])).expect("a pair has a unit");
        let old_calls = a.map_or_default(|a| calls(&old_units[a].list, &index[0], map));
        let new_calls = b.map_or_default(|b| calls(&new_units[b].list, &index[1], &same));
        let pairs = pair_calls(&old_calls, &new_calls, &unchanged);
        for (x, y, _) in pairs {
            let old = x.map(|x| &old_calls[x]);
            let new = y.map(|y| &new_calls[y]);
            // A call in an expansion gives a line only in a pair with an outer call.
            if old.is_none_or(|call| call.nested) && new.is_none_or(|call| call.nested) {
                continue;
            }
            let at = [old.and_then(|call| call.at.clone()), new.and_then(|call| call.at.clone())];
            let (old, new) = (old.map(|call| call.expansion), new.map(|call| call.expansion));
            if let (Some(o), Some(n)) = (old, new)
                && o.text == n.text
            {
                push_site(&mut equal, [old, new], at, unit, keep_equal);
                continue;
            }
            push_site(&mut sites, [old, new], at, unit, true);
        }
    }
    (sites, equal)
}

/// Add the site of one call pair to `list`. With `join`, a site with the same two texts and the
/// same anchors takes the configuration of `unit` instead.
fn push_site<'a>(
    list: &mut Vec<Site<'a>>,
    [old, new]: [Option<&'a Expansion>; 2],
    at: [Option<semilla_core::Anchor>; 2],
    unit: &ExpansionUnit,
    join: bool,
) {
    let found = if join {
        list.iter_mut()
            .find(|site| site.old.map(|e| &e.text) == old.map(|e| &e.text) && site.new.map(|e| &e.text) == new.map(|e| &e.text) && site.at == at)
    } else {
        None
    };
    match found {
        Some(site) => {
            if !site.configs.contains(&unit.config) {
                site.configs.push(unit.config.clone());
            }
        }
        None => list.push(Site {
            old,
            new,
            at,
            configs: vec![unit.config.clone()],
        }),
    }
}

/// The pairs of the calls of one unit pair, by the matcher ladder of [`pair_sites`]: first each
/// new call with its old partner or none, then each old call with no partner.
fn pair_calls(old_calls: &[Call], new_calls: &[Call], unchanged: &BTreeSet<&str>) -> Vec<(Option<usize>, Option<usize>, Option<Key>)> {
    let thing = |call: &Call| {
        let e = call.expansion;
        let identity = if !e.file.is_empty() && unchanged.contains(e.file.as_str()) {
            format!("place\u{0}{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}", e.file, e.line, e.col, e.name, e.kind)
        } else {
            format!("item\u{0}{}\u{0}{}\u{0}{}", call.owner, macro_identity(e), e.kind)
        };
        Thing {
            group: String::new(),
            identity: Some(identity),
            content: Some(format!("{}\u{0}{}\u{0}{}", call.owner, e.kind, e.call)),
        }
    };
    let (old_things, new_things): (Vec<Thing>, Vec<Thing>) = (old_calls.iter().map(thing).collect(), new_calls.iter().map(thing).collect());
    let (old_tokens, new_tokens): (Vec<Vec<String>>, Vec<Vec<String>>) = (
        old_calls.iter().map(|call| call_tokens(&call.expansion.call)).collect(),
        new_calls.iter().map(|call| call_tokens(&call.expansion.call)).collect(),
    );
    let similarity = |x: usize, y: usize| {
        let (o, n) = (&old_calls[x], &new_calls[y]);
        if o.owner != n.owner || o.expansion.kind != n.expansion.kind || o.nested || n.nested {
            return 0.0;
        }
        semilla_core::matcher::token_similarity(&old_tokens[x], &new_tokens[y])
    };
    let ladder = Ladder {
        similarity: &similarity,
        threshold: CALL_THRESHOLD,
        in_order: semilla_core::matcher::ListOrder,
    };
    let found = semilla_core::matcher::pair(&old_things, &new_things, &ladder);
    let mut partner: Vec<Option<(usize, Key)>> = vec![None; new_calls.len()];
    let mut used = vec![false; old_calls.len()];
    for pair in &found {
        partner[pair.new] = Some((pair.old, pair.key));
        used[pair.old] = true;
    }
    let mut pairs: Vec<(Option<usize>, Option<usize>, Option<Key>)> = partner
        .into_iter()
        .enumerate()
        .map(|(index, found)| (found.map(|(at, _)| at), Some(index), found.map(|(_, key)| key)))
        .collect();
    pairs.extend(used.iter().enumerate().filter(|(_, used)| !**used).map(|(at, _)| (Some(at), None, None)));
    pairs
}

/// A changed expansion for the owner pass (R63.9-5): the items that hold the call on each side,
/// the macros of its chain, and the files that its code reads.
#[derive(Clone, Debug, Default)]
pub struct Link {
    /// The item of the anchor of the call on each side and the items that its code makes (the
    /// old ones with the rename map).
    pub items: BTreeSet<String>,
    /// The definition places of the macros of the chain in the tree, on each side (the macro of
    /// the call and each macro that its code uses): the side (0 for the old tree), the file, the
    /// line, and true for a proc macro (R73.2-1).
    pub defs: BTreeSet<(usize, String, usize, bool)>,
    /// The files that the code of the call reads on the two sides.
    pub reads: BTreeSet<String>,
    /// The lines of the item that holds the call on each side: the side, the file, the first
    /// and the last line (R73.2-1: a body inside them has the expansion as an input).
    pub ranges: BTreeSet<(usize, String, usize, usize)>,
    /// [R112.1-5] The place of the call on each side (the file and the byte range), if the call
    /// only moves (`moves_only`). `None` for each other change.
    pub moved: Option<[crate::MirPlace; 2]>,
}

/// The changed expansions of a step (R63.9-5), for the owner pass: only a pair of two calls
/// with two different texts. An added or a removed call is an edit of the call or of its item.
pub fn links(step: &Step, trees: [&Workspace; 2], bodies: &(impl crate::BodyOracle + ?Sized), renames: &BTreeMap<String, String>) -> Vec<Link> {
    let Some(units) = bodies.expansions(step) else { return Vec::new() };
    let [old_units, new_units] = &*units;
    let map = |path: &str| renames.get(path).cloned().unwrap_or_else(|| path.to_string());
    let (sites, _) = pair_sites([old_units, new_units], trees, &map, false);
    let mut out = Vec::new();
    for site in &sites {
        let (Some(old), Some(new)) = (site.old, site.new) else { continue };
        let mut link = Link::default();
        for (side, at) in site.at.iter().enumerate() {
            if let Some(at) = at {
                link.items.insert(if side == 0 { map(&at.item) } else { at.item.clone() });
                if let Some(item) = trees[side].items.get(&at.item) {
                    link.ranges.insert((side, item.file.clone(), item.line_start, item.line_end));
                }
            }
        }
        for (side, expansion) in [old, new].into_iter().enumerate() {
            // R73.2-1: the items that the code of the call makes are on the edge of the call too
            // (a body that a call makes, also when the step has no list of the made sites).
            link.items
                .extend(expansion.items.iter().map(|item| if side == 0 { map(item) } else { item.clone() }));
            let mut all = vec![[expansion.name.clone(), expansion.def.clone()]];
            all.extend(expansion.uses.iter().cloned());
            for [name, def] in all {
                if let Some((file, line)) = inputs::place_of(&def) {
                    let proc = expansion.ids.iter().any(|id| id.starts_with(&format!("{name}: proc macro ")));
                    link.defs.insert((side, file.to_string(), line, proc));
                }
            }
            link.reads.extend(expansion.reads.iter().cloned());
        }
        link.moved = moves_only(old, new)
            .then(|| [old, new].map(Expansion::place))
            .and_then(|[old, new]| Some([old?, new?]));
        out.push(link);
    }
    out
}

/// The sides that `semilla expand` prints (R63.5-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sides {
    Both,
    Before,
    After,
}

/// The most lines of the text of one call in `semilla expand` with no `--full`.
pub const EXPAND_LIMIT: usize = 200;

/// The text of `semilla expand <place>` (R63.5-1): each call that the place selects, with the
/// expansion before the step and after it and a line diff. The place is `FILE:LINE` (a line
/// `-N` is in the old tree), an item path, or a macro name with `!` (each call of the macro, also
/// each call whose expansion uses it).
///
/// # Errors
/// Returns the message when the place is not valid or selects no call.
///
/// # Panics
/// Does not panic: each site has a side.
pub fn view(place: &str, units: [&[ExpansionUnit]; 2], trees: [&Workspace; 2], full: bool, sides: Sides, again: &str) -> Result<String, String> {
    let same = |path: &str| path.to_string();
    let (changed, equal) = pair_sites(units, trees, &same, true);
    let line_place = place.rsplit_once(':').and_then(|(file, line)| {
        let (old, line) = match line.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        line.parse::<usize>().ok().map(|line| (file.to_string(), old, line))
    });
    let selects = |site: &Site| -> bool {
        [site.old, site.new].iter().enumerate().any(|(side, expansion)| {
            let Some(expansion) = expansion else { return false };
            if let Some(name) = place.strip_suffix('!') {
                return expansion.name == name || expansion.uses.iter().any(|[used, _]| used == name);
            }
            if let Some((file, old, line)) = &line_place {
                if *old != (side == 0) || *file != expansion.file {
                    return false;
                }
                let (_, start, end) = input_lines(trees[side], expansion, site.at[side].as_ref());
                return (expansion.line <= *line && *line <= expansion.end_line.max(expansion.line))
                    || (expansion.kind != "bang" && start <= *line && *line <= end);
            }
            site.at[side]
                .as_ref()
                .is_some_and(|at| at.item == place || at.item.starts_with(&format!("{place}::")) || at.to_string() == place)
        })
    };
    let mut found: Vec<&Site> = changed.iter().chain(equal.iter()).filter(|site| selects(site)).collect();
    if found.is_empty() {
        return Err(format!(
            "no macro call with an expansion matches `{place}` (a place is FILE:LINE, an item path, or a macro name with `!`)"
        ));
    }
    found.sort_by_key(|site| {
        let e = site.new.or(site.old).expect("a site has a side");
        (e.file.clone(), e.line, e.col)
    });
    let all_configs: BTreeSet<&str> = units.iter().flat_map(|list| list.iter()).map(|unit| unit.config.as_str()).collect();
    let mut out = String::new();
    for site in found {
        let any = site.new.or(site.old).expect("a site has a side");
        let side = usize::from(site.new.is_some());
        let at = site.at[side]
            .as_ref()
            .map_or_else(|| "no item".to_string(), std::string::ToString::to_string);
        let result = match (site.old, site.new) {
            (Some(old), Some(new)) if !not_known(old).is_empty() || !not_known(new).is_empty() => NOT_KNOWN_RESULT,
            (Some(old), Some(new)) if old.text == new.text => "expansion equal",
            (Some(_), Some(_)) => "expansion changed",
            (None, _) => "expansion added",
            _ => "expansion removed",
        };
        let configs = if site.configs.len() == all_configs.len() {
            String::new()
        } else {
            format!(" (in {})", site.configs.join(", "))
        };
        let call = shown(any);
        let _ = writeln!(
            out,
            "{call} at `{at}` ({}:{}{}): {result}{configs}",
            any.file,
            if side == 0 { "-" } else { "" },
            any.line
        );
        let uses: Vec<String> = any.uses.iter().map(|[name, def]| format!("`{name}!` ({def})")).collect();
        let _ = writeln!(
            out,
            "  definition: {}{}",
            definition_text(any),
            if uses.is_empty() {
                String::new()
            } else {
                format!("; uses: {}", uses.join(", "))
            }
        );
        // R66.11-1: a part that the driver cannot print shows its cause, with no unique word.
        let text_of = |expansion: Option<&Expansion>| expansion.map_or_default(|e| semilla_core::text::without_unique(&e.text));
        let lines: Vec<String> = match sides {
            Sides::Before => text_of(site.old).lines().map(|line| format!("  {line}")).collect(),
            Sides::After => text_of(site.new).lines().map(|line| format!("  {line}")).collect(),
            Sides::Both if result == "expansion equal" => text_of(site.new).lines().map(|line| format!("  {line}")).collect(),
            Sides::Both => {
                let mut lines = vec!["--- before".to_string(), "+++ after".to_string()];
                lines.extend(line_diff(&text_of(site.old), &text_of(site.new)));
                lines
            }
        };
        let total = lines.len();
        for line in lines.iter().take(if full { usize::MAX } else { EXPAND_LIMIT }) {
            let _ = writeln!(out, "  {line}");
        }
        if !full && total > EXPAND_LIMIT {
            // R76.1-1: the command of this output with `--full` (its step and its commit).
            let _ = writeln!(out, "  … {} more lines: {again} --full", total - EXPAND_LIMIT);
        }
    }
    Ok(out)
}

/// The result of a call whose expansion has a part that the driver cannot print (R66.11-1).
pub const NOT_KNOWN_RESULT: &str = "expansion not known";

/// The causes of the parts of the text of an expansion that the driver cannot print (R66.11-1).
/// A part of the text with the marks of the context (`placeless`) only stops R65.1-4: the text
/// itself is known, so its compare stays.
fn not_known(expansion: &Expansion) -> Vec<String> {
    semilla_core::text::unknown_causes(&expansion.text)
}

/// The place text of a call with no place in a file of the workspace (R63.9-3).
pub const NO_PLACE: &str = "no place: the tokens of the call are not in a file of the workspace";

/// The start of the text of a call whose expansion changes only by its context (R65.1-4).
pub const CONTEXT: &str = "only the context of the call changes";

/// R65.1-4 (R63.9-8 is one case of it): the text of a changed call whose definitions and input
/// are equal. Each token of an expansion comes from a definition of the chain, from the input
/// of the call, or from the context of the call (R65.1-1). The driver gives each expansion a
/// second text (`placeless`) with a mark for each token of the context, and the source and the
/// value of each mark (`context`). With equal identities of the definitions that no fact can
/// show (`ids`: a macro of another crate, a proc macro), an equal call text, and equal texts
/// with the marks, each difference is in a token of the context: the text names the source of
/// each mark whose value changes ("the line of the call", "the environment variable `X`",
/// "the file `data.txt`", "the output of the proc macro `Rows`"). The caller checks the
/// definitions of the workspace (no changed `macro_rules!` of the chain) and the input (no
/// fact with an edit in it). A number or a text that only looks like the line is not
/// evidence: a record with no mark never gives this text. `None` for each other pair.
#[must_use]
pub fn context_only(old: &Expansion, new: &Expansion) -> Option<String> {
    let (sources, data) = context_sources(old, new)?;
    let values = if data {
        format!("; {}", changed_text(&old.text, &new.text))
    } else {
        String::new()
    };
    Some(format!("{CONTEXT}: {}{values}", sources.join(", ")))
}

/// [R112.1-5] True if a changed call only moves: its expansion changes only by the context of
/// the call (R65.1-4), and each changed token of the context is the line or the column of the
/// call, not a value of a source of data.
#[must_use]
pub fn moves_only(old: &Expansion, new: &Expansion) -> bool {
    context_sources(old, new).is_some_and(|(_, data)| !data)
}

/// The sources of the changed tokens of the context of a call (R65.1-4), and true if one of
/// them is a source of data (a read file, an environment variable, the module path, the output
/// of a proc macro). `None` if the expansion changes by more than its context.
fn context_sources<'e>(old: &Expansion, new: &'e Expansion) -> Option<(Vec<&'e str>, bool)> {
    if old.text == new.text || old.call != new.call || old.ids != new.ids {
        return None;
    }
    if old.placeless.is_empty() || old.placeless != new.placeless || old.context.len() != new.context.len() {
        return None;
    }
    // R66.11-1: a part that the driver cannot print is never evidence.
    if [old, new]
        .iter()
        .any(|e| !not_known(e).is_empty() || !semilla_core::text::unknown_causes(&e.placeless).is_empty())
    {
        return None;
    }
    // The marks of the text are stable (the maker and the text of its call); the source of a
    // mark comes from a compare of its value with the place, so it is the source of the new side.
    let mut sources: Vec<&str> = Vec::new();
    for ([_, before], [source, after]) in old.context.iter().zip(&new.context) {
        if before != after && !sources.contains(&source.as_str()) {
            sources.push(source);
        }
    }
    // The numbers are in the diff of the call: the text is the same for each such call, so the
    // calls of one macro fold into one line.
    if sources.is_empty() {
        return None;
    }
    // A source of data (a read file, an environment variable, the module path, the output of a
    // proc macro) gives a new value to the code: the text shows it. A source of the place (the
    // line, the column) only moves the call, and its value is in the diff.
    let data = sources.iter().any(|source| {
        [
            "the file `",
            "the environment variable `",
            "the module path",
            "the output of the proc macro",
        ]
        .iter()
        .any(|kind| source.starts_with(kind))
    });
    Some((sources, data))
}

/// R63.9-8: the changed part of two texts on one line: the text between the equal start and
/// the equal end: "changed code `39u32` → `41u32`". A part over the budget shows its changed
/// tokens (R71.1-1).
#[must_use]
pub fn changed_text(old: &str, new: &str) -> String {
    let a: Vec<char> = one_line(old).chars().collect();
    let b: Vec<char> = one_line(new).chars().collect();
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    // Start and end at a word boundary, so a token is not cut.
    let word = |c: &char| c.is_alphanumeric() || *c == '_';
    let mut from = start;
    while from > 0 && (word(&a[from - 1]) || word(&b[from - 1])) {
        from -= 1;
    }
    let (mut to_a, mut to_b) = (a.len() - end, b.len() - end);
    while to_a < a.len() && to_b < b.len() && (word(&a[to_a]) || word(&b[to_b])) && a[to_a] == b[to_b] {
        to_a += 1;
        to_b += 1;
    }
    // R71.1-1: the changed part shows in full under the budget (before batch 11c: a cut at 80
    // characters with no command); over the budget, its changed tokens.
    let (old_part, new_part) = (
        a[from..to_a].iter().collect::<String>().trim().to_string(),
        b[from..to_b].iter().collect::<String>().trim().to_string(),
    );
    match semilla_core::budget::pair(&old_part, &new_part, None, false) {
        Some(semilla_core::budget::Form::Line(text)) => format!("changed code {text}"),
        _ => format!("changed code `{old_part}` → `{new_part}`"),
    }
}

/// The text of a call for a line: `fee!(v)`, derive `PartialEq`, or the call and the call in a
/// file that makes it (R63.9-3): `make!{@inner …}` from `sum!(1, 2)`.
fn shown(expansion: &Expansion) -> String {
    if expansion.kind == "derive" {
        return format!("derive `{}`", expansion.name);
    }
    if expansion.via.is_empty() {
        return format!("`{}`", expansion.call);
    }
    format!("`{}` from `{}`", expansion.call, expansion.via)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expansion(form: &str, text: &str) -> Expansion {
        Expansion {
            name: "m".into(),
            kind: "bang".into(),
            def: "src/lib.rs:1".into(),
            form: form.into(),
            text: text.into(),
            ..Default::default()
        }
    }

    #[test]
    fn the_line_diff_has_each_line_of_the_two_texts() {
        let diff = line_diff("a\nb\nc", "a\nx\nc");
        assert_eq!(diff, vec!["  a", "- b", "+ x", "  c"]);
    }

    fn unit(target: &str, root: &str, calls: &[(&str, usize, &str)]) -> ExpansionUnit {
        let list = calls
            .iter()
            .map(|(file, line, text)| Expansion {
                file: file.to_string(),
                line: *line,
                ..expansion("expr", text)
            })
            .collect();
        ExpansionUnit {
            config: "dev".into(),
            target: target.into(),
            package: "shop".into(),
            root: root.into(),
            cfg: Vec::new(),
            list,
            names: None,
            front: None,
            macros: None,
            doc_tests: None,
        }
    }

    // rule+ R72.1-1
    // rule- R72.1-1
    #[test]
    fn a_unit_pairs_with_the_unit_of_its_root_file() {
        // A test and a bench with one name and one kind: the order of the files changes, and a
        // new bench comes. Each unit pairs with the unit of its root file.
        let old = vec![
            unit("load.test.aaaa", "benches/load.rs", &[("benches/load.rs", 5, "1")]),
            unit("load.test.bbbb", "tests/load.rs", &[("tests/load.rs", 5, "2")]),
        ];
        let new = vec![
            unit("load.test.cccc", "tests/load.rs", &[("tests/load.rs", 5, "2")]),
            unit("extra.test.dddd", "benches/extra.rs", &[]),
            unit("load.test.eeee", "benches/load.rs", &[("benches/load.rs", 5, "1")]),
        ];
        assert_eq!(unit_pairs(&old, &new), vec![(Some(1), Some(0)), (None, Some(1)), (Some(0), Some(2))]);
        // The negative case: a unit with a different root file is not the same target, and an
        // old unit with no pair is in the list alone (its calls are removed).
        assert!(!old[0].same_target(&new[0]));
        assert_eq!(unit_pairs(&old, &new[..1]), vec![(Some(1), Some(0)), (Some(0), None)]);
        // A moved root file: the one unit of the same crate name and kind whose root file is not
        // in the new tree.
        let moved = vec![unit("load.test.ffff", "tests/load/main.rs", &[])];
        assert_eq!(unit_pairs(&old[1..], &moved), vec![(Some(0), Some(0))]);
        // Two units of one target (a crate that the build compiles two times): the unit with the
        // most calls with the same place and text.
        let twice = vec![
            unit("load.lib.1", "src/lib.rs", &[("src/lib.rs", 1, "a")]),
            unit("load.lib.2", "src/lib.rs", &[("src/lib.rs", 1, "b")]),
        ];
        let again = vec![
            unit("load.lib.3", "src/lib.rs", &[("src/lib.rs", 1, "b")]),
            unit("load.lib.4", "src/lib.rs", &[("src/lib.rs", 1, "a")]),
        ];
        assert_eq!(unit_pairs(&twice, &again), vec![(Some(1), Some(0)), (Some(0), Some(1))]);
    }

    // rule+ R72.1-1
    // rule- R72.1-1
    #[test]
    fn a_target_with_a_new_name_pairs_by_its_root_file_and_its_calls() {
        // A binary target gets a new name: the same root file and the same calls.
        let old = vec![unit("tool.bin.aaaa", "src/main.rs", &[("src/main.rs", 2, "a"), ("src/main.rs", 3, "b")])];
        let new = vec![unit(
            "toolbox.bin.bbbb",
            "src/main.rs",
            &[("src/main.rs", 2, "a"), ("src/main.rs", 3, "b")],
        )];
        assert_eq!(unit_pairs(&old, &new), vec![(Some(0), Some(0))]);
        // A removed target and a new target with a different root file and other calls: no pair.
        let other = vec![unit("other.bin.cccc", "src/bin/other.rs", &[("src/bin/other.rs", 9, "z")])];
        assert_eq!(unit_pairs(&old, &other), vec![(None, Some(0)), (Some(0), None)]);
    }

    // rule+ R72.1-1
    // rule- R72.1-1
    #[test]
    fn a_call_is_identified_by_the_definition_of_its_macro() {
        let call = |name: &str, def: &str, ids: &[&str]| Expansion {
            name: name.into(),
            def: def.into(),
            ids: ids.iter().map(std::string::ToString::to_string).collect(),
            ..Default::default()
        };
        // `format!` and `alloc::format!`: one definition of the compiler.
        let a = call("format", "crate alloc", &["format: macro of crate alloc (definition 749bf28f6f9814cd)"]);
        let b = call(
            "alloc::format",
            "crate alloc",
            &["alloc::format: macro of crate alloc (definition 749bf28f6f9814cd)"],
        );
        assert_eq!(macro_identity(&a), macro_identity(&b));
        // A different macro of the same crate is a different identity.
        let c = call("vec", "crate alloc", &["vec: macro of crate alloc (definition 13b1c1d7b0b0b0b0)"]);
        assert_ne!(macro_identity(&a), macro_identity(&c));
        // A macro of the workspace: the file of the definition and the last name, not the line.
        assert_eq!(
            macro_identity(&call("table", "src/lib.rs:1", &[])),
            macro_identity(&call("crate::table", "src/lib.rs:7", &[]))
        );
        assert_ne!(
            macro_identity(&call("table", "src/lib.rs:1", &[])),
            macro_identity(&call("table", "src/other.rs:1", &[]))
        );
    }

    // rule+ R63.9-8
    // rule- R63.9-8
    // rule+ R65.1-4
    // rule- R65.1-4
    #[test]
    fn a_call_that_only_changes_by_its_context_has_one_text_and_a_file_fact_gives_the_changed_text() {
        let at = |line: usize, text: &str, placeless: &str, value: &str| Expansion {
            file: "src/lib.rs".into(),
            line,
            col: 4,
            call: "m!()".into(),
            placeless: placeless.into(),
            context: if placeless.is_empty() {
                Vec::new()
            } else {
                vec![["the line of the call".into(), value.into()]]
            },
            ..expansion("stmts", text)
        };
        // The driver marks the literal of `line!()` with its source and its value.
        let mark = "(1, \"\u{0}the line of the call\u{0}\")";
        assert_eq!(
            context_only(&at(16, "(1, 16u32)", mark, "16u32"), &at(18, "(1, 18u32)", mark, "18u32")).as_deref(),
            Some("only the context of the call changes: the line of the call")
        );
        // A value of `env!` and of `module_path!()`: the source names the variable.
        let env = |value: &str| Expansion {
            call: "m!()".into(),
            placeless: "\"\u{0}the environment variable `CARGO_PKG_DESCRIPTION` (`env!(\"CARGO_PKG_DESCRIPTION\")`)\u{0}\"".into(),
            context: vec![[
                "the environment variable `CARGO_PKG_DESCRIPTION` (`env!(\"CARGO_PKG_DESCRIPTION\")`)".into(),
                value.into(),
            ]],
            ..expansion("expr", value)
        };
        assert_eq!(
            context_only(&env("\"a\""), &env("\"b\"")).as_deref(),
            Some(
                "only the context of the call changes: the environment variable `CARGO_PKG_DESCRIPTION` (`env!(\"CARGO_PKG_DESCRIPTION\")`); changed code `a` → `b`"
            )
        );
        // The negative cases: a different change with the move, a changed literal that only
        // looks like the line (`5u32` → `6u32`, `"src/lib.rs:5"` → `"src/lib.rs:6"`, no mark of
        // the driver), a different call text, a call that does not move, a changed identity of
        // a definition of another crate, and a mark with a different source.
        assert_eq!(
            context_only(
                &at(16, "(1, 16u32)", mark, "16u32"),
                &at(18, "(2, 18u32)", "(2, \"\u{0}the line of the call\u{0}\")", "18u32")
            ),
            None
        );
        assert_eq!(context_only(&at(5, "5u32", "", ""), &at(6, "6u32", "", "")), None);
        assert_eq!(context_only(&at(5, "\"src/lib.rs:5\"", "", ""), &at(6, "\"src/lib.rs:6\"", "", "")), None);
        let mut other = at(18, "(1, 18u32)", mark, "18u32");
        other.call = "m!(x)".into();
        assert_eq!(context_only(&at(16, "(1, 16u32)", mark, "16u32"), &other), None);
        assert_eq!(
            context_only(&at(16, "(1, 16u32)", mark, "16u32"), &at(16, "(1, 16u32)", mark, "16u32")),
            None
        );
        let (mut a, mut b) = (at(16, "(1, 16u32)", mark, "16u32"), at(18, "(1, 18u32)", mark, "18u32"));
        a.ids = vec!["here: macro of crate depot 1".into()];
        b.ids = vec!["here: macro of crate depot 2".into()];
        assert_eq!(context_only(&a, &b), None);
        // A mark of another maker (the text of a changed call) is a different text with marks.
        let c = at(18, "(1, 18u32)", "(1, \"\u{0}made by `other!()`\u{0}\")", "18u32");
        assert_eq!(context_only(&at(16, "(1, 16u32)", mark, "16u32"), &c), None);
        // The changed text of two texts, at word bounds.
        assert_eq!(
            changed_text("let a = f(39u32, x);", "let a = f(41u32, x);"),
            "changed code `39u32` → `41u32`"
        );
        assert_eq!(changed_text("value_one + 1", "value_two + 1"), "changed code `value_one` → `value_two`");
    }

    // R66.11-1: a text with a part that the driver cannot print gives its cause, and it is never
    // evidence of a change of the context only (R65.1-4). The negative case: a known text with
    // known marks gives the text of R65.1-4 as before.
    // rule+ R66.11-1
    // rule- R66.11-1
    #[test]
    fn a_text_that_the_driver_cannot_print_is_never_evidence() {
        let at = |line: usize, text: &str, placeless: &str| Expansion {
            file: "src/lib.rs".into(),
            line,
            call: "m!()".into(),
            placeless: placeless.into(),
            context: vec![["the line of the call".into(), format!("{line}u32")]],
            ..expansion("stmts", text)
        };
        let mark = "(1, \"\u{0}the line of the call\u{0}\")";
        let unknown = |n: u32| format!("not known: the printer of the compiler cannot print an `else` that is not a block (unknown_print#9.{n}.1)");
        assert_eq!(
            context_only(&at(16, "(1, 16u32)", mark), &at(18, "(1, 18u32)", mark)).as_deref(),
            Some("only the context of the call changes: the line of the call")
        );
        assert_eq!(context_only(&at(16, "(1, 16u32)", &unknown(1)), &at(18, "(1, 18u32)", &unknown(2))), None);
        assert_eq!(context_only(&at(16, &unknown(3), mark), &at(18, &unknown(4), mark)), None);
        assert_eq!(
            not_known(&at(16, &format!("impl A {{ {} }}", unknown(5)), mark)),
            vec!["the printer of the compiler cannot print an `else` that is not a block".to_string()]
        );
        assert_eq!(not_known(&at(16, "(1, 16u32)", &unknown(6))), [] as [std::string::String; 0]);
    }
}
