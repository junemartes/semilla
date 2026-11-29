//! The live blocks of a body and the normal successors of each one, after the constant
//! conditions fold.

use rustc_public::mir::visit::{Location, MirVisitor, PlaceContext};
use rustc_public::mir::{BinOp, Body, LocalDecl, Operand, Place, Rvalue, StatementKind, TerminatorKind, UnOp};
use rustc_public::ty::{ConstantKind, RigidTy, Ty, TyKind};

/// The live blocks (see [`super::live_blocks`]), and the normal successors of each live block:
/// the successors after the constant conditions fold, with no unwind edge.
pub(super) fn flow(body: &Body) -> (Vec<bool>, Vec<Vec<usize>>) {
    let mut known = Known {
        locals: body.locals(),
        values: vec![None; body.locals().len()],
    };
    known.fold(body);
    known.walk(body)
}

/// The count of the writes of each local.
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

/// The known value of each local of a body: a local with one write that assigns a known value.
struct Known<'a> {
    locals: &'a [LocalDecl],
    values: Vec<Option<u128>>,
}

impl Known<'_> {
    /// Finds the known values. A chain of known locals needs one more round for each link.
    fn fold(&mut self, body: &Body) {
        let mut writes = Writes(vec![0; self.locals.len()]);
        writes.visit_body(body);
        // The caller writes a parameter.
        for index in 1..=body.arg_locals().len() {
            if let Some(count) = writes.0.get_mut(index) {
                *count += 1;
            }
        }
        for _ in 0..8 {
            if !self.fold_round(body, &writes) {
                break;
            }
        }
    }

    /// One round of [`Known::fold`]. True when a local gets a known value.
    fn fold_round(&mut self, body: &Body, writes: &Writes) -> bool {
        let mut changed = false;
        for block in &body.blocks {
            for statement in &block.statements {
                let StatementKind::Assign(place, value) = &statement.kind else {
                    continue;
                };
                if !place.projection.is_empty() || writes.0.get(place.local) != Some(&1) || self.values[place.local].is_some() {
                    continue;
                }
                if let Some(found) = self.rvalue(value) {
                    self.values[place.local] = Some(found);
                    changed = true;
                }
            }
        }
        changed
    }

    /// The live blocks and their normal successors.
    fn walk(&self, body: &Body) -> (Vec<bool>, Vec<Vec<usize>>) {
        let mut live = vec![false; body.blocks.len()];
        let mut next = vec![Vec::new(); body.blocks.len()];
        let mut todo = vec![0usize];
        while let Some(index) = todo.pop() {
            if index >= live.len() || live[index] {
                continue;
            }
            live[index] = true;
            let terminator = &body.blocks[index].terminator;
            match &terminator.kind {
                TerminatorKind::SwitchInt { discr, targets } => {
                    if let Some(value) = self.operand(discr) {
                        let target = targets
                            .branches()
                            .find(|(guard, _)| *guard == value)
                            .map_or(targets.otherwise(), |(_, target)| target);
                        next[index].push(target);
                        todo.push(target);
                    } else {
                        next[index] = terminator.successors();
                        todo.extend(terminator.successors());
                    }
                }
                kind => {
                    next[index] = match kind {
                        TerminatorKind::Goto { target } | TerminatorKind::Drop { target, .. } | TerminatorKind::Assert { target, .. } => {
                            vec![*target]
                        }
                        TerminatorKind::Call { target, .. } | TerminatorKind::InlineAsm { destination: target, .. } => {
                            target.iter().copied().collect()
                        }
                        _ => Vec::new(),
                    };
                    todo.extend(terminator.successors());
                }
            }
        }
        (live, next)
    }

    fn plain(ty: Ty) -> bool {
        matches!(
            ty.kind(),
            TyKind::RigidTy(RigidTy::Bool | RigidTy::Uint(_) | RigidTy::Int(_) | RigidTy::Char)
        )
    }

    /// The order of two values of a type: a signed type has the sign in its top bit.
    fn order(ty: Ty, a: u128, b: u128) -> Option<std::cmp::Ordering> {
        match ty.kind() {
            TyKind::RigidTy(RigidTy::Bool | RigidTy::Uint(_) | RigidTy::Char) => Some(a.cmp(&b)),
            TyKind::RigidTy(RigidTy::Int(int)) => {
                let shift = 128 - crate::cast::bits(int.num_bytes());
                Some(((a << shift).cast_signed() >> shift).cmp(&((b << shift).cast_signed() >> shift)))
            }
            _ => None,
        }
    }

    fn operand(&self, operand: &Operand) -> Option<u128> {
        match operand {
            Operand::Constant(constant) if Self::plain(constant.const_.ty()) => match constant.const_.kind() {
                ConstantKind::Allocated(alloc) => alloc.read_uint().ok(),
                _ => None,
            },
            Operand::Copy(place) | Operand::Move(place) if place.projection.is_empty() => self.values.get(place.local).copied().flatten(),
            _ => None,
        }
    }

    fn rvalue(&self, rvalue: &Rvalue) -> Option<u128> {
        let (plain, order) = (Self::plain, Self::order);
        match rvalue {
            Rvalue::Use(value, _) => self.operand(value),
            Rvalue::UnaryOp(UnOp::Not, value) if matches!(value.ty(self.locals).ok()?.kind(), TyKind::RigidTy(RigidTy::Bool)) => {
                Some(self.operand(value)? ^ 1)
            }
            Rvalue::BinaryOp(op, left, right) => {
                let ty = left.ty(self.locals).ok()?;
                let (a, b) = (self.operand(left)?, self.operand(right)?);
                match op {
                    BinOp::Eq if plain(ty) => Some(u128::from(a == b)),
                    BinOp::Ne if plain(ty) => Some(u128::from(a != b)),
                    BinOp::Lt => Some(u128::from(order(ty, a, b)?.is_lt())),
                    BinOp::Le => Some(u128::from(order(ty, a, b)?.is_le())),
                    BinOp::Gt => Some(u128::from(order(ty, a, b)?.is_gt())),
                    BinOp::Ge => Some(u128::from(order(ty, a, b)?.is_ge())),
                    BinOp::BitAnd if plain(ty) => Some(a & b),
                    BinOp::BitOr if plain(ty) => Some(a | b),
                    BinOp::BitXor if plain(ty) => Some(a ^ b),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}
