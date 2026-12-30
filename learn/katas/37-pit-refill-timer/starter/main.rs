/// Advance pit refill timers by `dt_ms` and return `(next_timers, closed_count)`.
/// Pits with timer `0` stay closed. Pits whose timer reaches `0` close and increment `closed_count`.
pub fn step_pit_timers(timers_ms: &[u32], dt_ms: u32) -> (Vec<u32>, usize) {
    let _ = (timers_ms, dt_ms);
    (Vec::new(), 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_pit_refill_timers_and_counts_closures() {
        assert_eq!(
            step_pit_timers(&[0, 500, 1200, 300], 500),
            (vec![0, 0, 700, 0], 2)
        );
        assert_eq!(step_pit_timers(&[0, 0], 100), (vec![0, 0], 0));
        assert_eq!(step_pit_timers(&[1000], 250), (vec![750], 0));
        assert_eq!(step_pit_timers(&[], 500), (vec![], 0));
    }
}
