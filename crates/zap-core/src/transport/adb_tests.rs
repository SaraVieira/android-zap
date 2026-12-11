use super::*;
use adb_client::RustADBError;
use std::io::ErrorKind;

#[test]
fn list_command_follows_root_symlink_and_stats_children() {
    assert_eq!(
        list_command("/sdcard/My Music"),
        "find -H '/sdcard/My Music' -mindepth 1 -maxdepth 1 -exec stat -c '%f %s %Y %n' {} +"
    );
}

#[test]
fn dd_command_uses_byte_offsets_and_status() {
    assert_eq!(
        dd_range_command("/sdcard/a.jpg", 4096, 512),
        "dd if='/sdcard/a.jpg' bs=65536 iflag=skip_bytes,count_bytes skip=4096 count=512 status=none 2>/dev/null; printf '%03d' $?"
    );
}

#[test]
fn tail_command_is_one_based() {
    assert_eq!(
        tail_range_command("/sdcard/a.jpg", 4096, 512),
        "tail -c +4097 '/sdcard/a.jpg' 2>/dev/null | head -c 512; printf '%03d' $?"
    );
}

#[test]
fn split_range_status_reads_last_three_bytes() {
    assert_eq!(split_range_status(b"abc000"), Some((b"abc".to_vec(), 0)));
    assert_eq!(split_range_status(b"001"), Some((Vec::new(), 1)));
    assert_eq!(
        split_range_status(&[0, 255, b'0', b'0', b'0']),
        Some((vec![0, 255], 0))
    );
    assert_eq!(split_range_status(b"12"), None);
    assert_eq!(split_range_status(b"abcxyz"), None);
}

#[test]
fn with_status_appends_trailer() {
    assert_eq!(
        with_status("ls /x"),
        "(ls /x) 2>&1; printf '\\n__ZAP_RC=%d\\n' $?"
    );
}

#[test]
fn split_status_parses_trailer() {
    assert_eq!(
        split_status(b"hello\n__ZAP_RC=0\n"),
        (b"hello".to_vec(), Some(0))
    );
    assert_eq!(
        split_status(b"hello\n\n__ZAP_RC=1\n"),
        (b"hello\n".to_vec(), Some(1))
    );
    assert_eq!(split_status(b"\n__ZAP_RC=127"), (Vec::new(), Some(127)));
}

#[test]
fn split_status_uses_last_marker() {
    assert_eq!(
        split_status(b"a\n__ZAP_RC=9\nb\n__ZAP_RC=0\n"),
        (b"a\n__ZAP_RC=9\nb".to_vec(), Some(0))
    );
}

#[test]
fn split_status_without_trailer() {
    assert_eq!(split_status(b"partial"), (b"partial".to_vec(), None));
    assert_eq!(
        split_status(b"x\n__ZAP_RC=\n"),
        (b"x\n__ZAP_RC=\n".to_vec(), None)
    );
}

#[test]
fn rename_script_quotes_paths() {
    let script = rename_script("/sdcard/it's", "/sdcard/b");
    assert_eq!(
        script,
        "if [ -d '/sdcard/b' ]; then if [ -d '/sdcard/it'\\''s' ]; then rmdir '/sdcard/b' 2>/dev/null || exit 22; else exit 21; fi; elif [ -e '/sdcard/b' ] && [ -d '/sdcard/it'\\''s' ]; then exit 23; fi; mv -f '/sdcard/it'\\''s' '/sdcard/b'"
    );
}

#[test]
fn maps_rename_status() {
    assert_eq!(
        rename_error(21, ""),
        FsError::Other("is a directory".into())
    );
    assert_eq!(rename_error(22, ""), FsError::NotEmpty);
    assert_eq!(
        rename_error(23, ""),
        FsError::Other("not a directory".into())
    );
    assert_eq!(
        rename_error(1, "mv: No such file or directory"),
        FsError::NotFound
    );
}

#[test]
fn temp_path_is_hidden_sibling() {
    assert_eq!(
        temp_path("/sdcard/DCIM/a.jpg"),
        "/sdcard/DCIM/.a.jpg.zap-part"
    );
    assert_eq!(temp_path("a.jpg"), ".a.jpg.zap-part");
}

#[test]
fn parse_list_skips_invalid_utf8_and_temp_files() {
    let mut out = Vec::new();
    out.extend_from_slice(b"81a4 10 100 /sdcard/a.txt\n");
    out.extend_from_slice(b"81a4 10 100 /sdcard/bad\xff.txt\n");
    out.extend_from_slice(b"81a4 10 100 /sdcard/.a.txt.zap-part\n");
    out.extend_from_slice(b"41ed 0 200 /sdcard/DCIM");
    let entries = parse_list(&out);
    let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["a.txt", "DCIM"]);
}

#[test]
fn list_result_keeps_entries_when_status_nonzero() {
    let out = b"81a4 10 100 /sdcard/a.txt\nstat: gone: No such file or directory";
    let entries = list_result(out, 1).unwrap();
    assert_eq!(entries.len(), 1);
}

#[test]
fn list_result_errors_when_nothing_parsed() {
    assert_eq!(
        list_result(b"find: '/x': No such file or directory", 1),
        Err(FsError::NotFound)
    );
    assert_eq!(list_result(b"", 0), Ok(Vec::new()));
}

#[test]
fn maps_adb_errors() {
    assert_eq!(
        map_adb(RustADBError::ADBRequestFailed(
            "No such file or directory".into()
        )),
        FsError::NotFound
    );
    assert!(matches!(
        map_adb(RustADBError::DeviceBusy),
        FsError::Other(_)
    ));
}

#[test]
fn maps_io_errors_by_kind() {
    for kind in [
        ErrorKind::ConnectionAborted,
        ErrorKind::BrokenPipe,
        ErrorKind::NotConnected,
        ErrorKind::UnexpectedEof,
    ] {
        assert_eq!(
            map_adb(RustADBError::IOError(std::io::Error::from(kind))),
            FsError::Disconnected
        );
    }
    assert_eq!(
        map_adb(RustADBError::IOError(std::io::Error::other("cancelled"))),
        FsError::Other("cancelled".into())
    );
}

#[test]
fn maps_missing_remote_file() {
    assert_eq!(
        map_adb(RustADBError::UnknownResponseType(
            "file does not exist".into()
        )),
        FsError::NotFound
    );
}
