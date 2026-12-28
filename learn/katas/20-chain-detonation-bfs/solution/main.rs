pub fn chain_count(bombs: &[(i32, i32)], start: usize, range: i32) -> usize {
    if start >= bombs.len() {
        return 0;
    }
    let mut visited = vec![false; bombs.len()];
    let mut queue = vec![start];
    visited[start] = true;
    let mut head = 0;
    while head < queue.len() {
        let cur = bombs[queue[head]];
        head += 1;
        for (i, &b) in bombs.iter().enumerate() {
            if visited[i] {
                continue;
            }
            let same_row = b.0 == cur.0 && (b.1 - cur.1).abs() <= range;
            let same_col = b.1 == cur.1 && (b.0 - cur.0).abs() <= range;
            if same_row || same_col {
                visited[i] = true;
                queue.push(i);
            }
        }
    }
    queue.len()
}

#[test]
fn bfs_chain_detonation_counts_each_bomb_once() {
    // Cross-chain: 0 at (0,0), 1 at (0,2) hits 0 & 2, 2 at (2,2) hits 1 & 3, 3 at (0,4) disconnected; 4 at (2,0) hits 0 & 2.
    let bombs = [(0, 0), (0, 2), (2, 2), (10, 10), (2, 0)];
    assert_eq!(chain_count(&bombs, 0, 2), 4);
    assert_eq!(chain_count(&bombs, 3, 2), 1);
}
