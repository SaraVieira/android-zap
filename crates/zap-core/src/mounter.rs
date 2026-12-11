use crate::vfs::{Flusher, ZapFs};
use nfsserve::tcp::{NFSTcp, NFSTcpListener};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use tokio::process::Command;
use tokio::task::JoinHandle;

const MOUNT_OPTIONS: &str = "nolocks,locallocks,vers=3,tcp,soft,intr,timeo=300,retrans=2,rsize=1048576,wsize=1048576,actimeo=5";

#[derive(Debug, thiserror::Error)]
pub enum MountError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("mount_nfs failed: {0}")]
    MountFailed(String),
}

pub fn sanitize_volume_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == ':' || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Android".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn is_mount_point(path: &Path) -> bool {
    match (
        std::fs::metadata(path),
        path.parent().map(std::fs::metadata),
    ) {
        (Ok(own), Some(Ok(parent))) => own.dev() != parent.dev(),
        _ => false,
    }
}

async fn force_unmount(path: &Path) {
    let _ = Command::new("/sbin/umount")
        .arg("-f")
        .arg(path)
        .output()
        .await;
}

pub struct Mounter {
    base: PathBuf,
}

pub struct MountHandle {
    pub volume_name: String,
    pub mount_point: PathBuf,
    pub fs: ZapFs,
    server: JoinHandle<()>,
    flusher: Flusher,
}

impl Mounter {
    pub fn new(base: PathBuf) -> Self {
        Self { base }
    }

    pub async fn cleanup_stale(&self) {
        let Ok(mut dir) = tokio::fs::read_dir(&self.base).await else {
            return;
        };
        while let Ok(Some(entry)) = dir.next_entry().await {
            let path = entry.path();
            if is_mount_point(&path) {
                force_unmount(&path).await;
            }
            let _ = tokio::fs::remove_dir(&path).await;
        }
    }

    pub async fn mount(&self, volume_name: &str, fs: ZapFs) -> Result<MountHandle, MountError> {
        let mut listener = NFSTcpListener::bind("127.0.0.1:0", fs.clone()).await?;
        listener.with_export_name(volume_name);
        let port = listener.get_listen_port();
        let server = tokio::spawn(async move {
            let _ = listener.handle_forever().await;
        });
        let mount_point = self.base.join(volume_name);
        if is_mount_point(&mount_point) {
            force_unmount(&mount_point).await;
        }
        tokio::fs::create_dir_all(&mount_point).await?;
        let output = Command::new("/sbin/mount_nfs")
            .arg("-o")
            .arg(format!("{MOUNT_OPTIONS},port={port},mountport={port}"))
            .arg(format!("127.0.0.1:/{volume_name}"))
            .arg(&mount_point)
            .output()
            .await?;
        if !output.status.success() {
            server.abort();
            let _ = tokio::fs::remove_dir(&mount_point).await;
            return Err(MountError::MountFailed(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        let flusher = fs.spawn_flusher();
        Ok(MountHandle {
            volume_name: volume_name.to_string(),
            mount_point,
            fs,
            server,
            flusher,
        })
    }
}

impl MountHandle {
    pub async fn unmount(self, force: bool) -> Vec<String> {
        if force {
            self.flusher.abort();
            force_unmount(&self.mount_point).await;
        } else {
            let ok = Command::new("/sbin/umount")
                .arg(&self.mount_point)
                .output()
                .await
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !ok {
                force_unmount(&self.mount_point).await;
            }
            self.flusher.stop().await;
            self.fs.flush_all().await;
        }
        let lost = self.fs.pending_names();
        self.server.abort();
        let _ = tokio::fs::remove_dir(&self.mount_point).await;
        self.fs.clear_cache();
        lost
    }
}

#[cfg(test)]
#[path = "mounter_tests.rs"]
mod tests;
