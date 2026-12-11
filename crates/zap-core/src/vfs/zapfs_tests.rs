use super::*;
use crate::transport::fake::FakeDeviceFs;
use crate::vfs::ids::ROOT_ID;
use nfsserve::nfs::{
    ftype3, nfsstat3, sattr3, set_atime, set_gid3, set_mode3, set_mtime, set_size3, set_uid3,
};
use nfsserve::vfs::NFSFileSystem;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const FAST_SCANS: ScanDebounce = ScanDebounce {
    quiet: Duration::from_millis(20),
    max_wait: Duration::from_millis(200),
};

struct Setup {
    _dir: tempfile::TempDir,
    fake: Arc<FakeDeviceFs>,
    fs: ZapFs,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeDeviceFs::new("/sdcard"));
    fake.add_dir("/sdcard/DCIM");
    fake.add_file("/sdcard/DCIM/a.jpg", b"jpegdata");
    let options = ZapFsOptions {
        root: "/sdcard".into(),
        cache_dir: dir.path().to_path_buf(),
        writeback_delay: Duration::from_millis(0),
        listing_ttl: Duration::from_secs(60),
        scan_debounce: FAST_SCANS,
        read_only: false,
    };
    let fs = ZapFs::new(fake.clone(), options).unwrap();
    Setup {
        _dir: dir,
        fake,
        fs,
    }
}

fn name(s: &str) -> filename3 {
    s.as_bytes().into()
}

fn sattr(size: Option<u64>) -> sattr3 {
    sattr3 {
        mode: set_mode3::Void,
        uid: set_uid3::Void,
        gid: set_gid3::Void,
        size: size.map_or(set_size3::Void, set_size3::size),
        atime: set_atime::DONT_CHANGE,
        mtime: set_mtime::DONT_CHANGE,
    }
}

fn names(entries: &[DirEntry]) -> Vec<String> {
    entries
        .iter()
        .map(|e| String::from_utf8(e.name.0.clone()).unwrap())
        .collect()
}

async fn dcim_and_file(s: &Setup) -> (fileid3, fileid3) {
    let dcim = s.fs.lookup(ROOT_ID, &name("DCIM")).await.unwrap();
    let file = s.fs.lookup(dcim, &name("a.jpg")).await.unwrap();
    (dcim, file)
}

#[tokio::test]
async fn lookup_and_getattr_existing_file() {
    let s = setup();
    let (dcim, file) = dcim_and_file(&s).await;
    let attr = s.fs.getattr(file).await.unwrap();
    assert_eq!(attr.size, 8);
    assert!(matches!(attr.ftype, ftype3::NF3REG));
    assert!(matches!(
        s.fs.lookup(dcim, &name("nope")).await,
        Err(nfsstat3::NFS3ERR_NOENT)
    ));
}

#[tokio::test]
async fn getattr_is_served_from_cache() {
    let s = setup();
    let (_, file) = dcim_and_file(&s).await;
    let before = s.fake.list_calls.load(Ordering::SeqCst);
    for _ in 0..50 {
        s.fs.getattr(file).await.unwrap();
    }
    assert_eq!(s.fake.list_calls.load(Ordering::SeqCst), before);
}

#[tokio::test]
async fn reads_file_contents() {
    let s = setup();
    let (_, file) = dcim_and_file(&s).await;
    let (data, eof) = s.fs.read(file, 0, 100).await.unwrap();
    assert_eq!(data, b"jpegdata");
    assert!(eof);
}

#[tokio::test]
async fn new_file_is_uploaded_on_flush() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let (id, _) =
        s.fs.create(dcim, &name("new.txt"), sattr(None))
            .await
            .unwrap();
    s.fs.write(id, 0, b"hello ").await.unwrap();
    s.fs.write(id, 6, b"world").await.unwrap();
    assert!(
        s.fake.file("/sdcard/DCIM/new.txt").is_none(),
        "nothing is pushed before flush"
    );
    assert_eq!(s.fs.getattr(id).await.unwrap().size, 11);
    assert!(s.fs.flush_all().await.is_empty());
    assert_eq!(s.fake.file("/sdcard/DCIM/new.txt").unwrap(), b"hello world");
    assert_eq!(s.fake.push_calls.load(Ordering::SeqCst), 1);
    assert_eq!(s.fs.pending_uploads(), 0);
}

#[tokio::test]
async fn pending_file_shows_in_readdir() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let (id, _) =
        s.fs.create(dcim, &name("new.txt"), sattr(None))
            .await
            .unwrap();
    s.fs.write(id, 0, b"x").await.unwrap();
    let listing = s.fs.readdir(dcim, 0, 100).await.unwrap();
    assert_eq!(names(&listing.entries), vec!["a.jpg", "new.txt"]);
    assert!(listing.end);
}

#[tokio::test]
async fn mac_junk_never_reaches_the_device() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let (double, _) =
        s.fs.create(dcim, &name("._a.jpg"), sattr(None))
            .await
            .unwrap();
    s.fs.write(double, 0, b"appledouble").await.unwrap();
    let (store, _) =
        s.fs.create(ROOT_ID, &name(".DS_Store"), sattr(None))
            .await
            .unwrap();
    s.fs.write(store, 0, b"x").await.unwrap();
    s.fs.flush_all().await;
    assert!(
        s.fake
            .paths()
            .iter()
            .all(|p| !p.contains("._") && !p.contains(".DS_Store"))
    );
    assert_eq!(s.fs.read(double, 0, 100).await.unwrap().0, b"appledouble");
}

#[tokio::test]
async fn root_lists_never_index_marker() {
    let s = setup();
    let listing = s.fs.readdir(ROOT_ID, 0, 100).await.unwrap();
    assert_eq!(
        names(&listing.entries),
        vec![".metadata_never_index", "DCIM"]
    );
}

#[tokio::test]
async fn mkdir_rename_remove_roundtrip() {
    let s = setup();
    let (dir, _) = s.fs.mkdir(ROOT_ID, &name("Music")).await.unwrap();
    assert!(s.fake.paths().contains(&"/sdcard/Music".to_string()));
    s.fs.rename(ROOT_ID, &name("Music"), ROOT_ID, &name("Songs"))
        .await
        .unwrap();
    assert!(s.fake.paths().contains(&"/sdcard/Songs".to_string()));
    assert_eq!(
        s.fs.getattr(dir).await.unwrap().fileid,
        dir,
        "the id follows the rename"
    );
    s.fs.remove(ROOT_ID, &name("Songs")).await.unwrap();
    assert!(!s.fake.paths().contains(&"/sdcard/Songs".to_string()));
}

#[tokio::test]
async fn editing_existing_file_pulls_then_pushes() {
    let s = setup();
    let (_, file) = dcim_and_file(&s).await;
    s.fs.write(file, 0, b"JPEG").await.unwrap();
    s.fs.flush_all().await;
    assert_eq!(s.fake.file("/sdcard/DCIM/a.jpg").unwrap(), b"JPEGdata");
}

#[tokio::test]
async fn truncate_to_zero_replaces_content() {
    let s = setup();
    let (_, file) = dcim_and_file(&s).await;
    s.fs.setattr(file, sattr(Some(0))).await.unwrap();
    s.fs.write(file, 0, b"new").await.unwrap();
    s.fs.flush_all().await;
    assert_eq!(s.fake.file("/sdcard/DCIM/a.jpg").unwrap(), b"new");
}

#[tokio::test]
async fn junk_file_renamed_into_place_is_uploaded() {
    let s = setup();
    let (tmp, _) =
        s.fs.create(ROOT_ID, &name("._save"), sattr(None))
            .await
            .unwrap();
    s.fs.write(tmp, 0, b"saved").await.unwrap();
    s.fs.rename(ROOT_ID, &name("._save"), ROOT_ID, &name("notes.txt"))
        .await
        .unwrap();
    s.fs.flush_all().await;
    assert_eq!(s.fake.file("/sdcard/notes.txt").unwrap(), b"saved");
}

#[tokio::test]
async fn permission_errors_map_to_acces() {
    let s = setup();
    s.fake.deny("/sdcard/DCIM");
    let dcim = s.fs.lookup(ROOT_ID, &name("DCIM")).await.unwrap();
    assert!(matches!(
        s.fs.readdir(dcim, 0, 10).await,
        Err(nfsstat3::NFS3ERR_ACCES)
    ));
}

#[tokio::test]
async fn upload_failure_is_reported() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let (id, _) =
        s.fs.create(dcim, &name("x.bin"), sattr(None))
            .await
            .unwrap();
    s.fs.write(id, 0, b"1").await.unwrap();
    s.fake.deny("/sdcard/DCIM");
    assert_eq!(
        s.fs.flush_all().await,
        vec!["/sdcard/DCIM/x.bin".to_string()]
    );
}

#[tokio::test]
async fn rename_onto_uploading_path_asks_client_to_retry() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let (id, _) =
        s.fs.create(dcim, &name("new.txt"), sattr(None))
            .await
            .unwrap();
    s.fs.write(id, 0, b"v1").await.unwrap();
    assert_eq!(s.fs.inner.writeback.all_idle().len(), 1);
    let result =
        s.fs.rename(dcim, &name("a.jpg"), dcim, &name("new.txt"))
            .await;
    assert!(matches!(result, Err(nfsstat3::NFS3ERR_JUKEBOX)));
    assert_eq!(s.fake.file("/sdcard/DCIM/a.jpg").unwrap(), b"jpegdata");
}

#[tokio::test]
async fn removing_a_folder_with_pending_files_is_refused() {
    let s = setup();
    let (dir, _) = s.fs.mkdir(ROOT_ID, &name("Music")).await.unwrap();
    let (id, _) = s.fs.create(dir, &name("t.mp3"), sattr(None)).await.unwrap();
    s.fs.write(id, 0, b"x").await.unwrap();
    let result = s.fs.remove(ROOT_ID, &name("Music")).await;
    assert!(matches!(result, Err(nfsstat3::NFS3ERR_NOTEMPTY)));
    assert_eq!(s.fs.pending_uploads(), 1);
    assert!(s.fake.paths().contains(&"/sdcard/Music".to_string()));
}

#[tokio::test]
async fn deleting_an_uploading_file_removes_the_late_copy() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let (id, _) =
        s.fs.create(dcim, &name("gone.txt"), sattr(None))
            .await
            .unwrap();
    s.fs.write(id, 0, b"x").await.unwrap();
    let items = s.fs.inner.writeback.all_idle();
    s.fs.remove(dcim, &name("gone.txt")).await.unwrap();
    assert!(s.fs.push_items(items).await.is_empty());
    assert!(s.fake.file("/sdcard/DCIM/gone.txt").is_none());
}

#[tokio::test]
async fn readdir_pages_with_cookies() {
    let s = setup();
    for i in 0..5 {
        s.fake.add_file(&format!("/sdcard/f{i}"), b"x");
    }
    let first = s.fs.readdir(ROOT_ID, 0, 3).await.unwrap();
    assert_eq!(first.entries.len(), 3);
    assert!(!first.end);
    let cookie = first.entries.last().unwrap().fileid;
    let second = s.fs.readdir(ROOT_ID, cookie, 10).await.unwrap();
    assert!(second.end);
    assert_eq!(first.entries.len() + second.entries.len(), 7);
    let first_names = names(&first.entries);
    assert!(
        names(&second.entries)
            .iter()
            .all(|n| !first_names.contains(n))
    );
    assert!(matches!(
        s.fs.readdir(ROOT_ID, 999_999, 10).await,
        Err(nfsstat3::NFS3ERR_BAD_COOKIE)
    ));
}

#[tokio::test]
async fn large_reads_use_background_download() {
    let s = setup();
    let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    s.fake.add_file("/sdcard/v.mp4", &data);
    let id = s.fs.lookup(ROOT_ID, &name("v.mp4")).await.unwrap();
    let mut out = Vec::new();
    let mut offset = 0u64;
    loop {
        let (chunk, eof) = s.fs.read(id, offset, 1 << 20).await.unwrap();
        offset += chunk.len() as u64;
        out.extend(chunk);
        if eof {
            break;
        }
    }
    assert_eq!(out, data);
    assert!(s.fake.read_range_calls.load(Ordering::SeqCst) <= 2);
}

#[tokio::test]
async fn size_changes_and_writes_on_a_directory_are_refused() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let truncated = s.fs.setattr(dcim, sattr(Some(0))).await;
    assert!(matches!(truncated, Err(nfsstat3::NFS3ERR_ISDIR)));
    assert!(matches!(
        s.fs.write(dcim, 0, b"x").await,
        Err(nfsstat3::NFS3ERR_ISDIR)
    ));
    assert!(matches!(
        s.fs.getattr(dcim).await.unwrap().ftype,
        ftype3::NF3DIR
    ));
    assert_eq!(s.fs.pending_uploads(), 0);
}

#[tokio::test]
async fn create_over_a_directory_is_refused() {
    let s = setup();
    let created = s.fs.create(ROOT_ID, &name("DCIM"), sattr(None)).await;
    assert!(matches!(created, Err(nfsstat3::NFS3ERR_EXIST)));
    let dcim = s.fs.lookup(ROOT_ID, &name("DCIM")).await.unwrap();
    assert!(matches!(
        s.fs.getattr(dcim).await.unwrap().ftype,
        ftype3::NF3DIR
    ));
    assert_eq!(s.fs.pending_uploads(), 0);
}

#[tokio::test]
async fn dir_renamed_over_cached_empty_dir() {
    let s = setup();
    s.fake.add_dir("/sdcard/Empty");
    let empty = s.fs.lookup(ROOT_ID, &name("Empty")).await.unwrap();
    s.fs.readdir(empty, 0, 10).await.unwrap();
    s.fs.rename(ROOT_ID, &name("DCIM"), ROOT_ID, &name("Empty"))
        .await
        .unwrap();
    let moved = s.fs.lookup(ROOT_ID, &name("Empty")).await.unwrap();
    assert!(
        s.fs.lookup(moved, &name("a.jpg")).await.is_ok(),
        "stale listing for rename target"
    );
}

#[tokio::test]
async fn invalid_child_names_are_rejected() {
    let s = setup();
    let (dcim, file) = dcim_and_file(&s).await;
    for bad in ["..", ".", "", "a/b", "a\0b"] {
        let created = s.fs.create(dcim, &name(bad), sattr(None)).await;
        assert!(matches!(created, Err(nfsstat3::NFS3ERR_INVAL)), "{bad:?}");
    }
    let renamed = s.fs.rename(dcim, &name("a.jpg"), dcim, &name("..")).await;
    assert!(matches!(renamed, Err(nfsstat3::NFS3ERR_INVAL)));
    assert!(matches!(
        s.fs.mkdir(ROOT_ID, &name("..")).await,
        Err(nfsstat3::NFS3ERR_INVAL)
    ));
    assert!(matches!(
        s.fs.lookup(file, &name("x")).await,
        Err(nfsstat3::NFS3ERR_NOTDIR)
    ));
    assert!(matches!(
        s.fs.readdir(file, 0, 10).await,
        Err(nfsstat3::NFS3ERR_NOTDIR)
    ));
}

#[tokio::test]
async fn truncate_to_the_current_size_is_a_no_op() {
    let s = setup();
    let (_, file) = dcim_and_file(&s).await;
    assert_eq!(s.fs.setattr(file, sattr(Some(8))).await.unwrap().size, 8);
    assert_eq!(s.fs.pending_uploads(), 0);
    assert!(s.fs.flush_all().await.is_empty());
    assert_eq!(s.fake.push_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn slow_first_write_asks_client_to_retry() {
    let s = setup();
    let (_, file) = dcim_and_file(&s).await;
    s.fake.set_pull_delay(Some(Duration::from_millis(2500)));
    assert!(matches!(
        s.fs.write(file, 0, b"JPEG").await,
        Err(nfsstat3::NFS3ERR_JUKEBOX)
    ));
    assert_eq!(s.fs.write(file, 0, b"JPEG").await.unwrap().size, 8);
    assert!(s.fs.flush_all().await.is_empty());
    assert_eq!(s.fake.file("/sdcard/DCIM/a.jpg").unwrap(), b"JPEGdata");
}

mod slow_device {
    use super::*;
    use crate::transport::{DeviceFs, Entry, FsResult, Transfer};
    use async_trait::async_trait;
    use std::path::Path;
    use tokio::sync::Notify;

    struct Slow {
        inner: Arc<FakeDeviceFs>,
        in_rename: Notify,
        go: Notify,
        gate_rename: std::sync::atomic::AtomicBool,
    }

    #[async_trait]
    impl DeviceFs for Slow {
        async fn list(&self, p: &str) -> FsResult<Vec<Entry>> {
            self.inner.list(p).await
        }
        async fn stat(&self, p: &str) -> FsResult<Entry> {
            self.inner.stat(p).await
        }
        async fn read_range(&self, p: &str, o: u64, l: u32) -> FsResult<Vec<u8>> {
            self.inner.read_range(p, o, l).await
        }
        async fn pull_to(&self, p: &str, d: &Path, t: Arc<Transfer>) -> FsResult<()> {
            for _ in 0..5 {
                tokio::task::yield_now().await;
            }
            self.inner.pull_to(p, d, t).await
        }
        async fn push_from(&self, s: &Path, p: &str) -> FsResult<()> {
            self.inner.push_from(s, p).await
        }
        async fn mkdir(&self, p: &str) -> FsResult<()> {
            self.inner.mkdir(p).await
        }
        async fn remove_file(&self, p: &str) -> FsResult<()> {
            self.inner.remove_file(p).await
        }
        async fn remove_dir(&self, p: &str) -> FsResult<()> {
            self.inner.remove_dir(p).await
        }
        async fn rename(&self, f: &str, t: &str) -> FsResult<()> {
            if self.gate_rename.load(Ordering::SeqCst) {
                self.in_rename.notify_one();
                self.go.notified().await;
            }
            self.inner.rename(f, t).await
        }
    }

    fn slow_setup() -> (tempfile::TempDir, Arc<FakeDeviceFs>, Arc<Slow>, ZapFs) {
        let dir = tempfile::tempdir().unwrap();
        let fake = Arc::new(FakeDeviceFs::new("/sdcard"));
        fake.add_file("/sdcard/doc.txt", b"0000000000");
        let slow = Arc::new(Slow {
            inner: fake.clone(),
            in_rename: Notify::new(),
            go: Notify::new(),
            gate_rename: false.into(),
        });
        let options = ZapFsOptions {
            root: "/sdcard".into(),
            cache_dir: dir.path().to_path_buf(),
            writeback_delay: Duration::from_millis(0),
            listing_ttl: Duration::from_secs(60),
            scan_debounce: FAST_SCANS,
            read_only: false,
        };
        let fs = ZapFs::new(slow.clone(), options).unwrap();
        (dir, fake, slow, fs)
    }

    #[tokio::test]
    async fn concurrent_first_writes_to_existing_file() {
        let (_d, fake, _slow, fs) = slow_setup();
        let id = fs.lookup(ROOT_ID, &name("doc.txt")).await.unwrap();
        let (a, b) = tokio::join!(fs.write(id, 0, b"AA"), fs.write(id, 8, b"BB"));
        a.unwrap();
        b.unwrap();
        fs.flush_all().await;
        assert_eq!(fake.file("/sdcard/doc.txt").unwrap(), b"AA000000BB");
    }

    #[tokio::test]
    async fn flusher_waits_for_a_rename_over_a_pending_file() {
        let (_d, fake, slow, fs) = slow_setup();
        fake.add_file("/sdcard/new.txt", b"NEWCONTENT");
        let id = fs.lookup(ROOT_ID, &name("doc.txt")).await.unwrap();
        fs.write(id, 0, b"OLD").await.unwrap();
        slow.gate_rename.store(true, Ordering::SeqCst);
        let fs2 = fs.clone();
        let renaming = tokio::spawn(async move {
            fs2.rename(ROOT_ID, &name("new.txt"), ROOT_ID, &name("doc.txt"))
                .await
        });
        slow.in_rename.notified().await;
        let fs3 = fs.clone();
        let picking = tokio::spawn(async move { fs3.take_idle().await });
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        slow.go.notify_one();
        renaming.await.unwrap().unwrap();
        let items = picking.await.unwrap();
        fs.push_items(items).await;
        assert_eq!(fake.file("/sdcard/doc.txt"), Some(b"NEWCONTENT".to_vec()));
    }
}

#[tokio::test]
async fn rescue_pending_copies_unsent_files() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let (id, _) =
        s.fs.create(dcim, &name("new.txt"), sattr(None))
            .await
            .unwrap();
    s.fs.write(id, 0, b"precious").await.unwrap();
    let dest = tempfile::tempdir().unwrap();
    assert_eq!(s.fs.rescue_pending(dest.path()).unwrap(), (1, 0));
    assert_eq!(
        std::fs::read(dest.path().join("DCIM/new.txt")).unwrap(),
        b"precious"
    );
}

async fn scanned(fake: &FakeDeviceFs, path: &str) -> bool {
    for _ in 0..100 {
        if fake.scanned_paths().iter().any(|p| p == path) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

#[tokio::test]
async fn uploaded_file_is_media_scanned_after_flush() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let (id, _) =
        s.fs.create(dcim, &name("new.jpg"), sattr(None))
            .await
            .unwrap();
    s.fs.write(id, 0, b"jpeg").await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(s.fake.scanned_paths().is_empty());
    assert!(s.fs.flush_all().await.is_empty());
    assert!(scanned(&s.fake, "/sdcard/DCIM/new.jpg").await);
}

#[tokio::test]
async fn late_copy_of_a_deleted_upload_is_media_scanned() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let (id, _) =
        s.fs.create(dcim, &name("gone.jpg"), sattr(None))
            .await
            .unwrap();
    s.fs.write(id, 0, b"x").await.unwrap();
    let items = s.fs.inner.writeback.all_idle();
    s.fs.remove(dcim, &name("gone.jpg")).await.unwrap();
    s.fake.add_file("/sdcard/DCIM/gone.jpg", b"late");
    s.fs.push_items(items).await;
    assert!(s.fake.file("/sdcard/DCIM/gone.jpg").is_none());
    assert!(scanned(&s.fake, "/sdcard/DCIM/gone.jpg").await);
}

#[tokio::test]
async fn device_rename_scans_both_paths() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    s.fs.rename(dcim, &name("a.jpg"), dcim, &name("b.jpg"))
        .await
        .unwrap();
    assert!(scanned(&s.fake, "/sdcard/DCIM/a.jpg").await);
    assert!(scanned(&s.fake, "/sdcard/DCIM/b.jpg").await);
    s.fs.rename(ROOT_ID, &name("DCIM"), ROOT_ID, &name("Camera"))
        .await
        .unwrap();
    assert!(scanned(&s.fake, "/sdcard/DCIM").await);
    assert!(scanned(&s.fake, "/sdcard/Camera").await);
}

#[tokio::test]
async fn device_remove_scans_the_path() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    s.fs.remove(dcim, &name("a.jpg")).await.unwrap();
    assert!(scanned(&s.fake, "/sdcard/DCIM/a.jpg").await);
    s.fs.remove(ROOT_ID, &name("DCIM")).await.unwrap();
    assert!(scanned(&s.fake, "/sdcard/DCIM").await);
}

#[tokio::test]
async fn junk_is_never_media_scanned() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let (double, _) =
        s.fs.create(dcim, &name("._a.jpg"), sattr(None))
            .await
            .unwrap();
    s.fs.write(double, 0, b"appledouble").await.unwrap();
    s.fs.rename(dcim, &name("._a.jpg"), dcim, &name("._b.jpg"))
        .await
        .unwrap();
    s.fs.remove(dcim, &name("._b.jpg")).await.unwrap();
    let (store, _) =
        s.fs.create(ROOT_ID, &name(".DS_Store"), sattr(None))
            .await
            .unwrap();
    s.fs.write(store, 0, b"x").await.unwrap();
    s.fs.flush_all().await;
    s.fs.remove(ROOT_ID, &name(".DS_Store")).await.unwrap();
    s.fs.remove(dcim, &name("a.jpg")).await.unwrap();
    assert!(scanned(&s.fake, "/sdcard/DCIM/a.jpg").await);
    assert_eq!(s.fake.scanned_paths(), vec!["/sdcard/DCIM/a.jpg"]);
}

#[tokio::test]
async fn many_removes_are_scanned_in_a_few_rounds() {
    let s = setup();
    let paths: Vec<String> = (0..500).map(|i| format!("/sdcard/DCIM/p{i}.jpg")).collect();
    for p in &paths {
        s.fake.add_file(p, b"x");
    }
    let (dcim, _) = dcim_and_file(&s).await;
    for i in 0..500 {
        s.fs.remove(dcim, &name(&format!("p{i}.jpg")))
            .await
            .unwrap();
    }
    assert!(scanned(&s.fake, "/sdcard/DCIM/p499.jpg").await);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let done = s.fake.scanned_paths();
    assert!(paths.iter().all(|p| done.contains(p)));
    assert!(s.fake.scans.lock().unwrap().len() <= 3);
}

#[tokio::test]
async fn failing_media_scans_do_not_affect_uploads() {
    let s = setup();
    s.fake.set_scan_error(true);
    let (dcim, _) = dcim_and_file(&s).await;
    let (id, _) =
        s.fs.create(dcim, &name("new.jpg"), sattr(None))
            .await
            .unwrap();
    s.fs.write(id, 0, b"jpeg").await.unwrap();
    assert!(s.fs.flush_all().await.is_empty());
    assert!(scanned(&s.fake, "/sdcard/DCIM/new.jpg").await);
    assert_eq!(s.fake.file("/sdcard/DCIM/new.jpg").unwrap(), b"jpeg");
    let (id, _) =
        s.fs.create(dcim, &name("second.jpg"), sattr(None))
            .await
            .unwrap();
    s.fs.write(id, 0, b"2").await.unwrap();
    assert!(s.fs.flush_all().await.is_empty());
    assert!(scanned(&s.fake, "/sdcard/DCIM/second.jpg").await);
    assert_eq!(s.fs.pending_uploads(), 0);
}

#[tokio::test]
async fn removing_an_overlay_file_is_not_scanned() {
    let s = setup();
    let (dcim, _) = dcim_and_file(&s).await;
    let (junk, _) =
        s.fs.create(dcim, &name("._a.jpg"), sattr(None))
            .await
            .unwrap();
    s.fs.write(junk, 0, b"x").await.unwrap();
    s.fs.remove(dcim, &name("._a.jpg")).await.unwrap();
    s.fs.remove(dcim, &name("a.jpg")).await.unwrap();
    assert!(scanned(&s.fake, "/sdcard/DCIM/a.jpg").await);
    assert_eq!(s.fake.scanned_paths(), vec!["/sdcard/DCIM/a.jpg"]);
}

#[tokio::test]
async fn stopping_the_flusher_runs_the_last_scan_and_closes_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeDeviceFs::new("/sdcard"));
    fake.add_file("/sdcard/a.jpg", b"x");
    fake.add_file("/sdcard/b.jpg", b"x");
    let options = ZapFsOptions {
        root: "/sdcard".into(),
        cache_dir: dir.path().to_path_buf(),
        writeback_delay: Duration::from_millis(0),
        listing_ttl: Duration::from_secs(60),
        scan_debounce: ScanDebounce {
            quiet: Duration::from_secs(30),
            max_wait: Duration::from_secs(60),
        },
        read_only: false,
    };
    let fs = ZapFs::new(fake.clone(), options).unwrap();
    let mut flusher = fs.spawn_flusher();
    fs.remove(ROOT_ID, &name("a.jpg")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(fake.scanned_paths().is_empty());
    flusher.stop().await;
    assert_eq!(fake.scanned_paths(), vec!["/sdcard/a.jpg"]);
    fs.remove(ROOT_ID, &name("b.jpg")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(fake.scanned_paths(), vec!["/sdcard/a.jpg"]);
}

#[tokio::test]
async fn aborting_the_flusher_drops_queued_scans() {
    let s = setup();
    let flusher = s.fs.spawn_flusher();
    let (dcim, _) = dcim_and_file(&s).await;
    s.fs.remove(dcim, &name("a.jpg")).await.unwrap();
    flusher.abort();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(s.fake.scanned_paths().is_empty());
}

fn many(dir: &str, count: usize) -> Vec<String> {
    (0..count).map(|i| format!("{dir}/f{i}.jpg")).collect()
}

#[test]
fn scan_targets_uses_the_folder_when_the_batch_is_most_of_it() {
    let paths = many("/sdcard/DCIM", 25);
    let targets = scan_targets(&paths, "/sdcard", |d| (d == "/sdcard/DCIM").then_some(30));
    assert_eq!(targets, vec!["/sdcard/DCIM".to_string()]);
}

#[test]
fn scan_targets_keeps_files_in_a_huge_folder() {
    let paths = many("/sdcard/DCIM", 25);
    assert_eq!(scan_targets(&paths, "/sdcard", |_| Some(9000)), paths);
}

#[test]
fn scan_targets_keeps_files_when_the_folder_size_is_unknown() {
    let paths = many("/sdcard/DCIM", 25);
    assert_eq!(scan_targets(&paths, "/sdcard", |_| None), paths);
}

#[test]
fn scan_targets_keeps_files_below_twenty() {
    let paths = many("/sdcard/DCIM", 19);
    assert_eq!(scan_targets(&paths, "/sdcard", |_| Some(19)), paths);
}

#[test]
fn scan_targets_never_scans_the_root() {
    let paths = many("/sdcard", 25);
    assert_eq!(scan_targets(&paths, "/sdcard", |_| Some(30)), paths);
}

#[test]
fn scan_targets_groups_per_folder() {
    let mut paths = vec!["/sdcard/Download/a.png".to_string()];
    paths.extend(many("/sdcard/DCIM", 20));
    paths.push("/sdcard/Download/b.png".to_string());
    assert_eq!(
        scan_targets(&paths, "/sdcard", |_| Some(200)),
        vec![
            "/sdcard/Download/a.png".to_string(),
            "/sdcard/Download/b.png".to_string(),
            "/sdcard/DCIM".to_string(),
        ]
    );
}

fn read_only_setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeDeviceFs::new("/storage/1A2B-3C4D"));
    fake.add_dir("/storage/1A2B-3C4D/DCIM");
    fake.add_file("/storage/1A2B-3C4D/DCIM/a.jpg", b"jpegdata");
    let options = ZapFsOptions {
        root: "/storage/1A2B-3C4D".into(),
        cache_dir: dir.path().to_path_buf(),
        writeback_delay: Duration::from_millis(0),
        listing_ttl: Duration::from_secs(60),
        scan_debounce: FAST_SCANS,
        read_only: true,
    };
    let fs = ZapFs::new(fake.clone(), options).unwrap();
    Setup {
        _dir: dir,
        fake,
        fs,
    }
}

fn rofs<T>(result: Result<T, nfsstat3>) -> bool {
    matches!(result, Err(nfsstat3::NFS3ERR_ROFS))
}

#[tokio::test]
async fn read_only_volume_rejects_every_change() {
    let s = read_only_setup();
    assert!(matches!(s.fs.capabilities(), VFSCapabilities::ReadOnly));
    let (dcim, file) = dcim_and_file(&s).await;
    let before = s.fake.paths();
    assert!(rofs(s.fs.create(dcim, &name("new.txt"), sattr(None)).await));
    assert!(rofs(
        s.fs.create(dcim, &name(".DS_Store"), sattr(None)).await
    ));
    assert!(rofs(s.fs.create_exclusive(dcim, &name("new.txt")).await));
    assert!(rofs(s.fs.mkdir(dcim, &name("Music")).await));
    assert!(rofs(s.fs.mkdir(dcim, &name(".Trashes")).await));
    assert!(rofs(s.fs.remove(dcim, &name("a.jpg")).await));
    assert!(rofs(
        s.fs.rename(dcim, &name("a.jpg"), dcim, &name("b.jpg"))
            .await
    ));
    assert!(rofs(s.fs.write(file, 0, b"x").await));
    assert!(rofs(s.fs.setattr(file, sattr(Some(0))).await));
    assert!(rofs(
        s.fs.symlink(
            dcim,
            &name("link"),
            &b"a.jpg".as_slice().into(),
            &sattr(None)
        )
        .await
    ));
    assert_eq!(s.fake.paths(), before);
    assert_eq!(
        s.fake.file("/storage/1A2B-3C4D/DCIM/a.jpg").unwrap(),
        b"jpegdata"
    );
    assert_eq!(s.fs.pending_uploads(), 0);
    assert!(s.fake.scanned_paths().is_empty());
}

#[tokio::test]
async fn read_only_volume_still_reads() {
    let s = read_only_setup();
    let (dcim, file) = dcim_and_file(&s).await;
    assert_eq!(s.fs.getattr(file).await.unwrap().size, 8);
    assert_eq!(s.fs.setattr(file, sattr(None)).await.unwrap().size, 8);
    assert_eq!(s.fs.read(file, 0, 100).await.unwrap().0, b"jpegdata");
    let listing = s.fs.readdir(dcim, 0, 100).await.unwrap();
    assert_eq!(names(&listing.entries), vec!["a.jpg"]);
}
