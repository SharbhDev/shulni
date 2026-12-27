pub fn acquire_local(free_list: &mut Vec<u32>, next_idx: &mut u32) -> u32 {
    if let Some(id) = free_list.pop() {
        return id;
    }
    let id = *next_idx;
    *next_idx += 1;
    id
}

#[test]
fn reuses_released_scratch_local_before_allocating() {
    let mut free = vec![2, 5];
    let mut next = 6;
    assert_eq!(acquire_local(&mut free, &mut next), 5);
    assert_eq!(next, 6);
    assert_eq!(acquire_local(&mut free, &mut next), 2);
    assert_eq!(next, 6);
    assert_eq!(acquire_local(&mut free, &mut next), 6);
    assert_eq!(next, 7);
}
