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
