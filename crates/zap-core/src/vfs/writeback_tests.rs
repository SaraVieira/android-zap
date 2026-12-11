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
    wb.write("/sdcard/a", 0, b"x").unwrap();
    assert!(wb.due(Instant::now()).is_empty());
    let later = Instant::now() + Duration::from_millis(60);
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
