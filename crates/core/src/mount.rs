//! The "on demand" mode: rclone mounts the account on its local folder.
//!
//! The folder shows all the files of the account, but a file downloads only
//! when a program opens it. The VFS cache of rclone (`--vfs-cache-mode
//! full`) keeps the opened files, up to `Account::cache_max_gb`. A change
//! goes back to the cloud when the file closes.
//!
//! The mount runs inside the `rclone rcd` of the engine (`mount/mount`), so
//! one rclone process owns the configuration file and its tokens. When rclone
//! starts again, `Engine::ensure_mounts` mounts the accounts again.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::settings::Account;

/// The default size of the cache of one account, in GB.
pub const DEFAULT_CACHE_GB: u64 = 10;

/// The parameters of `mount/mount` for an account.
pub fn mount_params(account: &Account) -> Value {
    let gb = if account.cache_max_gb == 0 {
        DEFAULT_CACHE_GB
    } else {
        account.cache_max_gb
    };
    json!({
        "fs": account.remote_fs(),
        "mountPoint": account.local_dir.to_string_lossy(),
        "vfsOpt": {
            "CacheMode": "full",
            "CacheMaxSize": format!("{gb}G"),
            // A file stays in the cache until the cache is full.
            "CacheMaxAge": "8760h",
            // Changes on the cloud show in the folder after one minute.
            "DirCacheTime": "1m",
            "PollInterval": "1m",
        },
        "mountOpt": {
            "VolumeName": account.name,
        },
        // The vaults of the provider never show (`Provider::vaults`).
        "_filter": {
            "ExcludeRule": crate::providers::vaults(&account.provider)
                .iter()
                .map(|v| format!("/{v}/**"))
                .collect::<Vec<_>>(),
        },
    })
}

/// The mount points in `mount/listmounts`.
pub fn listed_mounts(v: &Value) -> Vec<PathBuf> {
    v["mountPoints"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m["MountPoint"].as_str().map(PathBuf::from))
                .collect()
        })
        .unwrap_or_default()
}

/// The transfers of the mounts in `core/transferred` that completed after
/// `after` (an RFC 3339 time; the times of rclone sort as text). A mount
/// transfers in the group "global_stats"; a bisync job has a group of its
/// own. Returns the account id, the kind, and the path, and the latest time.
pub fn mount_transfers(
    v: &Value,
    after: &str,
    accounts: &[String],
) -> (
    Vec<(String, crate::snapshot::ChangeKind, String)>,
    Option<String>,
) {
    use crate::snapshot::ChangeKind;
    let mut out = Vec::new();
    let mut latest: Option<String> = None;
    for t in v["transferred"].as_array().into_iter().flatten() {
        let done = t["completed_at"].as_str().unwrap_or("");
        if t["group"].as_str() != Some("global_stats")
            || done <= after
            || !t["error"].as_str().unwrap_or("").is_empty()
            || t["checked"].as_bool() == Some(true)
        {
            continue;
        }
        if latest.as_deref().is_none_or(|l| done > l) {
            latest = Some(done.to_string());
        }
        let Some(name) = t["name"].as_str() else {
            continue;
        };
        let remote = |key: &str| {
            let fs = t[key].as_str()?;
            accounts.iter().find(|id| fs == format!("{id}:")).cloned()
        };
        let entry = match (remote("srcFs"), remote("dstFs")) {
            (Some(id), _) => (id, ChangeKind::Downloaded),
            (None, Some(id)) => (id, ChangeKind::Uploaded),
            _ => continue,
        };
        // The cache can read one file in more than one transfer.
        let item = (entry.0, entry.1, name.to_string());
        if !out.contains(&item) {
            out.push(item);
        }
    }
    (out, latest)
}

/// A change in a mount that `core/transferred` does not show: rclone writes
/// it only in its log, at the DEBUG level. `path` is relative to the mount.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VfsOp {
    Mkdir(String),
    Rename { from: String, to: String },
    Remove(String),
}

impl VfsOp {
    pub fn path(&self) -> &str {
        match self {
            VfsOp::Mkdir(p) | VfsOp::Remove(p) => p,
            VfsOp::Rename { to, .. } => to,
        }
    }
}

/// Reads the folder operations of the VFS in rclone log lines:
///
/// ```text
/// 2026/11/28 20:43:11 DEBUG : /: Mkdir: name="newdir"
/// 2026/11/28 20:43:11 DEBUG : docs/: Rename: oldName="a", newName="b", newDir=docs/
/// 2026/11/28 20:43:11 DEBUG : docs/: Remove: name="old.txt"
/// ```
///
/// The object before the colon is the folder ("/" is the root). Temporary
/// files of editors and system files are not included.
pub fn parse_vfs_ops(log: &str) -> Vec<VfsOp> {
    let mut out = Vec::new();
    for line in log.lines() {
        let Some((_, rest)) = line.split_once(" DEBUG : ") else {
            continue;
        };
        let op = if let Some((dir, args)) = rest.split_once("/: Mkdir: name=") {
            quoted(args).map(|(name, _)| VfsOp::Mkdir(join(dir, &name)))
        } else if let Some((dir, args)) = rest.split_once("/: Remove: name=") {
            quoted(args).map(|(name, _)| VfsOp::Remove(join(dir, &name)))
        } else if let Some((dir, args)) = rest.split_once("/: Rename: oldName=") {
            (|| {
                let (old, after) = quoted(args)?;
                let after = after.strip_prefix(", newName=")?;
                let (new, after) = quoted(after)?;
                let new_dir = after.strip_prefix(", newDir=")?.trim();
                let new_dir = new_dir.strip_suffix('/').unwrap_or(new_dir);
                Some(VfsOp::Rename {
                    from: join(dir, &old),
                    to: join(new_dir, &new),
                })
            })()
        } else {
            None
        };
        if let Some(op) = op
            && !is_temporary(op.path())
        {
            out.push(op);
        }
    }
    out
}

/// "docs" and "a.txt" as "docs/a.txt"; the root is "" (or "/" in the log).
fn join(dir: &str, name: &str) -> String {
    let dir = dir.trim_matches('/');
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// A Go quoted string at the start of `s` ("a \"b\""), and the rest.
fn quoted(s: &str) -> Option<(String, &str)> {
    let s = s.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &s[i + 1..])),
            '\\' => match chars.next()?.1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// Files that programs make and delete while they save: they are noise
/// in the Activity page.
fn is_temporary(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    crate::snapshot::is_junk(name)
        || name.starts_with(".goutputstream")
        || name.starts_with(".#")
        || name.ends_with('~')
        || name.ends_with(".swp")
        || name.ends_with(".tmp")
        || name.ends_with(".part")
        || name.ends_with(".crdownload")
}

/// The number of changed files that wait to go to the cloud, from
/// `vfs/stats`.
pub fn pending_uploads(stats: &Value) -> u64 {
    let cache = &stats["diskCache"];
    cache["uploadsInProgress"].as_u64().unwrap_or(0) + cache["uploadsQueued"].as_u64().unwrap_or(0)
}

/// True when the system has a mount at `path` (Linux: `/proc/self/mountinfo`).
/// After a crash of rclone, a FUSE mount can stay without its process: then
/// each access to the folder fails with "Transport endpoint is not
/// connected".
pub fn is_mount_point(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string("/proc/self/mountinfo") else {
        return false;
    };
    let target = path.to_string_lossy();
    text.lines()
        .filter_map(|l| l.split(' ').nth(4))
        .any(|p| unescape_mountinfo(p) == target)
}

/// mountinfo writes a space as `\040`, a tab as `\011`, a new line as
/// `\012`, and a backslash as `\134`.
fn unescape_mountinfo(s: &str) -> String {
    s.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

/// Removes a mount that a stopped rclone left (Linux only). The folder then
/// shows its own content again: it is empty for a mount point of NimbusCraft.
pub fn release_stale_mount(path: &Path) -> bool {
    if !cfg!(target_os = "linux") || !is_mount_point(path) {
        return false;
    }
    ["fusermount3", "fusermount"].iter().any(|tool| {
        Command::new(tool)
            .arg("-uz")
            .arg(path)
            .status()
            .is_ok_and(|s| s.success())
    })
}

/// Detaches a mount at once, also while a program uses the folder (Linux:
/// `fusermount3 -uz`). `mount/unmountall` of rclone fails with "Device or
/// resource busy" when a terminal or a file manager is open in the folder;
/// then the mount would stay without its rclone.
pub fn detach(path: &Path) {
    release_stale_mount(path);
}

/// Makes the mount point ready. On Windows, WinFsp needs a mount point
/// that does not exist: it makes the folder itself, so an empty folder is
/// removed first, and only its parent is made. On Linux and macOS, FUSE
/// needs an existing, empty folder.
pub fn prepare_mount_point(path: &Path) -> std::io::Result<()> {
    if cfg!(windows) {
        if path.is_dir() {
            fs::remove_dir(path)?;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(())
    } else {
        fs::create_dir_all(path)
    }
}

/// A clear message when the system part of the mount is missing: WinFsp on
/// Windows, macFUSE or FUSE-T on macOS, FUSE 3 on Linux.
pub fn missing_fuse_hint(error: &str) -> Option<&'static str> {
    let e = error.to_lowercase();
    if e.contains("winfsp") || (cfg!(windows) && e.contains("cgofuse")) {
        Some(
            "On demand needs WinFsp on Windows. Install it from https://winfsp.dev, then restart NimbusCraft.",
        )
    } else if cfg!(target_os = "macos") && (e.contains("fuse") || e.contains("osxfuse")) {
        Some(
            "On demand needs macFUSE or FUSE-T on macOS. Install one of them, then restart NimbusCraft.",
        )
    } else if cfg!(target_os = "linux") && e.contains("fusermount") && e.contains("not found") {
        Some(
            "On demand needs FUSE 3 on Linux. Install the fuse3 package, then restart NimbusCraft.",
        )
    } else {
        None
    }
}

/// True when a folder does not exist or is empty: rclone mounts only on an
/// empty folder.
pub fn is_empty_dir(path: &Path) -> bool {
    fs::read_dir(path).map_or(true, |mut d| d.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_params_use_the_full_cache_and_the_size_of_the_account() {
        let a = Account {
            id: "pcloud".into(),
            name: "pCloud".into(),
            local_dir: PathBuf::from("/home/me/NimbusCraft/pCloud"),
            cache_max_gb: 25,
            ..Account::default()
        };
        let p = mount_params(&a);
        assert_eq!(p["fs"], "pcloud:");
        assert_eq!(p["mountPoint"], "/home/me/NimbusCraft/pCloud");
        assert_eq!(p["vfsOpt"]["CacheMode"], "full");
        assert_eq!(p["vfsOpt"]["CacheMaxSize"], "25G");
        let default = mount_params(&Account {
            cache_max_gb: 0,
            ..a
        });
        assert_eq!(default["vfsOpt"]["CacheMaxSize"], "10G");
        let pcloud = mount_params(&Account {
            provider: "pcloud".into(),
            ..Account::default()
        });
        assert_eq!(pcloud["_filter"]["ExcludeRule"][0], "/Crypto Folder/**");
    }

    #[test]
    fn listed_mounts_and_pending_uploads_read_the_rclone_answers() {
        let v = json!({ "mountPoints": [{ "Fs": "pcloud:", "MountPoint": "/m/p" }] });
        assert_eq!(listed_mounts(&v), vec![PathBuf::from("/m/p")]);
        assert!(listed_mounts(&json!({})).is_empty());
        let stats = json!({ "diskCache": { "uploadsInProgress": 1, "uploadsQueued": 2 } });
        assert_eq!(pending_uploads(&stats), 3);
    }

    #[test]
    fn mount_transfers_are_new_files_of_the_mounts() {
        use crate::snapshot::ChangeKind;
        let v = json!({ "transferred": [
            { "name": "a.pdf", "group": "global_stats", "srcFs": "pcloud:",
              "completed_at": "2026-01-01T10:00:00Z", "error": "" },
            { "name": "a.pdf", "group": "global_stats", "srcFs": "pcloud:",
              "completed_at": "2026-01-01T10:00:01Z", "error": "" },
            { "name": "b.txt", "group": "global_stats", "srcFs": "/cache", "dstFs": "pcloud:",
              "completed_at": "2026-01-01T10:00:02Z", "error": "" },
            { "name": "c.txt", "group": "job/3", "srcFs": "pcloud:",
              "completed_at": "2026-01-01T10:00:03Z", "error": "" },
            { "name": "old.txt", "group": "global_stats", "srcFs": "pcloud:",
              "completed_at": "2025-01-01T10:00:00Z", "error": "" },
        ]});
        let (files, latest) = mount_transfers(&v, "2025-06-01", &["pcloud".to_string()]);
        assert_eq!(
            files,
            vec![
                ("pcloud".into(), ChangeKind::Downloaded, "a.pdf".into()),
                ("pcloud".into(), ChangeKind::Uploaded, "b.txt".into()),
            ]
        );
        assert_eq!(latest.as_deref(), Some("2026-01-01T10:00:02Z"));
    }

    #[test]
    fn vfs_ops_come_from_debug_lines() {
        let log = "\
2026/11/28 20:43:11 DEBUG : /: Mkdir: name=\"newdir\"
2026/11/28 20:43:11 DEBUG : Added virtual directory entry vAddDir: \"newdir\"
2026/11/28 20:43:11 DEBUG : /: Rename: oldName=\"newdir\", newName=\"renamed\", newDir=/
2026/11/28 20:43:12 DEBUG : renamed/: Rename: oldName=\"a \\\"b\\\".txt\", newName=\"c.txt\", newDir=docs/x/
2026/11/28 20:43:12 DEBUG : h.txt: Remove: 
2026/11/28 20:43:12 DEBUG : docs/: Remove: name=\"h.txt\"
2026/11/28 20:43:12 DEBUG : docs/: Remove: name=\".~lock.h.odt#\"
2026/11/28 20:43:12 INFO  : f.txt: Moved (server-side) to: h.txt
";
        assert_eq!(
            parse_vfs_ops(log),
            vec![
                VfsOp::Mkdir("newdir".into()),
                VfsOp::Rename {
                    from: "newdir".into(),
                    to: "renamed".into()
                },
                VfsOp::Rename {
                    from: "renamed/a \"b\".txt".into(),
                    to: "docs/x/c.txt".into()
                },
                VfsOp::Remove("docs/h.txt".into()),
            ]
        );
    }

    #[test]
    fn mountinfo_paths_are_unescaped() {
        assert_eq!(
            unescape_mountinfo("/home/me/NimbusCraft/iCloud\\040Drive"),
            "/home/me/NimbusCraft/iCloud Drive"
        );
    }
}
