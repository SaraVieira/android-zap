use super::*;
use crate::transport::EntryKind;

#[test]
fn recognises_mac_junk_names() {
    for name in [
        ".DS_Store",
        "._IMG_1.jpg",
        ".Spotlight-V100",
        ".Trashes",
        ".fseventsd",
        ".metadata_never_index",
    ] {
        assert!(is_junk_name(name), "{name}");
    }
    for name in ["IMG_1.jpg", ".nomedia", ".thumbnails", "_x"] {
        assert!(!is_junk_name(name), "{name}");
    }
}

#[test]
fn junk_path_checks_every_component_below_root() {
    assert!(is_junk_path("/sdcard", "/sdcard/.Spotlight-V100/Store-V2"));
    assert!(is_junk_path("/sdcard", "/sdcard/DCIM/._a.jpg"));
    assert!(!is_junk_path("/sdcard", "/sdcard/DCIM/a.jpg"));
}

#[test]
fn overlay_starts_with_never_index_marker() {
    let o = Overlay::new("/sdcard");
    let names: Vec<String> = o.children("/sdcard").into_iter().map(|e| e.name).collect();
    assert_eq!(names, vec![".metadata_never_index"]);
}

#[test]
fn overlay_write_read_truncate() {
    let o = Overlay::new("/sdcard");
    o.create_file("/sdcard/._a");
    assert_eq!(o.write("/sdcard/._a", 2, b"xy"), Ok(4));
    assert_eq!(
        o.read("/sdcard/._a", 0, 10),
        Some((vec![0, 0, b'x', b'y'], true))
    );
    assert_eq!(o.truncate("/sdcard/._a", 1), Ok(()));
    assert_eq!(o.entry("/sdcard/._a").unwrap().size, 1);
}

#[test]
fn overlay_remove_and_rename_cover_descendants() {
    let o = Overlay::new("/sdcard");
    o.mkdir("/sdcard/.Trashes");
    o.create_file("/sdcard/.Trashes/x");
    assert!(o.rename("/sdcard/.Trashes", "/sdcard/.Trashes2"));
    assert_eq!(
        o.entry("/sdcard/.Trashes2/x").unwrap().kind,
        EntryKind::File
    );
    assert!(o.remove("/sdcard/.Trashes2"));
    assert!(o.entry("/sdcard/.Trashes2/x").is_none());
}

#[test]
fn junk_path_is_component_aware_and_rooted() {
    assert!(!is_junk_path("/sdcard", "/sdcard2/._x"));
    assert!(!is_junk_path("/sdcard", "/other/.DS_Store"));
}

#[test]
fn overlay_write_is_bounded() {
    let o = Overlay::new("/sdcard");
    o.create_file("/sdcard/._a");
    assert_eq!(
        o.write("/sdcard/._a", 1 << 40, b"x"),
        Err(OverlayError::TooLarge)
    );
    assert_eq!(o.entry("/sdcard/._a").unwrap().size, 0);
    assert_eq!(
        o.write("/sdcard/._a", u64::MAX - 1, b"abcd"),
        Err(OverlayError::TooLarge)
    );
    assert_eq!(
        o.truncate("/sdcard/._a", MAX_OVERLAY_FILE + 1),
        Err(OverlayError::TooLarge)
    );
    assert_eq!(
        o.write("/sdcard/missing", 0, b"x"),
        Err(OverlayError::NotFound)
    );
    assert_eq!(
        o.truncate("/sdcard/missing", 0),
        Err(OverlayError::NotFound)
    );
}

#[test]
fn overlay_rename_replaces_destination_subtree() {
    let o = Overlay::new("/sdcard");
    o.mkdir("/sdcard/.T");
    o.create_file("/sdcard/.T/old");
    o.mkdir("/sdcard/.F");
    o.create_file("/sdcard/.F/new");
    assert!(o.rename("/sdcard/.F", "/sdcard/.T"));
    assert!(o.entry("/sdcard/.T/old").is_none());
    assert!(o.entry("/sdcard/.T/new").is_some());
}
