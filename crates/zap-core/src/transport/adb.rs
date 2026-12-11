use super::parse::{classify_stderr, parse_stat_line, shell_quote};
use super::{DeviceFs, Entry, FsError, FsResult, ProgressWriter, Transfer};
use adb_client::usb::ADBUSBDevice;
use adb_client::{ADBDeviceExt, RustADBError};
use async_trait::async_trait;
use std::fmt::Write as _;
use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

const STATUS_MARKER: &[u8] = b"\n__ZAP_RC=";
const RANGE_MARKER: &[u8] = b"__ZAP_RC=";
const RANGE_TRAILER_LEN: usize = 12;
const IFLAG_UNKNOWN: u8 = 0;
const IFLAG_YES: u8 = 1;
const IFLAG_NO: u8 = 2;
const BLOCK: u64 = 65536;
const TEMP_SUFFIX: &str = ".zap-part";
const SDCARD: &str = "/sdcard";
const MEDIA_ROOT: &str = "/storage/emulated/0";
const SCAN_ACTION: &str = "android.intent.action.MEDIA_SCANNER_SCAN_FILE";
const STORAGE: &str = "/storage";
const PROBE_UNREADABLE: i32 = 3;
const PROBE_READ_ONLY: i32 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageVolume {
    pub path: String,
    pub writable: bool,
}

pub(crate) fn with_status(command: &str) -> String {
    format!("({command}) 2>&1; printf '\\n__ZAP_RC=%d\\n' $?")
}

pub(crate) fn split_status(out: &[u8]) -> (Vec<u8>, Option<i32>) {
    let Some(pos) = out
        .windows(STATUS_MARKER.len())
        .rposition(|w| w == STATUS_MARKER)
    else {
        return (out.to_vec(), None);
    };
    let code = std::str::from_utf8(&out[pos + STATUS_MARKER.len()..])
        .ok()
        .and_then(|s| s.trim_end().parse::<i32>().ok());
    match code {
        Some(code) => (out[..pos].to_vec(), Some(code)),
        None => (out.to_vec(), None),
    }
}

pub(crate) fn split_range_status(out: &[u8]) -> Option<(Vec<u8>, i32)> {
    let split = out.len().checked_sub(RANGE_TRAILER_LEN)?;
    let trailer = &out[split..];
    let digits = trailer.strip_prefix(RANGE_MARKER)?;
    if digits.len() != 3 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let code = std::str::from_utf8(digits).ok()?.parse().ok()?;
    Some((out[..split].to_vec(), code))
}

pub(crate) fn iflag_probe_command() -> &'static str {
    "dd if=/dev/zero bs=4 iflag=skip_bytes,count_bytes skip=1 count=1 status=none 2>/dev/null | wc -c"
}

pub(crate) fn iflag_supported(body: &[u8], code: i32) -> bool {
    code == 0 && String::from_utf8_lossy(body).trim() == "1"
}

pub(crate) fn dd_range_command(path: &str, offset: u64, len: u32) -> String {
    format!(
        "dd if={} bs=65536 iflag=skip_bytes,count_bytes skip={offset} count={len} status=none 2>/dev/null; printf '__ZAP_RC=%03d' $?",
        shell_quote(path)
    )
}

pub(crate) fn block_range_command(path: &str, skip: u64, count: u64) -> String {
    format!(
        "dd if={} bs=65536 skip={skip} count={count} status=none 2>/dev/null; printf '__ZAP_RC=%03d' $?",
        shell_quote(path)
    )
}

pub(crate) fn block_window(offset: u64, len: u32) -> (u64, u64, usize) {
    let skip = offset / BLOCK;
    let start = offset - skip * BLOCK;
    let count = (start + u64::from(len)).div_ceil(BLOCK);
    (skip, count, start as usize)
}

pub(crate) fn slice_window(buf: &[u8], start: usize, len: u32) -> Vec<u8> {
    let begin = start.min(buf.len());
    let end = start.saturating_add(len as usize).min(buf.len());
    buf[begin..end].to_vec()
}

pub(crate) fn is_unexpected_empty(body_len: usize, len: u32, offset: u64, size: u64) -> bool {
    body_len == 0 && len > 0 && offset < size
}

pub(crate) fn rename_script(from: &str, to: &str) -> String {
    let (f, t) = (shell_quote(from), shell_quote(to));
    format!(
        "[ -e {f} ] || [ -L {f} ] || exit 24; if [ -d {t} ]; then if [ -d {f} ]; then rmdir {t} 2>/dev/null || exit 22; else exit 21; fi; elif [ -e {t} ] && [ -d {f} ]; then exit 23; fi; mv -f {f} {t}"
    )
}

pub(crate) fn rename_error(code: i32, body: &str) -> FsError {
    match code {
        21 => FsError::Other("is a directory".into()),
        22 => FsError::NotEmpty,
        23 => FsError::Other("not a directory".into()),
        24 => FsError::NotFound,
        _ => classify_stderr(body),
    }
}

pub(crate) fn temp_path(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((dir, name)) => format!("{dir}/.{name}{TEMP_SUFFIX}"),
        None => format!(".{path}{TEMP_SUFFIX}"),
    }
}

pub(crate) fn parse_list(out: &[u8]) -> Vec<Entry> {
    out.split(|b| *b == b'\n')
        .filter_map(|line| std::str::from_utf8(line).ok())
        .filter_map(parse_stat_line)
        .filter(|e| !e.name.ends_with(TEMP_SUFFIX))
        .collect()
}

pub(crate) fn list_result(body: &[u8], code: i32) -> FsResult<Vec<Entry>> {
    let entries = parse_list(body);
    if code != 0 && entries.is_empty() {
        return Err(classify_stderr(&String::from_utf8_lossy(body)));
    }
    Ok(entries)
}

pub(crate) fn list_command(path: &str) -> String {
    format!(
        "find -H {} -mindepth 1 -maxdepth 1 -exec stat -c '%f %s %Y %n' {{}} +",
        shell_quote(path)
    )
}

pub(crate) fn media_path(path: &str) -> String {
    match path.strip_prefix(SDCARD) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{MEDIA_ROOT}{rest}"),
        _ => path.to_string(),
    }
}

pub(crate) fn file_uri(path: &str) -> String {
    let mut uri = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            uri.push(b as char);
        } else {
            let _ = write!(uri, "%{b:02X}");
        }
    }
    uri
}

pub(crate) fn scan_command(targets: &[String]) -> String {
    targets
        .iter()
        .map(|t| {
            format!(
                "am broadcast -a {SCAN_ACTION} -d {}",
                shell_quote(&file_uri(&media_path(t)))
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub(crate) fn parse_storage_volumes(listing: &str) -> Vec<String> {
    let mut names: Vec<&str> = listing
        .lines()
        .map(str::trim)
        .filter(|n| !n.is_empty() && !n.starts_with('.') && *n != "emulated" && *n != "self")
        .collect();
    names.sort_unstable();
    names
        .into_iter()
        .map(|n| format!("{STORAGE}/{n}"))
        .collect()
}

pub(crate) fn volume_probe_command(path: &str, pid: u32) -> String {
    let p = shell_quote(path);
    let probe = shell_quote(&format!("{path}/.zap-probe-{pid}"));
    format!(
        "[ -d {p} ] && [ -r {p} ] && [ -x {p} ] || exit {PROBE_UNREADABLE}; if touch {probe} 2>/dev/null; then rm -f {probe}; exit 0; fi; exit {PROBE_READ_ONLY}"
    )
}

pub(crate) fn probe_writable(code: i32) -> Option<bool> {
    match code {
        0 => Some(true),
        PROBE_READ_ONLY => Some(false),
        _ => None,
    }
}

pub(crate) fn map_adb(e: RustADBError) -> FsError {
    match e {
        RustADBError::ADBRequestFailed(message) => classify_stderr(&message),
        RustADBError::IOError(io) => match io.kind() {
            ErrorKind::ConnectionAborted
            | ErrorKind::BrokenPipe
            | ErrorKind::NotConnected
            | ErrorKind::UnexpectedEof => FsError::Disconnected,
            _ => FsError::Other(io.to_string()),
        },
        RustADBError::UsbError(_) => FsError::Disconnected,
        RustADBError::UnknownResponseType(message) if message.contains("does not exist") => {
            FsError::NotFound
        }
        other => FsError::Other(other.to_string()),
    }
}

pub struct AdbFs {
    device: Arc<ADBUSBDevice>,
    iflag: AtomicU8,
}

impl AdbFs {
    pub fn new(device: ADBUSBDevice) -> Self {
        Self {
            device: Arc::new(device),
            iflag: AtomicU8::new(IFLAG_UNKNOWN),
        }
    }

    async fn blocking<T, F>(&self, f: F) -> FsResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&ADBUSBDevice) -> FsResult<T> + Send + 'static,
    {
        let device = self.device.clone();
        tokio::task::spawn_blocking(move || f(&device))
            .await
            .map_err(|e| FsError::Other(e.to_string()))?
    }

    async fn shell(&self, command: String) -> FsResult<Vec<u8>> {
        self.blocking(move |device| {
            let mut stdout = Vec::new();
            device
                .shell_command(&command, Some(&mut stdout), None)
                .map_err(map_adb)?;
            Ok(stdout)
        })
        .await
    }

    async fn run_raw(&self, command: &str) -> FsResult<(Vec<u8>, i32)> {
        let out = self.shell(with_status(command)).await?;
        match split_status(&out) {
            (body, Some(code)) => Ok((body, code)),
            (_, None) => Err(FsError::Disconnected),
        }
    }

    async fn run(&self, command: &str) -> FsResult<Vec<u8>> {
        let (body, code) = self.run_raw(command).await?;
        if code != 0 {
            return Err(classify_stderr(&String::from_utf8_lossy(&body)));
        }
        Ok(body)
    }

    async fn range_raw(&self, command: String) -> FsResult<(Vec<u8>, i32)> {
        let out = self.shell(command).await?;
        split_range_status(&out).ok_or(FsError::Disconnected)
    }

    async fn iflag_supported(&self) -> FsResult<bool> {
        match self.iflag.load(Ordering::Relaxed) {
            IFLAG_YES => return Ok(true),
            IFLAG_NO => return Ok(false),
            _ => {}
        }
        let (body, code) = self.run_raw(iflag_probe_command()).await?;
        let supported = iflag_supported(&body, code);
        let value = if supported { IFLAG_YES } else { IFLAG_NO };
        self.iflag.store(value, Ordering::Relaxed);
        Ok(supported)
    }

    #[doc(hidden)]
    pub fn force_block_reads(&self) {
        self.iflag.store(IFLAG_NO, Ordering::Relaxed);
    }

    #[doc(hidden)]
    pub async fn shell_output(&self, command: &str) -> FsResult<String> {
        let out = self.run(command).await?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    pub async fn model(&self) -> FsResult<String> {
        let out = self.run("getprop ro.product.model").await?;
        Ok(String::from_utf8_lossy(&out).trim().to_string())
    }

    pub async fn storage_volumes(&self) -> FsResult<Vec<StorageVolume>> {
        let listing = match self.run(&format!("ls -1 {STORAGE}")).await {
            Ok(out) => String::from_utf8_lossy(&out).into_owned(),
            Err(FsError::Disconnected) => return Err(FsError::Disconnected),
            Err(e) => {
                tracing::warn!(error = %e, "listing storage volumes failed");
                return Ok(Vec::new());
            }
        };
        let mut volumes = Vec::new();
        for path in parse_storage_volumes(&listing) {
            let probe = volume_probe_command(&path, std::process::id());
            match self.run_raw(&probe).await {
                Ok((_, code)) => {
                    if let Some(writable) = probe_writable(code) {
                        volumes.push(StorageVolume { path, writable });
                    }
                }
                Err(FsError::Disconnected) => return Err(FsError::Disconnected),
                Err(e) => tracing::warn!(error = %e, %path, "probing storage volume failed"),
            }
        }
        Ok(volumes)
    }

    async fn push_verified(&self, src: &Path, path: &str, temp: &str) -> FsResult<()> {
        let expected = std::fs::metadata(src)?.len();
        let (src, remote) = (src.to_path_buf(), temp.to_string());
        self.blocking(move |device| {
            let mut input = File::open(&src)?;
            device.push(&mut input, &remote).map_err(map_adb)
        })
        .await?;
        let out = self
            .run(&format!("stat -c %s {}", shell_quote(temp)))
            .await?;
        let actual = String::from_utf8_lossy(&out).trim().parse::<u64>().ok();
        if actual != Some(expected) {
            return Err(FsError::Other("upload incomplete".into()));
        }
        self.rename(temp, path).await
    }
}

#[async_trait]
impl DeviceFs for AdbFs {
    async fn list(&self, path: &str) -> FsResult<Vec<Entry>> {
        let (body, code) = self.run_raw(&list_command(path)).await?;
        list_result(&body, code)
    }

    async fn stat(&self, path: &str) -> FsResult<Entry> {
        let out = self
            .run(&format!("stat -c '%f %s %Y %n' {}", shell_quote(path)))
            .await?;
        parse_list(&out).into_iter().next().ok_or(FsError::NotFound)
    }

    async fn read_range(&self, path: &str, offset: u64, len: u32) -> FsResult<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let (command, start) = if self.iflag_supported().await? {
            (dd_range_command(path, offset, len), 0)
        } else {
            let (skip, count, start) = block_window(offset, len);
            (block_range_command(path, skip, count), start)
        };
        let (raw, code) = self.range_raw(command).await?;
        let body = slice_window(&raw, start, len);
        if code != 0 {
            self.stat(path).await?;
            return Err(FsError::Other(format!("read failed with status {code}")));
        }
        if body.is_empty() {
            let size = self.stat(path).await?.size;
            if is_unexpected_empty(body.len(), len, offset, size) {
                return Err(FsError::PermissionDenied);
            }
        }
        Ok(body)
    }

    async fn pull_to(&self, path: &str, dest: &Path, transfer: Arc<Transfer>) -> FsResult<()> {
        let (path, dest) = (path.to_string(), dest.to_path_buf());
        self.blocking(move |device| {
            let mut out = ProgressWriter::new(File::create(&dest)?, transfer);
            device.pull(&path, &mut out).map_err(map_adb)
        })
        .await
    }

    async fn push_from(&self, src: &Path, path: &str) -> FsResult<()> {
        let temp = temp_path(path);
        let result = self.push_verified(src, path, &temp).await;
        if result.is_err() {
            let _ = self.run(&format!("rm -f {}", shell_quote(&temp))).await;
        }
        result
    }

    async fn mkdir(&self, path: &str) -> FsResult<()> {
        self.run(&format!("mkdir {}", shell_quote(path)))
            .await
            .map(|_| ())
    }

    async fn remove_file(&self, path: &str) -> FsResult<()> {
        self.run(&format!("rm {}", shell_quote(path)))
            .await
            .map(|_| ())
    }

    async fn remove_dir(&self, path: &str) -> FsResult<()> {
        self.run(&format!("rmdir {}", shell_quote(path)))
            .await
            .map(|_| ())
    }

    async fn rename(&self, from: &str, to: &str) -> FsResult<()> {
        if from == to {
            return Ok(());
        }
        let (body, code) = self.run_raw(&rename_script(from, to)).await?;
        if code != 0 {
            return Err(rename_error(code, &String::from_utf8_lossy(&body)));
        }
        Ok(())
    }

    async fn media_scan(&self, paths: &[String]) -> FsResult<()> {
        if paths.is_empty() {
            return Ok(());
        }
        if let Err(e) = self.run(&scan_command(paths)).await {
            tracing::warn!(error = %e, targets = paths.len(), "media scan failed");
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "adb_tests.rs"]
mod tests;
