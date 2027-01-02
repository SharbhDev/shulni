/// Returns the remaining safe cells to reveal using saturating subtraction.
pub fn safe_cell_quota(cells: u32, mines: u32, revealed: u32) -> u32 {
    cells.saturating_sub(mines).saturating_sub(revealed)
}

#[cfg(test)]
mod tests {
    use super::safe_cell_quota;

    #[test]
    fn computes_remaining_safe_cells_with_saturation() {
        assert_eq!(safe_cell_quota(49, 8, 0), 41);
        assert_eq!(safe_cell_quota(49, 8, 12), 29);
        assert_eq!(safe_cell_quota(49, 8, 50), 0);
        assert_eq!(safe_cell_quota(4, 10, 0), 0);
    }
}

fn main() {}
