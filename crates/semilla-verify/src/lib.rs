//! The Semilla verifier.
//!
//! The verifier checks each step against its two snapshots. A tree intent mapping supplies
//! the source pairs; compiler records supply body identities, compiled comparisons, macro
//! results, and possible causes of indirect differences. The check assigns compiled
//! differences to the statements or reports a mismatch in the map.
//!
//! [`BodyOracle`] supplies the body comparisons. The change set check also checks the group rules. The result is accepted or rejected,
//! with diagnostics; it has no score.

mod causes;
pub mod cfgcond;
pub mod checks;
mod comments;
mod comparefacts;
mod corecalls;
mod corecheck;
mod corecompile;
mod corefacts;
mod corefinish;
mod coreunicode;
pub mod diffmap;
pub mod equiv;
pub mod expand;
pub mod facts;
pub mod files;
pub mod flow;
pub mod flowalign;
pub mod flowmap;
mod followers;
pub mod hints;
pub mod identity;
pub mod inputs;
pub mod itempairs;
mod joint;
pub mod links;
pub mod macros;
mod mapcheck;
pub mod mirmap;
mod moves;
mod num;
mod opaque;
pub mod owners;
mod records;
pub mod transforms;
pub use opaque::{KNOWN_TRAITS, KnownTrait};
mod srcconfig;
mod uncompiled;
pub use uncompiled::{print_cfg_atoms, target_hidden};
mod positions;
mod treespot;

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Category, ChangeSet, Compare, Report, Step, StepFacts, StepReport};
use semilla_report::{Options, organize};

use semilla_syntax::Workspace;

/// The MIR status of one body (design section 8.2).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum BodyStatus {
    /// Equal at a normal form level (`n0` through `n3`). `proof` names any substitutions.
    Equal {
        level: String,
        proof: Vec<String>,
    },
    /// Different at every level.
    Different {
        cfg_changed: bool,
    },
    BeforeOnly,
    AfterOnly,
}

/// The comparison of one MIR body between the two snapshots of a step.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BodyComparison {
    /// The MIR def path (after the renames), for example `demo::cart::Cart::total`.
    pub name: String,
    /// The file and the first line of the body on the "after" side (else the "before" side).
    pub span: Option<(String, usize)>,
    pub status: BodyStatus,
    /// The uses of the build configuration in the body, on the two sides: the text of each
    /// macro call that reads it (`cfg!(debug_assertions)`).
    pub config: Vec<String>,
    /// The checked configurations in which the body is not equal, if the body is equal in a
    /// different checked configuration (batch 5s, A5). The list is empty in each other case.
    pub differs_in: Vec<String>,
    /// The checked configurations in which the body is equal, if `differs_in` is not empty
    /// (batch 5u, part A).
    pub equal_in: Vec<String>,
    /// The causes of a proof that Semilla removed (batch 5u): the body is equal in the MIR of
    /// each checked configuration, its text has an edit, and the body depends on a build
    /// condition that Semilla did not check. An entry has the form of an entry of `config`.
    /// The list is the data of a note. It has no part in a decision.
    pub stopped: Vec<String>,
    /// The byte range of the body in the file of `span`, in the file as written (design 40.2).
    /// `None` for a body from a macro expansion and for an old record.
    pub range: Option<(usize, usize)>,
    /// [R139-1] [R139-2] The places of the body from the records of the driver: the lines of its
    /// definition on each side where it is, and, for a body from a macro expansion, the lines of
    /// the outermost macro call. Empty: no record gives a place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<semilla_core::places::Lines>,
    /// [R147-4] For a body that a macro call makes: the outermost macro call on each side where
    /// the body is, from the records of the driver. Empty: no macro call makes the body.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<semilla_core::causes::CallPlace>,
    /// [R141-1] The pairs of the definitions that the old body names: each entry `OLD → NEW` of
    /// the rename map of the compare whose old path is in the MIR text of the old body.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// The MIR elements that differ, for a body that is `Different` (design 40.3). `None`: no
    /// element data, and each edit of the body keeps the rule of design 38 (the doubt rule).
    pub elements: Option<MirDiff>,
    /// The control flow graphs of the body on the two sides, for each checked configuration
    /// and each pair of targets (design 60). Empty: no graph data.
    pub graphs: Vec<flow::GraphPair>,
}

/// A source range of a MIR element: the file and the byte range in the file as written.
pub type MirPlace = (String, usize, usize);

/// One MIR element that differs (design 40.3).
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct MirElement {
    /// The range of the tokens of the element. `None`: no source range.
    pub tokens: Option<MirPlace>,
    /// The range of the outermost macro call, for an element from a macro expansion.
    pub call: Option<MirPlace>,
    /// For a `switchInt` terminator: the count of its targets.
    pub targets: Option<usize>,
    /// True for `return` and for a call that does not return.
    pub exit: bool,
    /// True for `goto`, `return`, `resume`, `unreachable`, and `drop`: the glue of the blocks
    /// (design 40.3).
    pub glue: bool,
    /// True for `goto`, `return`, `resume`, and `unreachable`: a jump with no value.
    pub jump: bool,
    /// The symbols that the element names (design 44).
    pub symbols: Vec<Sym>,
    /// [R120.8-1] The structs, the enums, and the unions whose values the element holds (a move,
    /// a copy, a drop, the value of a call). `None`: the record has no list of the held types.
    pub holds: Option<Vec<Sym>>,
    /// The sources of the difference of the element (design 45): one group for each changed
    /// local and each changed cleanup block that the difference needs.
    pub sources: Vec<MirGroup>,
}

/// A group of sources of a MIR element (design 45): a changed local or a changed cleanup block.
/// The element has a cause only if each group that does not follow it has one; with no such
/// group, one group that follows it (the local that it writes, a temporary that it reads)
/// needs one.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct MirGroup {
    pub follows: bool,
    pub sources: Vec<MirSource>,
}

/// A source of the difference of a MIR element (design 45). The side is 0 (old) or 1 (new).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum MirSource {
    /// A declaration range of a changed local: the edits at this place.
    Declaration(usize, MirPlace),
    /// A changed element of the same body, by its tokens and its macro call: its causes.
    Element(usize, Option<MirPlace>, Option<MirPlace>),
}

/// A symbol that a MIR element or a definition names (design 44): the def path, and the place
/// of the definition in a file of the workspace (the file and the byte range).
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct Sym {
    pub path: String,
    pub place: Option<MirPlace>,
}

/// The definitions of one side of a step (design 44), by the def path of each definition.
pub type DefMap = BTreeMap<String, Def>;

/// A definition of a record (design 44): its place, and the symbols that it names with the
/// flags of the driver (its module `symbols`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Def {
    pub place: Option<MirPlace>,
    pub named: Vec<(Sym, u8)>,
}

/// The MIR elements that differ in a changed body, in each checked configuration together.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MirDiff {
    pub old: Vec<MirElement>,
    pub new: Vec<MirElement>,
    /// A part of the MIR text that is not an element differs (the signature line).
    pub other: bool,
    /// The token ranges of the aligned element pairs (old, new), for the MIR check of the
    /// statement map (design 41.8).
    pub pairs: Vec<(MirPlace, MirPlace)>,
    /// True if a record of the body has no symbol data (design 44). Then the body keeps the
    /// rules of the evidence of design 40.3.
    pub no_symbols: bool,
    /// The symbol of the function of the body on each side (0: old, 1: new): the signature line
    /// (`other`) names it (design 44).
    pub own: Vec<(usize, Sym)>,
    /// True for a body that rustc evaluates at compile time: a constant or a static (design 44).
    pub evaluated: bool,
    /// [R90.1-1] The token ranges of the pairs of elements that differ (old, new), inside one
    /// aligned region (design 90). An element that differs and is in no pair is new or
    /// removed code.
    pub changed: Vec<(MirPlace, MirPlace)>,
    /// [R94.1-1] [R94.2-1] The checks of the candidates of an extract or an inline of the body
    /// pair (design 94).
    pub transforms: Vec<MirTransform>,
    /// [R94.4-2] The new order of the same parts of the body pair, when the change is only a new
    /// order (design 94).
    pub reorder: Option<MirReorder>,
    /// [R151-2] The position digest of the driver that the two compiled texts share, when they
    /// differ only in values that the compiler takes from the place of the code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub positions: Option<String>,
    /// [R97.2-1] The element table of the body pair (design 97): the two texts, the ranges, the
    /// pairs of the alignment, and the map of the locals. `None`: no table (more than one
    /// checked configuration with different texts, or no element data). The stored form of the
    /// result has it (R93.1-1); the output form does not.
    #[serde(
        default,
        skip_serializing_if = "semilla_core::stored::output_only",
        serialize_with = "shared_table::serialize",
        deserialize_with = "shared_table::deserialize"
    )]
    pub table: Option<std::sync::Arc<MirTable>>,
    /// [R98.1-2] Each distinct element table of the targets and the checked configurations of the
    /// body pair (design 98): each pair of graphs takes the table that fits it, also when two
    /// configurations give two tables (then `table` is `None`). The stored form has them, as
    /// `table`.
    #[serde(
        default,
        skip_serializing_if = "graph_tables_skip",
        serialize_with = "shared_tables::serialize",
        deserialize_with = "shared_tables::deserialize"
    )]
    pub graph_tables: Vec<std::sync::Arc<MirTable>>,
}

impl MirDiff {
    /// [R139-3] The def paths of the symbols that the changed elements of the two sides name.
    pub(crate) fn symbol_paths(&self) -> impl Iterator<Item = &str> {
        self.old
            .iter()
            .chain(&self.new)
            .flat_map(|element| element.symbols.iter().map(|symbol| symbol.path.as_str()))
    }
}

/// True if the list of the tables of the graph compare is not in the serde form: the output form,
/// or an empty list.
fn graph_tables_skip(list: &[std::sync::Arc<MirTable>]) -> bool {
    list.is_empty() || semilla_core::stored::output_only(&())
}

/// [R98.1-2] The serde form of a list of shared tables: the values of the tables.
mod shared_tables {
    use super::MirTable;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(crate) fn serialize<S: Serializer>(value: &[std::sync::Arc<MirTable>], writer: S) -> Result<S::Ok, S::Error> {
        value.iter().map(std::convert::AsRef::as_ref).collect::<Vec<_>>().serialize(writer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(reader: D) -> Result<Vec<std::sync::Arc<MirTable>>, D::Error> {
        Ok(Vec::<MirTable>::deserialize(reader)?.into_iter().map(std::sync::Arc::new).collect())
    }
}

/// [R97.2-1] The serde form of a shared table: the value of the table.
mod shared_table {
    use super::MirTable;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    // `serialize_with` passes the field by reference.
    #[allow(clippy::ref_option)]
    pub(crate) fn serialize<S: Serializer>(value: &Option<std::sync::Arc<MirTable>>, writer: S) -> Result<S::Ok, S::Error> {
        value.as_deref().serialize(writer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(reader: D) -> Result<Option<std::sync::Arc<MirTable>>, D::Error> {
        Ok(Option::<MirTable>::deserialize(reader)?.map(std::sync::Arc::new))
    }
}

/// [R97.2-1] The element table of a changed body pair (design 97), from the element compare of
/// design 90. The checks of `#[rewrite]` (the sites) and of the repeated edits read it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MirTable {
    /// The canonical MIR text of each side (0: old, 1: new).
    pub texts: [String; 2],
    /// The range of each element of each side in the order of the text: the tokens and the
    /// outermost macro call.
    pub ranges: [Vec<(Option<MirPlace>, Option<MirPlace>)>; 2],
    /// The pairs of the alignment: old index, new index, and true for an equal pair.
    pub pairs: Vec<(usize, usize, bool)>,
    /// The map of the locals (old, new).
    pub locals: Vec<(usize, usize)>,
    /// The kind and the first declaration place of each local of each side (design 45).
    pub decls: [Vec<(i64, Option<MirPlace>)>; 2],
    /// True for each element of each side with an equal partner.
    pub same: [Vec<bool>; 2],
    /// [R100.1-1] The pairs of two equal elements in two regions (old index, new index): an
    /// element that moves across an anchor (design 100). Each one is also a pair of `pairs`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<(usize, usize)>,
}

/// [R94.1-1] [R94.2-1] The check of one candidate of an extract or an inline (design 94): the
/// MIR of a callee put in at its call, then the alignment with the other version of the body.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
// Each bool is a key of the stored record and of the JSON output.
#[allow(clippy::struct_excessive_bools)]
pub struct MirTransform {
    /// True for an inline (the old body calls the callee), false for an extract.
    pub inline: bool,
    /// The def path of the callee.
    pub callee: String,
    /// The place of the call: in the new body (an extract) or in the old body (an inline).
    pub call: Option<MirPlace>,
    /// [R94.5-1] Why the callee cannot go in at the call.
    pub refused: Option<String>,
    /// True if the check holds (R94.1-1).
    pub holds: bool,
    /// [R94.1-3] True for a tie with a different candidate of the same region.
    pub tie: bool,
    /// The count of the element places of the other side that the check explains.
    pub explained: usize,
    /// The places of the elements of the callee, and how many are equal after the check.
    pub callee_places: usize,
    pub callee_equal: usize,
    /// The places of the other side that the check explains.
    pub region: Vec<MirPlace>,
    /// The token places of the elements of the callee in the text with the callee.
    pub callee_at: Vec<MirPlace>,
    /// The elements that differ after the check: old (0) and new (1).
    pub left: [Vec<MirElement>; 2],
    /// True if nothing differs after the check.
    pub equal: bool,
    /// [R95.3-1] [R95.4-1] [R95.5-1] [R95.5-2] [R95.6-1] The rules of design 95 that the check
    /// used, the most specific first, each with a short text.
    pub via: Vec<(String, String)>,
}

/// [R94.4-2] A new order of the same parts of a body pair (design 94).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MirReorder {
    /// The count of the pairs of elements whose order changes.
    pub flips: usize,
    /// [R94.4-3] The pairs whose order changes and that depend on each other (the old places),
    /// with the cause.
    pub dependent: Vec<(Option<MirPlace>, Option<MirPlace>, String)>,
    /// The old places of the elements whose order changes.
    pub moved: Vec<MirPlace>,
    /// [R95.1-1] The places of the elements that are not a part of the new order (old 0, new 1):
    /// the real edits of the body. Empty: the change is only a new order.
    pub residue: [Vec<MirPlace>; 2],
    /// [R95.2-1] The count of the calls of the moved parts whose effect summary has no effect.
    pub pure_calls: usize,
}

/// One compile unit of a checked build, from the record of the compiler (batch 5t, part A).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Unit {
    /// The name of the unit. Each body record of the unit has it as its target.
    pub target: String,
    /// The folder of the package (relative to the workspace root).
    pub package: String,
    /// Each true `cfg` name (`unix`) and each true pair (`feature="std"`).
    pub cfg: BTreeSet<String>,
    /// Each source file that the unit reads (relative to the workspace root).
    pub files: BTreeSet<String>,
    /// The root file of the crate of the unit. Two units with one root are one crate in two
    /// builds, for example a library and its test build.
    pub root: String,
}

/// The true settings of one checked build configuration, by the compiler (batch 5s, B2;
/// batch 5t, part A).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ConfigTruth {
    /// The name of the configuration, for example `release, all features`.
    pub name: String,
    /// Each compile unit of the build.
    pub units: Vec<Unit>,
    /// False if a record file of the build has no unit record. Then no condition is covered.
    pub known: bool,
}

/// [R85.4-1] A configuration that the list of a step does not check (design 85): its name, the
/// command line option that checks it, and the units that the configuration would have in the
/// two trees. The units are a prediction from the checked units and the feature tables of the
/// manifests: the feature atoms and `debug_assertions` follow the configuration. A prediction
/// is never a part of a result: it only names an option in a line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OtherConfig {
    pub name: String,
    pub option: String,
    pub truths: [ConfigTruth; 2],
    /// The root files of the targets that the configuration builds and the checked list does
    /// not build (the `required-features` of the manifest), of the two trees.
    pub roots: [BTreeSet<String>; 2],
    /// [R85.4-4] The feature state of each package of the configuration, by the folder of the
    /// package (the features of the selection and each entry that they name in the feature
    /// tables: `dep:x`, `x/y`), in the two trees.
    pub states: [BTreeMap<String, BTreeSet<String>>; 2],
}

/// [R85.4-4] The data of the manifests for the parts of a change that only a configuration can
/// show (design 85): the dependencies of each package folder (the name, true if it is optional),
/// and the feature state of the checked configurations, in the two trees.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatureTable {
    pub dependencies: [BTreeMap<String, BTreeMap<String, bool>>; 2],
    pub checked: [BTreeMap<String, BTreeSet<String>>; 2],
}

/// The MIR facts of one body after a step: the calls that can carry a change to the body.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyFacts {
    pub name: String,
    pub span: Option<(String, usize)>,
    /// The def paths of the local functions that the body calls.
    pub callees: Vec<String>,
    /// True if the signature line of the MIR text is different on the two sides of the step
    /// (batch 5n, A1). The MIR signature shows the type behind an `impl Trait` return type, so a
    /// change of that type changes the MIR of each caller.
    pub signature_changed: bool,
}

/// The MIR facts of one item (all its bodies, with its closures).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemFacts {
    /// The items that the bodies call.
    pub callees: Vec<String>,
    /// True if the MIR signature of the item (not of a closure in it) changed in the step.
    pub signature_changed: bool,
}

const CORE_LINKS: &str = "the facts of the core check: the links of the changed expansions";
const CORE_OWNERS: &str = "the facts of the core check: the owners of the bodies";
const CORE_MIR_FACTS: &str = "the facts of the core check: the MIR facts of the bodies";
const CORE_OTHERS: &str = "the facts of the core check: the other configurations";

/// [R89.1-1] The kind of an entry of a [`PhaseStore`] (design 89).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhaseKind {
    /// A construction of the opaque inputs of two trees, with the answers of the rule of the
    /// build configuration that it read (`joint::OpaqueBases`).
    Opaque,
    /// [R127-7] The outcome of the compare of the expanded code of a step (`macros::Outcome`).
    Macros,
}

/// [R89.5-1] The counts of the stored kind of design 89 in the timing line of the new work of a
/// command: the constructions of the opaque inputs from the store, and those computed.
pub const OPAQUE_FROM_STORE: &str = "opaque inputs from the store";
pub const OPAQUE_COMPUTED: &str = "opaque inputs computed";

/// [R89.1-1] The store of the result of a phase by the digest of its inputs (design 89). The
/// app keeps the entries in the database of the store; a check with no store computes each
/// result.
pub trait PhaseStore: Send + Sync {
    /// The key of the inputs: a digest of their bytes and the identity of the program that
    /// computes the result.
    fn key(&self, kind: PhaseKind, inputs: &[&[u8]]) -> String;
    /// The payload of the entry of a kind with this key, or `None`.
    fn get(&self, kind: PhaseKind, key: &str) -> Option<Vec<u8>>;
    /// Writes one entry (one transaction). A failed write only costs time.
    fn put(&self, kind: PhaseKind, key: &str, payload: Vec<u8>);
}

/// The store of an oracle with no store: it has no value, so no call reaches its methods.
pub enum NoStore {}

impl PhaseStore for NoStore {
    fn key(&self, _: PhaseKind, _: &[&[u8]]) -> String {
        match *self {}
    }

    fn get(&self, _: PhaseKind, _: &str) -> Option<Vec<u8>> {
        match *self {}
    }

    fn put(&self, _: PhaseKind, _: &str, _: Vec<u8>) {
        match *self {}
    }
}

/// [R147-1] The map of the tree intent file of a step: each pair (the kept ones too) and the
/// origin of each token of the new tree.
pub type TreeMapData = (
    std::sync::Arc<Vec<semilla_core::places::PairPlaces>>,
    std::sync::Arc<semilla_core::treeorigins::TokenOrigins>,
);

pub trait BodyOracle {
    /// The store of the phase results (R6: the seam between the check and the store of the app).
    type Store: PhaseStore;

    /// [R89.1-1] The store of the phase results of the check of a step (design 89), or `None`.
    /// [R91.4-1] The store knows the pair of trees of the step: a stored construction has the
    /// pair in its key, so the clean can find the constructions of the pairs that no stored
    /// step has.
    fn phase_store(&self, _step: &Step) -> Option<std::sync::Arc<Self::Store>> {
        None
    }

    /// [R127-7] The store of the outcome of the compare of the expanded code of a step: the
    /// store of the oracle that gives the records of the expanded code ([`BodyOracle::macro_units`]).
    fn macro_store(&self, step: &Step) -> Option<std::sync::Arc<Self::Store>> {
        self.phase_store(step)
    }

    /// Compares all bodies of the two snapshots of a step.
    ///
    /// `renames` maps item paths (before to after) of the pairs of the
    /// tree intent file.
    ///
    /// # Errors
    /// Returns an error when the oracle cannot get the bodies of a snapshot.
    fn compare(&self, step: &Step, renames: &BTreeMap<String, String>) -> anyhow::Result<Vec<BodyComparison>>;

    /// `compare` with the opaque inputs of the source text (batch 5l). An oracle with normal
    /// forms that look into a different body must ask `opaque` first.
    ///
    /// # Errors
    /// Returns an error when the oracle cannot get the bodies of a snapshot.
    fn compare_with(
        &self,
        step: &Step,
        renames: &BTreeMap<String, String>,
        _opaque: &(impl OpaqueInputs + ?Sized),
    ) -> anyhow::Result<Vec<BodyComparison>> {
        self.compare(step, renames)
    }

    /// The changed files of the step that are build code by the dependency graph (design 28): a
    /// file of a host package (a proc macro crate, or a crate that a proc macro crate or a build
    /// script uses). Each entry is the path and the cause. The syntax does not show this role.
    fn build_code_files(&self, _step: &Step) -> Vec<(String, String)> {
        Vec::new()
    }

    /// The checked configurations of the tree before the step and of the tree after it (batch
    /// 5s), with the features and the profile of each package. Empty: no body check.
    ///
    /// # Errors
    /// Returns an error when the oracle cannot read the configurations.
    fn truths(&self, _step: &Step) -> anyhow::Result<[Vec<ConfigTruth>; 2]> {
        Ok(Default::default())
    }

    /// [R96.3-1] A guess of [`BodyOracle::truths`] while the builds of the step run (design 96):
    /// the truths of the tree before the step on the two sides. The check makes the opaque
    /// inputs with the guess, and uses them only if each answer of the rule is the same with
    /// the true configurations (R61.15-2). `None`: no guess (no build runs).
    fn truths_guess(&self, _step: &Step) -> Option<[Vec<ConfigTruth>; 2]> {
        None
    }

    /// The definitions of the workspace before the step and after it (design 44): each
    /// definition with the symbols that it names. Empty: no data.
    ///
    /// # Errors
    /// Returns an error when the oracle cannot read the definitions.
    fn defs(&self, _step: &Step) -> anyhow::Result<[DefMap; 2]> {
        Ok(Default::default())
    }

    /// The MIR facts of the bodies after a step. `None` when the MIR is not available (phase 1).
    ///
    /// # Errors
    /// Returns an error when the oracle cannot read the MIR facts.
    fn facts(&self, _step: &Step) -> anyhow::Result<Option<Vec<BodyFacts>>> {
        Ok(None)
    }

    /// Sets the feature selections that the oracle adds to the checked configurations of a
    /// step (batch 5u, part C). The list replaces the list of an earlier call. Each later
    /// call for the step uses the configurations of the list also. False: the oracle adds no
    /// configuration.
    ///
    /// # Errors
    /// Returns an error when the oracle cannot keep the selections.
    fn set_selections(&self, _step: &Step, _selections: &[Selection]) -> anyhow::Result<bool> {
        Ok(false)
    }

    /// [R85.4-1] True if the list of the build configurations of the step is the full list of
    /// design 8.12 (design 85). Then no line names an option that checks more.
    fn full_list(&self, _step: &Step) -> bool {
        true
    }

    /// [R85.4-1] The configurations that the list of the step does not check, each with its
    /// option and its predicted units. Empty with the full list.
    fn other_configs(&self, _step: &Step) -> Vec<OtherConfig> {
        Vec::new()
    }

    /// [R85.4-4] The dependencies and the feature state of the checked configurations, from the
    /// manifests. `None`: no data (the full list, or no manifest that cargo can read).
    fn feature_table(&self, _step: &Step) -> Option<FeatureTable> {
        None
    }

    /// The equivalence check of two versions of each body (design 61, part C): one answer for
    /// each query, `None` if the oracle cannot check it. `renames` is the rename map of the step
    /// (old path to new path).
    fn equivalence(&self, _step: &Step, _renames: &BTreeMap<String, String>, queries: &[equiv::Query]) -> Vec<Option<equiv::Answer>> {
        vec![None; queries.len()]
    }

    /// The budget of the equivalence check of a step (design 61.14, R61.14-6, R77.2-2): the text
    /// of its parts (solver steps, variant builds), for the line of a check that the budget
    /// stopped. `None`: no budget.
    fn equivalence_budget(&self, _step: &Step) -> Option<String> {
        None
    }

    /// The changed instances of the generic bodies and the changed candidates of the `dyn`
    /// calls (design 61, part B). Empty: no data.
    fn instances(&self, _step: &Step, _renames: &BTreeMap<String, String>) -> Vec<equiv::InstanceLine> {
        Vec::new()
    }

    /// [R140-1] The rename map of the bodies of a step with a tree intent file, by the pairs of
    /// the file (`semilla_core::treebodies`). `None`: the step has no such file, or no data.
    fn tree_renames(&self, _step: &Step) -> Option<BTreeMap<String, String>> {
        None
    }

    /// [R140-2] The pairs of the tree intent file of a step (each pair, the kept ones too).
    /// `None`: the step has no such file.
    fn tree_pairs(&self, _step: &Step) -> Option<std::sync::Arc<Vec<semilla_core::places::PairPlaces>>> {
        None
    }

    /// [R147-1] The pairs of the tree intent file of a step (each pair, the kept ones too) and
    /// the origin of each token of its new tree, also for a step that the command does not
    /// build. `None`: the step has no such file.
    fn tree_map(&self, _step: &Step) -> Option<TreeMapData> {
        None
    }

    /// The walk of the reverse call graph from the changed bodies of the step (design 61.10,
    /// part A): each reached caller with its result in each configuration. `None`: no data.
    fn reach(&self, _step: &Step, _renames: &BTreeMap<String, String>) -> Option<equiv::ReachReport> {
        None
    }

    /// The expansion of each macro call in each compiled target of each checked configuration
    /// of the tree before the step and of the tree after it (design 63). `None`: no data.
    /// The value is shared (R86.3-2): each caller reads one list.
    fn expansions(&self, _step: &Step) -> Option<std::sync::Arc<[Vec<expand::ExpansionUnit>; 2]>> {
        None
    }

    /// [R119-8] The units of the two trees of the step with their macro records (design 117):
    /// the units of the expansions, or, for a step that the command does not build, the units
    /// of the store by the key of the front end record (R112.2-6). `None`: no data.
    fn macro_units(&self, step: &Step) -> Option<std::sync::Arc<[Vec<expand::ExpansionUnit>; 2]>> {
        self.expansions(step)
    }

    /// [R112.2-1] The front end records of the two trees of the step (design 112): the records
    /// of the units of the expansion records. `None`: no data (an oracle of a test, a virtual
    /// crate).
    fn front(&self, step: &Step) -> Option<[semilla_core::front::FrontState; 2]> {
        let units = self.expansions(step)?;
        Some([0, 1].map(|side| expand::ExpansionUnit::front_state(&units[side])))
    }

    /// The name records of the two trees of the step (design 70, R70.1-1): the records of the
    /// units of the expansion records. Records of an earlier driver with no name record give the
    /// cause (R70.1-1); an oracle with no data (a virtual crate of an expansion compare, a
    /// configuration that does not build) gives neither.
    fn names(&self, step: &Step) -> NameState {
        let Some(units) = self.expansions(step) else {
            return NameState::None;
        };
        if !units.iter().any(|side| expand::ExpansionUnit::have_names(side)) {
            return NameState::Gap("the records of the compiler have no name record (a record of an earlier driver)".to_string());
        }
        NameState::Records([0, 1].map(|side| expand::ExpansionUnit::name_index(&units[side])))
    }
}

/// The name records of a step (design 70).
pub enum NameState {
    /// The index of the records of each tree: before the step, after the step.
    Records([std::sync::Arc<semilla_core::namerec::NameIndex>; 2]),
    /// The step has no record: the cause. The facts take the names from the text (R70.1-1).
    Gap(String),
    /// [R112.2-6] The index of the records of each tree that the store has, with no build (a
    /// fast run). A tree with no record has no index: each name of it waits for the record.
    Stored([Option<std::sync::Arc<semilla_core::namerec::NameIndex>>; 2]),
    /// No data and no cause (an oracle of a test, a virtual crate).
    None,
}

/// A feature selection that Semilla adds for a proof (batch 5u, part C): a build with these
/// features is a checked configuration of the step, in the two profiles.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct Selection {
    /// True: the default features are off (`--no-default-features`).
    pub no_default: bool,
    /// The features of the list (`--features a,b`), in order.
    pub features: Vec<String>,
}

/// The highest number of feature selections that Semilla adds for the proofs of one step.
pub const MOST_SELECTIONS: usize = 4;

/// One name of the expanded code of a body, by the compiler (batch 5p): an identifier after the
/// macro expansion, with its form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpandedName {
    pub word: String,
    /// After `.` or `::`.
    pub member: bool,
    /// The segment before `::`. `$`: a module of a crate outside the workspace. `>`: a type
    /// that is not a path. `.`: a field of a struct expression or a struct pattern.
    pub qual: Option<String>,
    /// Before `::`.
    pub prefix: bool,
    /// The name of the outermost macro call that gives the name.
    pub mac: Option<String>,
    /// The line of the name, or of the outermost macro call.
    pub line: usize,
    /// The count of the name in the body: a name of the list is in the body one time or more.
    pub count: std::num::NonZeroUsize,
    /// A method call or a path `Type::name` with a rival (batch 5q): a different item with
    /// the name wins if a trait fact changes. The kinds of the facts, then `|`, then the
    /// message.
    pub rival: Option<String>,
}

impl Default for ExpandedName {
    fn default() -> ExpandedName {
        ExpandedName {
            word: String::new(),
            member: false,
            qual: None,
            prefix: false,
            mac: None,
            line: 0,
            count: std::num::NonZeroUsize::MIN,
            rival: None,
        }
    }
}

/// The inputs of a proof that the build configuration can select, by the syntax tree of the
/// two snapshots of a step (batch 5l). The default answer is "opaque".
pub trait OpaqueInputs {
    /// Keeps the inputs of one body (the `types` list of the driver). The caller gives each
    /// body of the two trees before the first call of `callee` (batch 5o).
    fn note(&self, _after: bool, _name: &str, _span: Option<&(String, usize)>, _types: &[String]) {}

    /// Keeps the names of the expanded code of one body (the `names` list of the driver). The
    /// caller gives each body of the two trees before the first call of `callee` (batch 5p).
    fn names(&self, _after: bool, _name: &str, _span: Option<&(String, usize)>, _names: &[ExpandedName]) {}

    /// True if no normal form can look into the body `name` of the tree before or after the
    /// step. `span` is the file and the line of the body. `types` is the list of the types
    /// and the resolved items that the body uses.
    fn callee(&self, after: bool, name: &str, span: Option<&(String, usize)>, types: &[String]) -> bool;

    /// True if an entry of the list stops the proof of the body `name`: a type with a layout,
    /// a field set, or an `impl` that the build configuration selects, or an item under
    /// `cfg`.
    fn layout(&self, after: bool, name: &str, span: Option<&(String, usize)>, types: &[String]) -> bool;

    /// Keeps the unit of one body record (batch 5t, part B): the checked configuration `config`
    /// (its index in the list of `BodyOracle::truths`) has a record of the body `name` in the
    /// unit `target`. The caller gives each N0 record of the two trees.
    fn body(&self, _after: bool, _name: &str, _span: Option<&(String, usize)>, _config: usize, _target: &str) {}

    /// [R96.3-1] Makes the opaque inputs now, before the first body (design 96): the oracle
    /// reads the records in another thread at the same time.
    fn prepare(&self) {}
}

/// An oracle that proves nothing. Every check gives "not proved".
pub struct NoOracle;

impl BodyOracle for NoOracle {
    type Store = NoStore;

    fn compare(&self, _: &Step, _: &BTreeMap<String, String>) -> anyhow::Result<Vec<BodyComparison>> {
        Ok(Vec::new())
    }
}

/// The inputs of one step check. The two workspaces can live longer than the step: a check of
/// a changed step (the rename search) uses the workspaces of the check (R61.15-2).
pub struct StepInput<'s, 'w> {
    pub step: &'s Step,
    pub before: &'w Workspace,
    pub after: &'w Workspace,
}

/// Everything the verifier computed for one step. The views use it too.
///
/// [R93.1-1] The stored form (`semilla_core::stored::lossless`) has each member: a later
/// command takes the result of an equal step check from the store (design 93.1).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct StepOutcome {
    pub report: StepFacts,
    pub renames: semilla_syntax::Renames,
    pub bodies: Vec<BodyComparison>,
    /// The feature selections that the check added for a proof (batch 5u, part C).
    pub selections: Vec<Selection>,
    /// [R77.1-2] The results of the equivalence check of each body of the section "control
    /// flow", by the name of the body: each configuration with its verdict.
    pub verdicts: BTreeMap<String, Vec<(String, equiv::Verdict)>>,
    /// [R77.1-3] The items whose changed bodies proved claims explain: no line of the gap list.
    pub explained: BTreeSet<String>,
    /// [R79.7-1] The items (in the names of the two trees) with a node of the AST diff that is
    /// not mapped: the coverage shows the fact next to the proof result (it changes no result).
    pub not_mapped: BTreeSet<String>,
    /// [R94.1-1] The transformations of the map of the step (design 94).
    pub transforms: transforms::Plan,
    /// [R119-10] The compare of the expanded code of the step (design 118), for the lines of G2
    /// and G3. Data of the check only: the report has the lines.
    #[serde(skip)]
    pub macros: Option<std::sync::Arc<macros::Outcome>>,
    /// [R98.2-1] The graph changes of each body, from the graph compare to the map of design 98
    /// (`flowmap::apply`). Data of the check only: the report has the result.
    #[serde(skip)]
    pub flow_changes: Vec<flow::BodyChanges>,
}

/// Checks one step.
pub fn verify_step(input: &StepInput, bodies: &impl BodyOracle) -> StepOutcome {
    // [R96.3-1] While the builds of the step run, the opaque inputs are made with a guess of the
    // configurations (design 96): the construction reads the two workspaces and the answers of
    // the rule, not the records. A run of the check uses a guessed construction only if each
    // answer of the rule is the same with the true configurations (R61.15-2); else it makes
    // the inputs again.
    let guessed = joint::OpaqueBases::new(input.before, input.after).with_store(bodies.phase_store(input.step));
    if let Some([ref guess_0, ref guess_1, ..]) = bodies.truths_guess(input.step) {
        semilla_core::tasks::delay("the guess of the opaque inputs");
        let _span = semilla_core::tasks::span("the guess of the opaque inputs");
        let cover = cfgcond::Cover::cached(&[(input.before, guess_0), (input.after, guess_1)]);
        // The joint rule runs the strict mode when the cover has an atom (`Joint::settle`). In
        // that mode each answer is "not covered", so the answers do not depend on the guess.
        let strict = !cover.atoms().is_empty();
        let _scope = cfgcond::enter(cover);
        let _ = cfgcond::with_mode(&cfgcond::Mode::Plain, || guessed.get());
        if strict {
            let _ = cfgcond::with_mode(&cfgcond::Mode::Strict, || guessed.get());
        }
    }
    // Design 70: the name records of the two trees. Each rule that needs a name, an identity,
    // a visibility, a `cfg` state, or an `unsafe` state reads them from the workspace.
    let names_gap = match bodies.names(input.step) {
        NameState::Records([old, new]) => {
            input.before.names.set(Some(old));
            input.after.names.set(Some(new));
            None
        }
        NameState::Stored([old, new]) => {
            input.before.names.set(old);
            input.after.names.set(new);
            None
        }
        NameState::Gap(cause) => {
            input.before.names.set(None);
            input.after.names.set(None);
            Some(cause)
        }
        // No data and no cause: the workspaces keep their state (a virtual crate has none).
        NameState::None => None,
    };
    // [R163-1] The front end records of the two trees: the exported names of each library. No
    // data: the workspaces keep their state.
    if let Some([old, new]) = bodies.front(input.step) {
        input.before.front.set(Some(std::sync::Arc::new(old)));
        input.after.front.set(Some(std::sync::Arc::new(new)));
    }
    let mut outcome = verify_step_records(input, bodies, &guessed);
    outcome.report.shown.names_gap = names_gap;
    outcome
}

/// [`verify_step`] after the name records are in the two workspaces.
fn verify_step_records<'a, B: BodyOracle>(input: &StepInput<'_, 'a>, bodies: &B, guessed: &joint::OpaqueBases<'a, B::Store>) -> StepOutcome {
    // The opaque inputs of each check of this step, also of the rename search (R61.15-2).
    let bases = joint::OpaqueBases::new(input.before, input.after).with_store(bodies.phase_store(input.step));
    // [R96.3-1] The guessed constructions are for these two workspaces only.
    if guessed.fits(input.before, input.after) {
        bases.adopt(guessed);
    }
    // [R140-1] The pairs of a tree intent file pair the items of its step: no search for an
    // identity runs.
    let mut plain = semilla_core::timing::phase(CORE_PHASE, || verify_core(input, bodies, &bases));
    no_compare_result(input.step, &mut plain.report);
    semilla_core::timing::phase("the positions of the facts", || positions::assign(input, &mut plain));
    semilla_core::timing::phase("the flow graphs and the equal-MIR checks", || flow::apply(input, bodies, &mut plain));
    if let Some(pairs) = &plain.report.tree_pairs {
        plain.report.tree_spotlights = treespot::TreeSpots {
            sides: [input.before, input.after],
            pairs,
        }
        .spotlights();
    }
    macro_compare(input, bodies, &mut plain);
    diffmap::entries(&mut plain);
    diffmap::inner::OwnCompare {
        trees: [input.before, input.after],
    }
    .apply(&mut plain);
    // [R98.2-1] Each graph change goes to one entry of the complete map (design 98).
    semilla_core::timing::phase(flowmap::PHASE, || flowmap::apply(&mut plain));
    semilla_core::timing::phase("the comments of the facts", || comments::apply(input, &mut plain));
    semilla_core::timing::phase(itempairs::PHASE, || itempairs::impl_moves(input, &mut plain));
    // [R106.22-1] The cause of each compiled difference, after the map.
    semilla_core::timing::phase(causes::PHASE, || causes::apply(input, &mut plain));
    // [R106.23-1] The map check, after the classes of the compiled differences.
    semilla_core::timing::phase(mapcheck::PHASE, || mapcheck::apply(input, &mut plain));
    // [R147-4] [R147-5] The changed pairs of macro calls and the call of each made body.
    if let (Some(macros), Some(compiled)) = (plain.macros.as_deref(), plain.report.compiled.as_mut()) {
        macros.judge(&plain.bodies, compiled);
    }
    plain
}

/// [R119-5] The compare of the expanded code of the step, when the step has the records.
/// [R127-7] The store keeps the outcome by the digest of its inputs. [R147-1] The calls pair by the
/// map of the tree intent file of the step.
fn macro_compare<B: BodyOracle>(input: &StepInput, bodies: &B, outcome: &mut StepOutcome) {
    let map = bodies.tree_map(input.step);
    let macros = bodies.macro_units(input.step).map(|units| {
        let versions = macros::Versions {
            units: [&units[0], &units[1]],
            trees: [input.before, input.after],
            map: map.as_ref().map(|(pairs, origins)| macros::TreeMap {
                pairs: pairs.as_slice(),
                origins: origins.as_ref(),
            }),
        };
        macros::Outcome::of_store(&versions, bodies.macro_store(input.step).as_deref())
    });
    outcome.macros = macros.map(std::sync::Arc::new);
    // The map of the entries of the step: `diffmap::entries` gives each fact its kind from it.
    outcome.report.ast.get_or_insert_with(semilla_core::AstMap::default);
}

/// A syntax-only check (the virtual crate of an expansion compare, R83.1-3): no fact has a
/// compare result. This is the last pass, so a fact that a later rule made (a derived rename, a
/// folded fact) has none too.
fn no_compare_result(step: &Step, report: &mut StepFacts) {
    if step.syntax_only {
        for fact in &mut report.facts {
            fact.compare = Compare::Off;
            // No note gives a cause for a compare that Semilla did not make.
            if fact.note.as_deref().is_some_and(|note| note.starts_with(uncompiled::NO_COMPARE)) {
                fact.note = None;
            }
        }
    }
}

/// The phase name of a core check in the timing lines (R86.5-1).
pub const CORE_PHASE: &str = "the core check of a step";
/// The name of the count of all core checks.
pub const CORE_RUNS: &str = "the core checks of all searches";

pub(crate) use corecheck::verify_core;

/// True if `function` is a twin that a step adds or removes (design 38.3), and a checked
/// configuration compiles it. The compiled body has the name of the plain path, so the body
/// index has no body for the twin key. The twin is compiled if a checked unit that reads its
/// file makes each own `cfg` condition of the twin true.
fn twin_compiled(before: &Workspace, after: &Workspace, truths: &[Vec<ConfigTruth>; 2], function: &str) -> bool {
    let Some(base) = identity::twin_base(function) else { return false };
    [(before, &truths[0]), (after, &truths[1])].iter().any(|(ws, side)| {
        let Some(item) = ws.items.get(function).filter(|_| ws.items.contains_key(base)) else {
            return false;
        };
        let preds: Vec<cfgcond::Pred> = item.attrs.iter().flat_map(|attr| cfgcond::own_conditions(attr)).collect();
        !preds.is_empty()
            && side.iter().any(|config| {
                config.known
                    && config
                        .units
                        .iter()
                        .any(|unit| unit.files.contains(&item.file) && preds.iter().all(|pred| cfgcond::eval(pred, &unit.cfg) == Some(true)))
            })
    })
}

/// Maps the MIR facts of the bodies to the items (a closure belongs to its function).
fn item_facts(found: &[BodyFacts], after: &Workspace) -> BTreeMap<String, ItemFacts> {
    let names: BTreeMap<&str, String> = found
        .iter()
        .filter_map(|f| Some((f.name.as_str(), checks::find_item_by(&f.name, f.span.as_ref(), after)?)))
        .collect();
    let mut facts: BTreeMap<String, ItemFacts> = BTreeMap::new();
    let bodies: BTreeSet<&str> = found.iter().map(|f| f.name.as_str()).collect();
    for body in found {
        // A body with no syntax item (a derived impl, generated code) keeps its own name.
        let item = names.get(body.name.as_str()).cloned().unwrap_or_else(|| body.name.clone());
        let item = &item;
        let entry = facts.entry(item.clone()).or_default();
        // The signature of a closure is not a signature of the item: no caller names it.
        entry.signature_changed |= body.signature_changed && !body.name.contains("::{");
        for callee in &body.callees {
            let target = names
                .get(callee.as_str())
                .cloned()
                .or_else(|| (after.items.contains_key(callee.as_str()) || bodies.contains(callee.as_str())).then(|| callee.clone()));
            if let Some(target) = target.filter(|t| t != item) {
                entry.callees.push(target);
            }
        }
    }
    facts
}

/// The last segment of the record name of a test harness `main`. The MIR driver has the same
/// text (`semilla-mir/src/harness.rs`).
pub const TEST_HARNESS_MAIN: &str = "{test-harness-main}";

/// True for the record of the `main` function that rustc generates for a test build. The MIR
/// driver finds the function by its origin in the compiler, and gives the record a name that no
/// item of the user can have: `<crate>::{test-harness-main}`.
///
/// This function does not use the name `main`. A `main` function of the user (also one from a
/// macro) has the full check.
#[must_use]
pub fn is_test_harness_main(name: &str) -> bool {
    name.strip_suffix(TEST_HARNESS_MAIN).is_some_and(|start| start.ends_with("::"))
}

/// The body oracle of the check of a change set (R7), and the results of the step checks that the
/// process did before (design 37.21).
pub trait Oracles {
    type Bodies: BodyOracle;

    fn bodies(&self) -> &Self::Bodies;

    /// The result of an equal check of this step, if the process has it.
    fn stored(&mut self, _step: &Step) -> Option<StepOutcome> {
        None
    }

    /// Keeps the result of the check of a step.
    fn keep(&mut self, _step: &Step, _outcome: &StepOutcome) {}
}

/// The oracle with no cache: each step runs its check.
impl<B: BodyOracle> Oracles for &B {
    type Bodies = B;

    fn bodies(&self) -> &B {
        self
    }
}

/// The oracle with a cache: a step with a result in the cache does not run its check again.
impl<B: BodyOracle, C: StepCache> Oracles for (&B, &mut C) {
    type Bodies = B;

    fn bodies(&self) -> &B {
        self.0
    }

    fn stored(&mut self, step: &Step) -> Option<StepOutcome> {
        self.1.get(step)
    }

    fn keep(&mut self, step: &Step, outcome: &StepOutcome) {
        self.1.put(step, outcome);
    }
}

/// The results of the step checks that a process did before (design 37.21). The caller makes
/// the key: it must have each input of the check of a step.
pub trait StepCache {
    /// The result of an equal check of this step, if the process has it.
    fn get(&mut self, step: &Step) -> Option<StepOutcome>;
    /// Keeps the result of the check of a step.
    fn put(&mut self, step: &Step, outcome: &StepOutcome);
}

/// A cache that keeps no result.
pub struct NoStepCache;

impl StepCache for NoStepCache {
    fn get(&mut self, _: &Step) -> Option<StepOutcome> {
        None
    }

    fn put(&mut self, _: &Step, _: &StepOutcome) {}
}

/// [R99.6-1] The check of each step of a change set, with shared workspaces (design 99). The check of a step
/// gets its own copy of its two workspaces (it puts the name records into the copy, design 70),
/// and the rest of the work of that step reads the copy, as before. A step with a result in the
/// cache reads the shared workspaces: their name cell is empty, as in a new copy.
pub fn verify_changeset_shared(
    set: &ChangeSet,
    load: &mut impl FnMut(&str) -> anyhow::Result<std::sync::Arc<Workspace>>,
    oracles: &mut impl Oracles,
    options: Options,
) -> (Report, Vec<StepOutcome>) {
    let mut report = Report::default();
    let mut outcomes = Vec::new();
    for step in &set.steps {
        let loaded = load(&step.tree_before).and_then(|before| Ok((before, load(&step.tree_after)?)));
        match loaded {
            Ok((shared_before, shared_after)) => {
                let stored_span = semilla_core::tasks::span("a step result from the memo or the store");
                let found = oracles.stored(step);
                drop(stored_span);
                let own: (Workspace, Workspace);
                let (before, after): (&Workspace, &Workspace) = if found.is_some() {
                    (&shared_before, &shared_after)
                } else {
                    own = ((*shared_before).clone(), (*shared_after).clone());
                    (&own.0, &own.1)
                };
                let outcome = if let Some(outcome) = found {
                    outcome
                } else {
                    let outcome = verify_step(&StepInput { step, before, after }, oracles.bodies());
                    let _put_span = semilla_core::tasks::span("the write of a step result");
                    oracles.keep(step, &outcome);
                    outcome
                };
                outcomes.push(outcome);
            }
            Err(error) => {
                let step_report = StepFacts {
                    shown: StepReport {
                        step: step.index,
                        intent: step.intent.clone(),
                        errors: vec![format!("{error:#}")],
                        ..Default::default()
                    },
                    ..Default::default()
                };
                outcomes.push(StepOutcome {
                    macros: None,
                    report: step_report,
                    renames: semilla_syntax::Renames::default(),
                    bodies: Vec::new(),
                    selections: Vec::new(),
                    verdicts: BTreeMap::new(),
                    explained: BTreeSet::new(),
                    not_mapped: BTreeSet::new(),
                    transforms: crate::transforms::Plan::default(),
                    flow_changes: Vec::new(),
                });
            }
        }
    }
    organize::chain(set, &mut report, options);
    // [R99.7-1] The organization of a change set is on the time line (design 99).
    let _organize_span = semilla_core::tasks::span("the organization of a change set");
    report.steps = outcomes.iter().map(|outcome| outcome.report.shown.clone()).collect();
    organize::check(set, &mut report, options);
    report.finish();
    (report, outcomes)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests68;
#[cfg(test)]
mod tests70;
#[cfg(test)]
mod tests92;
#[cfg(test)]
mod tests94;
#[cfg(test)]
mod tests98;
