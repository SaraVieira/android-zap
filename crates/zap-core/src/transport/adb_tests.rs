use super::*;
use adb_client::RustADBError;

#[test]
fn list_command_stats_direct_children() {
    assert_eq!(
        list_command("/sdcard/My Music"),
        "find '/sdcard/My Music' -mindepth 1 -maxdepth 1 -exec stat -c '%f %s %Y %n' {} +"
    );
}

#[test]
fn read_range_command_uses_byte_offsets() {
    assert_eq!(
        read_range_command("/sdcard/a.jpg", 4096, 512),
        "dd if='/sdcard/a.jpg' bs=65536 iflag=skip_bytes,count_bytes skip=4096 count=512 status=none"
    );
}

#[test]
fn maps_adb_errors() {
    assert_eq!(
        map_adb(RustADBError::ADBRequestFailed(
            "No such file or directory".into()
        )),
        FsError::NotFound
    );
    assert_eq!(
        map_adb(RustADBError::IOError(std::io::Error::other("gone"))),
        FsError::Disconnected
    );
    assert!(matches!(
        map_adb(RustADBError::DeviceBusy),
        FsError::Other(_)
    ));
}
