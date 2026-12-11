use super::*;
use std::io::Write;

#[test]
fn join_adds_single_slash() {
    assert_eq!(join("/sdcard", "DCIM"), "/sdcard/DCIM");
    assert_eq!(join("/", "sdcard"), "/sdcard");
}

#[test]
fn parent_and_name_splits_last_component() {
    assert_eq!(
        parent_and_name("/sdcard/DCIM/a.jpg"),
        ("/sdcard/DCIM".to_string(), "a.jpg".to_string())
    );
    assert_eq!(
        parent_and_name("/sdcard"),
        ("/".to_string(), "sdcard".to_string())
    );
}

#[test]
fn progress_writer_counts_bytes() {
    let transfer = Arc::new(Transfer::default());
    let mut writer = ProgressWriter::new(Vec::new(), transfer.clone());
    writer.write_all(b"hello").unwrap();
    assert_eq!(transfer.progress(), 5);
}

#[test]
fn progress_writer_stops_after_cancel() {
    let transfer = Arc::new(Transfer::default());
    let mut writer = ProgressWriter::new(Vec::new(), transfer.clone());
    writer.write_all(b"hello").unwrap();
    transfer.cancel();
    let err = writer.write(b"more").unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::Other);
    assert_eq!(transfer.progress(), 5);
}

#[test]
fn io_not_found_maps_to_not_found() {
    let err: FsError = std::io::Error::from(std::io::ErrorKind::NotFound).into();
    assert_eq!(err, FsError::NotFound);
}
