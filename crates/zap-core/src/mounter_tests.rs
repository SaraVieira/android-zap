use super::*;

#[test]
fn volume_names_are_safe_for_paths() {
    assert_eq!(sanitize_volume_name("Pixel 8"), "Pixel 8");
    assert_eq!(sanitize_volume_name("Galaxy S23/Ultra"), "Galaxy S23-Ultra");
    assert_eq!(sanitize_volume_name("a:b"), "a-b");
    assert_eq!(sanitize_volume_name("   "), "Android");
}

#[test]
fn dot_names_are_neutralised() {
    assert_eq!(sanitize_volume_name("."), "Android");
    assert_eq!(sanitize_volume_name(".."), "Android");
    assert_eq!(sanitize_volume_name("...x"), "x");
    assert_eq!(sanitize_volume_name(".hidden"), "hidden");
}

#[test]
fn long_names_are_truncated_on_a_char_boundary() {
    let long = "a".repeat(300);
    assert_eq!(sanitize_volume_name(&long).len(), 200);
    let wide = "é".repeat(150);
    let out = sanitize_volume_name(&wide);
    assert!(out.len() <= 200);
    assert!(out.chars().all(|c| c == 'é'));
}

#[test]
fn only_single_normal_components_are_valid_names() {
    assert!(valid_volume_name("Pixel 8"));
    assert!(!valid_volume_name("."));
    assert!(!valid_volume_name(".."));
    assert!(!valid_volume_name("a/b"));
    assert!(!valid_volume_name(""));
    assert!(!valid_volume_name("/abs"));
}

#[test]
fn plain_folder_is_not_a_mount_point() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!mounted_at(dir.path()));
    assert!(mounted_at(Path::new("/")));
}

#[test]
fn mounts_under_excludes_the_base_itself() {
    assert!(!mounts_under(Path::new("/")).contains(&PathBuf::from("/")));
}

#[test]
fn mounted_at_resolves_a_symlinked_parent() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(!mounted_at(&link.join("vol")));
    let root_link = dir.path().join("rootlink");
    std::os::unix::fs::symlink("/", &root_link).unwrap();
    assert_eq!(
        mounted_at(&root_link.join("dev")),
        mounted_at(Path::new("/dev"))
    );
    assert!(mounted_at(Path::new("/dev")));
}
