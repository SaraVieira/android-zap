use super::*;
use crate::transport::EntryKind;
use nfsserve::nfs::ftype3;

#[test]
fn files_and_dirs_get_writable_modes() {
    let owner = Owner { uid: 501, gid: 20 };
    let file = make_attr(7, EntryKind::File, 10, 5, &owner);
    assert!(matches!(file.ftype, ftype3::NF3REG));
    assert_eq!(
        (file.mode, file.size, file.fileid, file.uid),
        (0o644, 10, 7, 501)
    );
    let dir = make_attr(8, EntryKind::Dir, 0, 5, &owner);
    assert!(matches!(dir.ftype, ftype3::NF3DIR));
    assert_eq!(dir.mode, 0o755);
    assert_eq!(dir.mtime.seconds, 5);
}
