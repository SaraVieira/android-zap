use crate::transport::{DeviceFs, Entry};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RUNNING: u8 = 0;
const DONE: u8 = 1;
const FAILED: u8 = 2;

pub struct Download {
    temp: PathBuf,
    size: u64,
    mtime: u32,
    progress: Arc<AtomicU64>,
    state: AtomicU8,
}

impl Download {
    pub fn temp(&self) -> &Path {
        &self.temp
    }

    pub fn progress(&self) -> u64 {
        self.progress.load(Ordering::SeqCst)
    }

    fn failed(&self) -> bool {
        self.state.load(Ordering::SeqCst) == FAILED
    }

    pub async fn wait_for(&self, end: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            match self.state.load(Ordering::SeqCst) {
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
        let mut file = File::open(&self.temp)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut buf = vec![0u8; (end - offset) as usize];
        file.read_exact(&mut buf)?;
        Ok(buf)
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

    pub fn start(&self, fs: Arc<dyn DeviceFs>, path: &str, entry: &Entry) -> Arc<Download> {
        let mut items = self.items.lock().unwrap();
        if let Some(existing) = items.get(path) {
            if existing.size == entry.size && existing.mtime == entry.mtime && !existing.failed() {
                return existing.clone();
            }
            let _ = std::fs::remove_file(&existing.temp);
        }
        let download = Arc::new(Download {
            temp: self.dir.join(format!(
                "{}.dl",
                self.counter.fetch_add(1, Ordering::SeqCst)
            )),
            size: entry.size,
            mtime: entry.mtime,
            progress: Arc::new(AtomicU64::new(0)),
            state: AtomicU8::new(RUNNING),
        });
        items.insert(path.to_string(), download.clone());
        let task = download.clone();
        let path = path.to_string();
        tokio::spawn(async move {
            let result = fs.pull_to(&path, &task.temp, task.progress.clone()).await;
            task.state
                .store(if result.is_ok() { DONE } else { FAILED }, Ordering::SeqCst);
        });
        download
    }

    pub fn invalidate(&self, path: &str) {
        if let Some(download) = self.items.lock().unwrap().remove(path) {
            let _ = std::fs::remove_file(&download.temp);
        }
    }
}

#[cfg(test)]
#[path = "reads_tests.rs"]
mod tests;
