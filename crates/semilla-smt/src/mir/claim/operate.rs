//! The binary operations of a claim on two values.

use semilla_intent::{BinOp, Expr};

use super::{Branches, Eval, Fail, Out, Val, World, fail, int_of, ty_text};
use crate::mir::{Stop, T, V, and, binary, bv_lit, checked, eq_t, not, t};

impl Eval<'_, '_> {
    pub(super) fn operate(&mut self, expr: &Expr, op: BinOp, a: Val, b: Val, world: World) -> Result<Branches, Fail> {
        match op {
            BinOp::Eq | BinOp::Ne => {
                let branches = self.equal(expr, a, b, world)?;
                if op == BinOp::Eq {
                    return Ok(branches);
                }
                self.bind(branches, |_, world, value| match &value.v {
                    V::Bool(term) => Ok(vec![(world, Self::val(V::Bool(not(term)), value.ty.clone(), None))]),
                    _ => Ok(vec![(world, Out::Val(value))]),
                })
            }
            _ => self.integer_operation(expr, op, &a, &b, world),
        }
    }

    /// An operation other than `==` and `!=`: on two integers, or a bit operation on two
    /// Booleans.
    fn integer_operation(&mut self, expr: &Expr, op: BinOp, a: &Val, b: &Val, world: World) -> Result<Branches, Fail> {
        let (Some((bits, signed)), Some((wb, _))) = (int_of(&a.ty), int_of(&b.ty)) else {
            return Self::bool_operation(expr, op, a, b, world);
        };
        let shift = matches!(op, BinOp::Shl | BinOp::Shr);
        if !shift && (bits != wb || int_of(&a.ty) != int_of(&b.ty)) {
            return Err(fail(
                &expr.place,
                format!(
                    "the two sides of `{}` have the types `{}` and `{}`",
                    op.text(),
                    ty_text(&a.ty),
                    ty_text(&b.ty)
                ),
            ));
        }
        let int = IntOp {
            op,
            name: op_name(op),
            a,
            b,
            bits,
            signed,
        };
        if matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
            let found = int.result()?;
            let bool_ty = self.bool_ty();
            return Ok(vec![(world, Self::val(found, bool_ty, None))]);
        }
        if matches!(op, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor) {
            return Ok(vec![(world, Self::val(int.result()?, a.ty.clone(), None))]);
        }
        // [R67.3-3] An operation of the claim has the checks of a debug build: an
        // overflow, a division by zero, and a shift past the width panic.
        let (V::Bv(x, _), V::Bv(y, _)) = (&a.v, &b.v) else { unreachable!() };
        match op {
            BinOp::Div | BinOp::Rem => int.division(expr, &world, x, y),
            _ => int.checked_branches(expr, &world),
        }
    }

    /// A bit operation on two Booleans; each other operation on values that are not integers
    /// fails.
    fn bool_operation(expr: &Expr, op: BinOp, a: &Val, b: &Val, world: World) -> Result<Branches, Fail> {
        if let (V::Bool(_), V::Bool(_), BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor) = (&a.v, &b.v, op) {
            let found = binary(op_name(op), &a.v, &b.v, false, None).map_err(|Stop(cause)| Fail::Claimed(cause))?;
            return Ok(vec![(world, Self::val(found, a.ty.clone(), None))]);
        }
        Err(fail(
            &expr.place,
            format!("`{}` needs integers, not `{}` and `{}`", op.text(), ty_text(&a.ty), ty_text(&b.ty)),
        ))
    }

    /// The panic branch of `kind` at `expr` where `condition` can hold.
    fn panic_where(world: &World, condition: &T, kind: String, expr: &Expr) -> Option<(World, Out)> {
        Self::with(world, condition).map(|next| {
            (
                next,
                Out::Panic {
                    kind,
                    args: Vec::new(),
                    msg: None,
                    at: expr.text.clone(),
                },
            )
        })
    }
}

/// The function name of an operation other than `==`, `!=`, `&&`, and `||`.
fn op_name(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "add",
        BinOp::Sub => "sub",
        BinOp::Mul => "mul",
        BinOp::Div => "div",
        BinOp::Rem => "rem",
        BinOp::BitAnd => "and",
        BinOp::BitOr => "or",
        BinOp::BitXor => "xor",
        BinOp::Shl => "shl",
        BinOp::Shr => "shr",
        BinOp::Lt => "lt",
        BinOp::Le => "le",
        BinOp::Gt => "gt",
        BinOp::Ge => "ge",
        BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or => unreachable!(),
    }
}

/// An operation on two integers of the width `bits`. The type of the result is the type of `a`.
struct IntOp<'v> {
    op: BinOp,
    name: &'static str,
    a: &'v Val,
    b: &'v Val,
    bits: u32,
    signed: bool,
}

impl IntOp<'_> {
    /// The value of the operation with no checks.
    fn result(&self) -> Result<V, Fail> {
        binary(self.name, &self.a.v, &self.b.v, self.signed, None).map_err(|Stop(cause)| Fail::Claimed(cause))
    }

    /// The branches of a division or a remainder `x / y`: a panic for a zero divisor, a panic for
    /// the overflow of a signed division, and the value.
    fn division(&self, expr: &Expr, world: &World, x: &T, y: &T) -> Result<Branches, Fail> {
        let bits = self.bits;
        let zero = eq_t(y, &bv_lit(0, bits));
        let overflow = if self.signed {
            and(&[
                eq_t(x, &bv_lit(1u128 << (bits - 1), bits)),
                eq_t(y, &bv_lit(if bits >= 128 { u128::MAX } else { (1u128 << bits) - 1 }, bits)),
            ])
        } else {
            t("false")
        };
        let found = self.result()?;
        let zero_kind = if self.op == BinOp::Div {
            "division by zero"
        } else {
            "remainder by zero"
        };
        let mut out = Vec::new();
        out.extend(Eval::panic_where(world, &zero, zero_kind.into(), expr));
        let rest = not(&zero);
        out.extend(Eval::panic_where(
            world,
            &and(&[rest.clone(), overflow.clone()]),
            format!("overflow {}", self.name),
            expr,
        ));
        if let Some(next) = Eval::with(world, &and(&[rest, not(&overflow)])) {
            out.push((next, Eval::val(found, self.a.ty.clone(), None)));
        }
        Ok(out)
    }

    /// The branches of an operation with an overflow check: a panic for an overflow, and the
    /// value.
    fn checked_branches(&self, expr: &Expr, world: &World) -> Result<Branches, Fail> {
        let checked_value = checked(self.name, &self.a.v, &self.b.v, self.signed).map_err(|Stop(cause)| Fail::Claimed(cause))?;
        let V::Tup(parts) = checked_value else { unreachable!() };
        let V::Bool(fails) = &parts[1] else { unreachable!() };
        let mut out = Vec::new();
        out.extend(Eval::panic_where(world, fails, format!("overflow {}", self.name), expr));
        if let Some(next) = Eval::with(world, &not(fails)) {
            out.push((next, Eval::val(parts[0].clone(), self.a.ty.clone(), None)));
        }
        Ok(out)
    }
}
