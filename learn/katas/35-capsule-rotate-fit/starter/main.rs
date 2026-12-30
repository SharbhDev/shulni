/// Return the second capsule cell coordinate after one clockwise 90-degree rotation
/// around anchor `(x, y)` from orientation `orient` (`0=Right, 1=Down, 2=Left, 3=Up`).
/// Return `None` if the anchor is out of bounds or the rotated cell falls outside `cols x rows`.
pub fn rotated_second_cell(
    x: usize,
    y: usize,
    orient: u8,
    cols: usize,
    rows: usize,
) -> Option<(usize, usize)> {
    let _ = (x, y, orient, cols, rows);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_second_capsule_cell_within_bounds() {
        assert_eq!(rotated_second_cell(3, 2, 0, 8, 14), Some((3, 3)));
        assert_eq!(rotated_second_cell(3, 2, 1, 8, 14), Some((2, 2)));
        assert_eq!(rotated_second_cell(3, 2, 2, 8, 14), Some((3, 1)));
        assert_eq!(rotated_second_cell(3, 2, 3, 8, 14), Some((4, 2)));
        assert_eq!(rotated_second_cell(0, 2, 1, 8, 14), None);
        assert_eq!(rotated_second_cell(7, 2, 3, 8, 14), None);
        assert_eq!(rotated_second_cell(8, 2, 0, 8, 14), None);
    }
}
