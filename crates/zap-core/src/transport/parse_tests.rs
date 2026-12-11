use super::*;
use crate::transport::{EntryKind, FsError};

#[test]
fn parses_regular_file_line_with_64_bit_size() {
    let e = parse_stat_line("81a4 5368709120 1700000000 /sdcard/Movies/big.mp4").unwrap();
    assert_eq!(e.name, "big.mp4");
    assert_eq!(e.kind, EntryKind::File);
    assert_eq!(e.size, 5_368_709_120);
    assert_eq!(e.mtime, 1_700_000_000);
    assert_eq!(e.mode, 0o644);
}

#[test]
fn parses_directory_line() {
    let e = parse_stat_line("41f9 3488 1690000000 /sdcard/DCIM").unwrap();
    assert_eq!(e.kind, EntryKind::Dir);
    assert_eq!(e.name, "DCIM");
}

#[test]
fn keeps_spaces_in_names() {
    let e = parse_stat_line("81b0 10 1 /sdcard/My Photos/a b.jpg").unwrap();
    assert_eq!(e.name, "a b.jpg");
}

#[test]
fn rejects_garbage() {
    assert!(parse_stat_line("").is_none());
    assert!(parse_stat_line("zz 1 2 /x").is_none());
    assert!(parse_stat_line("81a4 1 2").is_none());
}

#[test]
fn parses_multi_line_output_skipping_bad_lines() {
    let out = "81a4 1 2 /sdcard/a\nbogus\n41ed 0 3 /sdcard/b\n";
    let entries = parse_stat_output(out);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].name, "b");
}

#[test]
fn quotes_for_the_shell() {
    assert_eq!(shell_quote("it's"), r"'it'\''s'");
    assert_eq!(shell_quote("/sdcard/a b"), "'/sdcard/a b'");
}

#[test]
fn classifies_shell_errors() {
    assert_eq!(
        classify_stderr("rm: /x: No such file or directory"),
        FsError::NotFound
    );
    assert_eq!(
        classify_stderr("mkdir: '/x': Permission denied"),
        FsError::PermissionDenied
    );
    assert_eq!(classify_stderr("mkdir: '/x': File exists"), FsError::Exists);
    assert_eq!(
        classify_stderr("rmdir: '/x': Directory not empty"),
        FsError::NotEmpty
    );
    assert_eq!(classify_stderr("weird"), FsError::Other("weird".into()));
}
