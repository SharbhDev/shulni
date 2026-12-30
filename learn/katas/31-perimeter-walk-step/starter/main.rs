pub fn step_perimeter_index(idx: usize, perim: usize, cw: bool) -> Option<usize> {
    let _ = (idx, perim, cw);
    todo!("return None if perim == 0 or idx >= perim, else step cw or ccw modulo perim")
}

#[cfg(test)]
mod tests {
    use super::step_perimeter_index;

    #[test]
    fn wraps_perimeter_index_both_ways() {
        assert_eq!(step_perimeter_index(0, 0, true), None);
        assert_eq!(step_perimeter_index(4, 4, false), None);
        assert_eq!(step_perimeter_index(3, 4, true), Some(0));
        assert_eq!(step_perimeter_index(0, 4, false), Some(3));
        assert_eq!(step_perimeter_index(1, 4, true), Some(2));
        assert_eq!(step_perimeter_index(2, 4, false), Some(1));
    }
}
