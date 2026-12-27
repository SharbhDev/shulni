pub fn allow_yield(active_mut_borrows: u32, active_shared_borrows: u32) -> bool {
    let _ = (active_mut_borrows, active_shared_borrows);
    true
}

#[test]
fn rejects_live_mutable_borrow_across_yield_point() {
    assert!(allow_yield(0, 0));
    assert!(allow_yield(0, 2));
    assert!(!allow_yield(1, 0));
    assert!(!allow_yield(1, 1));
}
