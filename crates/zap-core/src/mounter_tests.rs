use super::*;

#[test]
fn volume_names_are_safe_for_paths() {
    assert_eq!(sanitize_volume_name("Pixel 8"), "Pixel 8");
    assert_eq!(sanitize_volume_name("Galaxy S23/Ultra"), "Galaxy S23-Ultra");
    assert_eq!(sanitize_volume_name("a:b"), "a-b");
    assert_eq!(sanitize_volume_name("   "), "Android");
}

#[test]
fn plain_folder_is_not_a_mount_point() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!is_mount_point(dir.path()));
}
