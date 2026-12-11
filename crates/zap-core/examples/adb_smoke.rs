use adb_client::usb::ADBUSBDevice;
use std::sync::Arc;
use std::time::Duration;
use zap_core::device::keys::resolve_adb_key;
use zap_core::transport::adb::AdbFs;
use zap_core::transport::{DeviceFs, EntryKind, FsError, Transfer};

const SCAN_TEST_PATH: &str = "/sdcard/Download/AndroidZAP-scan-test.png";
const SCAN_TEST_QUERY: &str = "content query --uri content://media/external/file --projection is_pending:is_download --where \"_data LIKE '%AndroidZAP-scan-test.png'\"";
const PNG_1X1: [u8; 67] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let write_test = std::env::args().any(|a| a == "--write-test");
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
    let volumes = fs.storage_volumes().await?;
    if volumes.is_empty() {
        println!("Storage volumes: none besides /sdcard");
    }
    for volume in &volumes {
        let entries = fs.list(&volume.path).await.map(|e| e.len());
        println!(
            "Storage volume: {} writable: {} entries: {entries:?}",
            volume.path, volume.writable
        );
    }
    if write_test {
        return media_scan_test(&fs).await;
    }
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

async fn media_scan_test(fs: &AdbFs) -> Result<(), Box<dyn std::error::Error>> {
    match fs.stat(SCAN_TEST_PATH).await {
        Ok(_) => {
            return Err(format!("{SCAN_TEST_PATH} already exists, refusing to touch it").into());
        }
        Err(FsError::NotFound) => {}
        Err(e) => return Err(e.into()),
    }
    let local = std::env::temp_dir().join("zap-scan-test.png");
    std::fs::write(&local, PNG_1X1)?;
    let pushed = fs.push_from(&local, SCAN_TEST_PATH).await;
    let _ = std::fs::remove_file(&local);
    pushed?;
    let paths = vec![SCAN_TEST_PATH.to_string()];
    let result = scan_round_trip(fs, &paths).await;
    if result.is_err() {
        let _ = fs.remove_file(SCAN_TEST_PATH).await;
        let _ = fs.media_scan(&paths).await;
    }
    result
}

async fn scan_round_trip(fs: &AdbFs, paths: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    fs.media_scan(paths).await?;
    println!("Pushed and scanned {SCAN_TEST_PATH}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    println!(
        "After upload: {}",
        fs.shell_output(SCAN_TEST_QUERY).await?.trim()
    );
    fs.remove_file(SCAN_TEST_PATH).await?;
    fs.media_scan(paths).await?;
    println!("Removed and scanned {SCAN_TEST_PATH}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    println!(
        "After delete: {}",
        fs.shell_output(SCAN_TEST_QUERY).await?.trim()
    );
    Ok(())
}
