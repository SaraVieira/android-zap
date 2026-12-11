use crate::transport::Entry;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Listing = (Instant, Arc<Vec<Entry>>);

pub struct MetaCache {
    ttl: Duration,
    dirs: Mutex<HashMap<String, Listing>>,
}

impl MetaCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            dirs: Mutex::new(HashMap::new()),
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

    pub fn invalidate(&self, dir: &str) {
        self.dirs.lock().unwrap().remove(dir);
    }

    pub fn invalidate_tree(&self, dir: &str) {
        let prefix = format!("{dir}/");
        self.dirs
            .lock()
            .unwrap()
            .retain(|k, _| k != dir && !k.starts_with(&prefix));
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
