use super::attr::{Owner, make_attr};
use super::cache::MetaCache;
use super::ids::{IdMap, ROOT_ID};
use super::junk::{Overlay, OverlayError, is_junk_name, is_junk_path};
use super::reads::Downloads;
use super::writeback::{DueItem, WriteBack, under};
use crate::transport::{DeviceFs, Entry, EntryKind, FsError, Transfer, join, parent_and_name};
use async_trait::async_trait;
use nfsserve::nfs::{fattr3, fileid3, filename3, nfspath3, nfsstat3, sattr3, set_size3};
use nfsserve::vfs::{DirEntry, NFSFileSystem, ReadDirResult, VFSCapabilities};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

const STREAM_THRESHOLD: u64 = 1 << 20;
const AHEAD_WINDOW: u64 = 16 << 20;
const DOWNLOAD_WAIT: Duration = Duration::from_secs(20);
const PULL_WAIT: Duration = Duration::from_secs(2);
const FLUSH_INTERVAL: Duration = Duration::from_millis(250);
const SCAN_TIMEOUT: Duration = Duration::from_secs(30);
const SCAN_DIR_MIN: usize = 20;
const SCAN_DIR_RATIO: usize = 10;

#[derive(Debug, Clone, Copy)]
pub struct ScanDebounce {
    pub quiet: Duration,
    pub max_wait: Duration,
}

impl Default for ScanDebounce {
    fn default() -> Self {
        Self {
            quiet: Duration::from_millis(750),
            max_wait: Duration::from_secs(5),
        }
    }
}

pub struct ZapFsOptions {
    pub root: String,
    pub cache_dir: PathBuf,
    pub writeback_delay: Duration,
    pub listing_ttl: Duration,
    pub scan_debounce: ScanDebounce,
    pub read_only: bool,
}

pub struct Flusher {
    stop: Arc<Notify>,
    task: JoinHandle<()>,
    scanner: Arc<Scanner>,
}

impl Flusher {
    pub async fn stop(&mut self) {
        self.stop.notify_one();
        let _ = (&mut self.task).await;
        self.scanner.finish().await;
    }

    pub fn abort(&self) {
        self.task.abort();
        self.scanner.abort();
    }
}

struct Scanner {
    queue: Mutex<Option<HashSet<String>>>,
    started: AtomicBool,
    task: Mutex<Option<JoinHandle<()>>>,
    wake: Notify,
    stop: Notify,
}

impl Scanner {
    fn new() -> Self {
        Self {
            queue: Mutex::new(Some(HashSet::new())),
            started: AtomicBool::new(false),
            task: Mutex::new(None),
            wake: Notify::new(),
            stop: Notify::new(),
        }
    }

    fn sorted(paths: HashSet<String>) -> Vec<String> {
        let mut paths: Vec<String> = paths.into_iter().collect();
        paths.sort();
        paths
    }

    fn drain(&self) -> Option<Vec<String>> {
        let mut queue = self.queue.lock().unwrap();
        queue.as_mut().map(|set| Self::sorted(std::mem::take(set)))
    }

    fn close(&self) -> Vec<String> {
        let paths = self.queue.lock().unwrap().take().unwrap_or_default();
        Self::sorted(paths)
    }

    async fn finish(&self) {
        let task = self.task.lock().unwrap().take();
        if let Some(task) = task {
            self.stop.notify_one();
            let _ = task.await;
        }
        self.close();
    }

    fn abort(&self) {
        self.close();
        if let Some(task) = self.task.lock().unwrap().take() {
            task.abort();
        }
    }
}

pub(crate) fn scan_targets(
    paths: &[String],
    root: &str,
    dir_len: impl Fn(&str) -> Option<usize>,
) -> Vec<String> {
    let root = root.trim_end_matches('/');
    let mut seen = HashSet::new();
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for path in paths {
        if !seen.insert(path.as_str()) {
            continue;
        }
        let parent = parent_and_name(path).0;
        match groups.iter_mut().find(|(dir, _)| *dir == parent) {
            Some((_, members)) => members.push(path.clone()),
            None => groups.push((parent, vec![path.clone()])),
        }
    }
    groups
        .into_iter()
        .flat_map(|(dir, members)| {
            let whole_dir = members.len() >= SCAN_DIR_MIN
                && dir.trim_end_matches('/') != root
                && dir_len(&dir).is_some_and(|len| len <= SCAN_DIR_RATIO * members.len());
            if whole_dir { vec![dir] } else { members }
        })
        .collect()
}

async fn scan_round(inner: &Weak<Inner>, paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    let Some(inner) = inner.upgrade() else {
        return;
    };
    let targets = scan_targets(&paths, &inner.root, |dir| {
        inner.cache.get(dir).map(|entries| entries.len())
    });
    let fs = inner.fs.clone();
    drop(inner);
    match tokio::time::timeout(SCAN_TIMEOUT, fs.media_scan(&targets)).await {
        Err(_) => tracing::warn!(targets = targets.len(), "media scan timed out"),
        Ok(Err(e)) => tracing::warn!(error = %e, targets = targets.len(), "media scan failed"),
        Ok(Ok(())) => {}
    }
}

async fn scan_worker(scanner: Arc<Scanner>, inner: Weak<Inner>, debounce: ScanDebounce) {
    loop {
        tokio::select! {
            biased;
            _ = scanner.stop.notified() => break,
            _ = scanner.wake.notified() => {}
        }
        let first = tokio::time::Instant::now();
        let stopping = loop {
            let deadline =
                (tokio::time::Instant::now() + debounce.quiet).min(first + debounce.max_wait);
            tokio::select! {
                biased;
                _ = scanner.stop.notified() => break true,
                _ = tokio::time::sleep_until(deadline) => break false,
                _ = scanner.wake.notified() => {}
            }
        };
        if stopping {
            break;
        }
        let Some(paths) = scanner.drain() else {
            return;
        };
        scan_round(&inner, paths).await;
    }
    scan_round(&inner, scanner.close()).await;
}

#[derive(Clone)]
pub struct ZapFs {
    inner: Arc<Inner>,
}

type PullResult = Option<Result<(), nfsstat3>>;

struct PullJob {
    result: watch::Receiver<PullResult>,
    cancelled: AtomicBool,
}

struct Inner {
    fs: Arc<dyn DeviceFs>,
    root: String,
    root_mtime: u32,
    cache_dir: PathBuf,
    ids: IdMap,
    cache: MetaCache,
    overlay: Overlay,
    writeback: WriteBack,
    downloads: Downloads,
    owner: Owner,
    pulls: Mutex<HashMap<String, Arc<PullJob>>>,
    ns: tokio::sync::Mutex<()>,
    scanner: Arc<Scanner>,
    scan_debounce: ScanDebounce,
    read_only: bool,
}

impl Inner {
    fn adopt_pulled(&self, job: &PullJob, path: &str, temp: PathBuf) -> Result<(), nfsstat3> {
        let _pulls = self.pulls.lock().unwrap();
        if job.cancelled.load(Ordering::SeqCst) {
            let _ = std::fs::remove_file(&temp);
            return Err(nfsstat3::NFS3ERR_NOENT);
        }
        self.writeback
            .adopt_if_absent(path, temp)
            .map(|_| ())
            .map_err(io_err)
    }
}

fn to_nfs(e: FsError) -> nfsstat3 {
    match e {
        FsError::NotFound => nfsstat3::NFS3ERR_NOENT,
        FsError::PermissionDenied => nfsstat3::NFS3ERR_ACCES,
        FsError::Exists => nfsstat3::NFS3ERR_EXIST,
        FsError::NotEmpty => nfsstat3::NFS3ERR_NOTEMPTY,
        FsError::Disconnected | FsError::Other(_) => nfsstat3::NFS3ERR_IO,
    }
}

fn io_err(_: std::io::Error) -> nfsstat3 {
    nfsstat3::NFS3ERR_IO
}

fn overlay_err(e: OverlayError) -> nfsstat3 {
    match e {
        OverlayError::NotFound => nfsstat3::NFS3ERR_NOENT,
        OverlayError::TooLarge => nfsstat3::NFS3ERR_FBIG,
    }
}

fn name_of(f: &filename3) -> Result<String, nfsstat3> {
    std::str::from_utf8(f.as_ref())
        .map(str::to_string)
        .map_err(|_| nfsstat3::NFS3ERR_INVAL)
}

fn now_secs() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0)
}

fn is_dir(entry: &Result<Entry, nfsstat3>) -> bool {
    matches!(entry, Ok(e) if e.kind == EntryKind::Dir)
}

impl ZapFs {
    pub fn new(fs: Arc<dyn DeviceFs>, opts: ZapFsOptions) -> std::io::Result<Self> {
        let _ = std::fs::remove_dir_all(&opts.cache_dir);
        let inner = Inner {
            ids: IdMap::new(&opts.root),
            cache: MetaCache::new(opts.listing_ttl),
            overlay: Overlay::new(&opts.root),
            writeback: WriteBack::new(opts.cache_dir.join("uploads"), opts.writeback_delay)?,
            downloads: Downloads::new(opts.cache_dir.join("downloads"))?,
            owner: Owner::current(),
            root_mtime: now_secs(),
            root: opts.root,
            cache_dir: opts.cache_dir,
            pulls: Mutex::new(HashMap::new()),
            ns: tokio::sync::Mutex::new(()),
            scanner: Arc::new(Scanner::new()),
            scan_debounce: opts.scan_debounce,
            read_only: opts.read_only,
            fs,
        };
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    pub fn pending_uploads(&self) -> usize {
        self.inner.writeback.count()
    }

    pub fn pending_names(&self) -> Vec<String> {
        self.inner.writeback.names()
    }

    pub fn rescue_pending(&self, dest: &std::path::Path) -> std::io::Result<(usize, usize)> {
        let root = self.inner.root.trim_end_matches('/');
        let mut copied = 0;
        let mut failed = 0;
        for (path, temp) in self.inner.writeback.pending_files() {
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .trim_start_matches('/');
            let target = dest.join(relative);
            let result = match target.parent() {
                Some(parent) => std::fs::create_dir_all(parent),
                None => Ok(()),
            }
            .and_then(|()| std::fs::copy(&temp, &target).map(|_| ()));
            match result {
                Ok(()) => copied += 1,
                Err(err) => {
                    tracing::warn!("rescuing {path} failed: {err}");
                    failed += 1;
                }
            }
        }
        Ok((copied, failed))
    }

    pub fn clear_cache(&self) {
        let _ = std::fs::remove_dir_all(&self.inner.cache_dir);
    }

    pub fn spawn_flusher(&self) -> Flusher {
        let me = self.clone();
        let stop = Arc::new(Notify::new());
        let signal = stop.clone();
        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = signal.notified() => break,
                    _ = tokio::time::sleep(FLUSH_INTERVAL) => {
                        let items = me.take_due().await;
                        me.push_items(items).await;
                    }
                }
            }
        });
        Flusher {
            stop,
            task,
            scanner: self.inner.scanner.clone(),
        }
    }

    pub async fn flush_all(&self) -> Vec<String> {
        loop {
            let failed = self.push_items(self.take_idle().await).await;
            if !failed.is_empty() {
                return failed;
            }
            if self.inner.writeback.count() == 0 {
                return Vec::new();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn take_due(&self) -> Vec<DueItem> {
        let _ns = self.inner.ns.lock().await;
        self.inner.writeback.due(Instant::now())
    }

    async fn take_idle(&self) -> Vec<DueItem> {
        let _ns = self.inner.ns.lock().await;
        self.inner.writeback.all_idle()
    }

    async fn push_items(&self, items: Vec<DueItem>) -> Vec<String> {
        let mut failed = Vec::new();
        let mut changed = Vec::new();
        for item in items {
            let pushed = self.inner.fs.push_from(&item.temp, &item.path).await;
            let orphaned = match &pushed {
                Ok(()) => self.inner.writeback.complete(&item),
                Err(_) => self.inner.writeback.failed(&item),
            };
            if orphaned {
                if self.inner.fs.remove_file(&item.path).await.is_ok() {
                    changed.push(item.path.clone());
                }
            } else if let Err(e) = pushed {
                tracing::warn!(path = %item.path, error = %e, "upload failed");
                failed.push(item.path.clone());
            } else {
                changed.push(item.path.clone());
            }
            self.inner.cache.invalidate(&parent_and_name(&item.path).0);
        }
        self.scan_later(changed);
        failed
    }

    fn scan_later(&self, mut paths: Vec<String>) {
        paths.retain(|p| !self.junk(p));
        if paths.is_empty() {
            return;
        }
        let scanner = &self.inner.scanner;
        {
            let mut queue = scanner.queue.lock().unwrap();
            let Some(set) = queue.as_mut() else {
                return;
            };
            set.extend(paths);
            if !scanner.started.swap(true, Ordering::SeqCst) {
                let worker = scan_worker(
                    scanner.clone(),
                    Arc::downgrade(&self.inner),
                    self.inner.scan_debounce,
                );
                *scanner.task.lock().unwrap() = Some(tokio::spawn(worker));
            }
        }
        scanner.wake.notify_one();
    }

    fn writable(&self) -> Result<(), nfsstat3> {
        if self.inner.read_only {
            Err(nfsstat3::NFS3ERR_ROFS)
        } else {
            Ok(())
        }
    }

    fn path_of(&self, id: fileid3) -> Result<String, nfsstat3> {
        self.inner.ids.path(id).ok_or(nfsstat3::NFS3ERR_STALE)
    }

    fn child_path(&self, dirid: fileid3, name: &filename3) -> Result<String, nfsstat3> {
        let name = name_of(name)?;
        if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
            return Err(nfsstat3::NFS3ERR_INVAL);
        }
        Ok(join(&self.path_of(dirid)?, &name))
    }

    fn junk(&self, path: &str) -> bool {
        is_junk_path(&self.inner.root, path)
    }

    fn attr_for(&self, id: fileid3, entry: &Entry) -> fattr3 {
        make_attr(id, entry.kind, entry.size, entry.mtime, &self.inner.owner)
    }

    async fn dir_entries(&self, dir: &str, fresh: bool) -> Result<Arc<Vec<Entry>>, nfsstat3> {
        if !fresh && let Some(hit) = self.inner.cache.get(dir) {
            return Ok(hit);
        }
        let started = self.inner.cache.begin();
        let listed = self.inner.fs.list(dir).await.map_err(to_nfs)?;
        let visible = listed
            .into_iter()
            .filter(|e| {
                matches!(e.kind, EntryKind::File | EntryKind::Dir) && !is_junk_name(&e.name)
            })
            .collect();
        Ok(self.inner.cache.put_if(dir, started, visible))
    }

    async fn on_device(&self, path: &str) -> Result<bool, nfsstat3> {
        let (dir, name) = parent_and_name(path);
        Ok(self
            .dir_entries(&dir, true)
            .await?
            .iter()
            .any(|e| e.name == name))
    }

    async fn resolve(&self, path: &str) -> Result<Entry, nfsstat3> {
        let i = &self.inner;
        if path == i.root {
            return Ok(Entry::dir("", i.root_mtime));
        }
        if self.junk(path) {
            return i.overlay.entry(path).ok_or(nfsstat3::NFS3ERR_NOENT);
        }
        let (dir, name) = parent_and_name(path);
        if let Some((size, mtime)) = i.writeback.attr(path) {
            return Ok(Entry::file(&name, size, mtime));
        }
        let entries = self.dir_entries(&dir, false).await?;
        entries
            .iter()
            .find(|e| e.name == name)
            .cloned()
            .ok_or(nfsstat3::NFS3ERR_NOENT)
    }

    async fn resolve_dir(&self, path: &str) -> Result<(), nfsstat3> {
        match self.resolve(path).await?.kind {
            EntryKind::Dir => Ok(()),
            _ => Err(nfsstat3::NFS3ERR_NOTDIR),
        }
    }

    fn spawn_pull(&self, path: &str) -> Arc<PullJob> {
        let (tx, rx) = watch::channel(None);
        let job = Arc::new(PullJob {
            result: rx,
            cancelled: AtomicBool::new(false),
        });
        let inner = self.inner.clone();
        let task_job = job.clone();
        let path = path.to_string();
        tokio::spawn(async move {
            let temp = inner.writeback.new_temp_path();
            let pulled = inner
                .fs
                .pull_to(&path, &temp, Arc::new(Transfer::default()))
                .await;
            let result = match pulled {
                Ok(()) => inner.adopt_pulled(&task_job, &path, temp),
                Err(e) => {
                    let _ = std::fs::remove_file(&temp);
                    Err(to_nfs(e))
                }
            };
            tx.send_replace(Some(result));
        });
        job
    }

    async fn ensure_pending(&self, path: &str) -> Result<(), nfsstat3> {
        let i = &self.inner;
        if i.writeback.is_pending(path) {
            return Ok(());
        }
        let job = {
            let mut pulls = i.pulls.lock().unwrap();
            pulls
                .entry(path.to_string())
                .or_insert_with(|| self.spawn_pull(path))
                .clone()
        };
        let mut result = job.result.clone();
        let outcome = match tokio::time::timeout(PULL_WAIT, result.wait_for(Option::is_some)).await
        {
            Err(_) => return Err(nfsstat3::NFS3ERR_JUKEBOX),
            Ok(Ok(done)) => (*done).unwrap_or(Err(nfsstat3::NFS3ERR_IO)),
            Ok(Err(_)) => Err(nfsstat3::NFS3ERR_IO),
        };
        let mut pulls = i.pulls.lock().unwrap();
        if pulls.get(path).is_some_and(|j| Arc::ptr_eq(j, &job)) {
            pulls.remove(path);
        }
        outcome
    }

    async fn with_pending<T>(
        &self,
        path: &str,
        op: impl Fn() -> std::io::Result<T>,
    ) -> Result<T, nfsstat3> {
        self.ensure_pending(path).await?;
        match op() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.ensure_pending(path).await?;
                op().map_err(io_err)
            }
            other => other.map_err(io_err),
        }
    }

    fn cancel_pulls(&self, path: &str) {
        self.inner.pulls.lock().unwrap().retain(|key, job| {
            let doomed = under(key, path);
            if doomed {
                job.cancelled.store(true, Ordering::SeqCst);
            }
            !doomed
        });
    }

    async fn truncate(&self, path: &str, size: u64) -> Result<(), nfsstat3> {
        let i = &self.inner;
        let entry = self.resolve(path).await?;
        if entry.kind == EntryKind::Dir {
            return Err(nfsstat3::NFS3ERR_ISDIR);
        }
        if entry.size == size {
            return Ok(());
        }
        if self.junk(path) {
            return i.overlay.truncate(path, size).map_err(overlay_err);
        }
        if size == 0 && !i.writeback.is_pending(path) {
            i.writeback.create_empty(path).map_err(io_err)?;
        } else {
            self.with_pending(path, || i.writeback.truncate(path, size))
                .await?;
        }
        i.downloads.invalidate(path);
        Ok(())
    }

    fn create_file(&self, path: &str) -> Result<fileid3, nfsstat3> {
        let i = &self.inner;
        if self.junk(path) {
            i.overlay.create_file(path);
        } else {
            i.writeback.create_empty(path).map_err(io_err)?;
            i.downloads.invalidate(path);
        }
        Ok(i.ids.id_for(path))
    }

    async fn materialize_junk(&self, from: &str, to: &str) -> Result<(), nfsstat3> {
        let i = &self.inner;
        let entry = i.overlay.entry(from).ok_or(nfsstat3::NFS3ERR_NOENT)?;
        if entry.kind == EntryKind::Dir {
            return Err(nfsstat3::NFS3ERR_NOTSUPP);
        }
        if is_dir(&self.resolve(to).await) {
            return Err(nfsstat3::NFS3ERR_ISDIR);
        }
        let (data, _) = i
            .overlay
            .read(from, 0, u32::MAX)
            .ok_or(nfsstat3::NFS3ERR_NOENT)?;
        let temp = i.writeback.new_temp_path();
        std::fs::write(&temp, data).map_err(io_err)?;
        self.cancel_pulls(to);
        i.writeback.adopt(to, temp).map_err(io_err)?;
        i.overlay.remove(from);
        i.ids.rename(from, to);
        i.cache.invalidate(&parent_and_name(to).0);
        Ok(())
    }

    async fn read_device(
        &self,
        path: &str,
        entry: &Entry,
        offset: u64,
        count: u32,
    ) -> Result<(Vec<u8>, bool), nfsstat3> {
        if offset >= entry.size {
            return Ok((Vec::new(), true));
        }
        let end = (offset + count as u64).min(entry.size);
        let eof = end == entry.size;
        let i = &self.inner;
        if (offset >= STREAM_THRESHOLD || i.downloads.has(path))
            && let Some(download) = i.downloads.start(i.fs.clone(), path, entry)
            && end <= download.progress() + AHEAD_WINDOW
            && download.wait_for(end, DOWNLOAD_WAIT).await
            && let Ok(data) = download.read(offset, end)
        {
            if eof {
                i.downloads.invalidate(path);
            }
            return Ok((data, eof));
        }
        let data =
            i.fs.read_range(path, offset, (end - offset) as u32)
                .await
                .map_err(to_nfs)?;
        let eof = eof || (data.len() as u64) < end - offset;
        Ok((data, eof))
    }
}

#[async_trait]
impl NFSFileSystem for ZapFs {
    fn capabilities(&self) -> VFSCapabilities {
        if self.inner.read_only {
            VFSCapabilities::ReadOnly
        } else {
            VFSCapabilities::ReadWrite
        }
    }

    fn root_dir(&self) -> fileid3 {
        ROOT_ID
    }

    async fn lookup(&self, dirid: fileid3, filename: &filename3) -> Result<fileid3, nfsstat3> {
        let dir = self.path_of(dirid)?;
        let name = name_of(filename)?;
        self.resolve_dir(&dir).await?;
        if name == "." {
            return Ok(dirid);
        }
        if name == ".." {
            if dir == self.inner.root {
                return Ok(ROOT_ID);
            }
            return Ok(self.inner.ids.id_for(&parent_and_name(&dir).0));
        }
        let path = join(&dir, &name);
        self.resolve(&path).await?;
        Ok(self.inner.ids.id_for(&path))
    }

    async fn getattr(&self, id: fileid3) -> Result<fattr3, nfsstat3> {
        let path = self.path_of(id)?;
        let entry = self.resolve(&path).await?;
        Ok(self.attr_for(id, &entry))
    }

    async fn setattr(&self, id: fileid3, setattr: sattr3) -> Result<fattr3, nfsstat3> {
        if let set_size3::size(size) = setattr.size {
            self.writable()?;
            let path = self.path_of(id)?;
            self.truncate(&path, size).await?;
        }
        self.getattr(id).await
    }

    async fn read(
        &self,
        id: fileid3,
        offset: u64,
        count: u32,
    ) -> Result<(Vec<u8>, bool), nfsstat3> {
        let path = self.path_of(id)?;
        let i = &self.inner;
        if self.junk(&path) {
            return i
                .overlay
                .read(&path, offset, count)
                .ok_or(nfsstat3::NFS3ERR_NOENT);
        }
        if let Some(hit) = i.writeback.read(&path, offset, count).map_err(io_err)? {
            return Ok(hit);
        }
        let entry = self.resolve(&path).await?;
        if entry.kind == EntryKind::Dir {
            return Err(nfsstat3::NFS3ERR_ISDIR);
        }
        self.read_device(&path, &entry, offset, count).await
    }

    async fn write(&self, id: fileid3, offset: u64, data: &[u8]) -> Result<fattr3, nfsstat3> {
        self.writable()?;
        let path = self.path_of(id)?;
        let i = &self.inner;
        if self.resolve(&path).await?.kind == EntryKind::Dir {
            return Err(nfsstat3::NFS3ERR_ISDIR);
        }
        if self.junk(&path) {
            i.overlay.write(&path, offset, data).map_err(overlay_err)?;
            return self.getattr(id).await;
        }
        self.with_pending(&path, || i.writeback.write(&path, offset, data))
            .await?;
        i.downloads.invalidate(&path);
        self.getattr(id).await
    }

    async fn create(
        &self,
        dirid: fileid3,
        filename: &filename3,
        _attr: sattr3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        self.writable()?;
        let path = self.child_path(dirid, filename)?;
        if is_dir(&self.resolve(&path).await) {
            return Err(nfsstat3::NFS3ERR_EXIST);
        }
        let id = self.create_file(&path)?;
        Ok((id, self.getattr(id).await?))
    }

    async fn create_exclusive(
        &self,
        dirid: fileid3,
        filename: &filename3,
    ) -> Result<fileid3, nfsstat3> {
        self.writable()?;
        let path = self.child_path(dirid, filename)?;
        let i = &self.inner;
        let exists = if self.junk(&path) {
            i.overlay.entry(&path).is_some()
        } else {
            i.writeback.is_pending(&path) || self.on_device(&path).await?
        };
        if exists {
            return Err(nfsstat3::NFS3ERR_EXIST);
        }
        self.create_file(&path)
    }

    async fn mkdir(
        &self,
        dirid: fileid3,
        dirname: &filename3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        self.writable()?;
        let path = self.child_path(dirid, dirname)?;
        let i = &self.inner;
        if self.junk(&path) {
            i.overlay.mkdir(&path);
        } else {
            i.fs.mkdir(&path).await.map_err(to_nfs)?;
            i.cache.invalidate(&parent_and_name(&path).0);
        }
        let id = i.ids.id_for(&path);
        let entry = Entry::dir(&parent_and_name(&path).1, now_secs());
        Ok((id, self.attr_for(id, &entry)))
    }

    async fn remove(&self, dirid: fileid3, filename: &filename3) -> Result<(), nfsstat3> {
        self.writable()?;
        let path = self.child_path(dirid, filename)?;
        let i = &self.inner;
        let _ns = i.ns.lock().await;
        if self.junk(&path) {
            if !i.overlay.remove(&path) {
                return Err(nfsstat3::NFS3ERR_NOENT);
            }
        } else if i.writeback.is_pending(&path) {
            self.cancel_pulls(&path);
            i.writeback.discard(&path);
            if self.on_device(&path).await? {
                i.fs.remove_file(&path).await.map_err(to_nfs)?;
                self.scan_later(vec![path.clone()]);
            }
        } else {
            let entry = self.resolve(&path).await?;
            if entry.kind == EntryKind::Dir && i.writeback.pending_under(&path) {
                return Err(nfsstat3::NFS3ERR_NOTEMPTY);
            }
            self.cancel_pulls(&path);
            let result = match entry.kind {
                EntryKind::Dir => i.fs.remove_dir(&path).await,
                _ => i.fs.remove_file(&path).await,
            };
            result.map_err(to_nfs)?;
            self.scan_later(vec![path.clone()]);
            i.writeback.discard(&path);
            i.overlay.remove(&path);
        }
        i.cache.invalidate(&parent_and_name(&path).0);
        i.cache.invalidate_tree(&path);
        i.downloads.invalidate(&path);
        i.ids.forget(&path);
        Ok(())
    }

    async fn rename(
        &self,
        from_dirid: fileid3,
        from_filename: &filename3,
        to_dirid: fileid3,
        to_filename: &filename3,
    ) -> Result<(), nfsstat3> {
        self.writable()?;
        let from = self.child_path(from_dirid, from_filename)?;
        let to = self.child_path(to_dirid, to_filename)?;
        let i = &self.inner;
        let _ns = i.ns.lock().await;
        match (self.junk(&from), self.junk(&to)) {
            (true, true) => {
                if !i.overlay.rename(&from, &to) {
                    return Err(nfsstat3::NFS3ERR_NOENT);
                }
                i.ids.rename(&from, &to);
                return Ok(());
            }
            (true, false) => return self.materialize_junk(&from, &to).await,
            (false, true) => return Err(nfsstat3::NFS3ERR_NOTSUPP),
            (false, false) => {}
        }
        if i.writeback.in_flight_under(&from) || i.writeback.in_flight_under(&to) {
            return Err(nfsstat3::NFS3ERR_JUKEBOX);
        }
        if i.writeback.is_pending(&from) {
            if is_dir(&self.resolve(&to).await) {
                return Err(nfsstat3::NFS3ERR_ISDIR);
            }
            self.cancel_pulls(&from);
            self.cancel_pulls(&to);
            if self.on_device(&from).await? {
                i.fs.rename(&from, &to).await.map_err(to_nfs)?;
                self.scan_later(vec![from.clone(), to.clone()]);
            }
        } else {
            self.cancel_pulls(&from);
            self.cancel_pulls(&to);
            i.fs.rename(&from, &to).await.map_err(to_nfs)?;
            self.scan_later(vec![from.clone(), to.clone()]);
            i.writeback.discard(&to);
        }
        i.writeback.rename(&from, &to);
        i.overlay.rename(&from, &to);
        i.ids.rename(&from, &to);
        i.downloads.invalidate(&from);
        i.downloads.invalidate(&to);
        i.cache.invalidate_tree(&from);
        i.cache.invalidate_tree(&to);
        i.cache.invalidate(&parent_and_name(&from).0);
        i.cache.invalidate(&parent_and_name(&to).0);
        Ok(())
    }

    async fn readdir(
        &self,
        dirid: fileid3,
        start_after: fileid3,
        max_entries: usize,
    ) -> Result<ReadDirResult, nfsstat3> {
        let dir = self.path_of(dirid)?;
        let i = &self.inner;
        self.resolve_dir(&dir).await?;
        let mut items: Vec<Entry> = if self.junk(&dir) {
            Vec::new()
        } else {
            self.dir_entries(&dir, start_after == 0)
                .await?
                .as_ref()
                .clone()
        };
        for (name, size, mtime) in i.writeback.children(&dir) {
            match items.iter_mut().find(|e| e.name == name) {
                Some(existing) => {
                    existing.size = size;
                    existing.mtime = mtime;
                }
                None => items.push(Entry::file(&name, size, mtime)),
            }
        }
        items.extend(i.overlay.children(&dir));
        items.sort_by(|a, b| a.name.cmp(&b.name));
        let listed: Vec<(fileid3, Entry)> = items
            .into_iter()
            .map(|e| (i.ids.id_for(&join(&dir, &e.name)), e))
            .collect();
        let start = if start_after == 0 {
            0
        } else {
            listed
                .iter()
                .position(|(id, _)| *id == start_after)
                .map(|p| p + 1)
                .ok_or(nfsstat3::NFS3ERR_BAD_COOKIE)?
        };
        let entries: Vec<DirEntry> = listed[start..]
            .iter()
            .take(max_entries)
            .map(|(id, e)| DirEntry {
                fileid: *id,
                name: e.name.as_bytes().into(),
                attr: self.attr_for(*id, e),
            })
            .collect();
        let end = start + entries.len() >= listed.len();
        Ok(ReadDirResult { entries, end })
    }

    async fn symlink(
        &self,
        _dirid: fileid3,
        _linkname: &filename3,
        _symlink: &nfspath3,
        _attr: &sattr3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        self.writable()?;
        Err(nfsstat3::NFS3ERR_NOTSUPP)
    }

    async fn readlink(&self, _id: fileid3) -> Result<nfspath3, nfsstat3> {
        Err(nfsstat3::NFS3ERR_NOTSUPP)
    }
}

#[cfg(test)]
#[path = "zapfs_tests.rs"]
mod tests;
