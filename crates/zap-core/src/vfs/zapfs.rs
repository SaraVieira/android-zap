use super::attr::{Owner, make_attr};
use super::cache::MetaCache;
use super::ids::{IdMap, ROOT_ID};
use super::junk::{Overlay, OverlayError, is_junk_name, is_junk_path};
use super::reads::Downloads;
use super::writeback::{DueItem, WriteBack};
use crate::transport::{DeviceFs, Entry, EntryKind, FsError, Transfer, join, parent_and_name};
use async_trait::async_trait;
use nfsserve::nfs::{fattr3, fileid3, filename3, nfspath3, nfsstat3, sattr3, set_size3};
use nfsserve::vfs::{DirEntry, NFSFileSystem, ReadDirResult, VFSCapabilities};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

const STREAM_THRESHOLD: u64 = 1 << 20;
const AHEAD_WINDOW: u64 = 16 << 20;
const DOWNLOAD_WAIT: Duration = Duration::from_secs(20);
const FLUSH_INTERVAL: Duration = Duration::from_millis(250);

pub struct ZapFsOptions {
    pub root: String,
    pub cache_dir: PathBuf,
    pub writeback_delay: Duration,
    pub listing_ttl: Duration,
}

pub struct Flusher {
    stop: Arc<Notify>,
    task: JoinHandle<()>,
}

impl Flusher {
    pub async fn stop(self) {
        self.stop.notify_one();
        let _ = self.task.await;
    }

    pub fn abort(self) {
        self.task.abort();
    }
}

#[derive(Clone)]
pub struct ZapFs {
    inner: Arc<Inner>,
}

struct Inner {
    fs: Arc<dyn DeviceFs>,
    root: String,
    cache_dir: PathBuf,
    ids: IdMap,
    cache: MetaCache,
    overlay: Overlay,
    writeback: WriteBack,
    downloads: Downloads,
    owner: Owner,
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
            root: opts.root,
            cache_dir: opts.cache_dir,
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
                        let items = me.inner.writeback.due(Instant::now());
                        me.push_items(items).await;
                    }
                }
            }
        });
        Flusher { stop, task }
    }

    pub async fn flush_all(&self) -> Vec<String> {
        loop {
            let failed = self.push_items(self.inner.writeback.all_idle()).await;
            if !failed.is_empty() {
                return failed;
            }
            if self.inner.writeback.count() == 0 {
                return Vec::new();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn push_items(&self, items: Vec<DueItem>) -> Vec<String> {
        let mut failed = Vec::new();
        for item in items {
            let pushed = self.inner.fs.push_from(&item.temp, &item.path).await;
            let orphaned = match &pushed {
                Ok(()) => self.inner.writeback.complete(&item),
                Err(_) => self.inner.writeback.failed(&item),
            };
            if orphaned {
                let _ = self.inner.fs.remove_file(&item.path).await;
            } else if let Err(e) = pushed {
                tracing::warn!(path = %item.path, error = %e, "upload failed");
                failed.push(item.path.clone());
            }
            self.inner.cache.invalidate(&parent_and_name(&item.path).0);
        }
        failed
    }

    fn path_of(&self, id: fileid3) -> Result<String, nfsstat3> {
        self.inner.ids.path(id).ok_or(nfsstat3::NFS3ERR_STALE)
    }

    fn child_path(&self, dirid: fileid3, name: &filename3) -> Result<String, nfsstat3> {
        Ok(join(&self.path_of(dirid)?, &name_of(name)?))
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
        let listed = self.inner.fs.list(dir).await.map_err(to_nfs)?;
        let visible = listed
            .into_iter()
            .filter(|e| {
                matches!(e.kind, EntryKind::File | EntryKind::Dir) && !is_junk_name(&e.name)
            })
            .collect();
        Ok(self.inner.cache.put(dir, visible))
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
            return Ok(Entry::dir("", 0));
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

    async fn adopt_existing(&self, path: &str) -> Result<(), nfsstat3> {
        let i = &self.inner;
        let temp = i.writeback.new_temp_path();
        i.fs.pull_to(path, &temp, Arc::new(Transfer::default()))
            .await
            .map_err(to_nfs)?;
        i.writeback.adopt(path, temp).map_err(io_err)
    }

    async fn truncate(&self, path: &str, size: u64) -> Result<(), nfsstat3> {
        let i = &self.inner;
        if self.junk(path) {
            return i.overlay.truncate(path, size).map_err(overlay_err);
        }
        if !i.writeback.is_pending(path) {
            if size == 0 {
                i.writeback.create_empty(path).map_err(io_err)?;
            } else {
                self.adopt_existing(path).await?;
            }
        }
        i.writeback.truncate(path, size).map_err(io_err)?;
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

    fn materialize_junk(&self, from: &str, to: &str) -> Result<(), nfsstat3> {
        let i = &self.inner;
        let entry = i.overlay.entry(from).ok_or(nfsstat3::NFS3ERR_NOENT)?;
        if entry.kind == EntryKind::Dir {
            return Err(nfsstat3::NFS3ERR_NOTSUPP);
        }
        let (data, _) = i
            .overlay
            .read(from, 0, u32::MAX)
            .ok_or(nfsstat3::NFS3ERR_NOENT)?;
        let temp = i.writeback.new_temp_path();
        std::fs::write(&temp, data).map_err(io_err)?;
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
        Ok((data, eof))
    }
}

#[async_trait]
impl NFSFileSystem for ZapFs {
    fn capabilities(&self) -> VFSCapabilities {
        VFSCapabilities::ReadWrite
    }

    fn root_dir(&self) -> fileid3 {
        ROOT_ID
    }

    async fn lookup(&self, dirid: fileid3, filename: &filename3) -> Result<fileid3, nfsstat3> {
        let dir = self.path_of(dirid)?;
        let name = name_of(filename)?;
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
        let path = self.path_of(id)?;
        let i = &self.inner;
        if self.junk(&path) {
            i.overlay.write(&path, offset, data).map_err(overlay_err)?;
            return self.getattr(id).await;
        }
        if !i.writeback.is_pending(&path) {
            self.adopt_existing(&path).await?;
        }
        i.writeback.write(&path, offset, data).map_err(io_err)?;
        i.downloads.invalidate(&path);
        self.getattr(id).await
    }

    async fn create(
        &self,
        dirid: fileid3,
        filename: &filename3,
        _attr: sattr3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        let id = self.create_file(&self.child_path(dirid, filename)?)?;
        Ok((id, self.getattr(id).await?))
    }

    async fn create_exclusive(
        &self,
        dirid: fileid3,
        filename: &filename3,
    ) -> Result<fileid3, nfsstat3> {
        let path = self.child_path(dirid, filename)?;
        if self.resolve(&path).await.is_ok() {
            return Err(nfsstat3::NFS3ERR_EXIST);
        }
        self.create_file(&path)
    }

    async fn mkdir(
        &self,
        dirid: fileid3,
        dirname: &filename3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        let path = self.child_path(dirid, dirname)?;
        let i = &self.inner;
        if self.junk(&path) {
            i.overlay.mkdir(&path);
        } else {
            i.fs.mkdir(&path).await.map_err(to_nfs)?;
            i.cache.invalidate(&parent_and_name(&path).0);
        }
        let id = i.ids.id_for(&path);
        Ok((id, self.getattr(id).await?))
    }

    async fn remove(&self, dirid: fileid3, filename: &filename3) -> Result<(), nfsstat3> {
        let path = self.child_path(dirid, filename)?;
        let i = &self.inner;
        if self.junk(&path) {
            if !i.overlay.remove(&path) {
                return Err(nfsstat3::NFS3ERR_NOENT);
            }
        } else if i.writeback.is_pending(&path) {
            i.writeback.discard(&path);
            if self.on_device(&path).await? {
                i.fs.remove_file(&path).await.map_err(to_nfs)?;
            }
        } else {
            let entry = self.resolve(&path).await?;
            if entry.kind == EntryKind::Dir && i.writeback.pending_under(&path) {
                return Err(nfsstat3::NFS3ERR_NOTEMPTY);
            }
            let result = match entry.kind {
                EntryKind::Dir => i.fs.remove_dir(&path).await,
                _ => i.fs.remove_file(&path).await,
            };
            result.map_err(to_nfs)?;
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
        let from = self.child_path(from_dirid, from_filename)?;
        let to = self.child_path(to_dirid, to_filename)?;
        let i = &self.inner;
        match (self.junk(&from), self.junk(&to)) {
            (true, true) => {
                if !i.overlay.rename(&from, &to) {
                    return Err(nfsstat3::NFS3ERR_NOENT);
                }
                i.ids.rename(&from, &to);
                return Ok(());
            }
            (true, false) => return self.materialize_junk(&from, &to),
            (false, true) => return Err(nfsstat3::NFS3ERR_NOTSUPP),
            (false, false) => {}
        }
        if i.writeback.in_flight_under(&from) || i.writeback.in_flight_under(&to) {
            return Err(nfsstat3::NFS3ERR_JUKEBOX);
        }
        if i.writeback.is_pending(&from) {
            if self.on_device(&from).await? {
                i.fs.rename(&from, &to).await.map_err(to_nfs)?;
            }
        } else {
            i.fs.rename(&from, &to).await.map_err(to_nfs)?;
            i.writeback.discard(&to);
        }
        i.writeback.rename(&from, &to);
        i.overlay.rename(&from, &to);
        i.ids.rename(&from, &to);
        i.downloads.invalidate(&from);
        i.downloads.invalidate(&to);
        i.cache.invalidate_tree(&from);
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
        Err(nfsstat3::NFS3ERR_NOTSUPP)
    }

    async fn readlink(&self, _id: fileid3) -> Result<nfspath3, nfsstat3> {
        Err(nfsstat3::NFS3ERR_NOTSUPP)
    }
}

#[cfg(test)]
#[path = "zapfs_tests.rs"]
mod tests;
