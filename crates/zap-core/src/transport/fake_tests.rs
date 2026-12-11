use super::*;
use crate::transport::{DeviceFs, EntryKind, FsError};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

fn fake() -> FakeDeviceFs {
    let f = FakeDeviceFs::new("/sdcard");
    f.add_dir("/sdcard/DCIM");
    f.add_file("/sdcard/DCIM/a.jpg", b"jpegdata");
    f
}

#[tokio::test]
async fn lists_direct_children_only() {
    let f = fake();
    let names: Vec<String> = f
        .list("/sdcard")
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, vec!["DCIM"]);
}

#[tokio::test]
async fn reads_ranges_and_clamps() {
    let f = fake();
    assert_eq!(
        f.read_range("/sdcard/DCIM/a.jpg", 4, 100).await.unwrap(),
        b"data"
    );
    assert!(
        f.read_range("/sdcard/DCIM/a.jpg", 50, 1)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn pull_and_push_roundtrip() {
    let f = fake();
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("x");
    let progress = Arc::new(AtomicU64::new(0));
    f.pull_to("/sdcard/DCIM/a.jpg", &local, progress.clone())
        .await
        .unwrap();
    assert_eq!(progress.load(Ordering::SeqCst), 8);
    f.push_from(&local, "/sdcard/b.jpg").await.unwrap();
    assert_eq!(f.file("/sdcard/b.jpg").unwrap(), b"jpegdata");
}

#[tokio::test]
async fn push_into_missing_dir_fails() {
    let f = fake();
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("x");
    std::fs::write(&local, b"1").unwrap();
    assert_eq!(
        f.push_from(&local, "/sdcard/nope/x").await,
        Err(FsError::NotFound)
    );
}

#[tokio::test]
async fn rename_moves_subtree() {
    let f = fake();
    f.rename("/sdcard/DCIM", "/sdcard/Camera").await.unwrap();
    assert!(f.file("/sdcard/Camera/a.jpg").is_some());
    assert!(f.file("/sdcard/DCIM/a.jpg").is_none());
}

#[tokio::test]
async fn remove_dir_requires_empty() {
    let f = fake();
    assert_eq!(f.remove_dir("/sdcard/DCIM").await, Err(FsError::NotEmpty));
    f.remove_file("/sdcard/DCIM/a.jpg").await.unwrap();
    f.remove_dir("/sdcard/DCIM").await.unwrap();
    assert!(f.list("/sdcard").await.unwrap().is_empty());
}

#[tokio::test]
async fn denied_paths_return_permission_denied() {
    let f = fake();
    f.deny("/sdcard/DCIM");
    assert_eq!(f.list("/sdcard/DCIM").await, Err(FsError::PermissionDenied));
}

#[tokio::test]
async fn stat_reports_kind() {
    let f = fake();
    assert_eq!(f.stat("/sdcard/DCIM").await.unwrap().kind, EntryKind::Dir);
}

#[tokio::test]
async fn rename_to_self_is_noop() {
    let f = fake();
    f.rename("/sdcard/DCIM/a.jpg", "/sdcard/DCIM/a.jpg")
        .await
        .unwrap();
    assert_eq!(f.file("/sdcard/DCIM/a.jpg").unwrap(), b"jpegdata");
}

#[tokio::test]
async fn rename_dir_into_own_subtree_fails() {
    let f = fake();
    f.add_dir("/sdcard/DCIM/sub");
    let before = f.paths();
    assert_eq!(
        f.rename("/sdcard/DCIM", "/sdcard/DCIM/sub/x").await,
        Err(FsError::Other("invalid argument".into()))
    );
    assert_eq!(f.paths(), before);
}

#[tokio::test]
async fn rename_onto_existing_targets() {
    let f = fake();
    f.add_file("/sdcard/b.jpg", b"other");
    f.rename("/sdcard/b.jpg", "/sdcard/DCIM/a.jpg")
        .await
        .unwrap();
    assert_eq!(f.file("/sdcard/DCIM/a.jpg").unwrap(), b"other");

    f.add_dir("/sdcard/empty");
    f.rename("/sdcard/DCIM", "/sdcard/empty").await.unwrap();
    assert!(f.file("/sdcard/empty/a.jpg").is_some());
    assert!(!f.paths().contains(&"/sdcard/DCIM".to_string()));

    f.add_dir("/sdcard/full");
    f.add_file("/sdcard/full/z", b"z");
    assert_eq!(
        f.rename("/sdcard/empty", "/sdcard/full").await,
        Err(FsError::NotEmpty)
    );

    f.add_file("/sdcard/f", b"f");
    assert_eq!(
        f.rename("/sdcard/f", "/sdcard/full").await,
        Err(FsError::Other("is a directory".into()))
    );
    assert_eq!(
        f.rename("/sdcard/full", "/sdcard/f").await,
        Err(FsError::Other("not a directory".into()))
    );
}

#[tokio::test]
async fn rename_requires_destination_parent() {
    let f = fake();
    assert_eq!(
        f.rename("/sdcard/DCIM", "/sdcard/nope/x").await,
        Err(FsError::NotFound)
    );
    assert!(f.file("/sdcard/DCIM/a.jpg").is_some());
}

#[tokio::test]
async fn deny_applies_to_descendants() {
    let f = fake();
    f.deny("/sdcard/DCIM");
    assert_eq!(
        f.stat("/sdcard/DCIM/a.jpg").await,
        Err(FsError::PermissionDenied)
    );
    assert_eq!(
        f.read_range("/sdcard/DCIM/a.jpg", 0, 1).await,
        Err(FsError::PermissionDenied)
    );
    assert!(
        f.stat("/sdcard/DCIM2")
            .await
            .is_err_and(|e| e != FsError::PermissionDenied)
    );
}

#[tokio::test]
async fn push_onto_dir_fails() {
    let f = fake();
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("x");
    std::fs::write(&local, b"1").unwrap();
    assert_eq!(
        f.push_from(&local, "/sdcard/DCIM").await,
        Err(FsError::Other("is a directory".into()))
    );
}

#[tokio::test]
async fn read_and_pull_on_dir_fail() {
    let f = fake();
    let dir = tempfile::tempdir().unwrap();
    let err = Err(FsError::Other("is a directory".into()));
    assert_eq!(f.read_range("/sdcard/DCIM", 0, 1).await, err);
    let pulled = f
        .pull_to(
            "/sdcard/DCIM",
            &dir.path().join("x"),
            Arc::new(AtomicU64::new(0)),
        )
        .await;
    assert_eq!(pulled, err.map(|_: Vec<u8>| ()));
}
