//! The check for a new version of NimbusCraft.
//!
//! Only installs that no package manager updates check: a zip, an
//! installer, or a Linux tar.gz from the GitHub release page (and winget,
//! which uses the same installer). Homebrew, Scoop, Flatpak, and the AUR
//! update NimbusCraft themselves.
//!
//! The check asks the GitHub API for the latest release, at most once a
//! day. It sends no data about the user or the accounts, and NimbusCraft
//! has no server: only GitHub sees the request, as for a visit to the
//! release page.
//!
//! On Linux and Windows, NimbusCraft can also install the update itself
//! (`install`, `Settings::auto_update`): it downloads the `tar.gz` (Linux)
//! or the `zip` (Windows) of the release, checks its SHA-256 against the
//! digest that GitHub gives, and replaces the app and rclone in the install
//! folder. The new version starts at the next start of the app. Windows
//! cannot replace a running program, but it can rename it: the old files
//! become `*.old`, and `remove_old_files` deletes them at the next start.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use anyhow::{Context, Result, bail};
use serde_json::Value;

const LATEST: &str = "https://api.github.com/repos/cece46/nimbuscraft/releases/latest";

/// The version of this build, for example "0.9.0".
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// A newer release.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    /// For example "0.9.1".
    pub version: String,
    /// The release page.
    pub url: String,
    /// The package for this computer, if the release has one with a
    /// SHA-256 digest. Only Linux packages can install themselves.
    pub package: Option<Package>,
}

/// One file of a release.
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub url: String,
    /// The SHA-256 of the file, in hexadecimal.
    pub sha256: String,
}

/// The name of the package of this computer in a release, for example
/// "linux-x64". None where NimbusCraft does not install itself.
fn package_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("linux-x64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        ("windows", "x86_64") => Some("windows-x64"),
        ("windows", "aarch64") => Some("windows-arm64"),
        _ => None,
    }
}

/// The file name of the package `name` of `version` in a release.
fn package_file(version: &str, name: &str) -> String {
    let ext = if name.starts_with("windows") {
        "zip"
    } else {
        "tar.gz"
    };
    format!("NimbusCraft-{version}-{name}.{ext}")
}

/// The app and rclone in the install folder, rclone first.
fn program_files() -> [&'static str; 2] {
    if cfg!(windows) {
        ["rclone.exe", "NimbusCraft.exe"]
    } else {
        ["rclone", "nimbuscraft"]
    }
}

/// Deletes the `*.old` files that an update on Windows left in the install
/// folder. They are free once the old app and its rclone have stopped.
pub fn remove_old_files() {
    let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    else {
        return;
    };
    for name in program_files() {
        let _ = fs::remove_file(dir.join(format!("{name}.old")));
    }
}

/// True when this install must check for updates itself: no package
/// manager updates it, and it is not a development build.
pub fn wanted() -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe = exe.canonicalize().unwrap_or(exe);
    !managed(&exe, crate::flatpak::is_sandboxed())
}

/// True when a package manager installed the executable `exe`.
fn managed(exe: &Path, flatpak: bool) -> bool {
    if flatpak {
        return true;
    }
    let path = exe.to_string_lossy().replace('\\', "/").to_lowercase();
    // Scoop: ~/scoop/apps/nimbuscraft/<version>/NimbusCraft.exe.
    // AUR: /usr/lib/nimbuscraft/nimbuscraft.
    if path.contains("/scoop/apps/nimbuscraft/") || path.starts_with("/usr/lib/nimbuscraft/") {
        return true;
    }
    // Homebrew: the app is in /Applications, and the cask in the Caskroom.
    cfg!(target_os = "macos")
        && path.starts_with("/applications/nimbuscraft.app/")
        && ["/opt/homebrew", "/usr/local"]
            .iter()
            .any(|prefix| Path::new(prefix).join("Caskroom/nimbuscraft").is_dir())
}

/// The latest release, if it is newer than this build.
pub fn check() -> Result<Option<Update>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut resp = agent
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        // GitHub requires a User-Agent. It names only the app.
        .header("User-Agent", &format!("NimbusCraft/{CURRENT}"))
        .call()
        .context("no connection to GitHub")?;
    let status = resp.status().as_u16();
    if status == 404 {
        // The repository has no release yet: nothing is newer.
        return Ok(None);
    }
    if status != 200 {
        bail!("GitHub answered with HTTP {status}");
    }
    let body: Value = resp.body_mut().read_json()?;
    Ok(newer(&body, CURRENT, package_name()))
}

/// The agent for the downloads: GitHub sends the files with a redirect.
fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .build()
        .into()
}

/// The folder of this install, if NimbusCraft can replace its files:
/// the folder of the executable, with the bundled rclone, and writable.
pub fn install_dir() -> Option<PathBuf> {
    package_name()?;
    let exe = std::env::current_exe().ok()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let dir = exe.parent()?.to_path_buf();
    let probe = dir.join(".nimbuscraft-write-test");
    let writable = fs::write(&probe, b"").is_ok();
    let _ = fs::remove_file(&probe);
    (writable && program_files().iter().all(|f| dir.join(f).is_file())).then_some(dir)
}

/// True when this install can install updates itself. The answer is
/// read once, because the UI asks at each frame.
pub fn can_install() -> bool {
    static CAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CAN.get_or_init(|| wanted() && install_dir().is_some())
}

/// Downloads the package of `update`, checks its SHA-256, and replaces
/// `nimbuscraft` and `rclone` in `dir`. The running app and rclone keep
/// their old files until they stop. A failure changes nothing.
pub fn install(update: &Update, dir: &Path) -> Result<()> {
    let package = update
        .package
        .as_ref()
        .context("the release has no package for this computer")?;
    let work = dir.join(format!(".update-{}", update.version));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work)?;
    let result = (|| {
        let mut resp = agent(Duration::from_secs(600))
            .get(&package.url)
            .header("User-Agent", &format!("NimbusCraft/{CURRENT}"))
            .call()
            .context("no connection to GitHub")?;
        let status = resp.status().as_u16();
        if status != 200 {
            bail!("GitHub answered with HTTP {status}");
        }
        let mut data = Vec::new();
        resp.body_mut()
            .with_config()
            .limit(512 * 1024 * 1024)
            .reader()
            .read_to_end(&mut data)?;
        if !sha256_hex(&data).eq_ignore_ascii_case(&package.sha256) {
            bail!("the download is damaged: its SHA-256 is not correct");
        }
        let archive = work.join(if cfg!(windows) {
            "package.zip"
        } else {
            "package.tar.gz"
        });
        fs::write(&archive, &data)?;
        // tar reads tar.gz and, on Windows 10 and later (bsdtar), zip.
        let ok = crate::rclone::command(Path::new("tar"))
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&work)
            .status()
            .context("cannot start tar")?
            .success();
        if !ok {
            bail!("cannot extract the package");
        }
        let new = work.join("NimbusCraft");
        for name in program_files() {
            if !new.join(name).is_file() {
                bail!("the package has no {name}");
            }
        }
        // rclone goes first: the old app works with a new rclone.
        for name in program_files() {
            let target = dir.join(name);
            if cfg!(windows) {
                // A running program cannot be replaced, but it can be
                // renamed. The *.old file goes at the next start.
                let old = dir.join(format!("{name}.old"));
                let _ = fs::remove_file(&old);
                fs::rename(&target, &old)?;
            }
            // On Unix, rename() replaces the file at once; a running
            // program keeps the old file.
            fs::rename(new.join(name), &target)?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&work);
    result
}

/// The SHA-256 of `data` in hexadecimal.
pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The release in `body` if it is newer than `current`, with the package
/// `name` (for example "linux-x64") if the release has it.
fn newer(body: &Value, current: &str, name: Option<&str>) -> Option<Update> {
    let tag = body["tag_name"].as_str()?;
    let version = tag.trim_start_matches('v');
    if parse(version)? <= parse(current)? {
        return None;
    }
    let package = name.and_then(|name| {
        let file = package_file(version, name);
        let asset = body["assets"]
            .as_array()?
            .iter()
            .find(|a| a["name"].as_str() == Some(file.as_str()))?;
        Some(Package {
            url: asset["browser_download_url"].as_str()?.to_string(),
            sha256: asset["digest"]
                .as_str()?
                .strip_prefix("sha256:")?
                .to_string(),
        })
    });
    Some(Update {
        version: version.to_string(),
        url: body["html_url"]
            .as_str()
            .unwrap_or("https://github.com/cece46/nimbuscraft/releases/latest")
            .to_string(),
        package,
    })
}

/// "0.9.1" as numbers. A pre-release ("1.0.0-rc1") is not an update.
fn parse(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split('.').map(|p| p.parse::<u64>().ok());
    let v = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_package_of_this_computer_comes_with_its_digest() {
        let body = json!({
            "tag_name": "v1.2.0",
            "html_url": "https://x/r",
            "assets": [
                { "name": "NimbusCraft-1.2.0-linux-arm64.tar.gz",
                  "browser_download_url": "https://x/arm", "digest": "sha256:bb" },
                { "name": "NimbusCraft-1.2.0-linux-x64.tar.gz",
                  "browser_download_url": "https://x/x64", "digest": "sha256:aa" },
            ],
        });
        let u = newer(&body, "1.1.0", Some("linux-x64")).unwrap();
        assert_eq!(
            u.package,
            Some(Package {
                url: "https://x/x64".into(),
                sha256: "aa".into()
            })
        );
        assert_eq!(
            newer(&body, "1.1.0", Some("macos-arm64")).unwrap().package,
            None
        );
        assert_eq!(
            package_file("1.2.0", "windows-x64"),
            "NimbusCraft-1.2.0-windows-x64.zip"
        );
        assert_eq!(
            package_file("1.2.0", "linux-x64"),
            "NimbusCraft-1.2.0-linux-x64.tar.gz"
        );
    }

    #[test]
    fn only_a_newer_release_is_an_update() {
        let release = |tag: &str| json!({"tag_name": tag, "html_url": "https://x/r"});
        assert_eq!(
            newer(&release("v0.10.0"), "0.9.0", None),
            Some(Update {
                version: "0.10.0".into(),
                url: "https://x/r".into(),
                package: None,
            })
        );
        assert_eq!(newer(&release("v0.9.0"), "0.9.0", None), None);
        assert_eq!(newer(&release("v0.8.9"), "0.9.0", None), None);
        assert_eq!(newer(&release("v1.0.0-rc1"), "0.9.0", None), None);
        assert_eq!(newer(&json!({}), "0.9.0", None), None);
    }

    #[test]
    fn package_managers_update_their_installs() {
        assert!(managed(Path::new("/x"), true), "Flatpak");
        assert!(managed(
            Path::new(r"C:\Users\me\scoop\apps\nimbuscraft\0.9.0\NimbusCraft.exe"),
            false
        ));
        assert!(managed(
            Path::new("/usr/lib/nimbuscraft/nimbuscraft"),
            false
        ));
        assert!(!managed(
            Path::new(r"C:\Users\me\AppData\Local\Programs\NimbusCraft\NimbusCraft.exe"),
            false
        ));
        assert!(!managed(
            Path::new("/home/me/Downloads/NimbusCraft/nimbuscraft"),
            false
        ));
    }
}
