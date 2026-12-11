use super::{Entry, EntryKind, FsError};

pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

pub fn parse_stat_line(line: &str) -> Option<Entry> {
    let mut parts = line.splitn(4, ' ');
    let raw_mode = u32::from_str_radix(parts.next()?, 16).ok()?;
    let size = parts.next()?.parse::<u64>().ok()?;
    let mtime = parts.next()?.parse::<u32>().ok()?;
    let full_path = parts.next()?;
    let name = full_path.rsplit('/').next()?.to_string();
    if name.is_empty() {
        return None;
    }
    let kind = match raw_mode & 0o170000 {
        0o040000 => EntryKind::Dir,
        0o100000 => EntryKind::File,
        0o120000 => EntryKind::Symlink,
        _ => EntryKind::Other,
    };
    Some(Entry {
        name,
        kind,
        size,
        mtime,
        mode: raw_mode & 0o7777,
    })
}

pub fn parse_stat_output(out: &str) -> Vec<Entry> {
    out.lines().filter_map(parse_stat_line).collect()
}

pub fn classify_stderr(stderr: &str) -> FsError {
    let lower = stderr.to_lowercase();
    if lower.contains("no such file") {
        FsError::NotFound
    } else if lower.contains("permission denied")
        || lower.contains("read-only")
        || lower.contains("operation not permitted")
    {
        FsError::PermissionDenied
    } else if lower.contains("file exists") {
        FsError::Exists
    } else if lower.contains("not empty") {
        FsError::NotEmpty
    } else {
        FsError::Other(stderr.trim().to_string())
    }
}

#[cfg(test)]
#[path = "parse_tests.rs"]
mod tests;
