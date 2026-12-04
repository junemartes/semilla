# Parked cases

The cases in this folder have no tree intent file (`.semilla/intent/step.intent`). The case
runner runs only a case with a tree intent file, so no test runs these files. Each case waits for a different
part of the product. The file format is the format of `tests/cases/` at the time of the move:
some header lines (`different`, `same_facts_as_no_option`, `option: --claim`, `option: --intent`)
name parts that the runner does not know now.

## The claim cases (20)

These cases test a claim, a typed statement, or a proposal of Semilla. A claim is a statement
about values that the solver proves. Each case waits for the claim tool of the reviewer after the
step.

- `agent1/old_claim.case`
- `compiled/reach_chain.case`
- `compiled/reach_closure.case`
- `compiled/reach_generic.case`
- `map102/code_error_last_line.case`
- `map102/intent_error_last_line.case`
- `map102/new_maps_members.case`
- `map102/qualified_trait_path.case`
- `passa134/claim_result_is_stated.case`
- `suggest75/confirmed.case`
- `suggest75/mut_write.case`
- `suggest75/own_debug.case`
- `suggest75/private_caller.case`
- `templates87/added_removed.case`
- `templates87/derived_impl.case`
- `templates87/generic_impl.case`
- `templates87/generic_receiver.case`
- `templates87/other_crate_type.case`
- `templates87/same_short_name.case`
- `templates87/trait_impl_method.case`

## The cases that wait for a form of the tree intent file (2)

- `cover/file_to_inline.case`: the tree intent file has no form for this change yet.
- `comments/use_line_one_tree.case`: the tree intent file has no form for this change yet.

## The case that waits for a correction (1)

- `r68/u7_new_check_beside_closure.case`: it waits for a correction of the pair of a closure.
