use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

const PKCS8_HEADER: &str = "-----BEGIN PRIVATE KEY-----";

static KEY_LOCK: Mutex<()> = Mutex::new(());

fn is_pkcs8_pem(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|s| s.contains(PKCS8_HEADER))
}

fn generate(own: &Path, app_dir: &Path) -> io::Result<()> {
    let output = Command::new("/usr/bin/openssl")
        .args([
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
        ])
        .output()?;
    if !output.status.success() || !String::from_utf8_lossy(&output.stdout).contains(PKCS8_HEADER) {
        return Err(io::Error::other("openssl genpkey failed"));
    }
    let tmp = app_dir.join(format!("adbkey.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&output.stdout)?;
        file.sync_all()?;
        std::fs::rename(&tmp, own)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

pub fn resolve_adb_key(home: Option<&Path>, app_dir: &Path) -> io::Result<PathBuf> {
    let _guard = KEY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(home) = home {
        let shared = home.join(".android/adbkey");
        if is_pkcs8_pem(&shared) {
            return Ok(shared);
        }
    }
    let own = app_dir.join("adbkey");
    if !is_pkcs8_pem(&own) {
        std::fs::create_dir_all(app_dir)?;
        generate(&own, app_dir)?;
    }
    Ok(own)
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
