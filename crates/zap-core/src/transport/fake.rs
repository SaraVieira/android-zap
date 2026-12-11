use super::{
    DeviceFs, Entry, EntryKind, FsError, FsResult, ProgressWriter, Transfer, parent_and_name,
};
use async_trait::async_trait;
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const FAKE_MTIME: u32 = 1_700_000_000;

#[derive(Clone, Debug)]
struct Node {
    kind: EntryKind,
    data: Vec<u8>,
}

#[derive(Default)]
pub struct FakeDeviceFs {
    nodes: Mutex<BTreeMap<String, Node>>,
    denied: Mutex<HashSet<String>>,
    pull_delay: Mutex<Option<Duration>>,
    push_delay: Mutex<Option<Duration>>,
    pub list_calls: AtomicUsize,
    pub push_calls: AtomicUsize,
    pub read_range_calls: AtomicUsize,
    pub scans: Mutex<Vec<Vec<String>>>,
    scan_error: AtomicBool,
}

impl FakeDeviceFs {
    pub fn new(root: &str) -> Self {
        let fs = Self::default();
        fs.add_dir(root);
        fs
    }

    pub fn add_dir(&self, path: &str) {
        let node = Node {
            kind: EntryKind::Dir,
            data: Vec::new(),
        };
        self.nodes.lock().unwrap().insert(path.to_string(), node);
    }

    pub fn add_file(&self, path: &str, data: &[u8]) {
        let node = Node {
            kind: EntryKind::File,
            data: data.to_vec(),
        };
        self.nodes.lock().unwrap().insert(path.to_string(), node);
    }

    pub fn set_pull_delay(&self, delay: Option<Duration>) {
        *self.pull_delay.lock().unwrap() = delay;
    }

    pub fn set_push_delay(&self, delay: Option<Duration>) {
        *self.push_delay.lock().unwrap() = delay;
    }

    pub fn deny(&self, path: &str) {
        self.denied.lock().unwrap().insert(path.to_string());
    }

    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        let nodes = self.nodes.lock().unwrap();
        nodes
            .get(path)
            .filter(|n| n.kind == EntryKind::File)
            .map(|n| n.data.clone())
    }

    pub fn set_scan_error(&self, failing: bool) {
        self.scan_error.store(failing, Ordering::SeqCst);
    }

    pub fn scanned_paths(&self) -> Vec<String> {
        self.scans.lock().unwrap().concat()
    }

    pub fn paths(&self) -> Vec<String> {
        self.nodes.lock().unwrap().keys().cloned().collect()
    }

    fn check(&self, path: &str) -> FsResult<()> {
        let denied = self.denied.lock().unwrap();
        if denied
            .iter()
            .any(|d| path == d || path.starts_with(&format!("{d}/")))
        {
            Err(FsError::PermissionDenied)
        } else {
            Ok(())
        }
    }

    fn require_dir(&self, path: &str) -> FsResult<()> {
        match self.nodes.lock().unwrap().get(path) {
            Some(n) if n.kind == EntryKind::Dir => Ok(()),
            Some(_) => Err(FsError::Other("not a directory".into())),
            None => Err(FsError::NotFound),
        }
    }

    fn file_data(&self, path: &str) -> FsResult<Vec<u8>> {
        match self.nodes.lock().unwrap().get(path) {
            Some(n) if n.kind == EntryKind::Dir => Err(FsError::Other("is a directory".into())),
            Some(n) => Ok(n.data.clone()),
            None => Err(FsError::NotFound),
        }
    }

    fn entry(path: &str, node: &Node) -> Entry {
        let name = parent_and_name(path).1;
        match node.kind {
            EntryKind::Dir => Entry::dir(&name, FAKE_MTIME),
            _ => Entry::file(&name, node.data.len() as u64, FAKE_MTIME),
        }
    }
}

#[async_trait]
impl DeviceFs for FakeDeviceFs {
    async fn list(&self, path: &str) -> FsResult<Vec<Entry>> {
        self.list_calls.fetch_add(1, Ordering::SeqCst);
        self.check(path)?;
        self.require_dir(path)?;
        let nodes = self.nodes.lock().unwrap();
        Ok(nodes
            .iter()
            .filter(|(p, _)| p.as_str() != path && parent_and_name(p).0 == path)
            .map(|(p, n)| Self::entry(p, n))
            .collect())
    }

    async fn stat(&self, path: &str) -> FsResult<Entry> {
        self.check(path)?;
        let nodes = self.nodes.lock().unwrap();
        nodes
            .get(path)
            .map(|n| Self::entry(path, n))
            .ok_or(FsError::NotFound)
    }

    async fn read_range(&self, path: &str, offset: u64, len: u32) -> FsResult<Vec<u8>> {
        self.read_range_calls.fetch_add(1, Ordering::SeqCst);
        self.check(path)?;
        let data = self.file_data(path)?;
        let start = (offset as usize).min(data.len());
        let end = (start + len as usize).min(data.len());
        Ok(data[start..end].to_vec())
    }

    async fn pull_to(&self, path: &str, dest: &Path, transfer: Arc<Transfer>) -> FsResult<()> {
        self.check(path)?;
        let data = self.file_data(path)?;
        let mut out = ProgressWriter::new(std::fs::File::create(dest)?, transfer);
        let delay = *self.pull_delay.lock().unwrap();
        for chunk in data.chunks(64 * 1024) {
            out.write_all(chunk)?;
            if let Some(delay) = delay {
                tokio::time::sleep(delay).await;
            }
        }
        Ok(())
    }

    async fn push_from(&self, src: &Path, path: &str) -> FsResult<()> {
        self.push_calls.fetch_add(1, Ordering::SeqCst);
        let delay = *self.push_delay.lock().unwrap();
        if let Some(delay) = delay {
            tokio::time::sleep(delay).await;
        }
        let parent = parent_and_name(path).0;
        self.check(&parent)?;
        self.require_dir(&parent)?;
        if self
            .nodes
            .lock()
            .unwrap()
            .get(path)
            .is_some_and(|n| n.kind == EntryKind::Dir)
        {
            return Err(FsError::Other("is a directory".into()));
        }
        let data = std::fs::read(src)?;
        self.add_file(path, &data);
        Ok(())
    }

    async fn mkdir(&self, path: &str) -> FsResult<()> {
        let parent = parent_and_name(path).0;
        self.check(&parent)?;
        self.require_dir(&parent)?;
        if self.nodes.lock().unwrap().contains_key(path) {
            return Err(FsError::Exists);
        }
        self.add_dir(path);
        Ok(())
    }

    async fn remove_file(&self, path: &str) -> FsResult<()> {
        self.check(path)?;
        let mut nodes = self.nodes.lock().unwrap();
        match nodes.get(path) {
            Some(n) if n.kind == EntryKind::Dir => Err(FsError::Other("is a directory".into())),
            Some(_) => {
                nodes.remove(path);
                Ok(())
            }
            None => Err(FsError::NotFound),
        }
    }

    async fn remove_dir(&self, path: &str) -> FsResult<()> {
        self.check(path)?;
        self.require_dir(path)?;
        let prefix = format!("{path}/");
        let mut nodes = self.nodes.lock().unwrap();
        if nodes.keys().any(|k| k.starts_with(&prefix)) {
            return Err(FsError::NotEmpty);
        }
        nodes.remove(path);
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> FsResult<()> {
        let to_parent = parent_and_name(to).0;
        self.check(from)?;
        self.check(&to_parent)?;
        let prefix = format!("{from}/");
        if to.starts_with(&prefix) {
            return Err(FsError::Other("invalid argument".into()));
        }
        if !self.nodes.lock().unwrap().contains_key(from) {
            return Err(FsError::NotFound);
        }
        if from == to {
            return Ok(());
        }
        self.require_dir(&to_parent)?;
        let mut nodes = self.nodes.lock().unwrap();
        let from_is_dir = nodes[from].kind == EntryKind::Dir;
        if let Some(target) = nodes.get(to) {
            let to_is_dir = target.kind == EntryKind::Dir;
            match (from_is_dir, to_is_dir) {
                (false, true) => return Err(FsError::Other("is a directory".into())),
                (true, false) => return Err(FsError::Other("not a directory".into())),
                (true, true) => {
                    let to_prefix = format!("{to}/");
                    if nodes.keys().any(|k| k.starts_with(&to_prefix)) {
                        return Err(FsError::NotEmpty);
                    }
                }
                (false, false) => {}
            }
        }
        let moved: Vec<String> = nodes
            .keys()
            .filter(|k| k.as_str() == from || k.starts_with(&prefix))
            .cloned()
            .collect();
        nodes.remove(to);
        for old in moved {
            if let Some(node) = nodes.remove(&old) {
                nodes.insert(format!("{to}{}", &old[from.len()..]), node);
            }
        }
        Ok(())
    }

    async fn media_scan(&self, paths: &[String]) -> FsResult<()> {
        self.scans.lock().unwrap().push(paths.to_vec());
        if self.scan_error.load(Ordering::SeqCst) {
            return Err(FsError::Other("scan failed".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "fake_tests.rs"]
mod tests;
