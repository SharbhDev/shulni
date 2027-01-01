/// Board found divers into the submarine hull without exceeding `cap`.
/// Returns `(added, remaining_found)`. If `crew >= cap`, returns `(0, found)`.
pub fn board_divers(crew: u32, found: u32, cap: u32) -> (u32, u32) {
    if crew >= cap {
        return (0, found);
    }
    let added = found.min(cap.saturating_sub(crew));
    (added, found.saturating_sub(added))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_rescued_divers_within_sub_hull_cap() {
        assert_eq!(board_divers(2, 3, 6), (3, 0));
        assert_eq!(board_divers(4, 5, 6), (2, 3));
        assert_eq!(board_divers(6, 2, 6), (0, 2));
        assert_eq!(board_divers(7, 2, 6), (0, 2));
        assert_eq!(board_divers(0, 0, 6), (0, 0));
    }
}
