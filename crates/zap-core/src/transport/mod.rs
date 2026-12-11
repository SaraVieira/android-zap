pub mod adb;
pub mod fake;
pub mod parse;

use async_trait::async_trait;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    Symlink,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
    pub size: u64,
    pub mtime: u32,
    pub mode: u32,
}

impl Entry {
    pub fn file(name: &str, size: u64, mtime: u32) -> Self {
        Self {
            name: name.to_string(),
            kind: EntryKind::File,
            size,
            mtime,
            mode: 0o644,
        }
    }

    pub fn dir(name: &str, mtime: u32) -> Self {
        Self {
            name: name.to_string(),
            kind: EntryKind::Dir,
            size: 0,
            mtime,
            mode: 0o755,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FsError {
    #[error("not found")]
    NotFound,
    #[error("permission denied")]
    PermissionDenied,
    #[error("already exists")]
    Exists,
    #[error("directory not empty")]
    NotEmpty,
    #[error("device disconnected")]
    Disconnected,
    #[error("{0}")]
    Other(String),
}

impl From<std::io::Error> for FsError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::NotFound => FsError::NotFound,
            std::io::ErrorKind::PermissionDenied => FsError::PermissionDenied,
            _ => FsError::Other(e.to_string()),
        }
    }
}

pub type FsResult<T> = Result<T, FsError>;

#[async_trait]
pub trait DeviceFs: Send + Sync + 'static {
    async fn list(&self, path: &str) -> FsResult<Vec<Entry>>;
    async fn stat(&self, path: &str) -> FsResult<Entry>;
    async fn read_range(&self, path: &str, offset: u64, len: u32) -> FsResult<Vec<u8>>;
    async fn pull_to(&self, path: &str, dest: &Path, transfer: Arc<Transfer>) -> FsResult<()>;
    async fn push_from(&self, src: &Path, path: &str) -> FsResult<()>;
    async fn mkdir(&self, path: &str) -> FsResult<()>;
    async fn remove_file(&self, path: &str) -> FsResult<()>;
    async fn remove_dir(&self, path: &str) -> FsResult<()>;
    async fn rename(&self, from: &str, to: &str) -> FsResult<()>;
    async fn media_scan(&self, _paths: &[String]) -> FsResult<()> {
        Ok(())
    }
}

pub fn join(parent: &str, name: &str) -> String {
    if parent.ends_with('/') {
        format!("{parent}{name}")
    } else {
        format!("{parent}/{name}")
    }
}

pub fn parent_and_name(path: &str) -> (String, String) {
    match path.rfind('/') {
        Some(0) => ("/".to_string(), path[1..].to_string()),
        Some(i) => (path[..i].to_string(), path[i + 1..].to_string()),
        None => ("/".to_string(), path.to_string()),
    }
}

#[derive(Default, Debug)]
pub struct Transfer {
    pub progress: AtomicU64,
    pub cancelled: AtomicBool,
}

impl Transfer {
    pub fn progress(&self) -> u64 {
        self.progress.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

pub struct ProgressWriter<W> {
    inner: W,
    transfer: Arc<Transfer>,
}

impl<W> ProgressWriter<W> {
    pub fn new(inner: W, transfer: Arc<Transfer>) -> Self {
        Self { inner, transfer }
    }
}

impl<W: Write> Write for ProgressWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.transfer.is_cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        let n = self.inner.write(buf)?;
        self.transfer.progress.fetch_add(n as u64, Ordering::SeqCst);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
