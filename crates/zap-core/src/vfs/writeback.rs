use crate::transport::parent_and_name;
use std::collections::{HashMap, HashSet};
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
}

#[derive(Default)]
struct State {
    pending: HashMap<String, Pending>,
    in_flight: HashMap<String, u64>,
    tombstones: HashSet<String>,
}

pub(crate) fn under(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub struct WriteBack {
    dir: PathBuf,
    delay: Duration,
    state: Mutex<State>,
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
            state: Mutex::new(State::default()),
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
        self.state.lock().unwrap().pending.contains_key(path)
    }

    pub fn count(&self) -> usize {
        self.state.lock().unwrap().pending.len()
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .state
            .lock()
            .unwrap()
            .pending
            .keys()
            .map(|p| parent_and_name(p).1)
            .collect();
        names.sort();
        names
    }

    pub fn pending_files(&self) -> Vec<(String, PathBuf)> {
        self.state
            .lock()
            .unwrap()
            .pending
            .iter()
            .map(|(path, pending)| (path.clone(), pending.temp.clone()))
            .collect()
    }

    pub fn create_empty(&self, path: &str) -> io::Result<()> {
        let temp = self.new_temp_path();
        File::create(&temp)?;
        self.adopt(path, temp)
    }

    pub fn adopt(&self, path: &str, temp: PathBuf) -> io::Result<()> {
        self.insert(path, temp, true).map(|_| ())
    }

    pub fn adopt_if_absent(&self, path: &str, temp: PathBuf) -> io::Result<bool> {
        self.insert(path, temp, false)
    }

    fn insert(&self, path: &str, temp: PathBuf, replace: bool) -> io::Result<bool> {
        let size = std::fs::metadata(&temp)?.len();
        let pending = Pending {
            temp,
            size,
            mtime: now_secs(),
            last_write: Instant::now(),
            generation: self.next(),
        };
        let mut state = self.state.lock().unwrap();
        if !replace && state.pending.contains_key(path) {
            drop(state);
            let _ = std::fs::remove_file(pending.temp);
            return Ok(false);
        }
        state.tombstones.remove(path);
        let old = state.pending.insert(path.to_string(), pending);
        drop(state);
        if let Some(old) = old {
            let _ = std::fs::remove_file(old.temp);
        }
        Ok(true)
    }

    fn touch(pending: &mut Pending, generation: u64) {
        pending.last_write = Instant::now();
        pending.mtime = now_secs();
        pending.generation = generation;
    }

    pub fn write(&self, path: &str, offset: u64, data: &[u8]) -> io::Result<u64> {
        let mut state = self.state.lock().unwrap();
        let generation = self.next();
        let pending = state.pending.get_mut(path).ok_or_else(not_pending)?;
        Self::touch(pending, generation);
        let mut file = OpenOptions::new().write(true).open(&pending.temp)?;
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(data)?;
        pending.size = pending.size.max(offset + data.len() as u64);
        Ok(pending.size)
    }

    pub fn truncate(&self, path: &str, size: u64) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        let generation = self.next();
        let pending = state.pending.get_mut(path).ok_or_else(not_pending)?;
        Self::touch(pending, generation);
        OpenOptions::new()
            .write(true)
            .open(&pending.temp)?
            .set_len(size)?;
        pending.size = size;
        Ok(())
    }

    pub fn read(&self, path: &str, offset: u64, count: u32) -> io::Result<Option<(Vec<u8>, bool)>> {
        let state = self.state.lock().unwrap();
        let Some(pending) = state.pending.get(path) else {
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
        self.state
            .lock()
            .unwrap()
            .pending
            .get(path)
            .map(|p| (p.size, p.mtime))
    }

    pub fn children(&self, dir: &str) -> Vec<(String, u64, u32)> {
        let state = self.state.lock().unwrap();
        let mut children: Vec<(String, u64, u32)> = state
            .pending
            .iter()
            .filter(|(k, _)| parent_and_name(k).0 == dir)
            .map(|(k, p)| (parent_and_name(k).1, p.size, p.mtime))
            .collect();
        children.sort();
        children
    }

    pub fn rename(&self, from: &str, to: &str) {
        if from == to {
            return;
        }
        let prefix = format!("{from}/");
        let mut state = self.state.lock().unwrap();
        let orphaned: Vec<String> = state
            .in_flight
            .keys()
            .filter(|k| under(k, from))
            .cloned()
            .collect();
        state.tombstones.extend(orphaned);
        let all = &mut state.pending;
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
                pending.generation = self.next();
                all.insert(format!("{to}{}", &old_path[from.len()..]), pending);
            }
        }
    }

    pub fn discard(&self, path: &str) {
        let mut state = self.state.lock().unwrap();
        let orphaned: Vec<String> = state
            .in_flight
            .keys()
            .filter(|k| under(k, path))
            .cloned()
            .collect();
        state.tombstones.extend(orphaned);
        let doomed: Vec<String> = state
            .pending
            .keys()
            .filter(|k| under(k, path))
            .cloned()
            .collect();
        for key in doomed {
            if let Some(pending) = state.pending.remove(&key) {
                let _ = std::fs::remove_file(pending.temp);
            }
        }
    }

    pub fn due(&self, now: Instant) -> Vec<DueItem> {
        self.take(|p| p.last_write + self.delay <= now)
    }

    pub fn all_idle(&self) -> Vec<DueItem> {
        self.take(|_| true)
    }

    fn take(&self, ready: impl Fn(&Pending) -> bool) -> Vec<DueItem> {
        let mut guard = self.state.lock().unwrap();
        let State {
            pending, in_flight, ..
        } = &mut *guard;
        let mut items = Vec::new();
        for (path, p) in pending.iter() {
            if !in_flight.contains_key(path) && ready(p) {
                in_flight.insert(path.clone(), p.generation);
                items.push(DueItem {
                    path: path.clone(),
                    temp: p.temp.clone(),
                    generation: p.generation,
                });
            }
        }
        items
    }

    pub fn in_flight_under(&self, path: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .in_flight
            .keys()
            .any(|k| under(k, path))
    }

    pub fn pending_under(&self, path: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .pending
            .keys()
            .any(|k| k != path && under(k, path))
    }

    pub fn is_in_flight(&self, path: &str) -> bool {
        self.state.lock().unwrap().in_flight.contains_key(path)
    }

    pub fn complete(&self, item: &DueItem) -> bool {
        let mut state = self.state.lock().unwrap();
        let orphaned = Self::release(&mut state, item);
        let unchanged = state
            .pending
            .get(&item.path)
            .is_some_and(|p| p.generation == item.generation);
        if unchanged && let Some(pending) = state.pending.remove(&item.path) {
            let _ = std::fs::remove_file(pending.temp);
        }
        orphaned
    }

    pub fn failed(&self, item: &DueItem) -> bool {
        let mut state = self.state.lock().unwrap();
        Self::release(&mut state, item)
    }

    fn release(state: &mut State, item: &DueItem) -> bool {
        if state.in_flight.get(&item.path) == Some(&item.generation) {
            state.in_flight.remove(&item.path);
            state.tombstones.remove(&item.path)
        } else {
            false
        }
    }
}

#[cfg(test)]
#[path = "writeback_tests.rs"]
mod tests;
