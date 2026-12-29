pub fn split_tanker_lanes(lane: usize, lanes: usize) -> Option<(usize, usize)> {
    if lanes < 3 || lane >= lanes {
        return None;
    }
    Some(((lane + lanes - 1) % lanes, (lane + 1) % lanes))
}

#[test]
fn splits_tanker_into_adjacent_wrapped_lanes() {
    assert_eq!(split_tanker_lanes(0, 12), Some((11, 1)));
    assert_eq!(split_tanker_lanes(11, 12), Some((10, 0)));
    assert_eq!(split_tanker_lanes(5, 12), Some((4, 6)));
    assert_eq!(split_tanker_lanes(12, 12), None);
    assert_eq!(split_tanker_lanes(0, 2), None);
}
