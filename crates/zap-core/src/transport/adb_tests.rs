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
        "dd if='/sdcard/a.jpg' bs=65536 iflag=skip_bytes,count_bytes skip=4096 count=512 status=none 2>/dev/null; printf '__ZAP_RC=%03d' $?"
    );
}

#[test]
fn split_range_status_requires_exact_suffix() {
    assert_eq!(
        split_range_status(b"abc__ZAP_RC=000"),
        Some((b"abc".to_vec(), 0))
    );
    assert_eq!(split_range_status(b"__ZAP_RC=001"), Some((Vec::new(), 1)));
    assert_eq!(
        split_range_status(&[
            0, 255, b'_', b'_', b'Z', b'A', b'P', b'_', b'R', b'C', b'=', b'0', b'0', b'0'
        ]),
        Some((vec![0, 255], 0))
    );
    assert_eq!(split_range_status(b"abc000"), None);
    assert_eq!(split_range_status(b"__ZAP_RC=12"), None);
    assert_eq!(split_range_status(b"__ZAP_RC=abc"), None);
    assert_eq!(split_range_status(b"x__ZAP_RC=0001"), None);
}

#[test]
fn block_command_uses_block_units() {
    assert_eq!(
        block_range_command("/sdcard/a.bin", 2, 1),
        "dd if='/sdcard/a.bin' bs=65536 skip=2 count=1 status=none 2>/dev/null; printf '__ZAP_RC=%03d' $?"
    );
}

#[test]
fn block_window_aligned() {
    assert_eq!(block_window(131072, 65536), (2, 1, 0));
    assert_eq!(block_window(0, 16), (0, 1, 0));
}

#[test]
fn block_window_unaligned() {
    assert_eq!(block_window(1, 3), (0, 1, 1));
    assert_eq!(block_window(100001, 777), (1, 1, 34465));
}

#[test]
fn block_window_crosses_boundary() {
    assert_eq!(block_window(65530, 20), (0, 2, 65530));
    assert_eq!(block_window(65536, 65537), (1, 2, 0));
}

#[test]
fn block_window_far_offset() {
    assert_eq!(block_window(10_000_000_000, 100), (152587, 1, 58368));
}

#[test]
fn slice_window_clamps_to_returned_bytes() {
    let buf: Vec<u8> = (0..10).collect();
    assert_eq!(slice_window(&buf, 2, 3), vec![2, 3, 4]);
    assert_eq!(slice_window(&buf, 8, 5), vec![8, 9]);
    assert_eq!(slice_window(&buf, 20, 5), Vec::<u8>::new());
}

#[test]
fn probe_reads_iflag_support() {
    assert_eq!(
        iflag_probe_command(),
        "dd if=/dev/zero bs=4 iflag=skip_bytes,count_bytes skip=1 count=1 status=none 2>/dev/null | wc -c"
    );
    assert!(iflag_supported(b"1\n", 0));
    assert!(iflag_supported(b"       1", 0));
    assert!(!iflag_supported(b"0\n", 0));
    assert!(!iflag_supported(b"dd: Unknown argument iflag", 1));
    assert!(!iflag_supported(b"1", 1));
}

#[test]
fn split_status_accepts_real_pixel_output() {
    assert_eq!(
        split_status(b"Pixel 8\n\n__ZAP_RC=0\n"),
        (b"Pixel 8\n".to_vec(), Some(0))
    );
}

#[test]
fn split_status_rejects_junk_after_number() {
    assert_eq!(split_status(b"a\n__ZAP_RC=0x").1, None);
    assert_eq!(split_status(b"a\n__ZAP_RC=0\nmore").1, None);
    assert_eq!(split_status(b"a\n__ZAP_RC=0").1, Some(0));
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
        "[ -e '/sdcard/it'\\''s' ] || [ -L '/sdcard/it'\\''s' ] || exit 24; if [ -d '/sdcard/b' ]; then if [ -d '/sdcard/it'\\''s' ]; then rmdir '/sdcard/b' 2>/dev/null || exit 22; else exit 21; fi; elif [ -e '/sdcard/b' ] && [ -d '/sdcard/it'\\''s' ]; then exit 23; fi; mv -f '/sdcard/it'\\''s' '/sdcard/b'"
    );
}

#[test]
fn maps_rename_status() {
    assert_eq!(
        rename_error(21, ""),
        FsError::Other("is a directory".into())
    );
    assert_eq!(rename_error(22, ""), FsError::NotEmpty);
    assert_eq!(rename_error(24, ""), FsError::NotFound);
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

#[test]
fn flags_unexpected_empty_reads() {
    assert!(is_unexpected_empty(0, 10, 0, 100));
    assert!(!is_unexpected_empty(0, 10, 100, 100));
    assert!(!is_unexpected_empty(5, 10, 0, 100));
    assert!(!is_unexpected_empty(0, 0, 0, 100));
}

#[test]
fn media_path_maps_the_sdcard_symlink() {
    assert_eq!(
        media_path("/sdcard/Download/a.png"),
        "/storage/emulated/0/Download/a.png"
    );
    assert_eq!(media_path("/sdcard"), "/storage/emulated/0");
    assert_eq!(media_path("/sdcard/"), "/storage/emulated/0/");
    assert_eq!(media_path("/sdcardx/a.png"), "/sdcardx/a.png");
    assert_eq!(
        media_path("/storage/emulated/0/a.png"),
        "/storage/emulated/0/a.png"
    );
}

#[test]
fn file_uri_percent_encodes_all_but_unreserved_and_slash() {
    assert_eq!(
        file_uri("/storage/emulated/0/Download/ZIIIIP (1).png"),
        "file:///storage/emulated/0/Download/ZIIIIP%20%281%29.png"
    );
    assert_eq!(
        file_uri("/storage/emulated/0/Música/é.mp3"),
        "file:///storage/emulated/0/M%C3%BAsica/%C3%A9.mp3"
    );
    assert_eq!(
        file_uri("/a/it's 100%#?.txt"),
        "file:///a/it%27s%20100%25%23%3F.txt"
    );
    assert_eq!(file_uri("/a/Az09-._~"), "file:///a/Az09-._~");
}

#[test]
fn scan_command_joins_quoted_broadcasts() {
    let targets = vec![
        "/sdcard/Download/ZIIIIP (1).png".to_string(),
        "/sdcard/DCIM".to_string(),
    ];
    assert_eq!(
        scan_command(&targets),
        "am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d 'file:///storage/emulated/0/Download/ZIIIIP%20%281%29.png'; am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d 'file:///storage/emulated/0/DCIM'"
    );
}

#[test]
fn scan_command_keeps_hostile_names_inert() {
    let targets = vec![
        "/sdcard/a\nb.png".to_string(),
        "/sdcard/$(reboot)`x`.png".to_string(),
        "/sdcard/back\\slash.png".to_string(),
        "/sdcard/it's.png".to_string(),
    ];
    let command = scan_command(&targets);
    assert_eq!(
        command,
        "am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d 'file:///storage/emulated/0/a%0Ab.png'; \
am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d 'file:///storage/emulated/0/%24%28reboot%29%60x%60.png'; \
am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d 'file:///storage/emulated/0/back%5Cslash.png'; \
am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d 'file:///storage/emulated/0/it%27s.png'"
    );
    assert!(!command.contains(['\n', '$', '\\', '`', '(', ')']));
    assert_eq!(command.matches('\'').count(), 2 * targets.len());
}

#[test]
fn storage_volumes_skip_emulated_and_self() {
    assert_eq!(
        parse_storage_volumes("emulated\nself\n1A2B-3C4D\n"),
        vec!["/storage/1A2B-3C4D"]
    );
}

#[test]
fn storage_volumes_can_be_empty() {
    assert!(parse_storage_volumes("emulated\nself\n").is_empty());
    assert!(parse_storage_volumes("").is_empty());
}

#[test]
fn storage_volumes_skip_hidden_entries() {
    assert_eq!(
        parse_storage_volumes(".hidden\nemulated\n.zap\nself\nABCD-1234\n"),
        vec!["/storage/ABCD-1234"]
    );
}

#[test]
fn storage_volumes_list_every_card_sorted() {
    assert_eq!(
        parse_storage_volumes("self\r\nFFFF-0001\r\nemulated\r\n  \r\n0A0A-1B1B\r\n"),
        vec!["/storage/0A0A-1B1B", "/storage/FFFF-0001"]
    );
}

#[test]
fn volume_probe_checks_access_then_writes_and_removes_a_probe() {
    assert_eq!(
        volume_probe_command("/storage/1A2B-3C4D", 42),
        "[ -d '/storage/1A2B-3C4D' ] && [ -r '/storage/1A2B-3C4D' ] && [ -x '/storage/1A2B-3C4D' ] || exit 3; if touch '/storage/1A2B-3C4D/.zap-probe-42' 2>/dev/null; then rm -f '/storage/1A2B-3C4D/.zap-probe-42'; exit 0; fi; exit 4"
    );
    assert_eq!(probe_writable(0), Some(true));
    assert_eq!(probe_writable(4), Some(false));
    assert_eq!(probe_writable(3), None);
    assert_eq!(probe_writable(1), None);
}

#[test]
fn media_path_leaves_sd_card_paths_alone() {
    assert_eq!(
        media_path("/storage/1A2B-3C4D/DCIM/a.jpg"),
        "/storage/1A2B-3C4D/DCIM/a.jpg"
    );
}
