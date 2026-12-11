use super::*;
use std::os::unix::fs::PermissionsExt;

const PEM_HEADER: &str = "-----BEGIN PRIVATE KEY-----\nabc\n";

#[test]
fn prefers_existing_android_studio_key() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".android")).unwrap();
    std::fs::write(home.path().join(".android/adbkey"), PEM_HEADER).unwrap();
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

#[test]
fn concurrent_callers_agree() {
    let home = tempfile::tempdir().unwrap();
    let app = tempfile::tempdir().unwrap();
    let results: Vec<_> = (0..8)
        .map(|_| {
            let home = home.path().to_path_buf();
            let app = app.path().to_path_buf();
            std::thread::spawn(move || {
                let key = resolve_adb_key(Some(&home), &app).unwrap();
                let pem = std::fs::read_to_string(&key).unwrap();
                (key, pem)
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|h| h.join().unwrap())
        .collect();
    assert!(results.iter().all(|r| *r == results[0]));
    assert!(results[0].1.contains("BEGIN PRIVATE KEY"));
}

#[test]
fn empty_own_key_is_regenerated() {
    let home = tempfile::tempdir().unwrap();
    let app = tempfile::tempdir().unwrap();
    std::fs::write(app.path().join("adbkey"), "").unwrap();
    let key = resolve_adb_key(Some(home.path()), app.path()).unwrap();
    assert!(
        std::fs::read_to_string(key)
            .unwrap()
            .contains("BEGIN PRIVATE KEY")
    );
}

#[test]
fn garbage_shared_key_is_ignored() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".android")).unwrap();
    std::fs::write(home.path().join(".android/adbkey"), "garbage").unwrap();
    let app = tempfile::tempdir().unwrap();
    let key = resolve_adb_key(Some(home.path()), app.path()).unwrap();
    assert_eq!(key, app.path().join("adbkey"));
    assert!(
        std::fs::read_to_string(key)
            .unwrap()
            .contains("BEGIN PRIVATE KEY")
    );
}
