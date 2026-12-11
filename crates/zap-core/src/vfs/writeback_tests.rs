use super::*;
use std::time::{Duration, Instant};

fn writeback(delay_ms: u64) -> (tempfile::TempDir, WriteBack) {
    let dir = tempfile::tempdir().unwrap();
    let wb = WriteBack::new(dir.path().join("up"), Duration::from_millis(delay_ms)).unwrap();
    (dir, wb)
}

#[test]
fn create_write_read() {
    let (_d, wb) = writeback(1000);
    wb.create_empty("/sdcard/a").unwrap();
    assert_eq!(wb.write("/sdcard/a", 0, b"hello").unwrap(), 5);
    assert_eq!(
        wb.read("/sdcard/a", 1, 3).unwrap(),
        Some((b"ell".to_vec(), false))
    );
    assert_eq!(wb.attr("/sdcard/a").unwrap().0, 5);
}

#[test]
fn write_to_unknown_path_is_error() {
    let (_d, wb) = writeback(1000);
    assert!(wb.write("/sdcard/zzz", 0, b"x").is_err());
}

#[test]
fn due_only_after_idle_delay() {
    let (_d, wb) = writeback(50);
    wb.create_empty("/sdcard/a").unwrap();
    let t = Instant::now();
    wb.write("/sdcard/a", 0, b"x").unwrap();
    assert!(wb.due(t).is_empty());
    let later = t + Duration::from_millis(60);
    assert_eq!(wb.due(later).len(), 1);
    assert!(
        wb.due(later).is_empty(),
        "in-flight items are not handed out twice"
    );
}

#[test]
fn complete_removes_only_matching_generation() {
    let (_d, wb) = writeback(0);
    wb.create_empty("/sdcard/a").unwrap();
    let first = wb.due(Instant::now()).remove(0);
    wb.write("/sdcard/a", 0, b"newer").unwrap();
    wb.complete(&first);
    assert!(
        wb.is_pending("/sdcard/a"),
        "a write during upload keeps the file pending"
    );
    let second = wb.due(Instant::now()).remove(0);
    wb.complete(&second);
    assert!(!wb.is_pending("/sdcard/a"));
    assert!(!second.temp.exists());
}

#[test]
fn failed_items_become_due_again() {
    let (_d, wb) = writeback(0);
    wb.create_empty("/sdcard/a").unwrap();
    let item = wb.due(Instant::now()).remove(0);
    wb.failed(&item);
    assert_eq!(wb.due(Instant::now()).len(), 1);
}

#[test]
fn rename_moves_pending_subtree() {
    let (_d, wb) = writeback(1000);
    wb.create_empty("/sdcard/D/a").unwrap();
    wb.rename("/sdcard/D", "/sdcard/E");
    assert!(wb.is_pending("/sdcard/E/a"));
    assert!(!wb.is_pending("/sdcard/D/a"));
}

#[test]
fn children_lists_pending_files_in_dir() {
    let (_d, wb) = writeback(1000);
    wb.create_empty("/sdcard/a").unwrap();
    wb.create_empty("/sdcard/sub/b").unwrap();
    let names: Vec<String> = wb
        .children("/sdcard")
        .into_iter()
        .map(|(n, _, _)| n)
        .collect();
    assert_eq!(names, vec!["a"]);
}

#[test]
fn discard_deletes_temp() {
    let (_d, wb) = writeback(1000);
    wb.create_empty("/sdcard/a").unwrap();
    let temp = wb.all_idle().remove(0).temp;
    wb.discard("/sdcard/a");
    assert!(!temp.exists());
    assert_eq!(wb.count(), 0);
}

#[test]
fn adopt_during_upload_is_not_handed_out_until_old_completes() {
    let (_d, wb) = writeback(0);
    wb.create_empty("/a").unwrap();
    let old = wb.due(Instant::now()).remove(0);
    let new_temp = wb.new_temp_path();
    std::fs::write(&new_temp, b"new").unwrap();
    wb.adopt("/a", new_temp.clone()).unwrap();
    assert!(wb.due(Instant::now()).is_empty());
    assert!(wb.all_idle().is_empty());
    wb.complete(&old);
    assert!(wb.is_pending("/a"));
    assert!(new_temp.exists());
    let next = wb.due(Instant::now()).remove(0);
    assert_ne!(next.generation, old.generation);
    assert_eq!(next.temp, new_temp);
}

#[test]
fn rename_onto_in_flight_path_is_not_handed_out() {
    let (_d, wb) = writeback(0);
    wb.create_empty("/a").unwrap();
    let old = wb.due(Instant::now()).remove(0);
    wb.create_empty("/b").unwrap();
    wb.rename("/b", "/a");
    assert!(wb.due(Instant::now()).is_empty());
    wb.failed(&old);
    assert_eq!(wb.due(Instant::now()).len(), 1);
}

#[test]
fn is_in_flight_tracks_lifecycle() {
    let (_d, wb) = writeback(0);
    wb.create_empty("/a").unwrap();
    assert!(!wb.is_in_flight("/a"));
    let item = wb.due(Instant::now()).remove(0);
    assert!(wb.is_in_flight("/a"));
    wb.complete(&item);
    assert!(!wb.is_in_flight("/a"));
    wb.create_empty("/a").unwrap();
    let item = wb.due(Instant::now()).remove(0);
    wb.failed(&item);
    assert!(!wb.is_in_flight("/a"));
}

#[test]
fn rename_to_self_is_noop() {
    let (_d, wb) = writeback(1000);
    wb.create_empty("/a").unwrap();
    let temp = wb.all_idle().remove(0).temp;
    wb.rename("/a", "/a");
    assert!(wb.is_pending("/a"));
    assert!(temp.exists());
}

#[test]
fn failed_write_still_invalidates_in_flight_generation() {
    let (_d, wb) = writeback(0);
    wb.create_empty("/a").unwrap();
    let item = wb.due(Instant::now()).remove(0);
    std::fs::remove_file(&item.temp).unwrap();
    assert!(wb.write("/a", 0, b"x").is_err());
    wb.complete(&item);
    assert!(wb.is_pending("/a"));
}

#[test]
fn discard_of_in_flight_path_orphans_the_upload() {
    let (_d, wb) = writeback(0);
    wb.create_empty("/a").unwrap();
    let item = wb.due(Instant::now()).remove(0);
    wb.discard("/a");
    assert!(wb.complete(&item));
    wb.create_empty("/a").unwrap();
    let fresh = wb.due(Instant::now()).remove(0);
    assert!(!wb.complete(&fresh));
}

#[test]
fn rename_of_in_flight_subtree_orphans_the_old_upload() {
    let (_d, wb) = writeback(0);
    wb.create_empty("/D/a").unwrap();
    let old = wb.due(Instant::now()).remove(0);
    wb.rename("/D", "/E");
    assert!(wb.complete(&old));
    let next = wb.due(Instant::now()).remove(0);
    assert_eq!(next.path, "/E/a");
}

#[test]
fn recreating_a_path_clears_its_tombstone() {
    let (_d, wb) = writeback(0);
    wb.create_empty("/a").unwrap();
    let item = wb.due(Instant::now()).remove(0);
    wb.discard("/a");
    wb.create_empty("/a").unwrap();
    assert!(!wb.complete(&item));
}

#[test]
fn discard_removes_subtree_only() {
    let (_d, wb) = writeback(1000);
    wb.create_empty("/D/x").unwrap();
    wb.create_empty("/D/y/z").unwrap();
    wb.create_empty("/D2/x").unwrap();
    wb.discard("/D");
    assert!(!wb.is_pending("/D/x"));
    assert!(!wb.is_pending("/D/y/z"));
    assert!(wb.is_pending("/D2/x"));
}

#[test]
fn failed_reports_orphaned_upload() {
    let (_d, wb) = writeback(0);
    wb.create_empty("/a").unwrap();
    let item = wb.due(Instant::now()).remove(0);
    wb.discard("/a");
    assert!(wb.failed(&item));
}

#[test]
fn in_flight_under_matches_subtree() {
    let (_d, wb) = writeback(0);
    wb.create_empty("/D/a").unwrap();
    let item = wb.due(Instant::now()).remove(0);
    assert!(wb.in_flight_under("/D"));
    assert!(wb.in_flight_under("/D/a"));
    assert!(!wb.in_flight_under("/D2"));
    wb.complete(&item);
    assert!(!wb.in_flight_under("/D"));
}

#[test]
fn pending_under_excludes_the_path_itself() {
    let (_d, wb) = writeback(1000);
    wb.create_empty("/D/x/y").unwrap();
    assert!(wb.pending_under("/D"));
    assert!(wb.pending_under("/D/x"));
    assert!(!wb.pending_under("/D/x/y"));
    assert!(!wb.pending_under("/D2"));
}

#[test]
fn adopt_if_absent_keeps_existing_pending_content() {
    let (_d, wb) = writeback(1000);
    let first = wb.new_temp_path();
    std::fs::write(&first, b"pulled").unwrap();
    assert!(wb.adopt_if_absent("/sdcard/a", first).unwrap());
    let second = wb.new_temp_path();
    std::fs::write(&second, b"late").unwrap();
    assert!(!wb.adopt_if_absent("/sdcard/a", second.clone()).unwrap());
    assert!(!second.exists());
    assert_eq!(wb.read("/sdcard/a", 0, 100).unwrap().unwrap().0, b"pulled");
}
