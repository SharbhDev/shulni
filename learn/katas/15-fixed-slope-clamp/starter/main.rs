pub fn clamp_slope(slope: i32, max_slope: i32) -> i32 {
    let _ = max_slope;
    slope
}

#[test]
fn clamps_fixed_point_slope_without_overflow() {
    assert_eq!(clamp_slope(10, 0), 0);
    assert_eq!(clamp_slope(10, -5), 0);
    assert_eq!(clamp_slope(400, 256), 256);
    assert_eq!(clamp_slope(-400, 256), -256);
    assert_eq!(clamp_slope(128, 256), 128);
}
