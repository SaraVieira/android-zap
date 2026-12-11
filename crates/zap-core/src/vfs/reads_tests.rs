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
    let dl = downloads
        .start(fs.clone(), "/sdcard/v.mp4", &entry)
        .unwrap();
    assert!(dl.wait_for(200_000, Duration::from_secs(5)).await);
    assert_eq!(dl.read(1000, 1010).unwrap(), data[1000..1010].to_vec());
    let again = downloads
        .start(fs.clone(), "/sdcard/v.mp4", &entry)
        .unwrap();
    assert!(Arc::ptr_eq(&dl, &again), "same file reuses the download");
}

#[tokio::test]
async fn changed_file_starts_new_download() {
    let dir = tempfile::tempdir().unwrap();
    let (fs, _) = device_with_video();
    let entry = fs.stat("/sdcard/v.mp4").await.unwrap();
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let first = downloads
        .start(fs.clone(), "/sdcard/v.mp4", &entry)
        .unwrap();
    let changed = Entry {
        size: entry.size + 1,
        ..entry.clone()
    };
    let second = downloads
        .start(fs.clone(), "/sdcard/v.mp4", &changed)
        .unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
}

#[tokio::test]
async fn failed_download_reports_false() {
    let dir = tempfile::tempdir().unwrap();
    let fs: Arc<dyn DeviceFs> = Arc::new(FakeDeviceFs::new("/sdcard"));
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let dl = downloads
        .start(fs, "/sdcard/missing", &Entry::file("missing", 10, 0))
        .unwrap();
    assert!(!dl.wait_for(10, Duration::from_secs(5)).await);
}

#[tokio::test]
async fn invalidate_removes_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let (fs, _) = device_with_video();
    let entry = fs.stat("/sdcard/v.mp4").await.unwrap();
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let dl = downloads.start(fs, "/sdcard/v.mp4", &entry).unwrap();
    assert!(dl.wait_for(entry.size, Duration::from_secs(5)).await);
    let temp = dl.temp().to_path_buf();
    downloads.invalidate("/sdcard/v.mp4");
    assert!(!temp.exists());
    assert!(!downloads.has("/sdcard/v.mp4"));
}

fn slow_device(delay: Duration) -> Arc<FakeDeviceFs> {
    let fake = Arc::new(FakeDeviceFs::new("/sdcard"));
    let data = vec![7u8; 200_000];
    for name in ["a", "b", "c", "d", "e"] {
        fake.add_file(&format!("/sdcard/{name}"), &data);
    }
    fake.set_pull_delay(Some(delay));
    fake
}

#[tokio::test]
async fn invalidate_cancels_running_download() {
    let dir = tempfile::tempdir().unwrap();
    let fake = slow_device(Duration::from_millis(100));
    let fs: Arc<dyn DeviceFs> = fake;
    let entry = fs.stat("/sdcard/a").await.unwrap();
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let dl = downloads.start(fs, "/sdcard/a", &entry).unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    downloads.invalidate("/sdcard/a");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(dl.progress() < 200_000);
    assert_eq!(dl.state(), FAILED);
    assert!(!dl.temp().exists());
}

#[tokio::test]
async fn failed_download_is_not_restarted_for_same_version() {
    let dir = tempfile::tempdir().unwrap();
    let fs: Arc<dyn DeviceFs> = Arc::new(FakeDeviceFs::new("/sdcard"));
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let entry = Entry::file("missing", 10, 0);
    let dl = downloads
        .start(fs.clone(), "/sdcard/missing", &entry)
        .unwrap();
    assert!(!dl.wait_for(10, Duration::from_secs(5)).await);
    assert!(
        downloads
            .start(fs.clone(), "/sdcard/missing", &entry)
            .is_none()
    );
    let changed = Entry { size: 11, ..entry };
    assert!(downloads.start(fs, "/sdcard/missing", &changed).is_some());
}

#[tokio::test]
async fn limits_concurrent_downloads() {
    let dir = tempfile::tempdir().unwrap();
    let fs: Arc<dyn DeviceFs> = slow_device(Duration::from_millis(50));
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let mut started = Vec::new();
    for name in ["a", "b", "c"] {
        let path = format!("/sdcard/{name}");
        let entry = fs.stat(&path).await.unwrap();
        started.push(downloads.start(fs.clone(), &path, &entry));
    }
    assert!(started[0].is_some());
    assert!(started[1].is_some());
    assert!(started[2].is_none());
    assert!(
        started[0]
            .as_ref()
            .unwrap()
            .wait_for(200_000, Duration::from_secs(5))
            .await
    );
    while started[0].as_ref().unwrap().state() == RUNNING {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let entry = fs.stat("/sdcard/c").await.unwrap();
    assert!(downloads.start(fs, "/sdcard/c", &entry).is_some());
}

#[tokio::test]
async fn read_survives_invalidate() {
    let dir = tempfile::tempdir().unwrap();
    let (fs, data) = device_with_video();
    let entry = fs.stat("/sdcard/v.mp4").await.unwrap();
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let dl = downloads.start(fs, "/sdcard/v.mp4", &entry).unwrap();
    assert!(dl.wait_for(entry.size, Duration::from_secs(5)).await);
    downloads.invalidate("/sdcard/v.mp4");
    assert!(!dl.temp().exists());
    assert_eq!(dl.read(5, 25).unwrap(), data[5..25].to_vec());
}

#[tokio::test]
async fn evicts_oldest_finished_entries() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeDeviceFs::new("/sdcard"));
    for name in ["a", "b", "c", "d", "e"] {
        fake.add_file(&format!("/sdcard/{name}"), &[1u8; 100]);
    }
    let fs: Arc<dyn DeviceFs> = fake;
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let mut temps = Vec::new();
    for name in ["a", "b", "c", "d", "e"] {
        let path = format!("/sdcard/{name}");
        let entry = fs.stat(&path).await.unwrap();
        let dl = downloads.start(fs.clone(), &path, &entry).unwrap();
        assert!(dl.wait_for(100, Duration::from_secs(5)).await);
        while dl.state() == RUNNING {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        temps.push(dl.temp().to_path_buf());
        if name == "d" {
            let a = fs.stat("/sdcard/a").await.unwrap();
            assert!(downloads.start(fs.clone(), "/sdcard/a", &a).is_some());
        }
    }
    assert!(downloads.has("/sdcard/a"));
    assert!(!downloads.has("/sdcard/b"));
    assert!(!temps[1].exists());
    for name in ["c", "d", "e"] {
        assert!(downloads.has(&format!("/sdcard/{name}")));
    }
    assert_eq!(downloads.items.lock().unwrap().len(), MAX_ENTRIES);
}

#[tokio::test]
async fn dropping_downloads_cancels_pulls() {
    let dir = tempfile::tempdir().unwrap();
    let fs: Arc<dyn DeviceFs> = slow_device(Duration::from_millis(100));
    let entry = fs.stat("/sdcard/a").await.unwrap();
    let downloads = Downloads::new(dir.path().join("dl")).unwrap();
    let dl = downloads.start(fs, "/sdcard/a", &entry).unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    drop(downloads);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(dl.transfer.is_cancelled());
    assert!(dl.progress() < 200_000);
    assert_eq!(dl.state(), FAILED);
}
