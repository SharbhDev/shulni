pub fn chain_count(bombs: &[(i32, i32)], start: usize, range: i32) -> usize {
    let _ = (bombs, start, range);
    1
}

#[test]
fn bfs_chain_detonation_counts_each_bomb_once() {
    // Cross-chain: 0 at (0,0), 1 at (0,2) hits 0 & 2, 2 at (2,2) hits 1 & 3, 3 at (0,4) disconnected; 4 at (2,0) hits 0 & 2.
    let bombs = [(0, 0), (0, 2), (2, 2), (10, 10), (2, 0)];
    assert_eq!(chain_count(&bombs, 0, 2), 4);
    assert_eq!(chain_count(&bombs, 3, 2), 1);
}
