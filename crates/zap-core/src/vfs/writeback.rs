use crate::transport::parent_and_name;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct DueItem {
    pub path: String,
    pub temp: PathBuf,
    pub generation: u64,
}

struct Pending {
    temp: PathBuf,
    size: u64,
    mtime: u32,
    last_write: Instant,
    generation: u64,
    uploading: bool,
}

pub struct WriteBack {
    dir: PathBuf,
    delay: Duration,
    pending: Mutex<HashMap<String, Pending>>,
    counter: AtomicU64,
}

fn now_secs() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0)
}

fn not_pending() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "file has no pending upload")
}

impl WriteBack {
    pub fn new(dir: PathBuf, delay: Duration) -> io::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            delay,
            pending: Mutex::new(HashMap::new()),
            counter: AtomicU64::new(0),
        })
    }

    fn next(&self) -> u64 {
        self.counter.fetch_add(1, Ordering::SeqCst)
    }

    pub fn new_temp_path(&self) -> PathBuf {
        self.dir.join(format!("{}.part", self.next()))
    }

    pub fn is_pending(&self, path: &str) -> bool {
        self.pending.lock().unwrap().contains_key(path)
    }

    pub fn count(&self) -> usize {
        self.pending.lock().unwrap().len()
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .pending
            .lock()
            .unwrap()
            .keys()
            .map(|p| parent_and_name(p).1)
            .collect();
        names.sort();
        names
    }

    pub fn create_empty(&self, path: &str) -> io::Result<()> {
        let temp = self.new_temp_path();
        File::create(&temp)?;
        self.adopt(path, temp)
    }

    pub fn adopt(&self, path: &str, temp: PathBuf) -> io::Result<()> {
        let size = std::fs::metadata(&temp)?.len();
        let pending = Pending {
            temp,
            size,
            mtime: now_secs(),
            last_write: Instant::now(),
            generation: self.next(),
            uploading: false,
        };
        let old = self
            .pending
            .lock()
            .unwrap()
            .insert(path.to_string(), pending);
        if let Some(old) = old {
            let _ = std::fs::remove_file(old.temp);
        }
        Ok(())
    }

    fn touch(pending: &mut Pending, generation: u64) {
        pending.last_write = Instant::now();
        pending.mtime = now_secs();
        pending.generation = generation;
    }

    pub fn write(&self, path: &str, offset: u64, data: &[u8]) -> io::Result<u64> {
        let generation = self.next();
        let mut all = self.pending.lock().unwrap();
        let pending = all.get_mut(path).ok_or_else(not_pending)?;
        let mut file = OpenOptions::new().write(true).open(&pending.temp)?;
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(data)?;
        pending.size = pending.size.max(offset + data.len() as u64);
        Self::touch(pending, generation);
        Ok(pending.size)
    }

    pub fn truncate(&self, path: &str, size: u64) -> io::Result<()> {
        let generation = self.next();
        let mut all = self.pending.lock().unwrap();
        let pending = all.get_mut(path).ok_or_else(not_pending)?;
        OpenOptions::new()
            .write(true)
            .open(&pending.temp)?
            .set_len(size)?;
        pending.size = size;
        Self::touch(pending, generation);
        Ok(())
    }

    pub fn read(&self, path: &str, offset: u64, count: u32) -> io::Result<Option<(Vec<u8>, bool)>> {
        let all = self.pending.lock().unwrap();
        let Some(pending) = all.get(path) else {
            return Ok(None);
        };
        let start = offset.min(pending.size);
        let end = (start + count as u64).min(pending.size);
        let mut file = File::open(&pending.temp)?;
        file.seek(SeekFrom::Start(start))?;
        let mut buf = vec![0u8; (end - start) as usize];
        file.read_exact(&mut buf)?;
        Ok(Some((buf, end == pending.size)))
    }

    pub fn attr(&self, path: &str) -> Option<(u64, u32)> {
        self.pending
            .lock()
            .unwrap()
            .get(path)
            .map(|p| (p.size, p.mtime))
    }

    pub fn children(&self, dir: &str) -> Vec<(String, u64, u32)> {
        let all = self.pending.lock().unwrap();
        let mut children: Vec<(String, u64, u32)> = all
            .iter()
            .filter(|(k, _)| parent_and_name(k).0 == dir)
            .map(|(k, p)| (parent_and_name(k).1, p.size, p.mtime))
            .collect();
        children.sort();
        children
    }

    pub fn rename(&self, from: &str, to: &str) {
        let prefix = format!("{from}/");
        let mut all = self.pending.lock().unwrap();
        if let Some(old) = all.remove(to) {
            let _ = std::fs::remove_file(old.temp);
        }
        let moved: Vec<String> = all
            .keys()
            .filter(|k| k.as_str() == from || k.starts_with(&prefix))
            .cloned()
            .collect();
        for old_path in moved {
            if let Some(mut pending) = all.remove(&old_path) {
                pending.uploading = false;
                pending.generation = self.next();
                all.insert(format!("{to}{}", &old_path[from.len()..]), pending);
            }
        }
    }

    pub fn discard(&self, path: &str) {
        if let Some(pending) = self.pending.lock().unwrap().remove(path) {
            let _ = std::fs::remove_file(pending.temp);
        }
    }

    pub fn due(&self, now: Instant) -> Vec<DueItem> {
        self.take(|p| p.last_write + self.delay <= now)
    }

    pub fn all_idle(&self) -> Vec<DueItem> {
        self.take(|_| true)
    }

    fn take(&self, ready: impl Fn(&Pending) -> bool) -> Vec<DueItem> {
        let mut all = self.pending.lock().unwrap();
        all.iter_mut()
            .filter(|(_, p)| !p.uploading && ready(p))
            .map(|(path, p)| {
                p.uploading = true;
                DueItem {
                    path: path.clone(),
                    temp: p.temp.clone(),
                    generation: p.generation,
                }
            })
            .collect()
    }

    pub fn complete(&self, item: &DueItem) {
        let mut all = self.pending.lock().unwrap();
        let unchanged = all
            .get(&item.path)
            .is_some_and(|p| p.generation == item.generation);
        if unchanged {
            if let Some(pending) = all.remove(&item.path) {
                let _ = std::fs::remove_file(pending.temp);
            }
        } else if let Some(pending) = all.get_mut(&item.path) {
            pending.uploading = false;
        }
    }

    pub fn failed(&self, item: &DueItem) {
        if let Some(pending) = self.pending.lock().unwrap().get_mut(&item.path) {
            pending.uploading = false;
        }
    }
}

#[cfg(test)]
#[path = "writeback_tests.rs"]
mod tests;
