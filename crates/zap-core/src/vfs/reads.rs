use crate::transport::{DeviceFs, Entry, Transfer};
use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RUNNING: u8 = 0;
const DONE: u8 = 1;
const FAILED: u8 = 2;

const MAX_ACTIVE: usize = 2;
const MAX_ENTRIES: usize = 4;

pub struct Download {
    temp: PathBuf,
    file: File,
    size: u64,
    mtime: u32,
    last_used: AtomicU64,
    transfer: Arc<Transfer>,
    state: AtomicU8,
}

impl Download {
    pub fn temp(&self) -> &Path {
        &self.temp
    }

    pub fn progress(&self) -> u64 {
        self.transfer.progress()
    }

    fn state(&self) -> u8 {
        self.state.load(Ordering::SeqCst)
    }

    pub async fn wait_for(&self, end: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            match self.state() {
                FAILED => return false,
                DONE => return self.progress() >= end,
                _ => {}
            }
            if self.progress() >= end {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    pub fn read(&self, offset: u64, end: u64) -> io::Result<Vec<u8>> {
        debug_assert!(end >= offset);
        let mut buf = vec![0u8; (end - offset) as usize];
        self.file.read_exact_at(&mut buf, offset)?;
        Ok(buf)
    }

    fn discard(&self) {
        self.transfer.cancel();
        let _ = std::fs::remove_file(&self.temp);
    }
}

pub struct Downloads {
    dir: PathBuf,
    items: Mutex<HashMap<String, Arc<Download>>>,
    counter: AtomicU64,
}

impl Downloads {
    pub fn new(dir: PathBuf) -> io::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            items: Mutex::new(HashMap::new()),
            counter: AtomicU64::new(0),
        })
    }

    pub fn has(&self, path: &str) -> bool {
        self.items.lock().unwrap().contains_key(path)
    }

    pub fn start(&self, fs: Arc<dyn DeviceFs>, path: &str, entry: &Entry) -> Option<Arc<Download>> {
        let mut dropped = Vec::new();
        let result = self.start_locked(fs, path, entry, &mut dropped);
        for download in dropped {
            download.discard();
        }
        result
    }

    fn start_locked(
        &self,
        fs: Arc<dyn DeviceFs>,
        path: &str,
        entry: &Entry,
        dropped: &mut Vec<Arc<Download>>,
    ) -> Option<Arc<Download>> {
        let mut items = self.items.lock().unwrap();
        if let Some(existing) = items.get(path) {
            if existing.size == entry.size && existing.mtime == entry.mtime {
                if existing.state() == FAILED {
                    return None;
                }
                let tick = self.counter.fetch_add(1, Ordering::SeqCst);
                existing.last_used.store(tick, Ordering::SeqCst);
                return Some(existing.clone());
            }
            dropped.extend(items.remove(path));
        }
        let running = items.values().filter(|d| d.state() == RUNNING).count();
        if running >= MAX_ACTIVE {
            return None;
        }
        while items.len() >= MAX_ENTRIES {
            let oldest = items
                .iter()
                .filter(|(_, d)| d.state() != RUNNING)
                .min_by_key(|(_, d)| d.last_used.load(Ordering::SeqCst))
                .map(|(key, _)| key.clone())?;
            dropped.extend(items.remove(&oldest));
        }
        let seq = self.counter.fetch_add(1, Ordering::SeqCst);
        let temp = self.dir.join(format!("{seq}.dl"));
        let created = File::create(&temp).and_then(|_| File::open(&temp));
        let Ok(file) = created else {
            let _ = std::fs::remove_file(&temp);
            return None;
        };
        let download = Arc::new(Download {
            temp,
            file,
            size: entry.size,
            mtime: entry.mtime,
            last_used: AtomicU64::new(seq),
            transfer: Arc::new(Transfer::default()),
            state: AtomicU8::new(RUNNING),
        });
        items.insert(path.to_string(), download.clone());
        let task = download.clone();
        let path = path.to_string();
        tokio::spawn(async move {
            let result = fs.pull_to(&path, &task.temp, task.transfer.clone()).await;
            if result.is_ok() {
                task.state.store(DONE, Ordering::SeqCst);
            } else {
                task.state.store(FAILED, Ordering::SeqCst);
                let _ = std::fs::remove_file(&task.temp);
            }
        });
        Some(download)
    }

    pub fn invalidate(&self, path: &str) {
        let removed = self.items.lock().unwrap().remove(path);
        if let Some(download) = removed {
            download.discard();
        }
    }
}

impl Drop for Downloads {
    fn drop(&mut self) {
        if let Ok(items) = self.items.get_mut() {
            for download in items.values() {
                download.transfer.cancel();
            }
        }
    }
}

#[cfg(test)]
#[path = "reads_tests.rs"]
mod tests;
