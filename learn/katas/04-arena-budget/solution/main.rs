pub fn arena_alloc(used: usize, req: usize, limit: usize) -> Option<usize> {
    let next = used.checked_add(req)?;
    if next <= limit { Some(next) } else { None }
}

#[test]
fn enforces_rp2350_sram_arena_cap_without_overflow() {
    assert_eq!(arena_alloc(64, 48, 112), Some(112));
    assert_eq!(arena_alloc(64, 49, 112), None);
    assert_eq!(arena_alloc(usize::MAX - 4, 8, 112), None);
}
