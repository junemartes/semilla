//! The semilla MIR driver.
//!
//! It runs rustc on a crate and writes the normalized MIR of each local body, as one JSON object
//! for each line.
//!
//! It has two modes:
//!
//! - **Command mode:** `semilla-mir-driver --level <n0|n2|n3|ex> -- <rustc arguments>`. The driver
//!   prints the records to stdout and stops before code generation.
//! - **Wrapper mode:** `RUSTC_WORKSPACE_WRAPPER=semilla-mir-driver cargo check`. Cargo gives the
//!   path of the real rustc as the first argument. The driver reads the level from
//!   `SEMILLA_MIR_LEVEL` and the output folder from `SEMILLA_MIR_OUT`, and writes the records of
//!   each crate to `$SEMILLA_MIR_OUT/<crate>.<kind>.<hash>.jsonl`. The compile continues
//!   normally, so the crates that depend on this crate get its metadata. Probe calls (`-vV`,
//!   `--print`, no source file) and calls without `SEMILLA_MIR_LEVEL` go to the real rustc
//!   unchanged.
//!
//! The driver tells cargo that the output depends on `SEMILLA_MIR_LEVEL`, `SEMILLA_MIR_OUT`, and
//! `SEMILLA_MIR_RUN`. Cargo compiles a crate again when one of them changes. A caller can set
//! `SEMILLA_MIR_RUN` to a new value to get the records of all workspace crates again.

#![feature(rustc_private)]

extern crate rustc_abi;
extern crate rustc_ast;
extern crate rustc_ast_pretty;
extern crate rustc_attr_ir;
extern crate rustc_crate_store;
extern crate rustc_data_structures;
extern crate rustc_driver;
extern crate rustc_hir;
extern crate rustc_index;
extern crate rustc_infer;
extern crate rustc_interface;
extern crate rustc_metadata;
extern crate rustc_middle;
extern crate rustc_public;
extern crate rustc_public_bridge;
extern crate rustc_session;
extern crate rustc_span;
extern crate rustc_trait_selection;

// [R99.8-1] The one search of the item of a place for the key and for Semilla (design 99.8).
// The file is shared with semilla-normal, where its items are public and each one has a use.
#[allow(dead_code, unreachable_pub)]
#[path = "../../semilla-normal/src/anchors.rs"]
mod anchors;
mod bodykey;
mod cast;
mod config;
mod consts;
mod effects;
mod expand;
mod graph;
mod harness;
mod inline;
mod instances;
mod ir;
mod made;
mod names;
mod normalize;
mod open;
mod parts;
mod pretty;
mod print;
mod reach;
mod rival;
mod safe;
mod spans;
mod stdlib;
mod symbols;
mod term;
mod traits;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use rustc_driver::Compilation;
use rustc_interface::interface;
use rustc_middle::ty::TyCtxt;
use rustc_public::mir::Body;
use rustc_public::mir::mono::Instance;
use rustc_public::ty::{Abi, RigidTy, TyKind};
use rustc_public::{CrateDef, CrateItem};

/// The environment variables that the output depends on.
const TRACKED_ENV: [&str; 3] = ["SEMILLA_MIR_LEVEL", "SEMILLA_MIR_OUT", "SEMILLA_MIR_RUN"];

/// A normal form level. Each level adds rustc flags before the normalization.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    /// Only the MIR passes that rustc requires. All drops stay explicit.
    N0,
    /// The rustc MIR optimizations.
    N2,
    /// N2, and then bounded inlining of the crate's own functions (see `inline.rs`).
    N3,
}

impl Level {
    fn parse(text: &str) -> Option<Level> {
        match text {
            "n0" => Some(Level::N0),
            "n2" => Some(Level::N2),
            "n3" => Some(Level::N3),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Level::N0 => "n0",
            Level::N2 => "n2",
            Level::N3 => "n3",
        }
    }

    /// The rustc flags for this level. Both sides of a compare must use the same flags.
    fn rustc_flags(self) -> &'static [&'static str] {
        match self {
            // `-Zinline-mir=no` has no effect at this level. It is a tracked flag: with it, rustc
            // does not use the incremental data of a driver without the pass of `config.rs`.
            Level::N0 => &["-Zmir-opt-level=0", "-Copt-level=0", "-Zinline-mir=no"],
            // The overflow checks and the debug assertions come from the profile of the tree (cargo
            // passes them). A forced value here would hide a profile change (`overflow-checks =
            // false`) at N2 and N3.
            // The inliner of rustc is off (batch 5k). It is on only with no incremental build, so
            // the result must not depend on it. It also copies code of other crates into a body,
            // and that code has values of the check configuration that the optimizer then folds
            // (`size_of::<usize>()`, a `cfg!` in a function of a dependency). N3 inlines the
            // functions of the workspace.
            Level::N2 | Level::N3 => &["-Zmir-opt-level=2", "-Copt-level=2", "-Zinline-mir=no"],
        }
    }
}

/// The `-C debug-assertions` and `-C overflow-checks` values of the original rustc arguments:
/// an explicit flag, or else the rustc default for the original opt-level (on at opt-level 0).
fn inherited_checks(args: &[String]) -> Vec<String> {
    let value = |key: &str| -> Option<String> {
        let mut found = None;
        for (index, arg) in args.iter().enumerate() {
            let flag = if arg == "-C" {
                args.get(index + 1).map(String::as_str)
            } else {
                arg.strip_prefix("-C")
            };
            if let Some(rest) = flag.and_then(|f| f.strip_prefix(key)) {
                found = Some(rest.trim_start_matches('=').to_string());
            }
        }
        found
    };
    let on = |text: &str| matches!(text, "" | "y" | "yes" | "on" | "true");
    let opt_zero = value("opt-level").is_none_or(|level| level == "0");
    let debug = value("debug-assertions").map_or(opt_zero, |v| on(&v));
    let overflow = value("overflow-checks").map_or(debug, |v| on(&v));
    let flag = |name: &str, on: bool| format!("-C{name}={}", if on { "on" } else { "off" });
    vec![flag("debug-assertions", debug), flag("overflow-checks", overflow)]
}

/// One line of output: the normalized MIR of one body.
#[derive(serde::Serialize)]
struct BodyRecord {
    /// The full def path, with the crate name first.
    name: String,
    /// [R75.1-1] True for the body of a constant or a static (the kind of the item from the
    /// compiler): a suggested test reads its value, it does not call it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    value: bool,
    level: &'static str,
    /// The canonical MIR text.
    text: String,
    /// The shape of the control flow graph, without statements.
    shape: String,
    /// The def paths of the local functions that the body refers to.
    callees: Vec<String>,
    /// True if the control flow graph has no cycle.
    loop_free: bool,
    /// The N4 term of a loop-free body (see `term.rs`), at the levels n2 and n3 only. At n3, the
    /// term can come from a body with only the loop-free callees inlined. The first
    /// line lists the build rules that changed the term.
    term: Option<String>,
    span: Option<SpanInfo>,
    /// For a body from a macro: the file, the line, and the column of the outermost macro call
    /// (see `made::place`; batch 6b, part 2). At n0 only.
    #[serde(skip_serializing_if = "Option::is_none")]
    site: Option<(String, usize, usize)>,
    /// The compiled target: `<crate>.<kind>.<metadata hash>` in wrapper mode (the same for both
    /// versions of a workspace), empty in command mode. A body name can exist in more than one
    /// target (a lib and its test build), and each target has its own body.
    target: String,
    /// The calls to functions of other crates, with a summary of their signatures (design 10.2).
    externals: Vec<External>,
    /// The calls whose target the driver cannot resolve: a call through a function pointer, a
    /// trait object, or a trait method on a type parameter (A3). At the level n0 only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    indirect: Vec<String>,
    /// The types and the traits whose trait impls can run with no direct call (batch 5f, A1): a
    /// type in the generic arguments of a call, the source of an unsize cast. At n0 only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reach_types: Vec<DropType>,
    /// The types with a destructor that the body drops or gives to generic code. At n0 only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    drop_types: Vec<DropType>,
    /// For a type of `drop_types` that the body does not drop itself: the first call that has
    /// the type in its generic arguments (batch 5k, D9). At n0 only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    drop_calls: Vec<DropCall>,
    /// For a method of a trait impl: the types and the trait of the impl header. For a provided
    /// method of a trait: the trait. At n0 only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    impl_of: Vec<String>,
    /// For the `drop` method of a `Drop` impl: the type. At n0 only.
    #[serde(skip_serializing_if = "Option::is_none")]
    drop_of: Option<String>,
    /// The types in the parameters of a function (see `reach::note_inputs`). At n0 only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    param_types: Vec<DropType>,
    /// The types in the constants and the statics that the body reads. At n0 only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    const_types: Vec<DropType>,
    /// The uses of the build configuration in the body: the text of each macro call that reads
    /// the configuration (`cfg!(..)`, `env!(..)`), sorted. Not the uses through `debug_assert!`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    config: Vec<String>,
    /// The functions that the body can call from a block that its start block reaches, through
    /// its closures (see `reach::live_callees`). Not for a closure. At n0 only.
    #[serde(skip_serializing_if = "Option::is_none")]
    live_callees: Option<Vec<String>>,
    /// The functions that the body calls on each path from its start to a normal return (see
    /// `reach::sure_callees`). Not for a closure. At n0 only.
    #[serde(skip_serializing_if = "Option::is_none")]
    sure_callees: Option<Vec<String>>,
    /// The facts for the ends of a run that are not a return (see `reach::sure_callees`).
    #[serde(skip_serializing_if = "Option::is_none")]
    sure_ends: Option<std::collections::BTreeMap<String, Vec<String>>>,
    /// The callees that the inline step put into the body, at each depth (batch 5l). At n3
    /// only. The compare drops the record if one of them is opaque.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    inlined: Vec<String>,
    /// The types with a definition outside the standard library that the body uses (see
    /// `reach::adts`). At n0 only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    adts: Vec<String>,
    /// The names of the expanded code of the item (see `config::names`). At n0 only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    names: Vec<NameRecord>,
    /// The source range of each MIR element of the canonical body (see `spans.rs`). At n0 only.
    #[serde(rename = "el", skip_serializing_if = "Option::is_none")]
    elements: Option<spans::Elements>,
    /// The control flow graph of the body (see `graph.rs`, design 60). At n0 only.
    #[serde(rename = "g", skip_serializing_if = "Option::is_none")]
    graph: Option<graph::Graph>,
    /// The body in the form of the equivalence check (see `ir.rs`, design 61), as a JSON text:
    /// a reader of the record copies the text and reads it only for a body that it checks. At
    /// n0 only.
    #[serde(skip_serializing_if = "Option::is_none")]
    q: Option<String>,
    /// The forms of the small callees of the standard library and of the instances of the
    /// generic functions of the workspace (design 61, C3), as a JSON text. At n0 only.
    #[serde(skip_serializing_if = "Option::is_none")]
    qx: Option<String>,
    /// The values of the constant items that the body reads (design 61, A2). At n0 only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cv: Vec<(String, String)>,
    /// The initial value of each static with interior mutability that the body reads (R73.2-1).
    /// At n0 only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    sv: Vec<(String, String)>,
    /// The instances of the generic bodies that this body makes (design 61, part B). At n0
    /// only, for a body with no generic parameter.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    inst: Vec<instances::InstanceRecord>,
    /// The conversions to `dyn Trait` in the body: the trait and the source type (design 61, B3).
    #[serde(rename = "dyn", skip_serializing_if = "Vec::is_empty")]
    dyn_casts: Vec<(String, String)>,
    /// [R101.4-1] The canonical texts of the small callees of a closure of the intent crate:
    /// the def path of each callee and its text (design 101). Only the case table of a pair of
    /// code reads them. At n0 only.
    #[serde(rename = "ct", skip_serializing_if = "Vec::is_empty")]
    callee_texts: Vec<(String, String)>,
    /// [R103.6-1] The definition path of each item of a tree that a record of the intent crate
    /// names by a visible path (a re-export through a facade): the printed path and the path of
    /// the definition, with the facade (design 103). At n0 only, only in the intent crate.
    #[serde(rename = "dp", skip_serializing_if = "Vec::is_empty")]
    def_paths: Vec<(String, String)>,
    /// [R103.7-2] The count of the fields of each variant of each enum in the types of the
    /// locals of a closure of the intent crate: the printed path of the variant and the count
    /// (design 103). At n0 only, only in the intent crate.
    #[serde(rename = "vf", skip_serializing_if = "Vec::is_empty")]
    variant_fields: Vec<(String, usize)>,
}

/// One name of the expanded code, with its count (see `config::NameUse`).
#[derive(serde::Serialize)]
struct NameRecord {
    word: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    member: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    qual: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    prefix: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    mac: Option<String>,
    line: usize,
    count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    rival: Option<String>,
}

/// The call that gives a type to generic code: the def path of the type, and the printed path
/// of the function.
#[derive(serde::Serialize)]
struct DropCall {
    path: String,
    call: String,
}

/// A type with a destructor: the def path and the crate that defines it.
#[derive(serde::Serialize)]
struct DropType {
    path: String,
    krate: String,
}

/// A call to a function of another crate, and the facts from its signature.
#[derive(serde::Serialize, PartialEq, Eq, PartialOrd, Ord)]
struct External {
    path: String,
    /// `err` (returns `Result` or `Option`), `mut` (takes `&mut`), `unsafe`, `never` (returns `!`).
    badges: Vec<&'static str>,
    /// The crate that defines the function (not the crate of a re-export).
    krate: String,
    /// The def path in the crate that defines the function.
    def: String,
}

/// True for the function of an opaque value (see `config.rs`): the intrinsic `black_box`. It
/// is not a call of the source.
pub(crate) fn is_opaque_wrap(func: &rustc_public::mir::Operand) -> bool {
    let rustc_public::mir::Operand::Constant(constant) = func else {
        return false;
    };
    let TyKind::RigidTy(RigidTy::FnDef(def, _)) = constant.const_.ty().kind() else {
        return false;
    };
    rustc_middle::ty::tls::with(|tcx| config::is_black_box(tcx, rustc_public::rustc_internal::internal(tcx, def.def_id())))
}

/// The calls in a body to functions of other crates.
fn external_calls(body: &Body) -> Vec<External> {
    use rustc_public::mir::{Mutability, Safety, TerminatorKind};
    let mut found = std::collections::BTreeSet::new();
    for block in &body.blocks {
        let TerminatorKind::Call { func, .. } = &block.terminator.kind else {
            continue;
        };
        let Ok(ty) = func.ty(body.locals()) else { continue };
        let kind = ty.kind();
        let TyKind::RigidTy(RigidTy::FnDef(def, _)) = &kind else { continue };
        if def.krate().is_local || is_opaque_wrap(func) {
            continue;
        }
        let mut badges = Vec::new();
        if let Some(signature) = kind.fn_sig() {
            let signature = signature.skip_binder();
            match signature.output().kind() {
                TyKind::RigidTy(RigidTy::Adt(adt, _)) if adt.name().ends_with("::Result") || adt.name().ends_with("::Option") => badges.push("err"),
                TyKind::RigidTy(RigidTy::Never) => badges.push("never"),
                _ => {}
            }
            if signature
                .inputs()
                .iter()
                .any(|input| matches!(input.kind(), TyKind::RigidTy(RigidTy::Ref(_, _, Mutability::Mut))))
            {
                badges.push("mut");
            }
            if signature.safety == Safety::Unsafe {
                badges.push("unsafe");
            }
        }
        let (krate, real) = rustc_middle::ty::tls::with(|tcx| reach::origin(rustc_public::rustc_internal::internal(tcx, def.def_id())));
        let path = rustc_middle::ty::tls::with(|tcx| reach::extern_crate_path(tcx, def.name()));
        found.insert(External {
            path,
            badges,
            krate,
            def: real,
        });
    }
    found.into_iter().collect()
}

#[derive(serde::Serialize)]
struct SpanInfo {
    file: String,
    line_start: usize,
    line_end: usize,
    /// The byte range of the body in the file as written (see `spans.rs`), if the span is in a
    /// file of the workspace and not from a macro expansion. At n0 only.
    #[serde(skip_serializing_if = "Option::is_none")]
    range: Option<(i64, i64)>,
}

/// [R93.3-1] The member of a pointer line (the key of a record of the store of Semilla).
const POINTER_MEMBER: &str = "semilla-body";

/// [R99.8-1] The member of the last line of a record file with the keys on: the table of the
/// items of the unit (design 99.8).
const ANCHORS_MEMBER: &str = "semilla-anchors";

/// [R93.3-1] The member of the last line of a record file with the keys on: the key of each
/// body line.
const KEYS_MEMBER: &str = "semilla-keys";

/// Where the records go.
enum Output {
    Stdout,
    File(PathBuf),
}

/// [R91.5-1] The start of the process, for the timing line of the driver.
static STARTED: std::sync::OnceLock<(std::time::Instant, std::time::SystemTime)> = std::sync::OnceLock::new();

fn main() -> ExitCode {
    STARTED.get_or_init(|| (std::time::Instant::now(), std::time::SystemTime::now()));
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--level") {
        return command_mode(&args);
    }
    wrapper_mode(&args)
}

fn command_mode(args: &[String]) -> ExitCode {
    let Some((level, rustc_args)) = parse_args(args) else {
        eprintln!("usage: semilla-mir-driver --level <n0|n2|n3|ex> -- <rustc arguments>");
        return ExitCode::from(2);
    };
    // [R78.2-1] Only a command of Semilla for the intent crate sets the open folders. The
    // wrapper mode (the compile of a tree) never reads the variable.
    run_compiler(level, rustc_args, Output::Stdout, open::folders_from_env())
}

fn wrapper_mode(args: &[String]) -> ExitCode {
    let Some(real_rustc) = args.get(1) else {
        eprintln!("usage: semilla-mir-driver --level <n0|n2|n3|ex> -- <rustc arguments>");
        eprintln!("   or: RUSTC_WORKSPACE_WRAPPER=semilla-mir-driver cargo check");
        return ExitCode::from(2);
    };
    let rustc_args = &args[2..];
    // [R78.1-2] The second check build of the old tree for the intent crate: each member whose
    // crate hash differs from the new tree gets one more `-C metadata` value, so rustc gives it
    // a new crate identity. Each other crate compiles as normal.
    if let Ok(metadata) = std::env::var("SEMILLA_INTENT_METADATA") {
        let names = std::env::var("SEMILLA_INTENT_RENAME").unwrap_or_default();
        let crate_name = rustc_args
            .iter()
            .position(|arg| arg == "--crate-name")
            .and_then(|at| rustc_args.get(at + 1))
            .cloned()
            .unwrap_or_default();
        let mut args = rustc_args.to_vec();
        if !is_probe(rustc_args) && names.split(',').any(|name| !name.is_empty() && name == crate_name) {
            args.push("-C".into());
            args.push(format!("metadata={metadata}"));
        }
        return pass_through(real_rustc, &args);
    }
    let level = std::env::var("SEMILLA_MIR_LEVEL").ok().and_then(|text| Level::parse(&text));
    let out = std::env::var_os("SEMILLA_MIR_OUT").map(PathBuf::from);
    match (level, out) {
        (Some(level), Some(out)) if !is_probe(rustc_args) && !is_build_script(rustc_args) => {
            let name = output_file_name(rustc_args);
            let file = out.join(&name);
            let (code, times) = run_compiler_timed(level, rustc_args, Output::File(file), None);
            // [R91.5-1] The timing line of the driver for this crate, only if Semilla asks for
            // it. The line changes no record and no output of the build.
            if let (Some(path), Some(times)) = (std::env::var_os("SEMILLA_DRIVER_TIMING"), times) {
                write_timing_line(&PathBuf::from(path), &name, &times);
            }
            code
        }
        _ => pass_through(real_rustc, rustc_args),
    }
}

/// Returns true for the compile of a build script: cargo gives the crate name
/// `build_script_<file>` and the crate type `bin`. Semilla reads no record of a build script, so
/// the driver writes none (batch 5v, part F): each record file is then the file of a unit that
/// the messages of cargo name. A binary of the user with such a name gets no record: its facts
/// stay facts to read.
fn is_build_script(args: &[String]) -> bool {
    let value = |key: &str| {
        args.iter()
            .position(|arg| arg == key)
            .and_then(|index| args.get(index + 1))
            .map(String::as_str)
    };
    value("--crate-name").is_some_and(|name| name.starts_with("build_script_")) && value("--crate-type") == Some("bin")
}

/// Returns true for a rustc call that does not compile a crate: a version query, a `--print`
/// query, or a call without a source file.
fn is_probe(args: &[String]) -> bool {
    let query = args
        .iter()
        .any(|arg| arg == "-vV" || arg == "-V" || arg == "--version" || arg == "-" || arg.starts_with("--print"));
    let has_source = args.iter().any(|arg| !arg.starts_with('-') && arg.as_bytes().ends_with(b".rs"));
    query || !has_source
}

/// Runs the real rustc with the same arguments, and returns its exit code.
fn pass_through(rustc: &str, args: &[String]) -> ExitCode {
    match Command::new(rustc).args(args).status() {
        Ok(status) => ExitCode::from(u8::try_from(status.code().unwrap_or(1).clamp(0, 255)).expect("the code is clamped to 0..=255")),
        Err(error) => {
            eprintln!("semilla-mir-driver: cannot run {rustc}: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Returns a file name that is different for each target of a crate: the crate name, the crate
/// kind (`lib`, `bin`, `test`, ...), and the metadata hash that cargo gives.
fn output_file_name(args: &[String]) -> String {
    let value_of = |flag: &str| args.iter().position(|arg| arg == flag).and_then(|index| args.get(index + 1)).cloned();
    let crate_name = value_of("--crate-name").unwrap_or_else(|| "unknown".to_string());
    let kind = if args.iter().any(|arg| arg == "--test") {
        "test".to_string()
    } else {
        let kinds: Vec<&str> = args
            .iter()
            .enumerate()
            .filter(|(_, arg)| *arg == "--crate-type")
            .filter_map(|(index, _)| args.get(index + 1).map(String::as_str))
            .collect();
        if kinds.is_empty() { "bin".to_string() } else { kinds.join("+") }
    };
    // The `extra-filename` hash is also in the artifact names that cargo reports, so a caller can
    // match the record files to the units of a build. `metadata` is the fallback.
    let codegen_value = |key: &str| {
        args.iter().enumerate().find_map(|(index, arg)| {
            let value = if arg == "-C" { args.get(index + 1)? } else { arg.strip_prefix("-C")? };
            value.strip_prefix(key).map(|v| v.trim_start_matches('-').to_string())
        })
    };
    let metadata = codegen_value("extra-filename=")
        .filter(|value| !value.is_empty())
        .or_else(|| codegen_value("metadata="))
        .unwrap_or_else(|| {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            args.hash(&mut hasher);
            format!("{:016x}", hasher.finish())
        });
    format!("{crate_name}.{kind}.{metadata}.jsonl")
}

/// [R91.5-1] The parts of the time of one compile of a member crate: the time in rustc before
/// the driver (the parse, the expansion, and the analysis), the time of the driver (the lists
/// after the expansion, and the records after the analysis), and the time in rustc after the
/// driver (the metadata for the dependent crates). With the start and the end in the time of
/// the system, so that Semilla can join the compiles of one build.
struct DriverTimes {
    start: std::time::SystemTime,
    before: std::time::Duration,
    driver: std::time::Duration,
    after: std::time::Duration,
}

/// Appends the timing line of one compile to the file of Semilla (one `write` with the append
/// flag: the line of a compile in a parallel build stays whole). An error changes nothing of
/// the build.
fn write_timing_line(path: &Path, name: &str, times: &DriverTimes) {
    let nanos = |time: std::time::SystemTime| time.duration_since(std::time::UNIX_EPOCH).map_or(0, |value| value.as_nanos());
    let end = times.start + times.before + times.driver + times.after;
    // [R93.5-1] The parts of the time of the driver come last.
    let line = format!(
        "semilla-driver-timing {name} {} {} {} {} {} {} {}\n",
        nanos(times.start),
        nanos(end),
        times.before.as_nanos(),
        times.driver.as_nanos(),
        times.after.as_nanos(),
        std::process::id(),
        parts::field()
    );
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

fn run_compiler(level: Level, rustc_args: &[String], output: Output, open: Option<Vec<PathBuf>>) -> ExitCode {
    run_compiler_timed(level, rustc_args, output, open).0
}

/// [`run_compiler`] with the parts of its time, if the compile reached the driver after the
/// analysis.
fn run_compiler_timed(level: Level, rustc_args: &[String], output: Output, open: Option<Vec<PathBuf>>) -> (ExitCode, Option<DriverTimes>) {
    let mut full_args = vec!["rustc".to_string()];
    full_args.extend(rustc_args.iter().cloned());
    full_args.extend(level.rustc_flags().iter().map(std::string::ToString::to_string));
    // A new opt-level changes the rustc defaults of the debug assertions and the overflow checks.
    // Keep the values of the build that cargo asked for (from the profile of the tree).
    full_args.extend(inherited_checks(rustc_args));

    let mut callbacks = Callbacks {
        level,
        output,
        open,
        error: None,
        made: None,
        expansions: None,
        driver: std::time::Duration::ZERO,
        analysis: None,
        interface: None,
    };
    let result = rustc_driver::catch_fatal_errors(|| rustc_driver::compiler_entrypoint(&full_args, &mut callbacks));
    let ended = std::time::Instant::now();
    if let Some(error) = callbacks.error {
        eprintln!("semilla-mir-driver: {error}");
        return (ExitCode::FAILURE, None);
    }
    // [R91.5-1] The parts of the time: from the start of the process to the start of the
    // driver after the analysis (less the time of the driver after the expansion), the driver,
    // and the rest.
    let times = STARTED.get().zip(callbacks.analysis).map(|(&(start, start_system), (from, to))| {
        let before = from.saturating_duration_since(start).saturating_sub(callbacks.driver);
        let driver = callbacks.driver + to.saturating_duration_since(from);
        DriverTimes {
            start: start_system,
            before,
            driver,
            after: ended.saturating_duration_since(to),
        }
    });
    // [R93.3-1] The interface file of a library, after its metadata file.
    if let (Ok(()), Some(hash)) = (&result, &callbacks.interface) {
        bodykey::write_interface(rustc_args, hash);
    }
    match result {
        Ok(()) => (ExitCode::SUCCESS, times),
        Err(_) => (ExitCode::FAILURE, None),
    }
}

struct Callbacks {
    level: Level,
    output: Output,
    /// The open folders of the intent compile (design 78.2). `None`: each other compile.
    open: Option<Vec<PathBuf>>,
    error: Option<String>,
    /// The items after the macro expansion (batch 6b, part 2). `None`: the driver cannot list
    /// them.
    made: Option<Vec<(Option<rustc_span::def_id::LocalDefId>, made::MadeItem)>>,
    /// The expansion of each macro call (batch 10c, design 63). `None`: the driver cannot read
    /// them.
    expansions: Option<Vec<expand::Expansion>>,
    /// [R91.5-1] The time of the driver after the expansion.
    driver: std::time::Duration,
    /// [R91.5-1] The start and the end of the driver after the analysis.
    analysis: Option<(std::time::Instant, std::time::Instant)>,
    /// [R93.3-1] The interface hash of this crate, for the file after the compile.
    interface: Option<String>,
}

impl rustc_driver::Callbacks for Callbacks {
    fn config(&mut self, config: &mut interface::Config) {
        config::install(config);
        if let Some(folders) = self.open.take() {
            open::install(config, folders);
        }
        let tracked: Vec<(String, Option<String>)> = TRACKED_ENV.iter().map(|name| (name.to_string(), std::env::var(name).ok())).collect();
        config.track_state = Some(Box::new(move |sess| {
            let mut env = sess.env_depinfo.lock();
            for (name, value) in &tracked {
                env.insert((rustc_span::Symbol::intern(name), value.as_deref().map(rustc_span::Symbol::intern)));
            }
        }));
    }

    fn after_expansion(&mut self, _compiler: &interface::Compiler, tcx: TyCtxt<'_>) -> Compilation {
        let started = std::time::Instant::now();
        let result = self.after_expansion_work(tcx);
        self.driver += started.elapsed();
        result
    }

    fn after_analysis(&mut self, _compiler: &interface::Compiler, tcx: TyCtxt<'_>) -> Compilation {
        let started = std::time::Instant::now();
        let result = self.after_analysis_work(tcx);
        self.analysis = Some((started, std::time::Instant::now()));
        result
    }
}

impl Callbacks {
    fn after_expansion_work(&mut self, tcx: TyCtxt<'_>) -> Compilation {
        // [R78.2-1] The intent compile: the open ADT data comes first.
        open::open_adts(tcx);
        // [R78.1-3] The definitions of the scope paths, also when the type check finds errors.
        open::print_links(tcx);
        // The list is large, and Semilla reads it only from the N0 records.
        if self.level == Level::N0 {
            self.made = parts::timed(parts::Part::Unit, || guarded(|| made::collect(tcx)));
        }
        if self.level == Level::N0 {
            self.expansions = parts::timed(parts::Part::Unit, || {
                guarded(|| rustc_middle::ty::print::with_no_trimmed_paths!(expand::collect(tcx)))
            });
        }
        Compilation::Continue
    }

    fn after_analysis_work(&mut self, tcx: TyCtxt<'_>) -> Compilation {
        if let Err(error) = parts::timed(parts::Part::Unit, || traits::write(tcx)) {
            self.error = Some(format!("cannot write the trait table: {error}"));
            return Compilation::Stop;
        }
        let level = self.level;
        let target = match &self.output {
            Output::Stdout => String::new(),
            Output::File(path) => path.file_stem().map_or_default(|stem| stem.to_string_lossy().into_owned()),
        };
        let records = rustc_public::rustc_internal::run(tcx, || collect(level, &target));
        // [R93.3-1] The interface of this crate for the keys of the crates that use it (each
        // compile at N0 writes it after the compile).
        if level == Level::N0 && matches!(self.output, Output::File(_)) {
            self.interface = parts::timed(parts::Part::Key, || bodykey::interface_hash(tcx));
        }
        let records = match records {
            Ok(records) => records,
            Err(error) => {
                self.error = Some(format!("rustc_public failed: {error:?}"));
                return Compilation::Stop;
            }
        };
        // The first line is the record of the compile unit (batch 5t, part A).
        let mut text = String::new();
        let unit = parts::timed(parts::Part::Unit, || {
            let mut unit = UnitLine {
                unit: unit_record(tcx, &target),
            };
            unit.unit.made = self.made.take().and_then(|items| guarded(|| made::finish(tcx, items)));
            unit.unit.expansions = self.expansions.take();
            // R70.1-1: the name record, at the levels of the expansion records.
            if level == Level::N0 {
                unit.unit.names = guarded(|| names::collect(tcx));
            }
            if level == Level::N0 {
                unit.unit.defs =
                    rustc_middle::ty::print::with_resolve_crate_name!(rustc_middle::ty::print::with_no_trimmed_paths!(guarded(|| symbols::defs(
                        tcx
                    ))));
            }
            unit
        });
        parts::timed(parts::Part::Json, || {
            text.push_str(&serde_json::to_string(&unit).expect("a unit record is valid JSON"));
            text.push('\n');
            // [R93.3-1] A pointer line has the key of a record of the store. With the keys on,
            // the last line gives the key of each body line (`null`: no key).
            let mut keys: Vec<Option<String>> = Vec::new();
            for line in &records {
                match line {
                    Line::Full(record, key) => {
                        text.push_str(&serde_json::to_string(record).expect("a record is valid JSON"));
                        keys.push(key.clone());
                    }
                    Line::Pointer(key) => {
                        text.push_str(&serde_json::json!({ POINTER_MEMBER: key }).to_string());
                        keys.push(Some(key.clone()));
                    }
                }
                text.push('\n');
            }
            if std::env::var_os(bodykey::KNOWN_ENV).is_some() && level == Level::N0 {
                // [R99.8-1] The table of the items of the unit: Semilla moves the places of a
                // stored record by the start of each item (design 99.8).
                let anchors = bodykey::take_anchor_text().unwrap_or_else(|| "null".to_string());
                let _ = write!(
                    text,
                    "{{{}:{},{}:{anchors}}}",
                    to_json(&KEYS_MEMBER),
                    to_json(&keys),
                    to_json(&ANCHORS_MEMBER)
                );
                text.push('\n');
            }
        });
        match &self.output {
            Output::Stdout => {
                let mut stdout = std::io::stdout().lock();
                stdout.write_all(text.as_bytes()).expect("stdout is writable");
                // Stop before code generation. The MIR is all that this mode needs.
                Compilation::Stop
            }
            Output::File(path) => {
                if let Err(error) = parts::timed(parts::Part::Write, || write_atomically(path, &text)) {
                    self.error = Some(format!("cannot write {}: {error}", path.display()));
                    return Compilation::Stop;
                }
                // Continue, so that cargo gets the metadata for the dependent crates.
                Compilation::Continue
            }
        }
    }
}

/// The record of one compile unit (batch 5t, part A). The compiler gives each value, so the
/// record has the effect of each flag: the profile, `RUSTFLAGS`, a `--cfg` argument, and a
/// `cargo:rustc-cfg` line of a build script.
#[derive(serde::Serialize)]
struct UnitRecord {
    /// The name of the unit: the stem of the record file.
    target: String,
    /// The name of the package (`CARGO_PKG_NAME`).
    package: String,
    /// The folder of the package, relative to the workspace root (`CARGO_MANIFEST_DIR`).
    folder: String,
    /// Each true `cfg` name (`unix`) and each true pair (`feature="std"`), in order.
    cfg: Vec<String>,
    /// Each source file of this crate that the compiler read, relative to the workspace root.
    files: Vec<String>,
    /// The root file of the crate, relative to the workspace root.
    root: String,
    /// The target triple.
    triple: String,
    /// [R78.1-2] The identity of the crate (`StableCrateId`, 16 hex digits).
    identity: String,

    /// Each item of the expanded code, with the place of the macro call that makes it (batch
    /// 6b, part 2). `None`: the driver cannot list the items.
    made: Option<Vec<made::MadeItem>>,
    /// The expansion of each macro call (batch 10c, design 63). At n0 only.
    #[serde(skip_serializing_if = "Option::is_none")]
    expansions: Option<Vec<expand::Expansion>>,
    /// The definitions of the crate and the symbols that each one names (design 44). At n0 only.
    #[serde(skip_serializing_if = "Option::is_none")]
    defs: Option<symbols::Defs>,
    /// The name record of the crate (design 70, R70.1-1): each definition, each resolved name,
    /// each `unsafe` block, and each evaluated `cfg`. At n0 and at the level `ex`.
    #[serde(skip_serializing_if = "Option::is_none")]
    names: Option<names::Names>,
}

/// The line of a unit record in the output.
#[derive(serde::Serialize)]
struct UnitLine {
    unit: UnitRecord,
}

/// [R93.5-2] The current folder of the compile: the compiler does not change it, so the driver
/// reads it one time.
pub(crate) fn current_folder() -> &'static std::path::Path {
    static CURRENT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    CURRENT.get_or_init(|| std::env::current_dir().unwrap_or_default())
}

/// A path without `.` and `..` parts, relative to the current folder if it is below it. Cargo
/// starts the compiler in the workspace root for a package of the workspace.
///
/// [R93.5-2] The text of a path is a function of the path and of the current folder, so the
/// driver makes it one time for each path of a compile (a body maps each of its elements).
pub(crate) fn workspace_path(path: &std::path::Path) -> String {
    thread_local! {
        static TEXTS: std::cell::RefCell<HashMap<PathBuf, String>> = std::cell::RefCell::new(HashMap::new());
    }
    TEXTS.with(|texts| parts::kept(texts, path.to_path_buf(), || workspace_path_text(path)))
}

fn workspace_path_text(path: &std::path::Path) -> String {
    let current = current_folder();
    let full = if path.is_absolute() { path.to_path_buf() } else { current.join(path) };
    let mut clean = PathBuf::new();
    for part in full.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                clean.pop();
            }
            part => clean.push(part),
        }
    }
    clean.strip_prefix(current).unwrap_or(&clean).to_string_lossy().into_owned()
}

fn unit_record(tcx: TyCtxt<'_>, target: &str) -> UnitRecord {
    let mut cfg: Vec<String> = tcx
        .sess
        .config
        .iter()
        .map(|(name, value)| match value {
            Some(value) => format!("{name}=\"{value}\""),
            None => name.to_string(),
        })
        .collect();
    cfg.sort();
    let mut files = BTreeSet::new();
    let root = match &tcx.sess.io.input {
        rustc_session::config::Input::File(path) => workspace_path(path),
        _ => String::new(),
    };
    for file in tcx.sess.source_map().files().iter() {
        if file.cnum != rustc_span::def_id::LOCAL_CRATE {
            continue;
        }
        if let rustc_span::FileName::Real(name) = &file.name
            && let Some(path) = name.local_path()
        {
            files.insert(workspace_path(path));
        }
    }
    UnitRecord {
        target: target.to_string(),
        package: std::env::var("CARGO_PKG_NAME").unwrap_or_default(),
        folder: std::env::var("CARGO_MANIFEST_DIR").map_or_default(|folder| workspace_path(std::path::Path::new(&folder))),
        cfg,
        files: files.into_iter().collect(),
        root,
        triple: tcx.sess.opts.target_triple.to_string(),
        identity: format!("{:016x}", tcx.stable_crate_id(rustc_span::def_id::LOCAL_CRATE).as_u64()),
        made: None,
        expansions: None,
        defs: None,
        names: None,
    }
}

/// Writes a file through a temporary file, so that a reader never sees a partial file.
fn write_atomically(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

/// [R93.3-1] One body line of a record file: a full record (with its key, if it has one), or
/// a pointer to a record of the store of Semilla.
enum Line {
    Full(Box<BodyRecord>, Option<String>),
    Pointer(String),
}

impl Line {
    fn full(record: BodyRecord) -> Line {
        Line::Full(Box::new(record), None)
    }
}

/// Returns the records of all local bodies. Paths print in full, with the crate name first.
fn collect(level: Level, target: &str) -> Vec<Line> {
    rustc_middle::ty::print::with_resolve_crate_name!(rustc_middle::ty::print::with_no_trimmed_paths!(collect_bodies(level, target)))
}

/// At N3, a body without an inlined call gets no record: its N3 body is its N2 body, and the
/// compare uses the N2 record of the same target and name.
fn collect_bodies(level: Level, target: &str) -> Vec<Line> {
    // The printer needs the source of each constant that is not configuration-free.
    if parts::timed(parts::Part::Items, || guarded(|| rustc_middle::ty::tls::with(config::note_local_bodies))).is_none() {
        return vec![Line::full(failed_record(
            "the driver failed to read the constants".to_string(),
            level,
            target,
        ))];
    }
    // [R93.3-1] The keys of the store of Semilla: only at N0, and only if Semilla gives them.
    let keys = if level == Level::N0 {
        parts::timed(parts::Part::Key, || {
            rustc_middle::ty::tls::with(|tcx| bodykey::Keys::of(tcx, level.name()))
        })
    } else {
        None
    };
    let bodies: Vec<(CrateItem, Body)> = parts::timed(parts::Part::Items, rustc_public::all_local_items)
        .into_iter()
        .filter_map(|item| {
            parts::timed(parts::Part::Mir, || guarded(|| item_body(item)))
                .flatten()
                .map(|body| (item, body))
        })
        .collect();
    // The `main` function of the test harness (see `harness.rs`). A failure of the test must not
    // hide a body: then the item keeps its def path and its full text.
    let harness: HashSet<rustc_public::DefId> = bodies
        .iter()
        .map(|(item, _)| item.def_id())
        .filter(|def| guarded(|| harness::is_harness_main(*def)).unwrap_or(false))
        .collect();
    let callees = if level == Level::N3 {
        guarded(|| inline_candidates(&bodies, &harness))
    } else {
        None
    };
    let by_def: std::collections::HashMap<rustc_public::DefId, &Body> = bodies.iter().map(|(item, body)| (item.def_id(), body)).collect();

    // A constant with a literal initializer has no MIR body. If the literal comes from the
    // build configuration, the constant gets a record that names its source.
    let known: HashSet<String> = bodies.iter().map(|(item, _)| item.name()).collect();
    let literal: Vec<Line> = if level == Level::N3 {
        Vec::new()
    } else {
        guarded(|| {
            rustc_middle::ty::tls::with(|tcx| {
                config::literal_constants(tcx)
                    .into_iter()
                    .filter(|(name, _, _)| !known.contains(name))
                    .map(|(name, identity, span)| {
                        Line::full(config_record(name, identity, rustc_public::rustc_internal::stable(span), level, target))
                    })
                    .collect()
            })
        })
        .unwrap_or_default()
    };

    bodies
        .iter()
        .filter_map(|(item, body)| {
            if harness.contains(&item.def_id()) {
                let name = guarded(harness::record_name).unwrap_or_else(|| format!("{}::{{test-harness-main}}", item.name()));
                // The harness has no N3 record: the compare uses its N2 record.
                if level == Level::N3 {
                    return None;
                }
                return Some(Line::full(
                    guarded(|| harness_record(name.clone(), body, level, target)).unwrap_or_else(|| failed_record(name, level, target)),
                ));
            }
            let name = item.name();
            // The descriptor of a `#[test]` function: its text names the crate `test` by one path
            // in each tree.
            let test_crate = guarded(|| test_crate_path(*item)).flatten();
            guarded(|| {
                // The printer reads the constants of this body.
                let _reader =
                    rustc_middle::ty::tls::with(|tcx| config::Reader::set(rustc_public::rustc_internal::internal(tcx, item.def_id()).as_local()));
                let Some(callees) = &callees else {
                    if level == Level::N3 {
                        return None;
                    }
                    let generics = generics_text(*item);
                    // [R93.3-1] The key comes first: the places with no print, and the names of the
                    // expanded code (a part of the key and of the record).
                    let unique_before = print::unique_count();
                    let early = (level == Level::N0 && keys.is_some()).then(|| body_names(*item));
                    let key = match (&keys, &early) {
                        (Some(keys), Some(names)) if print::unique_count() == unique_before => parts::timed(parts::Part::Key, || {
                            rustc_middle::ty::tls::with(|tcx| {
                                let def = rustc_public::rustc_internal::internal(tcx, item.def_id());
                                let places = guarded(|| keys.places(tcx, def)).flatten()?;
                                let flags = format!("{} {:?}", item.requires_monomorphization(), test_crate);
                                // [R99.8-1] The lines of the names are relative to their items, in the
                                // file of the span of the record (design 99.8).
                                let file = guarded(|| body.span.get_filename()).unwrap_or_default();
                                let parts = [
                                    generics.clone(),
                                    places,
                                    names.as_deref().map_or_else(|| "null".to_string(), |names| names_key(keys, &file, names)),
                                    flags,
                                ];
                                let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
                                keys.key(tcx, def, &parts)
                            })
                        }),
                        _ => None,
                    };
                    if let (Some(keys), Some(key)) = (&keys, &key)
                        && keys.is_known(key)
                    {
                        parts::count_pointer();
                        return Some(Line::Pointer(key.clone()));
                    }
                    let early_names = early;
                    let mut found = record(name.clone(), body, level, target, &[], &generics, Some(item.def_id()));
                    if level == Level::N0 {
                        parts::timed(parts::Part::Reach, || add_reach(&mut found, *item, body));
                        parts::timed(parts::Part::Forms, || add_forms(&mut found, *item, body));
                        // [R101.4-1] The callees of a closure of the intent crate (design 101).
                        if found.name.starts_with(INTENT_CRATE) && found.name.contains("{closure#") {
                            found.callee_texts = guarded(|| callee_texts(body)).unwrap_or_default();
                        }
                        // [R103.6-1] The definition paths of the items that a record of the
                        // intent crate names (design 103).
                        if found.name.starts_with(INTENT_CRATE) {
                            found.def_paths = guarded(|| def_paths(body)).unwrap_or_default();
                        }
                        if found.name.starts_with(INTENT_CRATE) && found.name.contains("{closure#") {
                            found.variant_fields = guarded(|| variant_fields(body)).unwrap_or_default();
                        }
                        let reach_started = std::time::Instant::now();
                        found.live_callees = guarded(|| reach::live_callees(item.def_id(), body, &by_def)).flatten();
                        if let Some((sure, ends)) = guarded(|| reach::sure_callees(item.def_id(), body, &by_def)).flatten() {
                            found.sure_callees = Some(sure);
                            found.sure_ends = Some(ends).filter(|ends| !ends.is_empty());
                        }
                        // No list: the driver failed. The marker makes the body opaque.
                        found.adts = guarded(|| reach::adts(body)).unwrap_or_else(|| vec!["?".to_string()]);
                        // A type alias of a crate outside the workspace: an entry `alias PATH`.
                        let aliases = guarded(|| {
                            rustc_middle::ty::tls::with(|tcx| {
                                let local = rustc_public::rustc_internal::internal(tcx, item.def_id()).as_local();
                                local.map(|local| config::aliases(tcx, local).iter().map(|path| format!("alias {path}")).collect::<Vec<_>>())
                            })
                        });
                        found.adts.extend(aliases.flatten().unwrap_or_else(|| vec!["?".to_string()]));
                        // The items and the types by the resolution of the compiler (batch 5o).
                        let uses = guarded(|| {
                            rustc_middle::ty::tls::with(|tcx| {
                                let local = rustc_public::rustc_internal::internal(tcx, item.def_id()).as_local();
                                local.map(|local| config::uses(tcx, local))
                            })
                        });
                        for entry in uses.flatten().unwrap_or_else(|| vec!["?".to_string()]) {
                            if !found.adts.contains(&entry) {
                                found.adts.push(entry);
                            }
                        }
                        parts::add(parts::Part::Reach, reach_started);
                        // The names of the expanded code (batch 5p). No list: the marker `?` in
                        // `adts` makes the body opaque.
                        let names = early_names.unwrap_or_else(|| body_names(*item));
                        match names {
                            Some(names) => {
                                found.names = names;
                            }
                            None => {
                                if !found.adts.iter().any(|entry| entry == "?") {
                                    found.adts.push("?".to_string());
                                }
                            }
                        }
                    }
                    // [R93.3-1] A record whose work called `unique` gets no key.
                    let key = key.filter(|_| print::unique_count() == unique_before);
                    return Some(Line::Full(Box::new(found), key));
                };
                let mut inlined = Vec::new();
                let full = inline::inline_calls_named(body, callees, inline::Scope::All, &mut inlined)?;
                // The N3 term comes from a body with only the loop-free callees inlined: a body
                // with all callees inlined often has a loop (from one callee) and then no term.
                // If that body has too many paths for a term, the next tries inline only the
                // small, then the tiny loop-free callees. The text and the term are two separate normal forms
                // of the same behavior.
                let mut tries = Vec::new();
                if normalize::is_loop_free(&full) {
                    tries.push(full.clone());
                }
                for scope in [inline::Scope::LoopFree, inline::Scope::SmallLoopFree, inline::Scope::TinyLoopFree] {
                    tries.push(inline::inline_calls(body, callees, scope).unwrap_or_else(|| body.clone()));
                }
                let mut found = record(name.clone(), &full, level, target, &tries, &generics_text(*item), Some(item.def_id()));
                inlined.sort();
                found.inlined = inlined;
                Some(Line::full(found))
            })
            .unwrap_or_else(|| Some(Line::full(failed_record(name, level, target))))
            .map(|line| {
                let Line::Full(mut found, key) = line else { return line };
                if let Some(path) = &test_crate {
                    let (from, to) = (format!("{path}::"), "test::");
                    found.text = found.text.replace(&from, to);
                    found.shape = found.shape.replace(&from, to);
                    found.term = found.term.map(|term| term.replace(&from, to));
                }
                Line::Full(found, key)
            })
        })
        .chain(literal)
        .collect()
}

/// True if the build asks for no forms of the equivalence check (`SEMILLA_MIR_FORMS=off`): the
/// second build after an internal compiler error (design 61.9, part 0).
fn forms_off() -> bool {
    std::env::var("SEMILLA_MIR_FORMS").is_ok_and(|value| value == "off")
}

/// Adds the data of the equivalence check to the record of a body (design 61, parts B and C):
/// the form, the forms of the callees, the constant values, the instances, and the `dyn`
/// conversions. Each extraction step runs in a guard. A failed step gives the form the mark
/// "no form: <cause>" (the check then says "not decided: Semilla has no form of this body"),
/// and the other data of the step stays empty. The steps ask the compiler only for data that
/// exists for the item (`safe.rs`), so a step never stops the build.
fn add_forms(found: &mut BodyRecord, item: CrateItem, body: &Body) {
    if forms_off() {
        let cause = safe::no_form("the driver stopped the compiler with an internal compiler error, so Semilla built the crate again with no forms");
        found.q = serde_json::to_string(&ir::Ir {
            u: Some(cause),
            ..ir::Ir::default()
        })
        .ok();
        return;
    }
    let form = guarded(|| {
        ir::build(
            body,
            Some(item.def_id()),
            rustc_middle::ty::tls::with(|tcx| Some(ir::Gen::of_session(tcx))),
        )
    })
    .unwrap_or_else(|| ir::Ir {
        u: Some(safe::no_form("the driver failed to read the body")),
        ..ir::Ir::default()
    });
    match guarded(|| ir::std_callees(&form, body)) {
        Some(callees) => found.qx = (!callees.is_empty()).then(|| serde_json::to_string(&callees).unwrap_or_default()),
        None => found.qx = None,
    }
    found.q = serde_json::to_string(&form).ok();
    found.cv = guarded(|| ir::const_values(item)).unwrap_or_default();
    found.sv = guarded(|| ir::static_initials(item)).unwrap_or_default();
    if !item.requires_monomorphization() {
        found.inst = guarded(|| instances::of(body)).unwrap_or_default();
    }
    found.dyn_casts = guarded(|| instances::dyn_casts(body)).unwrap_or_default();
}

/// For the item that `#[test]` makes for a test function (the test descriptor): the path
/// that the printer gives to the crate `test`, if it is not `test`.
///
/// The printer names a crate through an `extern crate` item of the local crate, if the crate
/// root has one. `#[test]` adds `extern crate test;` next to each test function. So a test
/// function in the crate root (the usual form of a file in `tests/`) changes the path of each
/// descriptor type from `test::TestDesc` to `<crate>::test::TestDesc`. The reader finds the
/// source position in a descriptor by the path `test::TestDesc`, and with the other path the
/// line of each test was a part of the compare: a new test above gave a changed MIR text for
/// each test below it (batch 6b, part 1, case 4). The record has the plain path in each case.
///
/// The identity comes from the compiler: a `static` or a `const` whose type is `TestDescAndFn`
/// of the crate `test`. A type of the user with this name is in a different crate.
fn test_crate_path(item: CrateItem) -> Option<String> {
    use rustc_hir::def::DefKind;
    rustc_middle::ty::tls::with(|tcx| {
        let def = rustc_public::rustc_internal::internal(tcx, item.def_id());
        // The compiler of today makes a `static`. An older compiler made a `const`.
        if !matches!(tcx.def_kind(def), DefKind::Static { .. } | DefKind::Const) {
            return None;
        }
        let rustc_middle::ty::Adt(adt, _) = tcx.type_of(def).instantiate_identity().skip_norm_wip().kind() else {
            return None;
        };
        let krate = adt.did().krate;
        if krate == rustc_span::def_id::LOCAL_CRATE
            || tcx.crate_name(krate) != rustc_span::sym::test
            || tcx.item_name(adt.did()).as_str() != "TestDescAndFn"
        {
            return None;
        }
        let path = tcx.def_path_str(krate.as_def_id());
        (path != "test").then_some(path)
    })
}

/// The place of the outermost macro call of a body from a macro expansion.
fn body_site(body: &Body) -> Option<(String, usize, usize)> {
    rustc_middle::ty::tls::with(|tcx| {
        let span = rustc_public::rustc_internal::internal(tcx, body.span);
        if span.from_expansion() { made::place(tcx, span) } else { None }
    })
}

/// The record of a constant with no MIR body whose value comes from the build configuration.
/// The text names the source and not the value.
fn config_record(name: String, identity: String, span: rustc_public::ty::Span, level: Level, target: &str) -> BodyRecord {
    let mut found = failed_record(name, level, target);
    found.text = format!("const _ = opaque(@{identity});");
    found.shape = "const".to_string();
    found.indirect = Vec::new();
    found.loop_free = true;
    found.span = guarded(|| {
        let lines = span.get_lines();
        SpanInfo {
            file: span.get_filename(),
            line_start: lines.start_line,
            line_end: lines.end_line,
            range: None,
        }
    });
    found.config = vec![identity];
    found
}

/// The record of the `main` function of the test harness. The text names the test runner and not
/// the list of the tests (see `harness.rs`). A body with an unknown form keeps its full text.
fn harness_record(name: String, body: &Body, level: Level, target: &str) -> BodyRecord {
    let mut found = record(name, body, level, target, &[], "", None);
    if let Some(text) = harness::text(body) {
        found.shape.clone_from(&text);
        found.text = text;
        found.term = None;
    }
    // The span of generated code has no line of the user.
    found.span = None;
    found.elements = None;
    found.graph = None;
    found
}

/// Runs `f`. Returns `None` if it panics. A panic in `rustc_public` for one body must not stop the
/// compile of the crate.
pub(crate) fn guarded<T>(f: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(f)).ok()
}

/// A record for a body that the driver could not read. Its text is unique, so it is never equal
/// to another body.
fn failed_record(name: String, level: Level, target: &str) -> BodyRecord {
    BodyRecord {
        name,
        value: false,
        level: level.name(),
        text: print::unique("failed_body"),
        shape: print::unique("failed_body"),
        callees: Vec::new(),
        loop_free: false,
        term: None,
        span: None,
        site: None,
        target: target.to_string(),
        externals: Vec::new(),
        // A property claim must not read a body with no record as examined.
        indirect: if level == Level::N0 {
            vec!["the driver failed to read a body".into()]
        } else {
            Vec::new()
        },
        reach_types: Vec::new(),
        drop_types: Vec::new(),
        drop_calls: Vec::new(),
        impl_of: Vec::new(),
        drop_of: None,
        live_callees: None,
        sure_callees: None,
        sure_ends: None,
        inlined: Vec::new(),
        adts: Vec::new(),
        names: Vec::new(),
        param_types: Vec::new(),
        const_types: Vec::new(),
        config: Vec::new(),
        elements: None,
        graph: None,
        q: None,
        qx: None,
        cv: Vec::new(),
        sv: Vec::new(),
        inst: Vec::new(),
        dyn_casts: Vec::new(),
        callee_texts: Vec::new(),
        def_paths: Vec::new(),
        variant_fields: Vec::new(),
    }
}

/// The generic type and const parameters of an item, with the parameters of its parents (an
/// impl, the function of a closure): ` generics <A#0, B#1>`, or empty for an item with none.
///
/// The body prints a type parameter by its name (`A`), and a caller gives the generic arguments
/// by position (`size::<u8, u64>`). A step that changes the order of the parameters changes the
/// map from names to positions, and no body text shows it (batch 5e). This text shows it.
/// The prefix of a record name of the intent crate (design 78).
const INTENT_CRATE: &str = "semilla_claims::";

/// [R103.6-1] The items of a tree that a body names by a visible path that is not the path of
/// the definition: the printed path (the visible path through a facade, as the printer of the
/// canonical text gives it) and the path of the definition with the same facade. The items are
/// the type constructors and the functions in the types of the locals and of the callees. Only
/// a path through a facade (`before::`, `after::`) gets an entry: a tree prints its own items
/// by the path of the definition, so the two texts then name one item by one path.
fn def_paths(body: &Body) -> Vec<(String, String)> {
    let mut types: Vec<rustc_public::ty::Ty> = body.locals().iter().map(|local| local.ty).collect();
    for block in &body.blocks {
        if let rustc_public::mir::TerminatorKind::Call { func, .. } = &block.terminator.kind
            && let Ok(ty) = func.ty(body.locals())
        {
            types.push(ty);
        }
    }
    rustc_middle::ty::tls::with(|tcx| {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut seen: HashSet<rustc_span::def_id::DefId> = HashSet::new();
        for ty in types {
            let internal = rustc_public::rustc_internal::internal(tcx, ty);
            for arg in internal.walk() {
                let Some(ty) = arg.as_type() else { continue };
                let def = match ty.kind() {
                    rustc_middle::ty::Adt(adt, _) => adt.did(),
                    rustc_middle::ty::FnDef(def, _) | rustc_middle::ty::Foreign(def) => *def,
                    _ => continue,
                };
                if def.is_local() || !seen.insert(def) {
                    continue;
                }
                let printed = rustc_middle::ty::print::with_no_trimmed_paths!(tcx.def_path_str(def));
                let Some((facade, _)) = printed.split_once("::").filter(|(facade, _)| ["before", "after"].contains(facade)) else {
                    continue;
                };
                let defined = rustc_middle::ty::print::with_no_visible_paths!(rustc_middle::ty::print::with_no_trimmed_paths!(tcx.def_path_str(def)));
                let defined = format!("{facade}::{defined}");
                if defined != printed {
                    out.push((printed, defined));
                }
            }
        }
        out.sort();
        out
    })
}

/// [R103.7-2] The count of the fields of each variant of each enum in the types of the locals of
/// a body: the definition path of the variant and the count.
fn variant_fields(body: &Body) -> Vec<(String, usize)> {
    rustc_middle::ty::tls::with(|tcx| {
        let mut out: Vec<(String, usize)> = Vec::new();
        let mut seen: HashSet<rustc_span::def_id::DefId> = HashSet::new();
        for local in body.locals() {
            let internal = rustc_public::rustc_internal::internal(tcx, local.ty);
            for arg in internal.walk() {
                let Some(ty) = arg.as_type() else { continue };
                let rustc_middle::ty::Adt(adt, _) = ty.kind() else { continue };
                if !adt.is_enum() || !seen.insert(adt.did()) {
                    continue;
                }
                for variant in adt.variants() {
                    out.push((
                        rustc_middle::ty::print::with_no_visible_paths!(rustc_middle::ty::print::with_no_trimmed_paths!(
                            tcx.def_path_str(variant.def_id)
                        )),
                        variant.fields.len(),
                    ));
                }
            }
        }
        out.sort();
        out
    })
}

/// [R101.4-1] The largest callee (blocks) whose text a closure of the intent crate gets.
const CALLEE_TEXT_BLOCKS: usize = 24;

/// [R101.4-1] The canonical texts of the small callees of a body, to depth 2: the def path of
/// each callee with a body (no intrinsic) of at most [`CALLEE_TEXT_BLOCKS`] blocks, and its
/// canonical text with its generic parameters. The text is the generic body of the callee (for
/// a crate outside the workspace, the MIR that the crate gives).
fn callee_texts(body: &Body) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut todo: Vec<(Body, usize)> = vec![(body.clone(), 0)];
    while let Some((current, depth)) = todo.pop() {
        for block in &current.blocks {
            let rustc_public::mir::TerminatorKind::Call { func, .. } = &block.terminator.kind else {
                continue;
            };
            let Ok(ty) = func.ty(current.locals()) else { continue };
            let TyKind::RigidTy(RigidTy::FnDef(def, _)) = ty.kind() else { continue };
            let (path, intrinsic) = rustc_middle::ty::tls::with(|tcx| {
                let id = rustc_public::rustc_internal::internal(tcx, def.def_id());
                (
                    rustc_middle::ty::print::with_no_trimmed_paths!(tcx.def_path_str(id)),
                    tcx.intrinsic(id).is_some(),
                )
            });
            if intrinsic || out.iter().any(|(known, _)| *known == path) {
                continue;
            }
            let item = CrateItem(def.def_id());
            let Some(callee) = guarded(|| if item.has_body() { item.body() } else { None }).flatten() else {
                continue;
            };
            if callee.blocks.len() > CALLEE_TEXT_BLOCKS {
                continue;
            }
            let Some(mut text) = guarded(|| normalize::canonical_text(&normalize::canonical_body(&callee)).text) else {
                continue;
            };
            let generics = generics_text(item);
            if !generics.is_empty()
                && let Some(end) = text.find(" {\n")
            {
                text.insert_str(end, &generics);
            }
            out.push((path, text));
            if depth < 1 {
                todo.push((callee, depth + 1));
            }
        }
    }
    out
}

fn generics_text(item: CrateItem) -> String {
    let params = rustc_middle::ty::tls::with(|tcx| {
        let mut params = Vec::new();
        let mut def_id = Some(rustc_public::rustc_internal::internal(tcx, item.def_id()));
        while let Some(id) = def_id {
            let generics = tcx.generics_of(id);
            for param in generics.own_params.iter().rev() {
                if !matches!(param.kind, rustc_middle::ty::GenericParamDefKind::Lifetime) {
                    params.push(format!("{}#{}", param.name, param.index));
                }
            }
            def_id = generics.parent;
        }
        params.reverse();
        params
    });
    if params.is_empty() {
        String::new()
    } else {
        format!(" generics <{}>", params.join(", "))
    }
}

/// Returns the body of an item. For an item without generic parameters, this is the body of its
/// instance, with all constants evaluated (also the promoted constants).
fn item_body(item: CrateItem) -> Option<Body> {
    if !item.has_body() {
        return None;
    }
    if !item.requires_monomorphization()
        && let Some(body) = Instance::try_from(item).ok().and_then(|instance| instance.body())
    {
        return Some(body);
    }
    item.body()
}

/// [R93.3-1] The places of a body: its canonical body (with the old number of each local), the
/// source ranges of its elements, its span, and its macro call. They are parts of the key of
/// the record, so the driver makes them before the print.
struct Places {
    canonical: Body,
    order: Vec<usize>,
    elements: Option<spans::Elements>,
    span: Option<SpanInfo>,
    site: Option<(String, usize, usize)>,
}

/// The places of a body (see [`Places`]).
fn places(body: &Body, level: Level, item: Option<rustc_public::DefId>) -> Places {
    let text_started = std::time::Instant::now();
    let (canonical, order) = normalize::canonical_body_with_order(body);
    let span = guarded(|| {
        let lines = body.span.get_lines();
        SpanInfo {
            file: body.span.get_filename(),
            line_start: lines.start_line,
            line_end: lines.end_line,
            range: if level == Level::N0 { spans::body_range(body.span) } else { None },
        }
    });
    let site = if level == Level::N0 {
        guarded(|| body_site(body)).flatten()
    } else {
        None
    };
    parts::add_time(parts::Part::Text, text_started);
    // [R93.5-1] The source ranges are a part of their own.
    let elements = if level == Level::N0 {
        parts::timed(parts::Part::Elements, || {
            guarded(|| spans::elements(&canonical, item, Some((body, &order))))
        })
    } else {
        None
    };
    Places {
        canonical,
        order,
        elements,
        span,
        site,
    }
}

/// [R93.3-1] The names of the expanded code of an item (batch 5p), or `None` (no list).
fn body_names(item: CrateItem) -> Option<Vec<NameRecord>> {
    let names = parts::timed(parts::Part::Names, || {
        guarded(|| {
            rustc_middle::ty::tls::with(|tcx| {
                let local = rustc_public::rustc_internal::internal(tcx, item.def_id()).as_local();
                local.map(|local| config::names(tcx, local))
            })
        })
    });
    names.flatten().map(|names| {
        names
            .into_iter()
            .map(|(name, count)| NameRecord {
                word: name.word,
                member: name.member,
                qual: name.qual,
                prefix: name.prefix,
                mac: name.mac,
                line: name.line,
                count,
                rival: name.rival,
            })
            .collect()
    })
}

/// [R99.8-1] The names of a body as a part of its key (design 99.8): each name with its line
/// relative to its item in `file`, and the lines of the place names in its rival text, relative
/// to their items.
fn names_key(keys: &bodykey::Keys, file: &str, names: &[NameRecord]) -> String {
    let mut out = String::new();
    for name in names {
        let mut lines: Vec<String> = Vec::new();
        let rival = name.rival.as_ref().map(|rival| {
            let _ = anchors::text_lines(rival, &mut |file, line| {
                lines.push(keys.relative_line(file, line));
                None
            });
            anchors::text_lines(rival, &mut |_, _| Some(0)).unwrap_or_else(|| rival.clone())
        });
        out.push_str(&to_json(&(
            &name.word,
            name.member,
            &name.qual,
            name.prefix,
            &name.mac,
            name.count,
            rival,
            keys.relative_line(file, crate::cast::count_i64(name.line)),
            lines,
        )));
        out.push('\n');
    }
    out
}

/// The JSON text of a part of a key.
fn to_json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

/// The canonical text of a body, with the generic parameters on the first line (the
/// signature), and the lines of the pattern constants that are not configuration-free.
fn record_text(canonical: &Body, body: &Body, generics: &str) -> (normalize::Canonical, Vec<String>) {
    let mut printed = normalize::canonical_text(canonical);
    if !generics.is_empty()
        && let Some(end) = printed.text.find(" {\n")
    {
        printed.text.insert_str(end, generics);
    }
    // A pattern constant that is not configuration-free has no operand: the text names it, and
    // the body gets no term (see `config.rs`).
    let patterns = rustc_middle::ty::tls::with(|tcx| config::pattern_lines(rustc_public::rustc_internal::internal(tcx, body.span)));
    for line in &patterns {
        printed.text.push_str(line);
        printed.text.push('\n');
    }
    (printed, patterns)
}

/// The term of the first body of `term_tries` that is loop-free and gives a term.
fn first_term(term_tries: &[Body], generics: &str) -> Option<String> {
    let mut found = None;
    let mut previous: Option<String> = None;
    for candidate in term_tries {
        let canonical = normalize::canonical_body(candidate);
        if !normalize::is_loop_free(&canonical) {
            continue;
        }
        // The same body as the try before has the same (missing) term.
        let text = normalize::canonical_text(&canonical).text;
        if previous.as_ref() == Some(&text) {
            continue;
        }
        previous = Some(text);
        found = body_term(&canonical, generics);
        if found.is_some() {
            break;
        }
    }
    found
}

/// The callees of the text, then each other callee that the compiler resolves.
fn record_callees(mut callees: Vec<String>, canonical: &Body) -> Vec<String> {
    for callee in guarded(|| resolved_callees(canonical)).unwrap_or_default() {
        if !callees.contains(&callee) {
            callees.push(callee);
        }
    }
    callees
}

/// Builds the record of a body. The term comes from the first body of `term_tries` that is
/// loop-free and gives a term (each one has the same behavior as `body`). Without tries, the
/// term comes from `body`.
fn record(
    name: String,
    body: &Body,
    level: Level,
    target: &str,
    term_tries: &[Body],
    generics: &str,
    item: Option<rustc_public::DefId>,
) -> BodyRecord {
    let Places {
        canonical,
        order,
        elements,
        span,
        site,
    } = places(body, level, item);
    let text_started = std::time::Instant::now();
    let (printed, patterns) = record_text(&canonical, body, generics);
    let loop_free = normalize::is_loop_free(&canonical);
    // No level uses an N0 term, so the driver does not build it.
    let term = if level == Level::N0 || !patterns.is_empty() {
        None
    } else if term_tries.is_empty() {
        loop_free.then(|| body_term(&canonical, generics)).flatten()
    } else {
        first_term(term_tries, generics)
    };
    let value = item.is_some_and(|def| matches!(CrateItem(def).kind(), rustc_public::ItemKind::Const | rustc_public::ItemKind::Static));
    parts::add(parts::Part::Text, text_started);
    let _ = &order;
    // The graph comes from the MIR before the N0 rules (design 60, reading 2).
    let graph = if level == Level::N0 {
        parts::timed(parts::Part::Graph, || guarded(|| graph::build(body, item)))
    } else {
        None
    };
    let text_started = std::time::Instant::now();
    let found = BodyRecord {
        name,
        value,
        level: level.name(),
        text: printed.text,
        shape: normalize::shape(&canonical),
        callees: record_callees(printed.callees, &canonical),
        loop_free,
        term,
        span,
        site,
        target: target.to_string(),
        externals: if level == Level::N0 {
            guarded(|| external_calls(&canonical)).unwrap_or_default()
        } else {
            Vec::new()
        },
        indirect: if level == Level::N0 {
            guarded(|| indirect_calls(&canonical)).unwrap_or_else(|| vec!["the driver failed to list the calls".into()])
        } else {
            Vec::new()
        },
        reach_types: Vec::new(),
        drop_types: Vec::new(),
        drop_calls: Vec::new(),
        impl_of: Vec::new(),
        drop_of: None,
        live_callees: None,
        sure_callees: None,
        sure_ends: None,
        inlined: Vec::new(),
        adts: Vec::new(),
        names: Vec::new(),
        param_types: Vec::new(),
        const_types: Vec::new(),
        config: printed.config,
        elements,
        graph,
        q: None,
        qx: None,
        cv: Vec::new(),
        sv: Vec::new(),
        inst: Vec::new(),
        dyn_casts: Vec::new(),
        callee_texts: Vec::new(),
        def_paths: Vec::new(),
        variant_fields: Vec::new(),
    };
    parts::add_time(parts::Part::Text, text_started);
    found
}

/// Adds the code that the body can run with no direct call (see `reach.rs`). At n0 only.
fn add_reach(record: &mut BodyRecord, item: CrateItem, body: &Body) {
    let Some(found) = guarded(|| reach::body_reach(item.def_id(), body)) else {
        record.indirect.push("the driver failed to list the types of a body".into());
        return;
    };
    for callee in found.callees {
        if !record.callees.contains(&callee) {
            record.callees.push(callee);
        }
    }
    for def_id in found.extern_values {
        let path = reach::printed_path(def_id);
        if !record.externals.iter().any(|external| external.path == path) {
            let (krate, def) = reach::origin(def_id);
            record.externals.push(External {
                path,
                badges: Vec::new(),
                krate,
                def,
            });
        }
    }
    record.indirect.extend(found.gaps);
    let refs = |found: BTreeSet<(String, String)>| found.into_iter().map(|(path, krate)| DropType { path, krate }).collect::<Vec<_>>();
    record.reach_types = refs(found.types);
    record.param_types = refs(found.params);
    record.const_types = refs(found.consts);
    record.drop_types = found.drops.into_iter().map(|(path, krate)| DropType { path, krate }).collect();
    record.drop_calls = found.drop_calls.into_iter().map(|(path, call)| DropCall { path, call }).collect();
    match guarded(|| reach::impl_header(item.def_id())) {
        Some((impl_of, drop_of)) => {
            record.impl_of = impl_of;
            record.drop_of = drop_of;
        }
        None => record.indirect.push("the driver failed to read the impl of a body".into()),
    }
}

/// True if a type or its arguments contain a type parameter, a `const` parameter, or an alias (a
/// generic type).
pub(crate) fn is_generic<T: rustc_public::visitor::Visitable>(item: &T) -> bool {
    struct Find;
    impl rustc_public::visitor::Visitor for Find {
        type Break = ();
        fn visit_ty(&mut self, ty: &rustc_public::ty::Ty) -> std::ops::ControlFlow<()> {
            match ty.kind() {
                TyKind::Param(_) | TyKind::Alias(..) | TyKind::Bound(..) => std::ops::ControlFlow::Break(()),
                TyKind::RigidTy(_) => rustc_public::visitor::Visitable::super_visit(ty, self),
            }
        }
        // A `const` parameter is generic too (`[usize; N]`). rustc stops with an internal error
        // if the driver asks for the impl of a call with such an argument.
        fn visit_const(&mut self, constant: &rustc_public::ty::TyConst) -> std::ops::ControlFlow<()> {
            use rustc_public::ty::TyConstKind;
            match constant.kind() {
                TyConstKind::Param(_) | TyConstKind::Bound(..) | TyConstKind::Unevaluated(..) => std::ops::ControlFlow::Break(()),
                _ => rustc_public::visitor::Visitable::super_visit(constant, self),
            }
        }
    }
    item.visit(&mut Find).is_break()
}

/// The calls in a body whose target the driver cannot resolve (A3): a call through a function
/// pointer, a call of a trait method on a trait object, and a call of a trait method on a type
/// parameter. A call of a trait method on a known type resolves to its impl: that is a callee.
fn indirect_calls(body: &Body) -> Vec<String> {
    use rustc_public::mir::TerminatorKind;
    use rustc_public::ty::{AssocContainer, GenericArgKind};
    let mut found = Vec::new();
    for block in &body.blocks {
        let TerminatorKind::Call { func, .. } = &block.terminator.kind else {
            continue;
        };
        let Ok(ty) = func.ty(body.locals()) else {
            found.push("a call with no known type".to_string());
            continue;
        };
        match ty.kind() {
            TyKind::RigidTy(RigidTy::FnPtr(_)) => found.push("a call through a function pointer".to_string()),
            TyKind::RigidTy(RigidTy::FnDef(def, args)) => {
                let trait_method = def.associated_item().is_some_and(|item| item.container == AssocContainer::Trait);
                if !trait_method {
                    continue;
                }
                let self_ty = args.0.first().and_then(|arg| match arg {
                    GenericArgKind::Type(ty) => Some(*ty),
                    _ => None,
                });
                match self_ty.map(|ty| ty.kind()) {
                    Some(TyKind::RigidTy(RigidTy::Dynamic(..))) => found.push(format!("a call of `{}` on a trait object", def.name())),
                    Some(TyKind::RigidTy(RigidTy::FnPtr(_))) => found.push(format!("a call of `{}` on a function pointer", def.name())),
                    Some(TyKind::RigidTy(RigidTy::Ref(_, inner, _))) if matches!(inner.kind(), TyKind::RigidTy(RigidTy::Dynamic(..))) => {
                        found.push(format!("a call of `{}` on a trait object", def.name()));
                    }
                    _ if is_generic(&args) => found.push(format!("a call of `{}` on a type parameter", def.name())),
                    _ => {}
                }
            }
            _ => found.push("a call of an unknown kind".to_string()),
        }
    }
    found
}

/// The local impl methods that the trait method calls of a body resolve to (A3). The callee list
/// of the printer names the trait item, not the impl body that runs.
fn resolved_callees(body: &Body) -> Vec<String> {
    use rustc_public::mir::TerminatorKind;
    use rustc_public::ty::AssocContainer;
    let mut found = Vec::new();
    for block in &body.blocks {
        let TerminatorKind::Call { func, .. } = &block.terminator.kind else {
            continue;
        };
        let Ok(ty) = func.ty(body.locals()) else { continue };
        let TyKind::RigidTy(RigidTy::FnDef(def, args)) = ty.kind() else {
            continue;
        };
        if !def.associated_item().is_some_and(|item| item.container == AssocContainer::Trait) || is_generic(&args) {
            continue;
        }
        if let Ok(instance) = Instance::resolve(def, &args)
            && instance.def.krate().is_local
        {
            found.push(instance.def.name());
        }
    }
    found
}

/// Returns the term text of a canonical loop-free body, with the line of the build rules first.
fn body_term(canonical: &Body, generics: &str) -> Option<String> {
    term::body_term(canonical, generics).map(|term| {
        let text = normalize::stable_closure_names(&term.text);
        format!(";rules {}\n{text}", term.rules.join(" "))
    })
}

/// Returns the functions that N3 can inline: local, without generic parameters, with the Rust
/// ABI, without `#[track_caller]`, not in a cycle of the call graph, and small.
///
/// In the test build of a binary crate, the `main` function of the test harness has the def path
/// of the `main` function of the user. The harness is not a candidate, and its name is not in
/// the index: a call of `main` must find the body of the user.
fn inline_candidates(bodies: &[(CrateItem, Body)], harness: &HashSet<rustc_public::DefId>) -> inline::Callees {
    let names: Vec<String> = bodies
        .iter()
        .map(|(item, _)| {
            if harness.contains(&item.def_id()) {
                format!("{}::{{test-harness-main}}", item.name())
            } else {
                item.name()
            }
        })
        .collect();
    let index: HashMap<&str, usize> = names.iter().enumerate().map(|(i, name)| (name.as_str(), i)).collect();
    let edges: Vec<Vec<usize>> = bodies
        .iter()
        .map(|(_, body)| {
            body.blocks
                .iter()
                .filter_map(|block| inline::direct_local_callee(&block.terminator.kind))
                .filter_map(|callee| index.get(callee.as_str()).copied())
                .collect()
        })
        .collect();
    let recursive = in_cycles(&edges);

    let mut callees = HashMap::new();
    let mut loop_free = HashSet::new();
    for (position, (item, body)) in bodies.iter().enumerate() {
        if recursive.contains(&position) || item.requires_monomorphization() || harness.contains(&item.def_id()) {
            continue;
        }
        let TyKind::RigidTy(RigidTy::FnDef(def, _)) = item.ty().kind() else {
            continue;
        };
        if def.fn_sig().skip_binder().abi != Abi::Rust {
            continue;
        }
        let Ok(instance) = Instance::try_from(*item) else {
            continue;
        };
        if instance.requires_caller_location() {
            continue;
        }
        // An item that the build configuration selects is opaque (batch 5l).
        let selected =
            guarded(|| rustc_middle::ty::tls::with(|tcx| config::under_cfg(tcx, rustc_public::rustc_internal::internal(tcx, item.def_id()))))
                .unwrap_or(true);
        if selected {
            continue;
        }
        let statements: usize = body.blocks.iter().map(|block| block.statements.len()).sum();
        if body.blocks.len() > inline::MAX_CALLEE_BLOCKS || statements > inline::MAX_CALLEE_STATEMENTS {
            continue;
        }
        if normalize::is_loop_free(body) {
            loop_free.insert(names[position].clone());
        }
        callees.insert(names[position].clone(), body.clone());
    }
    inline::Callees { bodies: callees, loop_free }
}

/// Returns the nodes that are in a cycle of a graph: in a strongly connected component with more
/// than one node, or with an edge to itself. This is Tarjan's algorithm, without recursion.
fn in_cycles(edges: &[Vec<usize>]) -> HashSet<usize> {
    let count = edges.len();
    let mut index = vec![usize::MAX; count];
    let mut low = vec![0; count];
    let mut on_stack = vec![false; count];
    let mut stack = Vec::new();
    let mut next = 0;
    let mut result = HashSet::new();
    for start in 0..count {
        if index[start] != usize::MAX {
            continue;
        }
        let mut work = vec![(start, 0usize)];
        while let Some((node, edge)) = work.pop() {
            if edge == 0 {
                index[node] = next;
                low[node] = next;
                next += 1;
                stack.push(node);
                on_stack[node] = true;
            }
            if let Some(&target) = edges[node].get(edge) {
                work.push((node, edge + 1));
                if index[target] == usize::MAX {
                    work.push((target, 0));
                } else if on_stack[target] {
                    low[node] = low[node].min(index[target]);
                }
                continue;
            }
            if low[node] == index[node] {
                let mut component = Vec::new();
                loop {
                    let member = stack.pop().expect("the stack holds the component");
                    on_stack[member] = false;
                    component.push(member);
                    if member == node {
                        break;
                    }
                }
                if component.len() > 1 || edges[node].contains(&node) {
                    result.extend(component);
                }
            }
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[node]);
            }
        }
    }
    result
}

/// Splits the arguments into the level and the rustc arguments.
fn parse_args(args: &[String]) -> Option<(Level, &[String])> {
    let separator = args.iter().position(|arg| arg == "--")?;
    let ours = &args[1..separator];
    let level = match ours {
        [flag, value] if flag == "--level" => Level::parse(value)?,
        _ => return None,
    };
    Some((level, &args[separator + 1..]))
}
