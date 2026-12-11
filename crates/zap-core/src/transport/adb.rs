use super::parse::{classify_stderr, parse_stat_output, shell_quote};
use super::{DeviceFs, Entry, FsError, FsResult, ProgressWriter, Transfer};
use adb_client::usb::ADBUSBDevice;
use adb_client::{ADBDeviceExt, RustADBError};
use async_trait::async_trait;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

pub(crate) fn list_command(path: &str) -> String {
    format!(
        "find {} -mindepth 1 -maxdepth 1 -exec stat -c '%f %s %Y %n' {{}} +",
        shell_quote(path)
    )
}

pub(crate) fn read_range_command(path: &str, offset: u64, len: u32) -> String {
    format!(
        "dd if={} bs=65536 iflag=skip_bytes,count_bytes skip={offset} count={len} status=none",
        shell_quote(path)
    )
}

pub(crate) fn map_adb(e: RustADBError) -> FsError {
    match e {
        RustADBError::ADBRequestFailed(message) => classify_stderr(&message),
        RustADBError::IOError(_) | RustADBError::UsbError(_) => FsError::Disconnected,
        other => FsError::Other(other.to_string()),
    }
}

struct ShellOutput {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    code: Option<u8>,
}

pub struct AdbFs {
    device: Arc<ADBUSBDevice>,
}

impl AdbFs {
    pub fn new(device: ADBUSBDevice) -> Self {
        Self {
            device: Arc::new(device),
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

    async fn shell(&self, command: String) -> FsResult<ShellOutput> {
        self.blocking(move |device| {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = device
                .shell_command(&command, Some(&mut stdout), Some(&mut stderr))
                .map_err(map_adb)?;
            Ok(ShellOutput {
                stdout,
                stderr,
                code,
            })
        })
        .await
    }

    async fn run(&self, command: String) -> FsResult<Vec<u8>> {
        let out = self.shell(command).await?;
        let failed = match out.code {
            Some(code) => code != 0,
            None => !out.stderr.is_empty(),
        };
        if failed {
            return Err(classify_stderr(&String::from_utf8_lossy(&out.stderr)));
        }
        Ok(out.stdout)
    }

    pub async fn model(&self) -> FsResult<String> {
        let out = self.run("getprop ro.product.model".to_string()).await?;
        Ok(String::from_utf8_lossy(&out).trim().to_string())
    }
}

#[async_trait]
impl DeviceFs for AdbFs {
    async fn list(&self, path: &str) -> FsResult<Vec<Entry>> {
        let out = self.run(list_command(path)).await?;
        Ok(parse_stat_output(&String::from_utf8_lossy(&out)))
    }

    async fn stat(&self, path: &str) -> FsResult<Entry> {
        let out = self
            .run(format!("stat -c '%f %s %Y %n' {}", shell_quote(path)))
            .await?;
        parse_stat_output(&String::from_utf8_lossy(&out))
            .into_iter()
            .next()
            .ok_or(FsError::NotFound)
    }

    async fn read_range(&self, path: &str, offset: u64, len: u32) -> FsResult<Vec<u8>> {
        self.run(read_range_command(path, offset, len)).await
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
        let (src, path) = (src.to_path_buf(), path.to_string());
        self.blocking(move |device| {
            let mut input = File::open(&src)?;
            device.push(&mut input, &path).map_err(map_adb)
        })
        .await
    }

    async fn mkdir(&self, path: &str) -> FsResult<()> {
        self.run(format!("mkdir {}", shell_quote(path)))
            .await
            .map(|_| ())
    }

    async fn remove_file(&self, path: &str) -> FsResult<()> {
        self.run(format!("rm {}", shell_quote(path)))
            .await
            .map(|_| ())
    }

    async fn remove_dir(&self, path: &str) -> FsResult<()> {
        self.run(format!("rmdir {}", shell_quote(path)))
            .await
            .map(|_| ())
    }

    async fn rename(&self, from: &str, to: &str) -> FsResult<()> {
        self.run(format!("mv -f {} {}", shell_quote(from), shell_quote(to)))
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
#[path = "adb_tests.rs"]
mod tests;
