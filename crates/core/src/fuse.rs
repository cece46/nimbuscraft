//! WinFsp, the file system driver that the on demand mode needs on Windows
//! (`mount.rs`). It is a kernel driver: an app cannot bundle it, and its
//! installer needs administrator rights. NimbusCraft downloads the official
//! installer, checks its SHA-256, and starts it; Windows then asks the user
//! for the rights (UAC).
//!
//! Linux (FUSE 3) and macOS (macFUSE, FUSE-T) are not installed by the app:
//! `mount::missing_fuse_hint` explains what to install.

use std::time::Duration;

use anyhow::{Context, Result, bail};

/// The official installer of WinFsp 2.2, and its SHA-256 (the digest that
/// GitHub gives for the file, checked again with sha256sum). A new version
/// needs a new URL and a new hash.
const WINFSP_URL: &str =
    "https://github.com/winfsp/winfsp/releases/download/v2.2/winfsp-2.2.26323.msi";
const WINFSP_SHA256: &str = "36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19";

/// True when the on demand mode needs WinFsp and it is not installed. Always
/// false outside Windows.
pub fn winfsp_missing() -> bool {
    cfg!(windows) && !winfsp_installed()
}

#[cfg(windows)]
fn winfsp_installed() -> bool {
    // The installer writes its folder here (a 32-bit key).
    let from_registry = windows_registry::LOCAL_MACHINE
        .open(r"SOFTWARE\WOW6432Node\WinFsp")
        .and_then(|k| k.get_string("InstallDir"))
        .ok()
        .map(std::path::PathBuf::from);
    let default =
        std::env::var_os("ProgramFiles(x86)").map(|p| std::path::PathBuf::from(p).join("WinFsp"));
    [from_registry, default].into_iter().flatten().any(|dir| {
        ["winfsp-x64.dll", "winfsp-a64.dll"]
            .iter()
            .any(|dll| dir.join("bin").join(dll).is_file())
    })
}

#[cfg(not(windows))]
fn winfsp_installed() -> bool {
    true
}

/// Downloads the WinFsp installer, checks it, and runs it. It waits until
/// the installer ends. Windows asks for administrator rights.
pub fn install_winfsp() -> Result<()> {
    if !cfg!(windows) {
        bail!("WinFsp is only for Windows");
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .into();
    let mut resp = agent
        .get(WINFSP_URL)
        .header(
            "User-Agent",
            &format!("NimbusCraft/{}", crate::update::CURRENT),
        )
        .call()
        .context("no connection to GitHub")?;
    let status = resp.status().as_u16();
    if status != 200 {
        bail!("GitHub answered with HTTP {status}");
    }
    let mut data = Vec::new();
    std::io::Read::read_to_end(
        &mut resp
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .reader(),
        &mut data,
    )?;
    if !crate::update::sha256_hex(&data).eq_ignore_ascii_case(WINFSP_SHA256) {
        bail!("the download is damaged: its SHA-256 is not correct");
    }
    let dir = std::env::temp_dir().join("nimbuscraft-winfsp");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let msi = dir.join("winfsp.msi");
    std::fs::write(&msi, &data)?;
    // msiexec asks Windows for the administrator rights (UAC). /passive
    // shows only a progress bar.
    let code = crate::rclone::command(std::path::Path::new("msiexec"))
        .arg("/i")
        .arg(&msi)
        .arg("/passive")
        .arg("/norestart")
        .status()
        .context("cannot start the Windows installer")?
        .code();
    let _ = std::fs::remove_dir_all(&dir);
    match code {
        // 3010 and 1641: installed, a restart completes it.
        Some(0) | Some(3010) | Some(1641) => Ok(()),
        Some(1602) | Some(1223) => bail!("you stopped the installation of WinFsp"),
        other => bail!(
            "the installer of WinFsp stopped with the code {}",
            other.map_or("?".into(), |c| c.to_string())
        ),
    }
}
