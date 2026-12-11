use std::collections::HashMap;
use std::sync::Mutex;

pub const ROOT_ID: u64 = 1;

struct Maps {
    by_id: HashMap<u64, String>,
    by_path: HashMap<String, u64>,
    next: u64,
}

pub struct IdMap {
    inner: Mutex<Maps>,
}

impl IdMap {
    pub fn new(root: &str) -> Self {
        let mut by_id = HashMap::new();
        let mut by_path = HashMap::new();
        by_id.insert(ROOT_ID, root.to_string());
        by_path.insert(root.to_string(), ROOT_ID);
        Self {
            inner: Mutex::new(Maps {
                by_id,
                by_path,
                next: ROOT_ID + 1,
            }),
        }
    }

    pub fn id_for(&self, path: &str) -> u64 {
        let mut m = self.inner.lock().unwrap();
        if let Some(&id) = m.by_path.get(path) {
            return id;
        }
        let id = m.next;
        m.next += 1;
        m.by_id.insert(id, path.to_string());
        m.by_path.insert(path.to_string(), id);
        id
    }

    pub fn path(&self, id: u64) -> Option<String> {
        self.inner.lock().unwrap().by_id.get(&id).cloned()
    }

    pub fn forget(&self, path: &str) {
        let mut m = self.inner.lock().unwrap();
        m.drop_subtree(path);
    }

    pub fn rename(&self, from: &str, to: &str) {
        if from == to {
            return;
        }
        let prefix = format!("{from}/");
        let mut m = self.inner.lock().unwrap();
        m.drop_subtree(to);
        let moved: Vec<(String, u64)> = m
            .by_path
            .iter()
            .filter(|(p, _)| p.as_str() == from || p.starts_with(&prefix))
            .map(|(p, id)| (p.clone(), *id))
            .collect();
        for (old_path, id) in moved {
            m.by_path.remove(&old_path);
            let new_path = format!("{to}{}", &old_path[from.len()..]);
            m.by_id.insert(id, new_path.clone());
            m.by_path.insert(new_path, id);
        }
    }
}

impl Maps {
    fn drop_subtree(&mut self, path: &str) {
        let prefix = format!("{path}/");
        let doomed: Vec<String> = self
            .by_path
            .keys()
            .filter(|p| p.as_str() == path || p.starts_with(&prefix))
            .cloned()
            .collect();
        for p in doomed {
            if let Some(id) = self.by_path.remove(&p) {
                self.by_id.remove(&id);
            }
        }
    }
}

#[cfg(test)]
#[path = "ids_tests.rs"]
mod tests;
