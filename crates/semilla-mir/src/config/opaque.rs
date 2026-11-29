//! The steps of the pass that makes each value opaque that is not configuration-free.

use rustc_middle::mir::visit::{MutVisitor, Visitor};
use rustc_middle::mir::{BasicBlock, Body, Local, LocalDecl, Location, Operand, Place, StatementKind, TerminatorKind};
use rustc_middle::ty::TyCtxt;
use rustc_span::def_id::{DefId, LocalDefId};
use rustc_span::{DUMMY_SP, Span};

use super::{Cut, Mark, Operands, Pass, Replace, black_box_def, hir_sources, is_array_unsize, is_macro_variant, is_target_operation, maybe_const};

/// The pass: makes each value opaque that is not configuration-free (see the module text).
pub(super) fn make_opaque<'tcx>(tcx: TyCtxt<'tcx>, def: LocalDefId, body: &mut Body<'tcx>) {
    let Some(black_box) = black_box_def(tcx) else {
        // A crate with no `core` has no code that this pass must change.
        return;
    };
    // A pattern constant that is not free: each switch of the body can use its value.
    let switches = !hir_sources(tcx, def).is_empty();
    let slice_len = tcx.lang_items().slice_len_fn();
    let mut pass = Pass { tcx, black_box };
    pass.opaque_constants(body);
    pass.opaque_macro_variants(body);
    pass.opaque_array_unsizes(body);
    pass.opaque_target_operations(body, switches, slice_len);
}

impl<'tcx> Pass<'tcx> {
    /// Step 1: each constant operand that is not configuration-free.
    fn opaque_constants(&mut self, body: &mut Body<'tcx>) {
        let tcx = self.tcx;
        let mut index = 0;
        while index < body.basic_blocks.len() {
            let block = BasicBlock::from_usize(index);
            index += 1;
            if self.is_opaque_call(body, block) {
                continue;
            }
            let local = Local::from_usize(body.local_decls.len());
            let count = body.basic_blocks[block].statements.len();
            for at in 0..=count {
                let (blocks, locals) = (body.basic_blocks.as_mut(), &body.local_decls);
                let mut replace = Replace {
                    tcx,
                    locals,
                    local,
                    any: false,
                    found: None,
                };
                match blocks[block].statements.get_mut(at) {
                    Some(statement) => replace.visit_statement(statement, Location::START),
                    None => replace.visit_terminator(blocks[block].terminator_mut(), Location::START),
                }
                if let Some((operand, ty, mark)) = replace.found {
                    self.before(body, block, at, operand, ty, mark);
                    break;
                }
            }
        }
    }

    /// Step 1b: each value of an enum that a macro makes, if the macro is not on the allow list.
    /// `option_env!` gives `Some("..")` or `None`. Step 1 makes the text opaque, but the variant
    /// is not an operand: a `match` on the value reads it. The result is opaque.
    fn opaque_macro_variants(&mut self, body: &mut Body<'tcx>) {
        let tcx = self.tcx;
        let mut index = 0;
        while index < body.basic_blocks.len() {
            let block = BasicBlock::from_usize(index);
            index += 1;
            let found = body.basic_blocks[block]
                .statements
                .iter()
                .position(|statement| is_macro_variant(tcx, statement));
            let Some(at) = found else { continue };
            // The span of the call gives the source to the printer.
            let span = body.basic_blocks[block].statements[at].source_info.span;
            self.wrap_assigned_value(body, block, at, span);
        }
    }

    /// Step 2: each unsize coercion of an array. The length of the array type becomes a value
    /// here: the result is opaque.
    fn opaque_array_unsizes(&mut self, body: &mut Body<'tcx>) {
        let tcx = self.tcx;
        let mut index = 0;
        while index < body.basic_blocks.len() {
            let block = BasicBlock::from_usize(index);
            index += 1;
            let found = body.basic_blocks[block].statements.iter().position(|statement| match &statement.kind {
                StatementKind::Assign(assign) => is_array_unsize(tcx, body, &assign.1),
                _ => false,
            });
            let Some(at) = found else { continue };
            self.wrap_assigned_value(body, block, at, DUMMY_SP);
        }
    }

    /// The assignment `at` of `block` writes to a new local, and an opaque call with the span
    /// `span` moves that local to the old place. The rest of the block goes to a new block, which
    /// the loop of the caller reads later.
    fn wrap_assigned_value(&mut self, body: &mut Body<'tcx>, block: BasicBlock, at: usize, span: Span) {
        let tcx = self.tcx;
        let source_info = body.basic_blocks[block].statements[at].source_info;
        let StatementKind::Assign(assign) = &body.basic_blocks[block].statements[at].kind else {
            unreachable!()
        };
        let ty = assign.0.ty(&body.local_decls, tcx).ty;
        let local = body.local_decls.push(LocalDecl::new(ty, source_info.span));
        let StatementKind::Assign(assign) = &mut body.basic_blocks.as_mut()[block].statements[at].kind else {
            unreachable!()
        };
        let destination = std::mem::replace(&mut assign.0, Place::from(local));
        self.call(body, Cut { block, at: at + 1 }, Operand::Move(Place::from(local)), ty, destination, span);
    }

    /// Step 3: each operation of the target on values that the optimizer can know. The result
    /// of an opaque call is not such a value, so no value goes through two opaque calls here.
    fn opaque_target_operations(&mut self, body: &mut Body<'tcx>, switches: bool, slice_len: Option<DefId>) {
        let maybe = maybe_const(self.tcx, body);
        let known = |operand: &Operand<'tcx>| match operand {
            Operand::Copy(place) | Operand::Move(place) => maybe.get(place.local.as_usize()).copied().unwrap_or(false),
            _ => true,
        };
        let mut index = 0;
        while index < body.basic_blocks.len() {
            let block = BasicBlock::from_usize(index);
            index += 1;
            if self.is_opaque_call(body, block) {
                continue;
            }
            let local = Local::from_usize(body.local_decls.len());
            if self.opaque_target_statement(body, block, local, &known) {
                continue;
            }
            self.opaque_target_terminator(body, block, local, &known, switches, slice_len);
        }
    }

    /// The first statement of `block` that is an operation of the target on known values gets an
    /// opaque operand. Gives true if such a statement exists.
    fn opaque_target_statement(&mut self, body: &mut Body<'tcx>, block: BasicBlock, local: Local, known: &impl Fn(&Operand<'tcx>) -> bool) -> bool {
        let tcx = self.tcx;
        let count = body.basic_blocks[block].statements.len();
        for at in 0..count {
            let StatementKind::Assign(assign) = &body.basic_blocks[block].statements[at].kind else {
                continue;
            };
            if !is_target_operation(tcx, body, &assign.1) {
                continue;
            }
            let mut all = true;
            let mut some = false;
            Operands(&mut |operand: &Operand<'tcx>| {
                some = true;
                all &= known(operand);
            })
            .visit_rvalue(&assign.1, Location::START);
            if !(all && some) {
                continue;
            }
            let (blocks, locals) = (body.basic_blocks.as_mut(), &body.local_decls);
            let mut replace = Replace {
                tcx,
                locals,
                local,
                any: true,
                found: None,
            };
            replace.visit_statement(&mut blocks[block].statements[at], Location::START);
            if let Some((operand, ty, _)) = replace.found {
                self.before(body, block, at, operand, ty, Mark::Plain);
                return true;
            }
        }
        false
    }

    /// The terminator. A call of an intrinsic or of the slice length is an operation of the
    /// target: the optimizer replaces it by an operation that it can fold.
    fn opaque_target_terminator(
        &mut self,
        body: &mut Body<'tcx>,
        block: BasicBlock,
        local: Local,
        known: &impl Fn(&Operand<'tcx>) -> bool,
        switches: bool,
        slice_len: Option<DefId>,
    ) {
        let tcx = self.tcx;
        let count = body.basic_blocks[block].statements.len();
        let first_or_result = match &body.basic_blocks[block].terminator().kind {
            TerminatorKind::Call { func, args, target, .. } => match func.const_fn_def() {
                Some((def_id, _)) if tcx.intrinsic(def_id).is_some() || Some(def_id) == slice_len => {
                    (target.is_some() && args.iter().all(|arg| known(&arg.node))).then_some(!args.is_empty())
                }
                _ => None,
            },
            TerminatorKind::SwitchInt { discr, .. } if switches && known(discr) => Some(true),
            _ => None,
        };
        match first_or_result {
            Some(true) => {
                let (blocks, locals) = (body.basic_blocks.as_mut(), &body.local_decls);
                let mut replace = Replace {
                    tcx,
                    locals,
                    local,
                    any: true,
                    found: None,
                };
                match &mut blocks[block].terminator_mut().kind {
                    // Not the function of the call.
                    TerminatorKind::Call { args, .. } => {
                        for arg in args.iter_mut() {
                            replace.visit_operand(&mut arg.node, Location::START);
                        }
                    }
                    TerminatorKind::SwitchInt { discr, .. } => replace.visit_operand(discr, Location::START),
                    _ => {}
                }
                if let Some((operand, ty, _)) = replace.found {
                    self.before(body, block, count, operand, ty, Mark::Plain);
                }
            }
            Some(false) => self.after(body, block, local),
            None => {}
        }
    }
}
