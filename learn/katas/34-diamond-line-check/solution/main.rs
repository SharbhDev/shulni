pub fn diamonds_aligned(d: [(usize, usize); 3]) -> bool {
    let same_row = d[0].1 == d[1].1 && d[1].1 == d[2].1;
    let same_col = d[0].0 == d[1].0 && d[1].0 == d[2].0;
    if same_row {
        let mut xs = [d[0].0, d[1].0, d[2].0];
        xs.sort_unstable();
        xs[0].checked_add(1) == Some(xs[1]) && xs[1].checked_add(1) == Some(xs[2])
    } else if same_col {
        let mut ys = [d[0].1, d[1].1, d[2].1];
        ys.sort_unstable();
        ys[0].checked_add(1) == Some(ys[1]) && ys[1].checked_add(1) == Some(ys[2])
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::diamonds_aligned;

    #[test]
    fn checks_three_contiguous_diamonds_in_line() {
        assert!(diamonds_aligned([(2, 5), (4, 5), (3, 5)]));
        assert!(diamonds_aligned([(7, 1), (7, 3), (7, 2)]));
        assert!(!diamonds_aligned([(2, 5), (5, 5), (3, 5)]));
        assert!(!diamonds_aligned([(1, 1), (2, 2), (3, 3)]));
        assert!(!diamonds_aligned([(4, 4), (4, 4), (4, 5)]));
    }
}
