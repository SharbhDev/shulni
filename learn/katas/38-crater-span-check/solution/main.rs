/// Compute the clamped lunar crater span for a given sector and terrain roughness.
/// Base width is `20 + (sector - 1) * 6` (saturating), plus `min(roughness, 18)`,
/// clamped to `20..=56`.
pub fn crater_width_for_sector(sector: u8, roughness: u32) -> u32 {
    let base = 20u32.saturating_add(u32::from(sector.saturating_sub(1)).saturating_mul(6));
    base.saturating_add(roughness.min(18)).clamp(20, 56)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_clamped_crater_span_by_sector() {
        assert_eq!(crater_width_for_sector(0, 0), 20);
        assert_eq!(crater_width_for_sector(1, 5), 25);
        assert_eq!(crater_width_for_sector(3, 10), 42);
        assert_eq!(crater_width_for_sector(5, 30), 56);
    }
}
