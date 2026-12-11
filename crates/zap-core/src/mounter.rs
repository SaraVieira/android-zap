use crate::vfs::{Flusher, ZapFs};
use nfsserve::tcp::{NFSTcp, NFSTcpListener};
use std::ffi::CStr;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::process::Command;
use tokio::task::JoinHandle;

const MOUNT_OPTIONS: &str = "locallocks,vers=3,tcp,soft,intr,timeo=300,retrans=2,deadtimeout=60,rsize=1048576,wsize=1048576,actimeo=5";
const MAX_NAME_BYTES: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum MountError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("mount_nfs failed: {0}")]
    MountFailed(String),
    #[error("invalid volume name: {0:?}")]
    InvalidName(String),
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
    let mut result = cleaned.trim().trim_start_matches('.').trim().to_string();
    if result.len() > MAX_NAME_BYTES {
        let mut end = MAX_NAME_BYTES;
        while !result.is_char_boundary(end) {
            end -= 1;
        }
        result.truncate(end);
        result = result.trim().to_string();
    }
    if result.is_empty() {
        "Android".to_string()
    } else {
        result
    }
}

pub fn valid_volume_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(part)), None) if part == name
    )
}

pub fn mount_points() -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if count <= 0 {
        return Vec::new();
    }
    let mut entries: Vec<libc::statfs> = Vec::with_capacity(count as usize);
    let size = (count as usize * std::mem::size_of::<libc::statfs>()) as libc::c_int;
    let filled = unsafe { libc::getfsstat(entries.as_mut_ptr(), size, libc::MNT_NOWAIT) };
    if filled <= 0 {
        return Vec::new();
    }
    unsafe { entries.set_len((filled as usize).min(count as usize)) };
    entries
        .iter()
        .map(|entry| {
            let name = unsafe { CStr::from_ptr(entry.f_mntonname.as_ptr()) };
            PathBuf::from(std::ffi::OsStr::from_bytes(name.to_bytes()))
        })
        .collect()
}

fn resolve_parent(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => match std::fs::canonicalize(parent) {
            Ok(parent) => parent.join(name),
            Err(_) => path.to_path_buf(),
        },
        _ => path.to_path_buf(),
    }
}

pub fn mounted_at(path: &Path) -> bool {
    let wanted = resolve_parent(path);
    mount_points().contains(&wanted)
}

pub fn mounts_under(base: &Path) -> Vec<PathBuf> {
    let base = std::fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
    mount_points()
        .into_iter()
        .filter(|mount| *mount != base && mount.starts_with(&base))
        .collect()
}

async fn force_unmount(path: &Path) -> bool {
    match Command::new("/sbin/umount")
        .arg("-f")
        .arg(path)
        .output()
        .await
    {
        Ok(output) if !output.status.success() => {
            tracing::warn!(
                "umount -f {} failed: {}",
                path.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Err(err) => tracing::warn!("umount -f {} failed: {err}", path.display()),
        _ => {}
    }
    !mounted_at(path)
}

struct AbortOnDrop(Option<JoinHandle<()>>);

impl AbortOnDrop {
    fn take(&mut self) -> JoinHandle<()> {
        self.0.take().expect("server handle already taken")
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

pub struct Mounter {
    base: PathBuf,
    rescue_base: PathBuf,
}

pub struct MountHandle {
    pub mount_point: PathBuf,
    pub fs: ZapFs,
    pub rescue_root: PathBuf,
    server: JoinHandle<()>,
    flusher: Flusher,
}

pub struct Unmounted {
    pub lost: Vec<String>,
    pub rescued_to: Option<PathBuf>,
}

impl Mounter {
    pub fn new(base: PathBuf, rescue_base: PathBuf) -> Self {
        Self { base, rescue_base }
    }

    async fn canonical_base(&self) -> std::io::Result<PathBuf> {
        tokio::fs::create_dir_all(&self.base).await?;
        tokio::fs::canonicalize(&self.base).await
    }

    pub async fn cleanup_stale(&self) {
        let Ok(base) = self.canonical_base().await else {
            return;
        };
        for mount in mounts_under(&base) {
            force_unmount(&mount).await;
        }
        let still_mounted = mounts_under(&base);
        let Ok(mut dir) = tokio::fs::read_dir(&base).await else {
            return;
        };
        while let Ok(Some(entry)) = dir.next_entry().await {
            let path = entry.path();
            if still_mounted.contains(&path) {
                continue;
            }
            if let Ok(meta) = tokio::fs::symlink_metadata(&path).await
                && meta.is_dir()
            {
                let _ = tokio::fs::remove_dir(&path).await;
            }
        }
    }

    pub async fn mount(&self, volume_name: &str, fs: ZapFs) -> Result<MountHandle, MountError> {
        if !valid_volume_name(volume_name) {
            return Err(MountError::InvalidName(volume_name.to_string()));
        }
        let mount_point = self.canonical_base().await?.join(volume_name);
        if mounted_at(&mount_point) && !force_unmount(&mount_point).await {
            return Err(MountError::MountFailed(format!(
                "still mounted at {}",
                mount_point.display()
            )));
        }
        tokio::fs::create_dir_all(&mount_point).await?;
        let mut listener = match NFSTcpListener::bind("127.0.0.1:0", fs.clone()).await {
            Ok(listener) => listener,
            Err(err) => {
                let _ = tokio::fs::remove_dir(&mount_point).await;
                return Err(err.into());
            }
        };
        listener.with_export_name(volume_name);
        let port = listener.get_listen_port();
        let mut server = AbortOnDrop(Some(tokio::spawn(async move {
            let _ = listener.handle_forever().await;
        })));
        let output = Command::new("/sbin/mount_nfs")
            .arg("-o")
            .arg(format!("{MOUNT_OPTIONS},port={port},mountport={port}"))
            .arg(format!("127.0.0.1:/{volume_name}"))
            .arg(&mount_point)
            .output()
            .await;
        let output = match output {
            Ok(output) => output,
            Err(err) => {
                let _ = tokio::fs::remove_dir(&mount_point).await;
                return Err(err.into());
            }
        };
        if !output.status.success() {
            let _ = tokio::fs::remove_dir(&mount_point).await;
            return Err(MountError::MountFailed(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        let flusher = fs.spawn_flusher();
        let rescue_root = self.rescue_base.join(volume_name);
        Ok(MountHandle {
            mount_point,
            fs,
            rescue_root,
            server: server.take(),
            flusher,
        })
    }
}

impl MountHandle {
    pub async fn unmount(self, force: bool) -> Result<Unmounted, (MountHandle, String)> {
        self.unmount_with(force, None).await
    }

    pub async fn unmount_within(
        self,
        flush_deadline: Duration,
    ) -> Result<Unmounted, (MountHandle, String)> {
        self.unmount_with(false, Some(flush_deadline)).await
    }

    async fn unmount_with(
        mut self,
        force: bool,
        flush_deadline: Option<Duration>,
    ) -> Result<Unmounted, (MountHandle, String)> {
        if force {
            self.flusher.abort();
            force_unmount(&self.mount_point).await;
        } else {
            let output = Command::new("/sbin/umount")
                .arg(&self.mount_point)
                .output()
                .await;
            let failure = match output {
                Ok(o) if o.status.success() => None,
                Ok(o) => {
                    let text = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    Some(if text.is_empty() {
                        "in use".to_string()
                    } else {
                        text
                    })
                }
                Err(err) => Some(err.to_string()),
            };
            if let Some(reason) = failure {
                return Err((self, reason));
            }
            let (fs, flusher) = (&self.fs, &mut self.flusher);
            let flush = async {
                fs.flush_all().await;
                flusher.stop().await;
            };
            match flush_deadline {
                None => flush.await,
                Some(deadline) => {
                    if tokio::time::timeout(deadline, flush).await.is_err() {
                        tracing::warn!(
                            "flushing {} timed out; rescuing pending uploads",
                            self.mount_point.display()
                        );
                        self.flusher.abort();
                    }
                }
            }
        }
        let lost = self.fs.pending_names();
        let mut rescued_to = None;
        let mut rescue_failed = false;
        if !lost.is_empty() {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let dest = self.rescue_root.join(stamp.to_string());
            let fs = self.fs.clone();
            let target = dest.clone();
            match tokio::task::spawn_blocking(move || fs.rescue_pending(&target)).await {
                Ok(Ok((_, 0))) => rescued_to = Some(dest),
                Ok(Ok((_, _))) => {
                    rescue_failed = true;
                    rescued_to = Some(dest);
                }
                Ok(Err(err)) => {
                    rescue_failed = true;
                    tracing::warn!("rescuing pending uploads failed: {err}");
                }
                Err(err) => {
                    rescue_failed = true;
                    tracing::warn!("rescuing pending uploads failed: {err}");
                }
            }
        }
        self.server.abort();
        if mounted_at(&self.mount_point) {
            tracing::warn!(
                "{} is still mounted after unmount",
                self.mount_point.display()
            );
        } else {
            let _ = tokio::fs::remove_dir(&self.mount_point).await;
            if rescue_failed {
                tracing::warn!("keeping the cache because the rescue copy was incomplete");
            } else {
                let fs = self.fs.clone();
                let _ = tokio::task::spawn_blocking(move || fs.clear_cache()).await;
            }
        }
        Ok(Unmounted { lost, rescued_to })
    }
}

#[cfg(test)]
#[path = "mounter_tests.rs"]
mod tests;
