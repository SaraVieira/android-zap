pub mod keys;
pub mod names;
pub mod usb;

use crate::config::Config;
use crate::mounter::{MountHandle, Mounter, Unmounted, sanitize_volume_name};
use crate::transport::DeviceFs;
use crate::transport::adb::AdbFs;
use crate::vfs::{ScanDebounce, ZapFs, ZapFsOptions};
use adb_client::RustADBError;
use adb_client::usb::{ADBUSBDevice, USBTransport};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, mpsc, watch};
use tokio::task::JoinSet;
use usb::UsbKind;

const DEVICE_ROOT: &str = "/sdcard";
const SCAN_INTERVAL: Duration = Duration::from_secs(1);
const AUTH_HINT_DELAY: Duration = Duration::from_millis(1500);
const FALLBACK_NAME: &str = "Android phone";
const AUTH_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
const SHUTDOWN_FLUSH_DEADLINE: Duration = Duration::from_secs(8);
const SHUTDOWN_TEARDOWN_DEADLINE: Duration = Duration::from_secs(5);
const SHUTTING_DOWN: &str = "Shutting down";
const DEVICE_BUSY: &str = "Device is busy";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DeviceState {
    Connecting,
    AwaitingAuth,
    NeedsDebugging,
    Busy,
    Ready,
    Mounted {
        mount_point: String,
        uploading: usize,
    },
    Ejecting,
    Error {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStatus {
    pub id: String,
    pub name: String,
    pub state: DeviceState,
}

#[derive(Clone, Debug)]
pub enum Notice {
    Mounted {
        mount_point: PathBuf,
    },
    UploadsLost {
        name: String,
        files: Vec<String>,
        saved_to: Option<PathBuf>,
    },
    NeedsDebugging,
}

pub struct ManagerPaths {
    pub app_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub mount_base: PathBuf,
}

struct Slot {
    kind: UsbKind,
    name: String,
    state: DeviceState,
    fs: Option<Arc<AdbFs>>,
    mount: Option<MountHandle>,
    retry_at: Option<Instant>,
    busy: bool,
    generation: u64,
    auth_attempts: u32,
    auth_stalled: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Gate {
    AlreadyMounted,
    Busy,
    Proceed,
}

fn mount_gate(has_mount: bool, busy: bool) -> Gate {
    if has_mount {
        Gate::AlreadyMounted
    } else if busy {
        Gate::Busy
    } else {
        Gate::Proceed
    }
}

#[derive(Debug, PartialEq, Eq)]
enum EjectGate<T> {
    NotMounted,
    Busy,
    Proceed(T),
}

fn eject_gate<T>(mount: &mut Option<T>, busy: bool) -> EjectGate<T> {
    if busy {
        return EjectGate::Busy;
    }
    match mount.take() {
        Some(handle) => EjectGate::Proceed(handle),
        None => EjectGate::NotMounted,
    }
}

fn auth_retry_delay(attempt: u32) -> Option<Duration> {
    AUTH_RETRY_DELAYS.get(attempt as usize).copied()
}

fn taken_names(
    active: impl IntoIterator<Item = String>,
    tearing_down: &HashSet<String>,
) -> Vec<String> {
    active
        .into_iter()
        .chain(tearing_down.iter().cloned())
        .collect()
}

fn slot_mut<'a>(
    slots: &'a mut HashMap<String, Slot>,
    key: &str,
    generation: u64,
) -> Option<&'a mut Slot> {
    slots.get_mut(key).filter(|s| s.generation == generation)
}

fn report_lost(notices: &mpsc::UnboundedSender<Notice>, name: String, done: &Unmounted) {
    if !done.lost.is_empty() {
        let _ = notices.send(Notice::UploadsLost {
            name,
            files: done.lost.clone(),
            saved_to: done.rescued_to.clone(),
        });
    }
}

#[derive(Clone)]
pub struct DeviceManager {
    slots: Arc<Mutex<HashMap<String, Slot>>>,
    status_tx: Arc<watch::Sender<Vec<DeviceStatus>>>,
    notice_tx: mpsc::UnboundedSender<Notice>,
    mounter: Arc<Mounter>,
    paths: Arc<ManagerPaths>,
    config: Arc<RwLock<Config>>,
    generations: Arc<AtomicU64>,
    shutting_down: Arc<AtomicBool>,
    tearing_down: Arc<std::sync::Mutex<HashSet<String>>>,
    teardowns: Arc<Mutex<JoinSet<()>>>,
}

impl DeviceManager {
    pub fn new(paths: ManagerPaths) -> (Self, mpsc::UnboundedReceiver<Notice>) {
        let config = Config::load(&paths.app_dir.join("config.json"));
        let (status_tx, _) = watch::channel(Vec::new());
        let (notice_tx, notice_rx) = mpsc::unbounded_channel();
        let manager = Self {
            slots: Arc::new(Mutex::new(HashMap::new())),
            status_tx: Arc::new(status_tx),
            notice_tx,
            mounter: Arc::new(Mounter::new(
                paths.mount_base.clone(),
                paths.app_dir.join("Unsent"),
            )),
            paths: Arc::new(paths),
            config: Arc::new(RwLock::new(config)),
            generations: Arc::new(AtomicU64::new(0)),
            shutting_down: Arc::new(AtomicBool::new(false)),
            tearing_down: Arc::new(std::sync::Mutex::new(HashSet::new())),
            teardowns: Arc::new(Mutex::new(JoinSet::new())),
        };
        (manager, notice_rx)
    }

    pub fn subscribe(&self) -> watch::Receiver<Vec<DeviceStatus>> {
        self.status_tx.subscribe()
    }

    pub fn statuses(&self) -> Vec<DeviceStatus> {
        self.status_tx.borrow().clone()
    }

    pub fn config(&self) -> Config {
        self.config.read().unwrap().clone()
    }

    pub fn set_config(&self, config: Config) -> std::io::Result<()> {
        config.save(&self.paths.app_dir.join("config.json"))?;
        *self.config.write().unwrap() = config;
        Ok(())
    }

    pub async fn mount_point(&self, id: &str) -> Option<PathBuf> {
        let slots = self.slots.lock().await;
        slots
            .get(id)
            .and_then(|s| s.mount.as_ref())
            .map(|m| m.mount_point.clone())
    }

    pub async fn run(self) {
        self.mounter.cleanup_stale().await;
        let context = match rusb::Context::new() {
            Ok(context) => context,
            Err(e) => {
                tracing::error!(error = %e, "libusb is unavailable");
                return;
            }
        };
        loop {
            self.tick(&context).await;
            tokio::time::sleep(SCAN_INTERVAL).await;
        }
    }

    fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    async fn tick(&self, context: &rusb::Context) {
        if self.is_shutting_down() {
            return;
        }
        let known: HashSet<String> = self.slots.lock().await.keys().cloned().collect();
        let scan_context = context.clone();
        let found =
            match tokio::task::spawn_blocking(move || usb::scan(&scan_context, &known)).await {
                Ok(Some(found)) => found,
                _ => return,
            };
        let mut slots = self.slots.lock().await;
        let present: HashSet<String> = found.iter().map(|c| c.key.clone()).collect();
        let gone: Vec<String> = slots
            .keys()
            .filter(|k| !present.contains(*k))
            .cloned()
            .collect();
        for key in gone {
            if let Some(slot) = slots.remove(&key) {
                self.release(slot).await;
            }
        }
        let now = Instant::now();
        for candidate in found {
            if slots
                .get(&candidate.key)
                .is_some_and(|s| s.kind != candidate.kind)
                && let Some(slot) = slots.remove(&candidate.key)
            {
                self.release(slot).await;
            }
            match slots.get_mut(&candidate.key) {
                None => {
                    let state = match candidate.kind {
                        UsbKind::Adb => DeviceState::Connecting,
                        UsbKind::NeedsDebugging => DeviceState::NeedsDebugging,
                    };
                    let name = candidate
                        .product
                        .clone()
                        .unwrap_or_else(|| FALLBACK_NAME.to_string());
                    let slot = Slot {
                        kind: candidate.kind,
                        name,
                        state,
                        fs: None,
                        mount: None,
                        retry_at: None,
                        busy: false,
                        generation: self.generations.fetch_add(1, Ordering::SeqCst),
                        auth_attempts: 0,
                        auth_stalled: false,
                    };
                    let generation = slot.generation;
                    slots.insert(candidate.key.clone(), slot);
                    match candidate.kind {
                        UsbKind::Adb => {
                            self.spawn_connect(candidate.key, generation, candidate.device)
                        }
                        UsbKind::NeedsDebugging => {
                            let _ = self.notice_tx.send(Notice::NeedsDebugging);
                        }
                    }
                }
                Some(slot) => {
                    if slot.kind == UsbKind::Adb && slot.retry_at.is_some_and(|t| t <= now) {
                        slot.retry_at = None;
                        if slot.state != DeviceState::AwaitingAuth {
                            slot.state = DeviceState::Connecting;
                        }
                        self.spawn_connect(candidate.key, slot.generation, candidate.device);
                    }
                }
            }
        }
        for slot in slots.values_mut() {
            if let (Some(mount), DeviceState::Mounted { uploading, .. }) =
                (&slot.mount, &mut slot.state)
            {
                *uploading = mount.fs.pending_uploads();
            }
        }
        self.publish(&slots);
    }

    async fn release(&self, slot: Slot) {
        if let Some(mount) = slot.mount {
            self.spawn_teardown(slot.name, mount).await;
        }
    }

    async fn spawn_teardown(&self, name: String, handle: MountHandle) {
        self.tearing_down.lock().unwrap().insert(name.clone());
        let tearing_down = self.tearing_down.clone();
        let notices = self.notice_tx.clone();
        let mut teardowns = self.teardowns.lock().await;
        while teardowns.try_join_next().is_some() {}
        teardowns.spawn(async move {
            if let Ok(done) = handle.unmount(true).await {
                report_lost(&notices, name.clone(), &done);
            }
            tearing_down.lock().unwrap().remove(&name);
        });
    }

    fn spawn_connect(&self, key: String, generation: u64, device: rusb::Device<rusb::Context>) {
        let me = self.clone();
        tokio::spawn(async move { me.connect(key, generation, device).await });
    }

    async fn connect(&self, key: String, generation: u64, device: rusb::Device<rusb::Context>) {
        let app_dir = self.paths.app_dir.clone();
        let resolved = tokio::task::spawn_blocking(move || {
            keys::resolve_adb_key(std::env::home_dir().as_deref(), &app_dir)
        })
        .await
        .map_err(std::io::Error::other)
        .and_then(|r| r);
        let key_path = match resolved {
            Ok(path) => path,
            Err(e) => {
                let message = format!("Could not create ADB key: {e}");
                return self
                    .set_state(&key, generation, DeviceState::Error { message }, None)
                    .await;
            }
        };
        let hint = {
            let me = self.clone();
            let key = key.clone();
            tokio::spawn(async move {
                tokio::time::sleep(AUTH_HINT_DELAY).await;
                me.replace_state(
                    &key,
                    generation,
                    &DeviceState::Connecting,
                    DeviceState::AwaitingAuth,
                )
                .await;
            })
        };
        let result = tokio::task::spawn_blocking(move || {
            ADBUSBDevice::new_from_transport(USBTransport::new_from_device(device), Some(key_path))
        })
        .await;
        hint.abort();
        match result {
            Ok(Ok(device)) => {
                self.on_connected(&key, generation, AdbFs::new(device))
                    .await
            }
            Ok(Err(RustADBError::DeviceBusy)) => {
                self.set_state(
                    &key,
                    generation,
                    DeviceState::Busy,
                    Some(Duration::from_secs(5)),
                )
                .await
            }
            Ok(Err(RustADBError::UsbError(rusb::Error::Timeout))) => {
                self.auth_timed_out(&key, generation).await
            }
            Ok(Err(e)) => {
                let message = e.to_string();
                self.set_state(
                    &key,
                    generation,
                    DeviceState::Error { message },
                    Some(Duration::from_secs(5)),
                )
                .await
            }
            Err(e) => {
                let message = e.to_string();
                self.set_state(
                    &key,
                    generation,
                    DeviceState::Error { message },
                    Some(Duration::from_secs(5)),
                )
                .await
            }
        }
    }

    async fn auth_timed_out(&self, key: &str, generation: u64) {
        let mut slots = self.slots.lock().await;
        if let Some(slot) = slot_mut(&mut slots, key, generation) {
            let delay = auth_retry_delay(slot.auth_attempts);
            slot.auth_attempts = slot.auth_attempts.saturating_add(1);
            slot.auth_stalled = delay.is_none();
            slot.state = DeviceState::AwaitingAuth;
            slot.retry_at = delay.map(|d| Instant::now() + d);
        }
        self.publish(&slots);
    }

    async fn on_connected(&self, key: &str, generation: u64, fs: AdbFs) {
        let model = match fs.model().await {
            Ok(model) => model,
            Err(crate::transport::FsError::Disconnected) => {
                return self
                    .set_state(
                        key,
                        generation,
                        DeviceState::Connecting,
                        Some(Duration::from_secs(2)),
                    )
                    .await;
            }
            Err(_) => String::new(),
        };
        {
            let mut slots = self.slots.lock().await;
            let active: Vec<String> = slots
                .iter()
                .filter(|(k, s)| k.as_str() != key && s.fs.is_some())
                .map(|(_, s)| s.name.clone())
                .collect();
            let taken = taken_names(active, &self.tearing_down.lock().unwrap());
            let Some(slot) = slot_mut(&mut slots, key, generation) else {
                return;
            };
            let base = if model.is_empty() {
                slot.name.clone()
            } else {
                model
            };
            slot.name = names::unique_name(&sanitize_volume_name(&base), &taken);
            slot.fs = Some(Arc::new(fs));
            slot.state = DeviceState::Ready;
            slot.auth_attempts = 0;
            slot.auth_stalled = false;
            self.publish(&slots);
        }
        if self.config().auto_mount {
            let _ = self.mount(key).await;
        }
    }

    pub async fn mount(&self, id: &str) -> Result<(), String> {
        if self.is_shutting_down() {
            return Err(SHUTTING_DOWN.to_string());
        }
        let (name, fs) = {
            let mut slots = self.slots.lock().await;
            let slot = slots.get_mut(id).ok_or("Unknown device")?;
            match mount_gate(slot.mount.is_some(), slot.busy) {
                Gate::AlreadyMounted => return Ok(()),
                Gate::Busy => return Err(DEVICE_BUSY.to_string()),
                Gate::Proceed => {}
            }
            let Some(fs) = slot.fs.clone() else {
                if slot.auth_stalled {
                    slot.auth_stalled = false;
                    slot.auth_attempts = 0;
                    slot.retry_at = Some(Instant::now());
                }
                return Err("Device is not connected".to_string());
            };
            slot.busy = true;
            (slot.name.clone(), fs)
        };
        let device_fs: Arc<dyn DeviceFs> = fs;
        let options = ZapFsOptions {
            root: DEVICE_ROOT.to_string(),
            cache_dir: self.paths.cache_dir.join(&name),
            writeback_delay: Duration::from_secs(1),
            listing_ttl: Duration::from_secs(5),
            scan_debounce: ScanDebounce::default(),
        };
        let result = match ZapFs::new(device_fs, options) {
            Ok(zap) => self
                .mounter
                .mount(&name, zap)
                .await
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let mut slots = self.slots.lock().await;
        if let Some(slot) = slots.get_mut(id) {
            slot.busy = false;
        }
        let result = match result {
            Ok(handle) if self.is_shutting_down() => {
                self.spawn_teardown(name.clone(), handle).await;
                Err(SHUTTING_DOWN.to_string())
            }
            other => other,
        };
        let outcome = match (slots.get_mut(id), result) {
            (Some(slot), Ok(handle)) => {
                let mount_point = handle.mount_point.clone();
                slot.state = DeviceState::Mounted {
                    mount_point: mount_point.display().to_string(),
                    uploading: 0,
                };
                slot.mount = Some(handle);
                let _ = self.notice_tx.send(Notice::Mounted { mount_point });
                Ok(())
            }
            (None, Ok(handle)) => {
                self.spawn_teardown(name, handle).await;
                Err("Device was unplugged".to_string())
            }
            (Some(slot), Err(message)) => {
                slot.state = DeviceState::Error {
                    message: message.clone(),
                };
                Err(message)
            }
            (None, Err(message)) => Err(message),
        };
        self.publish(&slots);
        outcome
    }

    pub async fn eject(&self, id: &str) -> Result<Vec<String>, String> {
        let (handle, previous, name) = {
            let mut slots = self.slots.lock().await;
            let Some(slot) = slots.get_mut(id) else {
                return Ok(Vec::new());
            };
            let handle = match eject_gate(&mut slot.mount, slot.busy) {
                EjectGate::NotMounted => return Ok(Vec::new()),
                EjectGate::Busy => return Err(DEVICE_BUSY.to_string()),
                EjectGate::Proceed(handle) => handle,
            };
            slot.busy = true;
            let previous = std::mem::replace(&mut slot.state, DeviceState::Ejecting);
            let name = slot.name.clone();
            self.publish(&slots);
            (handle, previous, name)
        };
        let result = handle.unmount(false).await;
        let mut slots = self.slots.lock().await;
        if let Some(slot) = slots.get_mut(id) {
            slot.busy = false;
        }
        let outcome = match result {
            Ok(done) => {
                if let Some(slot) = slots.get_mut(id) {
                    slot.state = DeviceState::Ready;
                }
                report_lost(&self.notice_tx, name, &done);
                Ok(done.lost)
            }
            Err((handle, reason)) => {
                match slots.get_mut(id) {
                    Some(slot) => {
                        slot.mount = Some(handle);
                        slot.state = previous;
                    }
                    None => self.spawn_teardown(name.clone(), handle).await,
                }
                Err(format!(
                    "{name} is in use ({reason}). Close any files open on the phone and try again."
                ))
            }
        };
        self.publish(&slots);
        outcome
    }

    pub async fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let handles: Vec<(String, MountHandle)> = {
            let mut slots = self.slots.lock().await;
            slots
                .values_mut()
                .filter_map(|s| s.mount.take().map(|m| (s.name.clone(), m)))
                .collect()
        };
        let mut unmounts = JoinSet::new();
        for (name, handle) in handles {
            let notices = self.notice_tx.clone();
            unmounts.spawn(async move {
                let done = match handle.unmount_within(SHUTDOWN_FLUSH_DEADLINE).await {
                    Ok(done) => Ok(done),
                    Err((handle, _)) => handle.unmount(true).await,
                };
                if let Ok(done) = done {
                    report_lost(&notices, name, &done);
                }
            });
        }
        while unmounts.join_next().await.is_some() {}
        let mut teardowns = std::mem::take(&mut *self.teardowns.lock().await);
        let drained = async { while teardowns.join_next().await.is_some() {} };
        if tokio::time::timeout(SHUTDOWN_TEARDOWN_DEADLINE, drained)
            .await
            .is_err()
        {
            tracing::warn!("some unplugged volumes were still unmounting at shutdown");
        }
    }

    async fn set_state(
        &self,
        key: &str,
        generation: u64,
        state: DeviceState,
        retry: Option<Duration>,
    ) {
        let mut slots = self.slots.lock().await;
        if let Some(slot) = slot_mut(&mut slots, key, generation) {
            slot.state = state;
            slot.retry_at = retry.map(|d| Instant::now() + d);
        }
        self.publish(&slots);
    }

    async fn replace_state(
        &self,
        key: &str,
        generation: u64,
        expected: &DeviceState,
        state: DeviceState,
    ) {
        let mut slots = self.slots.lock().await;
        if let Some(slot) = slot_mut(&mut slots, key, generation)
            && &slot.state == expected
        {
            slot.state = state;
        }
        self.publish(&slots);
    }

    fn publish(&self, slots: &HashMap<String, Slot>) {
        let mut list: Vec<DeviceStatus> = slots
            .iter()
            .map(|(id, s)| DeviceStatus {
                id: id.clone(),
                name: s.name.clone(),
                state: s.state.clone(),
            })
            .collect();
        list.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        self.status_tx.send_if_modified(|current| {
            if *current == list {
                false
            } else {
                *current = list;
                true
            }
        });
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
