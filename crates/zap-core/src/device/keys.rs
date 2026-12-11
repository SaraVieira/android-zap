use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub fn resolve_adb_key(home: Option<&Path>, app_dir: &Path) -> io::Result<PathBuf> {
    if let Some(home) = home {
        let shared = home.join(".android/adbkey");
        if shared.exists() {
            return Ok(shared);
        }
    }
    let own = app_dir.join("adbkey");
    if !own.exists() {
        std::fs::create_dir_all(app_dir)?;
        let status = std::process::Command::new("/usr/bin/openssl")
            .args([
                "genpkey",
                "-algorithm",
                "RSA",
                "-pkeyopt",
                "rsa_keygen_bits:2048",
                "-out",
            ])
            .arg(&own)
            .status()?;
        if !status.success() {
            return Err(io::Error::other("openssl genpkey failed"));
        }
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(own)
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
