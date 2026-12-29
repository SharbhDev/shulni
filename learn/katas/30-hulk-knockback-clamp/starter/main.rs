//! Kata 30: Apply Clamped Hulk Knockback (starter).

/// Return `None` when `half_bound_mm <= 0`, else add `delta_mm` to `pos_mm` in `i64`
/// and clamp the result to `[-half_bound_mm, half_bound_mm]`.
pub fn apply_hulk_knockback(pos_mm: i32, delta_mm: i32, half_bound_mm: i32) -> Option<i32> {
    let _ = (pos_mm, delta_mm, half_bound_mm);
    todo!("validate half_bound_mm > 0, add using i64, clamp, and convert back to i32")
}

#[test]
fn applies_hulk_knockback_clamped() {
    assert_eq!(apply_hulk_knockback(100, 50, 500), Some(150));
    assert_eq!(apply_hulk_knockback(480, 90, 500), Some(500));
    assert_eq!(apply_hulk_knockback(-480, -90, 500), Some(-500));
    assert_eq!(apply_hulk_knockback(i32::MAX, 100, 500), Some(500));
    assert_eq!(apply_hulk_knockback(0, 10, 0), None);
}
