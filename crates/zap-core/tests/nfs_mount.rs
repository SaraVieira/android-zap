use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use zap_core::mounter::{Mounter, mounted_at};
use zap_core::transport::fake::FakeDeviceFs;
use zap_core::vfs::{ScanDebounce, ZapFs, ZapFsOptions};

struct UnmountGuard(PathBuf);

impl Drop for UnmountGuard {
    fn drop(&mut self) {
        if mounted_at(&self.0) {
            let _ = std::process::Command::new("/sbin/umount")
                .arg("-f")
                .arg(&self.0)
                .status();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "mounts a real NFS volume; run with `pnpm test:mount`"]
async fn finder_style_operations_through_a_real_mount() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp_path = std::fs::canonicalize(tmp.path()).unwrap();
    let fake = Arc::new(FakeDeviceFs::new("/sdcard"));
    fake.add_dir("/sdcard/DCIM");
    fake.add_file("/sdcard/DCIM/a.jpg", b"jpegdata");
    let video: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    fake.add_file("/sdcard/video.mp4", &video);

    let options = ZapFsOptions {
        root: "/sdcard".into(),
        cache_dir: tmp_path.join("cache"),
        writeback_delay: Duration::from_millis(100),
        listing_ttl: Duration::from_secs(1),
        scan_debounce: ScanDebounce::default(),
        read_only: false,
    };
    let fs = ZapFs::new(fake.clone(), options).unwrap();
    let mounter = Mounter::new(tmp_path.join("mnt"), tmp_path.join("rescue"));
    let handle = mounter.mount("Zap Test", fs).await.unwrap();
    let mp = handle.mount_point.clone();
    let _guard = UnmountGuard(mp.clone());
    assert!(mounted_at(&handle.mount_point));

    let mount_point = tokio::task::spawn_blocking(move || {
        assert_eq!(std::fs::read(mp.join("DCIM/a.jpg")).unwrap(), b"jpegdata");
        assert_eq!(std::fs::read(mp.join("video.mp4")).unwrap(), video);
        std::fs::write(mp.join("DCIM/new.txt"), b"hello").unwrap();
        std::fs::create_dir(mp.join("Music")).unwrap();
        for i in 0..50u8 {
            std::fs::write(mp.join(format!("Music/t{i}.mp3")), vec![i; 4096]).unwrap();
        }
        std::fs::rename(mp.join("DCIM/new.txt"), mp.join("DCIM/renamed.txt")).unwrap();
        let status = std::process::Command::new("xattr")
            .args(["-w", "com.androidzap.test", "1"])
            .arg(mp.join("DCIM/a.jpg"))
            .status()
            .unwrap();
        assert!(status.success());
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i % 241) as u8).collect();
        std::fs::write(mp.join("big.bin"), &big).unwrap();
        assert_eq!(std::fs::read(mp.join("big.bin")).unwrap(), big);
        mp
    })
    .await
    .unwrap();

    let lost = handle.unmount(false).await.ok().unwrap().lost;
    assert!(lost.is_empty(), "{lost:?}");
    assert_eq!(fake.file("/sdcard/DCIM/renamed.txt").unwrap(), b"hello");
    assert_eq!(fake.file("/sdcard/Music/t49.mp3").unwrap().len(), 4096);
    assert_eq!(fake.file("/sdcard/big.bin").unwrap().len(), 3_000_000);
    assert!(
        fake.scanned_paths()
            .contains(&"/sdcard/big.bin".to_string()),
        "the last upload is media scanned before unmount returns"
    );
    let paths = fake.paths();
    assert!(
        paths
            .iter()
            .all(|p| !p.contains("/._") && !p.ends_with(".DS_Store")),
        "{paths:?}"
    );
    assert!(
        !mount_point.exists(),
        "the mount point folder is removed after unmount"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "mounts a real NFS volume; run with `pnpm test:mount`"]
async fn unplug_rescues_pending_uploads() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp_path = std::fs::canonicalize(tmp.path()).unwrap();
    let fake = Arc::new(FakeDeviceFs::new("/sdcard"));
    fake.add_dir("/sdcard/DCIM");
    let options = ZapFsOptions {
        root: "/sdcard".into(),
        cache_dir: tmp_path.join("cache"),
        writeback_delay: Duration::from_secs(60),
        listing_ttl: Duration::from_secs(1),
        scan_debounce: ScanDebounce::default(),
        read_only: false,
    };
    let fs = ZapFs::new(fake.clone(), options).unwrap();
    let mounter = Mounter::new(tmp_path.join("mnt"), tmp_path.join("rescue"));
    let handle = mounter.mount("Zap Rescue", fs).await.unwrap();
    let mp = handle.mount_point.clone();
    let _guard = UnmountGuard(mp.clone());
    assert!(mounted_at(&handle.mount_point));

    let writer = mp.clone();
    tokio::task::spawn_blocking(move || {
        std::fs::write(writer.join("DCIM/precious.txt"), b"unsent").unwrap();
    })
    .await
    .unwrap();

    let result = handle.unmount(true).await.ok().unwrap();
    assert!(
        result.lost.contains(&"precious.txt".to_string()),
        "{:?}",
        result.lost
    );
    let rescued = result.rescued_to.expect("a rescue folder");
    assert_eq!(
        std::fs::read(rescued.join("DCIM/precious.txt")).unwrap(),
        b"unsent"
    );
    assert!(fake.file("/sdcard/DCIM/precious.txt").is_none());
    assert!(!mounted_at(&mp));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "mounts a real NFS volume; run with `pnpm test:mount`"]
async fn bounded_unmount_rescues_uploads_that_miss_the_deadline() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp_path = std::fs::canonicalize(tmp.path()).unwrap();
    let fake = Arc::new(FakeDeviceFs::new("/sdcard"));
    fake.add_dir("/sdcard/DCIM");
    fake.set_push_delay(Some(Duration::from_secs(60)));
    let options = ZapFsOptions {
        root: "/sdcard".into(),
        cache_dir: tmp_path.join("cache"),
        writeback_delay: Duration::from_secs(60),
        listing_ttl: Duration::from_secs(1),
        scan_debounce: ScanDebounce::default(),
        read_only: false,
    };
    let fs = ZapFs::new(fake.clone(), options).unwrap();
    let mounter = Mounter::new(tmp_path.join("mnt"), tmp_path.join("rescue"));
    let handle = mounter.mount("Zap Test Deadline", fs).await.unwrap();
    let mp = handle.mount_point.clone();
    let _guard = UnmountGuard(mp.clone());

    let writer = mp.clone();
    tokio::task::spawn_blocking(move || {
        std::fs::write(writer.join("DCIM/slow.txt"), b"late").unwrap();
    })
    .await
    .unwrap();

    let started = std::time::Instant::now();
    let result = handle
        .unmount_within(Duration::from_millis(500))
        .await
        .ok()
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    assert!(
        result.lost.contains(&"slow.txt".to_string()),
        "{:?}",
        result.lost
    );
    let rescued = result.rescued_to.expect("a rescue folder");
    assert_eq!(
        std::fs::read(rescued.join("DCIM/slow.txt")).unwrap(),
        b"late"
    );
    assert!(fake.file("/sdcard/DCIM/slow.txt").is_none());
    assert!(!mounted_at(&mp));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "mounts a real NFS volume; run with `pnpm test:mount`"]
async fn read_only_volume_through_a_real_mount() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp_path = std::fs::canonicalize(tmp.path()).unwrap();
    let fake = Arc::new(FakeDeviceFs::new("/storage/1A2B-3C4D"));
    fake.add_file("/storage/1A2B-3C4D/song.mp3", b"music");
    let options = ZapFsOptions {
        root: "/storage/1A2B-3C4D".into(),
        cache_dir: tmp_path.join("cache"),
        writeback_delay: Duration::from_millis(100),
        listing_ttl: Duration::from_secs(1),
        scan_debounce: ScanDebounce::default(),
        read_only: true,
    };
    let fs = ZapFs::new(fake.clone(), options).unwrap();
    let mounter = Mounter::new(tmp_path.join("mnt"), tmp_path.join("rescue"));
    let handle = mounter.mount("Zap Test SD", fs).await.unwrap();
    let mp = handle.mount_point.clone();
    let _guard = UnmountGuard(mp.clone());

    let reader = mp.clone();
    tokio::task::spawn_blocking(move || {
        assert_eq!(std::fs::read(reader.join("song.mp3")).unwrap(), b"music");
        assert!(std::fs::write(reader.join("new.txt"), b"x").is_err());
        assert!(std::fs::create_dir(reader.join("Music")).is_err());
        assert!(std::fs::remove_file(reader.join("song.mp3")).is_err());
    })
    .await
    .unwrap();

    let result = handle.unmount(false).await.ok().unwrap();
    assert!(result.lost.is_empty());
    assert_eq!(fake.file("/storage/1A2B-3C4D/song.mp3").unwrap(), b"music");
    assert!(fake.file("/storage/1A2B-3C4D/new.txt").is_none());
    assert!(!fake.paths().iter().any(|p| p.ends_with("/Music")));
    assert!(!mounted_at(&mp));
}
