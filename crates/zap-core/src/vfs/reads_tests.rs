use super::*;
use crate::transport::fake::FakeDeviceFs;
use crate::transport::{DeviceFs, Entry};
use std::sync::Arc;
use std::time::Duration;

fn device_with_video() -> (Arc<dyn DeviceFs>, Vec<u8>) {
    let fake = Arc::new(FakeDeviceFs::new("/sdcard"));
    let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    fake.add_file("/sdcard/v.mp4", &data);
    (fake, data)
}

#[tokio::test]
async fn downloads_whole_file_and_serves_ranges() {
    let dir = tempfile::tempdir().unwrap();
    let (fs, data) = device_with_video();
    let entry = fs.stat("/sdcard/v.mp4").await.unwrap();
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let dl = downloads.start(fs.clone(), "/sdcard/v.mp4", &entry);
    assert!(dl.wait_for(200_000, Duration::from_secs(5)).await);
    assert_eq!(dl.read(1000, 1010).unwrap(), data[1000..1010].to_vec());
    let again = downloads.start(fs.clone(), "/sdcard/v.mp4", &entry);
    assert!(Arc::ptr_eq(&dl, &again), "same file reuses the download");
}

#[tokio::test]
async fn changed_file_starts_new_download() {
    let dir = tempfile::tempdir().unwrap();
    let (fs, _) = device_with_video();
    let entry = fs.stat("/sdcard/v.mp4").await.unwrap();
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let first = downloads.start(fs.clone(), "/sdcard/v.mp4", &entry);
    let changed = Entry {
        size: entry.size + 1,
        ..entry.clone()
    };
    let second = downloads.start(fs.clone(), "/sdcard/v.mp4", &changed);
    assert!(!Arc::ptr_eq(&first, &second));
}

#[tokio::test]
async fn failed_download_reports_false() {
    let dir = tempfile::tempdir().unwrap();
    let fs: Arc<dyn DeviceFs> = Arc::new(FakeDeviceFs::new("/sdcard"));
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let dl = downloads.start(fs, "/sdcard/missing", &Entry::file("missing", 10, 0));
    assert!(!dl.wait_for(10, Duration::from_secs(5)).await);
}

#[tokio::test]
async fn invalidate_removes_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let (fs, _) = device_with_video();
    let entry = fs.stat("/sdcard/v.mp4").await.unwrap();
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let dl = downloads.start(fs, "/sdcard/v.mp4", &entry);
    assert!(dl.wait_for(entry.size, Duration::from_secs(5)).await);
    let temp = dl.temp().to_path_buf();
    downloads.invalidate("/sdcard/v.mp4");
    assert!(!temp.exists());
    assert!(!downloads.has("/sdcard/v.mp4"));
}
