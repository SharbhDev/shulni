/// Counts unique crate coordinates that rest on a dock coordinate.
pub fn dock_lock_count(crates: &[(u8, u8)], docks: &[(u8, u8)]) -> usize {
    let mut locked = Vec::new();
    for &c in crates {
        if docks.contains(&c) && !locked.contains(&c) {
            locked.push(c);
        }
    }
    locked.len()
}

#[cfg(test)]
mod tests {
    use super::dock_lock_count;

    #[test]
    fn counts_unique_crates_seated_on_docks() {
        assert_eq!(dock_lock_count(&[], &[(1, 1)]), 0);
        assert_eq!(dock_lock_count(&[(1, 1), (2, 2)], &[(1, 1), (3, 3)]), 1);
        assert_eq!(
            dock_lock_count(&[(1, 1), (1, 1), (2, 2)], &[(1, 1), (2, 2)]),
            2
        );
    }
}

fn main() {}
