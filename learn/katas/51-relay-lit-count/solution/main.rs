/// Counts active relay bits inside the lower 25-bit 5x5 grid mask.
pub fn relay_lit_count(mask: u32) -> u32 {
    const GRID_MASK: u32 = (1u32 << 25) - 1;
    (mask & GRID_MASK).count_ones()
}

#[cfg(test)]
mod tests {
    use super::relay_lit_count;

    #[test]
    fn counts_active_bits_within_25_cell_relay_mask() {
        assert_eq!(relay_lit_count(0), 0);
        assert_eq!(relay_lit_count(0b10101), 3);
        assert_eq!(relay_lit_count(u32::MAX), 25);
        assert_eq!(relay_lit_count(1u32 << 31), 0);
    }
}

fn main() {}
