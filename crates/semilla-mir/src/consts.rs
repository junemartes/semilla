//! The constant values of a body (design 61, part A).
//!
//! A value is known for a constant operand (a literal, a `const` item, an associated constant:
//! the compiler evaluates it), and for a local that the body writes one time from known values.
//! The rule follows the chains: `_3 = CheckedMul(const 60_u32, const 1000_u32)` gives the pair
//! `(60000, false)`, and `assert(!move (_3.1: bool))` has a known condition.
//!
//! A parameter that the body never writes (no assignment, no mutable borrow) has the value of
//! the input. A local that the body writes one time with a copy of such a parameter has that
//! value too. The value key of a check or a branch (`Mul u64 p0 60000`) names the operation and
//! each operand as a value: two keys that are equal give the same operation on the same values.

use rustc_public::mir::visit::{Location, MirVisitor, PlaceContext};
use rustc_public::mir::{BinOp, Body, Operand, Place, ProjectionElem, Rvalue, StatementKind, UnOp};
use rustc_public::ty::{RigidTy, Ty, TyKind};

/// A known value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Val {
    /// An integer, a `bool`, or a `char`: the bits (zero extended), the width, and the sign.
    Bits { v: u128, w: u32, s: bool },
    /// The result of a checked operation: the wrapped value and the overflow flag.
    Pair { v: u128, w: u32, s: bool, o: bool },
    /// The input value of the parameter with this local index.
    Param(usize),
}

/// The width and the sign of an integer type, a `bool`, or a `char`.
pub(crate) fn int_of(ty: Ty) -> Option<(u32, bool)> {
    match ty.kind() {
        TyKind::RigidTy(RigidTy::Bool) => Some((1, false)),
        TyKind::RigidTy(RigidTy::Char) => Some((32, false)),
        TyKind::RigidTy(RigidTy::Uint(uint)) => Some((crate::cast::bits(uint.num_bytes()), false)),
        TyKind::RigidTy(RigidTy::Int(int)) => Some((crate::cast::bits(int.num_bytes()), true)),
        _ => None,
    }
}

fn mask(w: u32) -> u128 {
    if w >= 128 { u128::MAX } else { (1u128 << w) - 1 }
}

fn signed(v: u128, w: u32) -> i128 {
    if w >= 128 {
        v.cast_signed()
    } else {
        (v << (128 - w)).cast_signed() >> (128 - w)
    }
}

/// The value of an evaluated constant operand of a scalar type, if the compiler can evaluate it.
pub(crate) fn const_bits(constant: &rustc_public::ty::MirConst, item: Option<rustc_public::DefId>) -> Option<Val> {
    let (w, s) = int_of(constant.ty())?;
    rustc_middle::ty::tls::with(|tcx| {
        let internal = rustc_public::rustc_internal::internal(tcx, constant);
        if rustc_middle::ty::TypeVisitableExt::has_param(&internal.ty()) {
            return None;
        }
        if let rustc_middle::mir::Const::Unevaluated(unevaluated, _) = internal
            && rustc_middle::ty::TypeVisitableExt::has_param(&unevaluated.args)
        {
            return None;
        }
        let typing = match item.map(|item| rustc_public::rustc_internal::internal(tcx, item)) {
            Some(def) => rustc_middle::ty::TypingEnv::post_analysis(tcx, def),
            None => rustc_middle::ty::TypingEnv::fully_monomorphized(),
        };
        let int = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| internal.try_eval_scalar_int(tcx, typing))).ok()??;
        Some(Val::Bits {
            v: int.to_bits_unchecked() & mask(w),
            w,
            s,
        })
    })
}

/// The known values of the locals of one body.
pub(crate) struct Consts {
    pub known: Vec<Option<Val>>,
    pub item: Option<rustc_public::DefId>,
    /// The locals of the body (for the types).
    decls: Vec<rustc_public::mir::LocalDecl>,
}

impl Consts {
    pub(crate) fn new(body: &Body, item: Option<rustc_public::DefId>) -> Consts {
        struct Writes(Vec<u32>);
        impl MirVisitor for Writes {
            fn visit_place(&mut self, place: &Place, context: PlaceContext, _location: Location) {
                if context.is_mutating()
                    && let Some(count) = self.0.get_mut(place.local)
                {
                    *count += 1;
                }
            }
        }
        let decls = body.locals().to_vec();
        let mut writes = Writes(vec![0; decls.len()]);
        writes.visit_body(body);
        let args = body.arg_locals().len();
        let mut consts = Consts {
            known: vec![None; decls.len()],
            item,
            decls,
        };
        // A parameter that the body never writes keeps the input value.
        for (index, known) in consts.known.iter_mut().enumerate().take(args + 1).skip(1) {
            if writes.0.get(index) == Some(&0) {
                *known = Some(Val::Param(index));
            }
        }
        // A chain of known locals needs one more round for each link.
        for _ in 0..8 {
            let mut changed = false;
            for block in &body.blocks {
                for statement in &block.statements {
                    let StatementKind::Assign(place, value) = &statement.kind else {
                        continue;
                    };
                    if !place.projection.is_empty()
                        || place.local <= args
                        || writes.0.get(place.local) != Some(&1)
                        || consts.known[place.local].is_some()
                    {
                        continue;
                    }
                    if let Some(found) = consts.rvalue(value) {
                        consts.known[place.local] = Some(found);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        consts
    }

    /// The value of an operand.
    pub(crate) fn operand(&self, operand: &Operand) -> Option<Val> {
        match operand {
            Operand::Constant(constant) => const_bits(&constant.const_, self.item),
            Operand::Copy(place) | Operand::Move(place) => self.place(place),
            Operand::RuntimeChecks(_) => None,
        }
    }

    fn place(&self, place: &Place) -> Option<Val> {
        let value = self.known.get(place.local).copied().flatten()?;
        match (place.projection.as_slice(), value) {
            ([], value) => Some(value),
            ([ProjectionElem::Field(index, _)], Val::Pair { v, w, s, o }) => match index {
                0 => Some(Val::Bits { v, w, s }),
                1 => Some(Val::Bits {
                    v: u128::from(o),
                    w: 1,
                    s: false,
                }),
                _ => None,
            },
            _ => None,
        }
    }

    fn rvalue(&self, rvalue: &Rvalue) -> Option<Val> {
        match rvalue {
            Rvalue::Use(value, _) => self.operand(value),
            Rvalue::CopyForDeref(place) => self.place(place),
            Rvalue::UnaryOp(op, value) => {
                let Val::Bits { v, w, s } = self.operand(value)? else { return None };
                match op {
                    UnOp::Not => Some(Val::Bits { v: !v & mask(w), w, s }),
                    UnOp::Neg if s => Some(Val::Bits {
                        v: v.wrapping_neg() & mask(w),
                        w,
                        s,
                    }),
                    _ => None,
                }
            }
            Rvalue::BinaryOp(op, left, right) => {
                let (Val::Bits { v: a, w, s }, Val::Bits { v: b, w: wb, .. }) = (self.operand(left)?, self.operand(right)?) else {
                    return None;
                };
                binary(*op, a, b, w, wb, s).map(|(v, w, s, _)| Val::Bits { v, w, s })
            }
            Rvalue::CheckedBinaryOp(op, left, right) => {
                let (Val::Bits { v: a, w, s }, Val::Bits { v: b, w: wb, .. }) = (self.operand(left)?, self.operand(right)?) else {
                    return None;
                };
                binary(*op, a, b, w, wb, s).map(|(v, w, s, o)| Val::Pair { v, w, s, o })
            }
            Rvalue::Cast(rustc_public::mir::CastKind::IntToInt, value, to) => {
                let Val::Bits { v, w, s } = self.operand(value)? else { return None };
                let (tw, ts) = int_of(*to)?;
                let wide = if s { signed(v, w).cast_unsigned() } else { v };
                Some(Val::Bits {
                    v: wide & mask(tw),
                    w: tw,
                    s: ts,
                })
            }
            _ => None,
        }
    }

    /// The value key of an operation (design 61, A1): the operation, the type, and each operand
    /// as a value. `None` if an operand is not a known value.
    pub(crate) fn key(&self, op: &str, operands: &[&Operand]) -> Option<String> {
        let mut parts = vec![op.to_string()];
        let ty = operands.first()?.ty(&self.decls).ok()?;
        let (w, s) = int_of(ty)?;
        parts.push(format!("{}{w}", if s { "i" } else { "u" }));
        for operand in operands {
            parts.push(match self.operand(operand)? {
                Val::Bits { v, .. } => v.to_string(),
                Val::Param(index) => format!("p{index}"),
                Val::Pair { .. } => return None,
            });
        }
        Some(parts.join(" "))
    }

    /// The value key of the local that a switch reads: the comparison that the body assigns to
    /// it one time, or the parameter.
    pub(crate) fn switch_key(&self, body: &Body, discr: &Operand) -> Option<String> {
        if let Some(Val::Param(index)) = self.operand(discr) {
            return Some(format!("p{index}"));
        }
        let (Operand::Copy(place) | Operand::Move(place)) = discr else {
            return None;
        };
        if !place.projection.is_empty() {
            return None;
        }
        let mut found = None;
        let mut count = 0;
        for block in &body.blocks {
            for statement in &block.statements {
                if let StatementKind::Assign(target, value) = &statement.kind
                    && target.local == place.local
                {
                    count += 1;
                    found = Some(value);
                }
            }
        }
        if count != 1 {
            return None;
        }
        match found? {
            Rvalue::BinaryOp(op, left, right) => self.key(&format!("{op:?}"), &[left, right]),
            Rvalue::UnaryOp(UnOp::Not, value) => self.key("Not", &[value]),
            _ => None,
        }
    }
}

/// A binary operation on known bits: the wrapped result, its width and sign, and the overflow
/// flag. `None` for an operation that the rule does not fold (a division by zero, a shift).
fn binary(op: BinOp, a: u128, b: u128, width: u32, wb: u32, is_signed: bool) -> Option<(u128, u32, bool, bool)> {
    let bits_mask = mask(width);
    let (sa, sb) = (signed(a, width), signed(b, wb));
    let in_range = |value: i128| -> bool {
        if is_signed {
            let low = if width >= 128 { i128::MIN } else { -(1i128 << (width - 1)) };
            let high = if width >= 128 { i128::MAX } else { (1i128 << (width - 1)) - 1 };
            low <= value && value <= high
        } else {
            value >= 0 && (width >= 128 || value.cast_unsigned() <= bits_mask)
        }
    };
    let arith = |result: Option<i128>, wrapped: u128| -> Option<(u128, u32, bool, bool)> {
        let overflow = match result {
            Some(value) => !in_range(value),
            None => true,
        };
        Some((wrapped & bits_mask, width, is_signed, overflow))
    };
    let (x, y) = if is_signed { (sa, sb) } else { (a.cast_signed(), b.cast_signed()) };
    // An operand of 128 bits that does not fit `i128` gives no fold.
    if !is_signed && (a > i128::MAX as u128 || b > i128::MAX as u128) {
        return None;
    }
    let flag = |value: bool| Some((u128::from(value), 1, false, false));
    match op {
        BinOp::Add => arith(x.checked_add(y), a.wrapping_add(b)),
        BinOp::Sub => arith(x.checked_sub(y), a.wrapping_sub(b)),
        BinOp::Mul => arith(x.checked_mul(y), a.wrapping_mul(b)),
        BinOp::Div if y != 0 => arith(x.checked_div(y), x.wrapping_div(y).cast_unsigned()),
        BinOp::Rem if y != 0 => arith(x.checked_rem(y), x.wrapping_rem(y).cast_unsigned()),
        BinOp::BitAnd => Some((a & b, width, is_signed, false)),
        BinOp::BitOr => Some((a | b, width, is_signed, false)),
        BinOp::BitXor => Some((a ^ b, width, is_signed, false)),
        BinOp::Eq => flag(a == b),
        BinOp::Ne => flag(a != b),
        BinOp::Lt => flag(x < y),
        BinOp::Le => flag(x <= y),
        BinOp::Gt => flag(x > y),
        BinOp::Ge => flag(x >= y),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_product_of_two_constants_folds_with_its_overflow_flag() {
        assert_eq!(binary(BinOp::Mul, 60, 1000, 32, 32, false), Some((60000, 32, false, false)));
        assert_eq!(binary(BinOp::Add, 255, 1, 8, 8, false), Some((0, 8, false, true)));
        assert_eq!(binary(BinOp::Sub, 0x80, 1, 8, 8, true), Some((0x7f, 8, true, true)));
        assert_eq!(binary(BinOp::Div, 1, 0, 8, 8, false), None);
        assert_eq!(binary(BinOp::Gt, 0xff, 1, 8, 8, true), Some((0, 1, false, false)));
    }

    /// R66.10-1: a part of a digest that the driver cannot compute (the limit of the digest, the
    /// limit of the depth, a local item with no MIR) is never equal to another value, also with
    /// the same cause, and each digest that contains it says so. The negative case: a digest
    /// with only known parts keeps one text for one list. The driver never asks the compiler
    /// for the hash of its own crate: the compiler has no such hash before it writes the
    /// metadata, and the query stops the build.
    // rule+ R66.10-1
    // rule- R66.10-1
    #[test]
    fn a_part_that_the_driver_cannot_compute_is_never_equal_to_another_value() {
        let (a, b) = (
            not_known("an item of the crate with no MIR"),
            not_known("an item of the crate with no MIR"),
        );
        assert_ne!(a, b);
        assert!(a.starts_with(NOT_KNOWN));
        let list = |value: &str| {
            vec![
                ("shop::unit".to_string(), "4f1c".to_string()),
                ("shop::Grid::ROWS".to_string(), value.to_string()),
            ]
        };
        let (first, second) = (digest_text(&list(&a)), digest_text(&list(&b)));
        assert_ne!(first, second);
        assert!(first.starts_with("definition not known: an item of the crate with no MIR"), "{first}");
        // A nested digest keeps the part.
        let outer = digest_text(&[("impl: shop::L0::X for u8".to_string(), first.clone())]);
        assert!(outer.starts_with("definition not known: "), "{outer}");
        assert_eq!(digest_text(&list("9a2b")), digest_text(&list("9a2b")));
        assert!(digest_text(&list("9a2b")).starts_with("definition #"));
        // No source file of the driver asks for the hash of the local crate.
        let query = format!("{}({}", "crate_hash", "rustc_hir::def_id::LOCAL");
        let short = format!("{}({}", "crate_hash", "LOCAL");
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in std::fs::read_dir(&folder).unwrap().flatten() {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            let code: String = text
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                !code.contains(&query) && !code.contains(&short),
                "{} asks for the hash of the local crate",
                entry.path().display()
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The definition of a constant that the compiler does not evaluate here (design 66, part B).

/// The most items in the digest of one constant (design 66, part B, Decided by Claude). Past it,
/// the digest gets a part that the driver cannot compute (R66.10-1).
const MAX_DIGEST_ITEMS: usize = 48;

/// The start of the value of a digest part that the driver cannot compute (R66.10-1).
pub(crate) const NOT_KNOWN: &str = "not known: ";

/// The value of a digest part that the driver cannot compute (R66.10-1): the cause and a word
/// that no other call returns (`print::unique`), so the value is never equal to another value,
/// also in the other version. A body that reads the constant gets "not decided", never a proof.
/// Before, the value was the hash of the local crate (`tcx.crate_hash(LOCAL_CRATE)`), but the
/// compiler has no such hash before it writes the metadata of the crate: the query stops the
/// compiler, and the build fails.
fn not_known(cause: &str) -> String {
    format!("{NOT_KNOWN}{cause} ({})", crate::print::unique("digest"))
}

/// The deepest nesting of the digests of the impls of trait constants.
const MAX_DIGEST_DEPTH: usize = 4;

/// A constant: its definition and its promoted index.
type ConstKey = (rustc_hir::def_id::DefId, Option<u32>);

thread_local! {
    /// The nesting of the digests of the impls of trait constants.
    static DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The digest of each constant (the def and the promoted index), for the run of the driver.
    static DIGESTS: std::cell::RefCell<std::collections::HashMap<ConstKey, Vec<(String, String)>>> = std::cell::RefCell::new(std::collections::HashMap::new());
    /// [R128-5] The constants whose digest is open on the stack of the nested digests.
    static OPEN: std::cell::RefCell<std::collections::HashSet<ConstKey>> = std::cell::RefCell::new(std::collections::HashSet::new());
}

/// A short hash of a text.
pub(crate) fn short_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    crate::cast::hex(&Sha256::digest(text.as_bytes())[..8])
}

/// The text of a digest list for the constant values of a record (design 66, part B): one short
/// hash of each item and its digest. A list with a part that the driver cannot compute gives a
/// text with that part (R66.10-1): it is never equal to another text.
pub(crate) fn digest_text(list: &[(String, String)]) -> String {
    // A nested digest (the impl of a trait constant) keeps the part, so it reaches each digest
    // that contains it.
    if let Some(at) = list.iter().find_map(|(_, value)| value.find(NOT_KNOWN).map(|at| &value[at..])) {
        return format!("definition {at}");
    }
    let all: Vec<String> = list.iter().map(|(item, hash)| format!("{item}={hash}")).collect();
    format!("definition #{}", short_hash(&all.join(";")))
}

/// The constant values of a record for a constant with a digest (R66.3-2): the path with one
/// digest of the entries that are not impls, and one value for each impl (`PATH for TYPE`). The
/// compare of two records only compares the paths of the two versions, so an impl of one
/// version only gives no changed value.
pub(crate) fn digest_values(path: &str, list: &[(String, String)]) -> Vec<(String, String)> {
    let own: Vec<(String, String)> = list.iter().filter(|(item, _)| !item.starts_with("impl: ")).cloned().collect();
    let mut found = vec![(path.to_string(), digest_text(&own))];
    for (item, value) in list {
        if let Some(rest) = item.strip_prefix("impl: ")
            && let Some((_, ty)) = rest.split_once(" for ")
        {
            found.push((format!("{path} for {ty}"), value.clone()));
        }
    }
    found
}

/// The items that the value of a constant depends on, with a digest of each one (design 66,
/// part B):
///
/// - the definition of the constant: the text of its MIR (or its value for a trivial constant),
///   or of the promoted body;
/// - each function and each constant that this MIR uses, to the end of the chain;
/// - each impl of a trait constant (a type parameter selects the impl);
/// - the declaration of each ADT of the crate in a type of the MIR (its layout can be a value).
///
/// An item of another crate has the hash of its crate (one tool chain gives one standard library;
/// a dependency with another version gives another hash). A part that the driver cannot compute
/// (the limit of the digest, the limit of the depth, a local item with no MIR) has a value that
/// is never equal to another value (R66.10-1). Two equal lists give one value for the same
/// generic arguments.
pub(crate) fn definition_digest(def: rustc_public::DefId, promoted: Option<u32>) -> Vec<(String, String)> {
    rustc_middle::ty::tls::with(|tcx| {
        let def = rustc_public::rustc_internal::internal(tcx, def);
        if let Some(found) = DIGESTS.with(|memo| memo.borrow().get(&(def, promoted)).cloned()) {
            return found;
        }
        // [R128-5] A cycle of trait constants (the impl for `Wrapping<T>` reads `T::ONE` of the
        // same trait): the digest of a constant that is open on the stack is a reference to it.
        // The open digest has each entry of the constant, so the reference loses no change.
        if !OPEN.with(|open| open.borrow_mut().insert((def, promoted))) {
            return vec![("a cycle".into(), tcx.def_path_str(def))];
        }
        let found = digest_of(tcx, def, promoted);
        // A nested digest can hold a reference to an open constant, so only the digest of a
        // root (no other constant open) goes to the memo.
        let root = OPEN.with(|open| {
            let mut open = open.borrow_mut();
            open.remove(&(def, promoted));
            open.is_empty()
        });
        if root {
            DIGESTS.with(|memo| memo.borrow_mut().insert((def, promoted), found.clone()));
        }
        found
    })
}

fn digest_of(tcx: rustc_middle::ty::TyCtxt<'_>, def: rustc_hir::def_id::DefId, promoted: Option<u32>) -> Vec<(String, String)> {
    let mut digest = Digest {
        tcx,
        found: Vec::new(),
        seen: std::collections::HashSet::new(),
        adts: std::collections::HashSet::new(),
        work: vec![(def, promoted)],
    };
    while let Some((item, index)) = digest.work.pop() {
        if !digest.seen.insert((item, index)) {
            continue;
        }
        if digest.found.len() >= MAX_DIGEST_ITEMS {
            digest
                .found
                .push(("the limit of the digest".into(), not_known("the limit of the digest")));
            break;
        }
        digest.note_item(item, index);
    }
    digest.found.sort();
    digest.found
}

/// The walk of [`digest_of`]: the entries, and the items and the ADTs that it saw or must see.
struct Digest<'tcx> {
    tcx: rustc_middle::ty::TyCtxt<'tcx>,
    found: Vec<(String, String)>,
    seen: std::collections::HashSet<(rustc_hir::def_id::DefId, Option<u32>)>,
    adts: std::collections::HashSet<rustc_hir::def_id::DefId>,
    work: Vec<(rustc_hir::def_id::DefId, Option<u32>)>,
}

impl<'tcx> Digest<'tcx> {
    /// Adds the entries of one item (or of one promoted constant of an item), and puts the
    /// items that its body names on the work list.
    fn note_item(&mut self, item: rustc_hir::def_id::DefId, index: Option<u32>) {
        use rustc_hir::def::DefKind;
        let tcx = self.tcx;
        let name = match index {
            Some(index) => format!("{}::promoted[{index}]", tcx.def_path_str(item)),
            None => tcx.def_path_str(item),
        };
        if index.is_none()
            && matches!(tcx.def_kind(item), DefKind::AssocConst)
            && let Some(trait_id) = tcx.trait_of_assoc(item)
        {
            self.note_impls(item, trait_id, &name);
        }
        // [R128-8] An item of another crate of the workspace gives its own MIR or value, as an
        // item of the local crate: the hash of its crate changes with each edit of that crate.
        let workspace = item.is_local() || crate::config::is_workspace_crate(tcx, item.krate);
        if !workspace {
            // The hash of another crate comes from its metadata, so the compiler has it.
            self.found.push((name, format!("crate {}", tcx.crate_hash(item.krate))));
            return;
        }
        // An item with no body (a trait constant with no default value): its impls give the
        // value.
        let has_body = match item.as_local() {
            Some(local) => tcx.hir_maybe_body_owned_by(local).is_some(),
            None => tcx.opt_associated_item(item).is_none_or(|assoc| assoc.defaultness(tcx).has_value()),
        };
        if !has_body {
            self.found.push((name, "no body".into()));
            return;
        }
        let body: Option<rustc_public::mir::Body> = if let Some(index) = index {
            if !tcx.is_mir_available(item)
                && !matches!(
                    tcx.def_kind(item),
                    DefKind::Const | DefKind::AssocConst | DefKind::AnonConst | DefKind::Static { .. }
                )
            {
                None
            } else {
                let all = tcx.promoted_mir(item);
                all.get(rustc_middle::mir::Promoted::from_u32(index))
                    .map(rustc_public::rustc_internal::stable)
            }
        } else {
            if matches!(tcx.def_kind(item), DefKind::Const | DefKind::AssocConst) && tcx.is_trivial_const(item) {
                self.found.push((name, short_hash(&format!("{:?}", tcx.trivial_const(item)))));
                return;
            }
            let crate_item = rustc_public::CrateItem(rustc_public::rustc_internal::stable(item));
            let constant = matches!(tcx.def_kind(item), DefKind::Const | DefKind::AssocConst | DefKind::AnonConst);
            if crate_item.has_body() {
                crate_item.body()
            } else if constant && !item.is_local() {
                // The metadata of another crate has the MIR of a constant for its evaluation.
                Some(rustc_public::rustc_internal::stable(tcx.mir_for_ctfe(item)))
            } else {
                None
            }
        };
        let Some(body) = body else {
            self.found.push((name, not_known("an item of the crate with no MIR")));
            return;
        };
        let text = crate::print::Printer::default().body(&crate::normalize::canonical_body(&body));
        self.found.push((name, short_hash(&text)));
        let types = self.note_body(&body);
        self.note_adts(types);
    }

    /// A trait constant: the impl that a type parameter selects gives the value. Each impl
    /// has an entry of its own (`impl: …`): the digest of its item, or "the default". An impl
    /// of one version only is a new type for the generic body, not a change of an old one.
    fn note_impls(&mut self, item: rustc_hir::def_id::DefId, trait_id: rustc_hir::def_id::DefId, name: &str) {
        let tcx = self.tcx;
        for implementation in tcx.all_impls(trait_id) {
            let self_ty = tcx.type_of(implementation).instantiate_identity().skip_norm_wip();
            let key = format!("impl: {name} for {self_ty}");
            let value = match tcx.impl_item_implementor_ids(implementation).get(&item) {
                Some(target) => {
                    let nested = DEPTH.with(std::cell::Cell::get);
                    if nested >= MAX_DIGEST_DEPTH {
                        not_known("the limit of the depth of the digest")
                    } else {
                        DEPTH.with(|depth| depth.set(nested + 1));
                        let found = definition_digest(rustc_public::rustc_internal::stable(*target), None);
                        DEPTH.with(|depth| depth.set(nested));
                        digest_text(&found)
                    }
                }
                None => "the default".into(),
            };
            self.found.push((key, value));
        }
    }

    /// The functions, the constants, and the types of a body. The functions and the
    /// constants go on the work list; the result is the types.
    fn note_body(&mut self, body: &rustc_public::mir::Body) -> Vec<rustc_middle::ty::Ty<'tcx>> {
        let tcx = self.tcx;
        let mut types: Vec<_> = body
            .locals()
            .iter()
            .map(|decl| rustc_public::rustc_internal::internal(tcx, decl.ty))
            .collect();
        for block in &body.blocks {
            for operand in Self::operands(block) {
                let Operand::Constant(constant) = operand else { continue };
                let ty = rustc_public::rustc_internal::internal(tcx, constant.const_.ty());
                types.push(ty);
                if let rustc_middle::ty::FnDef(callee, _) = ty.kind() {
                    self.work.push((*callee, None));
                }
                if let rustc_public::ty::ConstantKind::Unevaluated(unevaluated) = constant.const_.kind() {
                    let target = rustc_public::rustc_internal::internal(tcx, rustc_public::CrateDef::def_id(&unevaluated.def));
                    self.work.push((target, unevaluated.promoted));
                }
            }
        }
        types
    }

    /// The operands of the assignments and of the terminator of a block, in order.
    fn operands(block: &rustc_public::mir::BasicBlock) -> Vec<&Operand> {
        let mut operands: Vec<&Operand> = Vec::new();
        for statement in &block.statements {
            if let StatementKind::Assign(_, value) = &statement.kind {
                match value {
                    Rvalue::Use(operand, _) | Rvalue::UnaryOp(_, operand) | Rvalue::Cast(_, operand, _) | Rvalue::Repeat(operand, _) => {
                        operands.push(operand);
                    }
                    Rvalue::BinaryOp(_, a, b) | Rvalue::CheckedBinaryOp(_, a, b) => {
                        operands.push(a);
                        operands.push(b);
                    }
                    Rvalue::Aggregate(_, list) => operands.extend(list.iter()),
                    _ => {}
                }
            }
        }
        match &block.terminator.kind {
            rustc_public::mir::TerminatorKind::Call { func, args, .. } => {
                operands.push(func);
                operands.extend(args.iter());
            }
            rustc_public::mir::TerminatorKind::SwitchInt { discr, .. } => operands.push(discr),
            rustc_public::mir::TerminatorKind::Assert { cond, .. } => operands.push(cond),
            _ => {}
        }
        operands
    }

    /// The declaration of each ADT of the crate in a type of the body.
    fn note_adts(&mut self, types: Vec<rustc_middle::ty::Ty<'tcx>>) {
        let tcx = self.tcx;
        for ty in types {
            for part in ty.walk() {
                let Some(part) = part.as_type() else { continue };
                if let rustc_middle::ty::Adt(adt, _) = part.kind()
                    && crate::config::is_workspace_crate(tcx, adt.did().krate)
                    && self.adts.insert(adt.did())
                {
                    // The type of each field in the order of the declaration, with no name: the
                    // bytes of a value do not depend on the names, and the name map of a step
                    // cannot read a name in a digest.
                    let fields: Vec<String> = adt
                        .all_fields()
                        .map(|field| tcx.type_of(field.did).instantiate_identity().skip_norm_wip().to_string())
                        .collect();
                    let text = format!(
                        "{} {:?} {}",
                        repr_text(&adt.repr()),
                        adt.variants().iter().map(|variant| format!("{:?}", variant.discr)).collect::<Vec<_>>(),
                        fields.join(", ")
                    );
                    self.found
                        .push((format!("the declaration of {}", tcx.def_path_str(adt.did())), short_hash(&text)));
                }
            }
        }
    }
}

/// [R83.2-1] The text of the `repr` of an ADT for a digest: each part that the source gives.
/// The seed of the field order is not a part: the compiler derives it from the identity of the
/// crate, and cargo makes that identity from the folders and the tools of the build. A digest
/// never depends on the folder of the build or of the binary.
///
/// The pattern names each field: a new field of the compiler type is a build error here, so the
/// text never drops a part of the source without a decision.
fn repr_text(repr: &rustc_abi::ReprOptions) -> String {
    let rustc_abi::ReprOptions {
        int,
        align,
        pack,
        flags,
        scalable,
        field_shuffle_seed: _,
    } = repr;
    format!("int {int:?} align {align:?} pack {pack:?} flags {flags:?} scalable {scalable:?}")
}

/// The most elements of a static value with a text of each element (R68.6-1). A larger value
/// has the digest of its allocation.
const MAX_STATIC_ELEMENTS: u64 = 1024;

/// R68.6-1: the value text of a static that cannot change, for the constant values of a reader
/// (`cv`). An integer, a `bool`, a `char`, or an array of them (also nested) has the text of its
/// elements (`[1, 2, 9]`), so the line of a reader can name each changed element. Each other
/// value has a short hash of the text of its allocation (the bytes and the targets of its
/// pointers): two equal values have equal texts. A static that the compiler does not evaluate
/// has the digest of its definition (R66.3-2).
pub(crate) fn static_value(def: rustc_public::mir::mono::StaticDef) -> String {
    thread_local! {
        /// The value of each static, for the run of the driver: many bodies read one table.
        static VALUES: std::cell::RefCell<std::collections::HashMap<String, String>> = std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let key = format!("{:?}", rustc_public::CrateDef::def_id(&def));
    if let Some(found) = VALUES.with(|memo| memo.borrow().get(&key).cloned()) {
        return found;
    }
    let found = static_value_of(def);
    VALUES.with(|memo| memo.borrow_mut().insert(key, found.clone()));
    found
}

fn static_value_of(def: rustc_public::mir::mono::StaticDef) -> String {
    match def.eval_initializer() {
        Ok(alloc) => match typed_value(def.ty(), &alloc, 0) {
            Some((text, _)) => text,
            None => format!("value #{}", short_hash(&crate::print::Printer::default().allocation(&alloc, 0))),
        },
        Err(_) => digest_text(&definition_digest(rustc_public::CrateDef::def_id(&def), None)),
    }
}

/// The text and the size in bytes of a value of an integer, a `bool`, a `char`, or an array of
/// them at an offset of an allocation. `None` for each other type, and for a byte that is not
/// initialized or that has a pointer.
fn typed_value(ty: Ty, alloc: &rustc_public::ty::Allocation, offset: usize) -> Option<(String, usize)> {
    if let Some((w, s)) = int_of(ty) {
        let size = (w as usize).div_ceil(8);
        if alloc.provenance.ptrs.iter().any(|(at, _)| *at < offset + size && offset < *at + 8) {
            return None;
        }
        let v = alloc.read_partial_uint(offset..offset + size).ok()?;
        let text = match ty.kind() {
            TyKind::RigidTy(RigidTy::Bool) => (v != 0).to_string(),
            TyKind::RigidTy(RigidTy::Char) => u32::try_from(v)
                .ok()
                .and_then(char::from_u32)
                .map_or_else(|| v.to_string(), |c| format!("{c:?}")),
            _ if s => signed(v & mask(w), w).to_string(),
            _ => (v & mask(w)).to_string(),
        };
        return Some((text, size));
    }
    let TyKind::RigidTy(RigidTy::Array(elem, len)) = ty.kind() else {
        return None;
    };
    let count = len.eval_target_usize().ok()?;
    if count > MAX_STATIC_ELEMENTS {
        return None;
    }
    let mut parts = Vec::new();
    let mut at = offset;
    for _ in 0..count {
        let (text, size) = typed_value(elem, alloc, at)?;
        parts.push(text);
        at += size;
    }
    Some((format!("[{}]", parts.join(", ")), at - offset))
}
