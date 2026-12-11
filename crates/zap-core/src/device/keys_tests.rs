use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn prefers_existing_android_studio_key() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".android")).unwrap();
    std::fs::write(home.path().join(".android/adbkey"), "existing").unwrap();
    let app = tempfile::tempdir().unwrap();
    let key = resolve_adb_key(Some(home.path()), app.path()).unwrap();
    assert_eq!(key, home.path().join(".android/adbkey"));
}

#[test]
fn generates_a_private_pkcs8_key_once() {
    let home = tempfile::tempdir().unwrap();
    let app = tempfile::tempdir().unwrap();
    let key = resolve_adb_key(Some(home.path()), app.path()).unwrap();
    let pem = std::fs::read_to_string(&key).unwrap();
    assert!(pem.contains("BEGIN PRIVATE KEY"));
    assert_eq!(
        std::fs::metadata(&key).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let again = resolve_adb_key(Some(home.path()), app.path()).unwrap();
    assert_eq!(std::fs::read_to_string(again).unwrap(), pem);
}
