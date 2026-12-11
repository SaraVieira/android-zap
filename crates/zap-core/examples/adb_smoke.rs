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
    verify_ranges(&fs).await?;
    Ok(())
}

async fn verify_ranges(fs: &AdbFs) -> Result<(), Box<dyn std::error::Error>> {
    let downloads = fs.list("/sdcard/Download").await?;
    let Some(file) = downloads
        .iter()
        .find(|e| e.kind == EntryKind::File && e.size > 200 * 1024)
    else {
        println!("No file over 200 KB in Download, skipping range checks");
        return Ok(());
    };
    let path = format!("/sdcard/Download/{}", file.name);
    let size = file.size;
    println!("Range check file size: {size}");
    let local = std::env::temp_dir().join("zap-smoke-range.bin");
    fs.pull_to(&path, &local, Arc::new(Transfer::default()))
        .await?;
    let full = std::fs::read(&local)?;
    std::fs::remove_file(&local)?;
    println!("Pulled size matches listing: {}", full.len() as u64 == size);
    let ranges: [(u64, u32); 5] = [
        (0, 16),
        (1, 3),
        (65536, 65536),
        (100001, 777),
        (size - 10, 100),
    ];
    for forced in [false, true] {
        if forced {
            fs.force_block_reads();
        }
        let mut all = true;
        for (offset, len) in ranges {
            let got = fs.read_range(&path, offset, len).await?;
            let start = offset as usize;
            let end = (start + len as usize).min(full.len());
            let ok = got == full[start..end];
            all &= ok;
            println!(
                "  offset {offset} len {len}: got {} bytes, match {ok}",
                got.len()
            );
        }
        println!("Range reads (forced blocks: {forced}) all match: {all}");
    }
    Ok(())
}
