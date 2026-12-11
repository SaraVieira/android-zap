use super::*;

#[test]
fn appends_counter_for_duplicates() {
    let taken = vec!["Pixel 8".to_string(), "Pixel 8 (2)".to_string()];
    assert_eq!(unique_name("Galaxy S23", &taken), "Galaxy S23");
    assert_eq!(unique_name("Pixel 8", &taken), "Pixel 8 (3)");
}
