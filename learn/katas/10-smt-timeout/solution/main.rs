pub fn eval_smt_gate(timeout_ms: u32, result: &str) -> (u32, bool) {
    let clamped = timeout_ms.clamp(1, 5_000);
    (clamped, result == "unsat")
}

#[test]
fn clamps_solver_timeout_and_fails_closed_on_unknown() {
    assert_eq!(eval_smt_gate(0, "unsat"), (1, true));
    assert_eq!(eval_smt_gate(90_000, "unsat"), (5_000, true));
    assert_eq!(eval_smt_gate(250, "sat"), (250, false));
    assert_eq!(eval_smt_gate(250, "unknown"), (250, false));
    assert_eq!(eval_smt_gate(250, "timeout"), (250, false));
}
