pub fn step_perimeter_index(idx: usize, perim: usize, cw: bool) -> Option<usize> {
    if perim == 0 || idx >= perim {
        return None;
    }
    if cw {
        Some((idx + 1) % perim)
    } else {
        Some((idx + perim - 1) % perim)
    }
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
