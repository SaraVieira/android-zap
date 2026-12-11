use adb_client::usb::ADBUSBDevice;
use std::sync::Arc;
use zap_core::device::keys::resolve_adb_key;
use zap_core::transport::adb::AdbFs;
use zap_core::transport::{DeviceFs, EntryKind, Transfer};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let home = std::env::home_dir().ok_or("no home directory")?;
    let key = resolve_adb_key(
        Some(&home),
        &home.join("Library/Application Support/dev.androidzap.app"),
    )?;
    println!(
        "Using key {}. Tap Allow on the phone if asked.",
        key.display()
    );
    let device =
        tokio::task::spawn_blocking(move || ADBUSBDevice::autodetect_with_custom_private_key(key))
            .await??;
    let fs = AdbFs::new(device);
    println!("Model: {}", fs.model().await?);
    let entries = fs.list("/sdcard").await?;
    for e in &entries {
        println!("{:?}\t{:>12}\t{}", e.kind, e.size, e.name);
    }
    if let Some(file) = entries.iter().find(|e| e.kind == EntryKind::File) {
        let path = format!("/sdcard/{}", file.name);
        let head = fs.read_range(&path, 0, 16).await?;
        println!("First bytes of {path}: {head:02x?}");
        let local = std::env::temp_dir().join("zap-smoke.bin");
        fs.pull_to(&path, &local, Arc::new(Transfer::default()))
            .await?;
        println!("Pulled {} bytes", std::fs::metadata(&local)?.len());
    }
    Ok(())
}
