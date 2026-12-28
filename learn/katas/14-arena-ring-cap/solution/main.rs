pub fn ring_push_slot(head: usize, len: usize, cap: usize) -> Option<usize> {
    if cap == 0 || len >= cap {
        return None;
    }
    head.checked_add(len).map(|n| n % cap)
}

#[test]
fn rejects_zero_capacity_or_full_ring_push() {
    assert_eq!(ring_push_slot(0, 0, 0), None);
    assert_eq!(ring_push_slot(2, 4, 4), None);
    assert_eq!(ring_push_slot(usize::MAX, 1, 8), None);
    assert_eq!(ring_push_slot(2, 3, 4), Some(1));
}
