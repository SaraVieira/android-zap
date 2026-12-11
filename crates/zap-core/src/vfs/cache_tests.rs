use super::*;
use crate::transport::Entry;
use std::time::Duration;

#[test]
fn returns_fresh_entries() {
    let c = MetaCache::new(Duration::from_secs(60));
    c.put("/sdcard", vec![Entry::dir("DCIM", 1)]);
    assert_eq!(c.get("/sdcard").unwrap().len(), 1);
}

#[test]
fn expires_after_ttl() {
    let c = MetaCache::new(Duration::from_millis(10));
    c.put("/sdcard", vec![]);
    std::thread::sleep(Duration::from_millis(20));
    assert!(c.get("/sdcard").is_none());
}

#[test]
fn invalidate_tree_removes_descendants_only() {
    let c = MetaCache::new(Duration::from_secs(60));
    for dir in ["/sdcard/A", "/sdcard/A/B", "/sdcard/AB"] {
        c.put(dir, vec![]);
    }
    c.invalidate_tree("/sdcard/A");
    assert!(c.get("/sdcard/A").is_none());
    assert!(c.get("/sdcard/A/B").is_none());
    assert!(c.get("/sdcard/AB").is_some());
}

#[test]
fn put_if_skips_listings_started_before_an_invalidation() {
    let c = MetaCache::new(Duration::from_secs(60));
    let stale = c.begin();
    c.invalidate_tree("/sdcard/A");
    let returned = c.put_if("/sdcard", stale, vec![Entry::dir("DCIM", 1)]);
    assert_eq!(returned.len(), 1);
    assert!(c.get("/sdcard").is_none());
    let fresh = c.begin();
    c.put_if("/sdcard", fresh, vec![]);
    assert!(c.get("/sdcard").is_some());
    let before = c.begin();
    c.invalidate("/sdcard/B");
    assert_ne!(c.begin(), before);
}
