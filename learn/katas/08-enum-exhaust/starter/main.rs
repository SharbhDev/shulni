pub fn is_exhaustive(variants: &[&str], arms: &[&str]) -> bool {
    arms.len() == variants.len()
}

#[test]
fn rejects_missing_variant_in_exhaustive_match() {
    let v = ["Ok", "Err", "Pending"];
    assert!(is_exhaustive(&v, &["Ok", "Err", "Pending"]));
    assert!(!is_exhaustive(&v, &["Ok", "Ok", "Err"]));
    assert!(!is_exhaustive(&v, &["Ok", "Err"]));
    assert!(!is_exhaustive(&v, &["Ok", "Err", "Unknown"]));
}
