use crate::transport::{Entry, EntryKind, join, parent_and_name};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const JUNK_NAMES: &[&str] = &[
    ".DS_Store",
    ".Spotlight-V100",
    ".Trashes",
    ".fseventsd",
    ".TemporaryItems",
    ".metadata_never_index",
    ".apdisk",
    ".VolumeIcon.icns",
];

pub fn is_junk_name(name: &str) -> bool {
    name.starts_with("._") || JUNK_NAMES.contains(&name)
}

pub fn is_junk_path(root: &str, path: &str) -> bool {
    path.strip_prefix(root)
        .unwrap_or(path)
        .split('/')
        .any(is_junk_name)
}

#[derive(Clone, Debug)]
struct Node {
    kind: EntryKind,
    data: Vec<u8>,
    mtime: u32,
}

pub struct Overlay {
    nodes: Mutex<BTreeMap<String, Node>>,
}

fn now() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0)
}

fn to_entry(path: &str, node: &Node) -> Entry {
    let name = parent_and_name(path).1;
    match node.kind {
        EntryKind::Dir => Entry::dir(&name, node.mtime),
        _ => Entry::file(&name, node.data.len() as u64, node.mtime),
    }
}

impl Overlay {
    pub fn new(root: &str) -> Self {
        let overlay = Self {
            nodes: Mutex::new(BTreeMap::new()),
        };
        overlay.create_file(&join(root, ".metadata_never_index"));
        overlay
    }

    pub fn entry(&self, path: &str) -> Option<Entry> {
        self.nodes
            .lock()
            .unwrap()
            .get(path)
            .map(|n| to_entry(path, n))
    }

    pub fn children(&self, dir: &str) -> Vec<Entry> {
        let nodes = self.nodes.lock().unwrap();
        nodes
            .iter()
            .filter(|(p, _)| parent_and_name(p).0 == dir)
            .map(|(p, n)| to_entry(p, n))
            .collect()
    }

    pub fn create_file(&self, path: &str) {
        let node = Node {
            kind: EntryKind::File,
            data: Vec::new(),
            mtime: now(),
        };
        self.nodes.lock().unwrap().insert(path.to_string(), node);
    }

    pub fn mkdir(&self, path: &str) {
        let node = Node {
            kind: EntryKind::Dir,
            data: Vec::new(),
            mtime: now(),
        };
        self.nodes.lock().unwrap().insert(path.to_string(), node);
    }

    pub fn write(&self, path: &str, offset: u64, data: &[u8]) -> Option<u64> {
        let mut nodes = self.nodes.lock().unwrap();
        let node = nodes.get_mut(path)?;
        let start = offset as usize;
        let end = start + data.len();
        if node.data.len() < end {
            node.data.resize(end, 0);
        }
        node.data[start..end].copy_from_slice(data);
        node.mtime = now();
        Some(node.data.len() as u64)
    }

    pub fn truncate(&self, path: &str, size: u64) {
        if let Some(node) = self.nodes.lock().unwrap().get_mut(path) {
            node.data.resize(size as usize, 0);
        }
    }

    pub fn read(&self, path: &str, offset: u64, count: u32) -> Option<(Vec<u8>, bool)> {
        let nodes = self.nodes.lock().unwrap();
        let data = &nodes.get(path)?.data;
        let start = (offset as usize).min(data.len());
        let end = (start + count as usize).min(data.len());
        Some((data[start..end].to_vec(), end == data.len()))
    }

    pub fn remove(&self, path: &str) -> bool {
        let prefix = format!("{path}/");
        let mut nodes = self.nodes.lock().unwrap();
        let existed = nodes.remove(path).is_some();
        nodes.retain(|k, _| !k.starts_with(&prefix));
        existed
    }

    pub fn rename(&self, from: &str, to: &str) -> bool {
        let prefix = format!("{from}/");
        let mut nodes = self.nodes.lock().unwrap();
        let moved: Vec<String> = nodes
            .keys()
            .filter(|k| k.as_str() == from || k.starts_with(&prefix))
            .cloned()
            .collect();
        if moved.is_empty() {
            return false;
        }
        for old in moved {
            if let Some(node) = nodes.remove(&old) {
                nodes.insert(format!("{to}{}", &old[from.len()..]), node);
            }
        }
        true
    }
}

#[cfg(test)]
#[path = "junk_tests.rs"]
mod tests;
