/// Advance pit refill timers by `dt_ms` and return `(next_timers, closed_count)`.
/// Pits with timer `0` stay closed. Pits whose timer reaches `0` close and increment `closed_count`.
pub fn step_pit_timers(timers_ms: &[u32], dt_ms: u32) -> (Vec<u32>, usize) {
    let mut next = Vec::with_capacity(timers_ms.len());
    let mut closed = 0usize;
    for &t in timers_ms {
        if t == 0 {
            next.push(0);
        } else {
            let rem = t.saturating_sub(dt_ms);
            if rem == 0 {
                closed += 1;
            }
            next.push(rem);
        }
    }
    (next, closed)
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
