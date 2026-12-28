pub fn can_grow_table(current: usize, delta: usize, hard_cap: usize) -> Option<usize> {
    let next = current.checked_add(delta)?;
    if next <= hard_cap { Some(next) } else { None }
}

#[test]
fn rejects_table_growth_above_hard_cap() {
    assert_eq!(can_grow_table(16, 8, 32), Some(24));
    assert_eq!(can_grow_table(32, 0, 32), Some(32));
    assert_eq!(can_grow_table(28, 8, 32), None);
    assert_eq!(can_grow_table(usize::MAX, 1, usize::MAX), None);
}
