use crate::transport::Entry;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Listing = (Instant, Arc<Vec<Entry>>);

pub struct MetaCache {
    ttl: Duration,
    dirs: Mutex<HashMap<String, Listing>>,
    generation: AtomicU64,
}

impl MetaCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            dirs: Mutex::new(HashMap::new()),
            generation: AtomicU64::new(0),
        }
    }

    pub fn get(&self, dir: &str) -> Option<Arc<Vec<Entry>>> {
        let dirs = self.dirs.lock().unwrap();
        dirs.get(dir)
            .filter(|(at, _)| at.elapsed() < self.ttl)
            .map(|(_, e)| e.clone())
    }

    pub fn put(&self, dir: &str, entries: Vec<Entry>) -> Arc<Vec<Entry>> {
        let entries = Arc::new(entries);
        self.dirs
            .lock()
            .unwrap()
            .insert(dir.to_string(), (Instant::now(), entries.clone()));
        entries
    }

    pub fn begin(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn put_if(&self, dir: &str, started: u64, entries: Vec<Entry>) -> Arc<Vec<Entry>> {
        let entries = Arc::new(entries);
        let mut dirs = self.dirs.lock().unwrap();
        if self.generation.load(Ordering::SeqCst) == started {
            dirs.insert(dir.to_string(), (Instant::now(), entries.clone()));
        }
        entries
    }

    pub fn invalidate(&self, dir: &str) {
        let mut dirs = self.dirs.lock().unwrap();
        dirs.remove(dir);
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn invalidate_tree(&self, dir: &str) {
        let prefix = format!("{dir}/");
        let mut dirs = self.dirs.lock().unwrap();
        dirs.retain(|k, _| k != dir && !k.starts_with(&prefix));
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
