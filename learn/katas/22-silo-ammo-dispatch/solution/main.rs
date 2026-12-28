const SILO_XS: [i32; 3] = [-6, 0, 6];

pub fn pick_silo(ammo: &[u16; 3], target_x: i32) -> Option<usize> {
    let mut best: Option<(usize, i64)> = None;
    for (i, &count) in ammo.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let dist = (i64::from(SILO_XS[i]) - i64::from(target_x)).abs();
        if best.is_none_or(|(_, bd)| dist < bd) {
            best = Some((i, dist));
        }
    }
    best.map(|(i, _)| i)
}

#[test]
fn picks_nearest_loaded_silo_with_low_index_tiebreak() {
    assert_eq!(pick_silo(&[2, 2, 2], 0), Some(1));
    assert_eq!(pick_silo(&[2, 0, 2], 0), Some(0));
    assert_eq!(pick_silo(&[0, 1, 5], 5), Some(2));
    assert_eq!(pick_silo(&[0, 0, 0], -6), None);
}
