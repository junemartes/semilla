//! Tests of the solver interface. The tests need a Z3 binary (see scripts/fetch-z3.sh).

use semilla_smt::Solver;

#[test]
fn solver_facts() {
    let s = Solver::find().expect("a Z3 solver (run scripts/fetch-z3.sh)");
    assert!(s.version().contains("Z3"), "{}", s.version());
    assert!(Solver::available());
    // [R77.2-1] The time limit of a query is only a safety stop; the limit that decides is the
    // count of solver steps.
    assert_eq!(s.timeout(), semilla_smt::budget::SAFETY_QUERY);
    assert_eq!(s.steps(), semilla_smt::budget::QUERY_STEPS);
}
