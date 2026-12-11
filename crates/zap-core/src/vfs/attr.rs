use crate::transport::EntryKind;
use nfsserve::nfs::{fattr3, fileid3, ftype3, nfstime3, specdata3};

#[derive(Clone, Copy, Debug)]
pub struct Owner {
    pub uid: u32,
    pub gid: u32,
}

impl Owner {
    pub fn current() -> Self {
        unsafe {
            Self {
                uid: libc::getuid(),
                gid: libc::getgid(),
            }
        }
    }
}

pub fn make_attr(id: fileid3, kind: EntryKind, size: u64, mtime: u32, owner: &Owner) -> fattr3 {
    let is_dir = kind == EntryKind::Dir;
    let time = nfstime3 {
        seconds: mtime,
        nseconds: 0,
    };
    fattr3 {
        ftype: if is_dir {
            ftype3::NF3DIR
        } else {
            ftype3::NF3REG
        },
        mode: if is_dir { 0o755 } else { 0o644 },
        nlink: if is_dir { 2 } else { 1 },
        uid: owner.uid,
        gid: owner.gid,
        size,
        used: size,
        rdev: specdata3::default(),
        fsid: 0,
        fileid: id,
        atime: time,
        mtime: time,
        ctime: time,
    }
}

#[cfg(test)]
#[path = "attr_tests.rs"]
mod tests;
