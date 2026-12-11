use super::*;

#[test]
fn appends_counter_for_duplicates() {
    let taken = vec!["Pixel 8".to_string(), "Pixel 8 (2)".to_string()];
    assert_eq!(unique_name("Galaxy S23", &taken), "Galaxy S23");
    assert_eq!(unique_name("Pixel 8", &taken), "Pixel 8 (3)");
}

#[test]
fn volume_names_add_sd_suffixes() {
    assert_eq!(volume_names("Odin 2", 0), vec!["Odin 2"]);
    assert_eq!(volume_names("Odin 2", 1), vec!["Odin 2", "Odin 2 SD"]);
    assert_eq!(
        volume_names("Odin 2", 3),
        vec!["Odin 2", "Odin 2 SD", "Odin 2 SD 2", "Odin 2 SD 3"]
    );
}
