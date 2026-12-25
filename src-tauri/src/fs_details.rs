//! Symlink target inspection and cross-platform file permission editing.

use std::fs;
use std::io;
use std::path::Path;

/// Symlink target and permission details shown in the Inspector for one item.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryDetails {
    /// Resolved link target if the item is a symlink or junction.
    pub symlink_target: Option<String>,
    /// Whether a symlink's target does not exist or cannot be resolved.
    pub broken: bool,
    /// Read-only attribute (all platforms).
    pub readonly: bool,
    /// Lower 9 permission bits (`rwxrwxrwx`) on Unix; `None` on Windows.
    pub unix_mode: Option<u32>,
}

/// Strips the Windows `\\?\` extended-path prefix produced by `fs::canonicalize`.
fn display_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    #[cfg(windows)]
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        return rest.to_owned();
    }
    s.into_owned()
}

/// Reads symlink target (if any) and permissions for `path`.
pub fn inspect_entry(path: &Path) -> io::Result<EntryDetails> {
    let sym = fs::symlink_metadata(path)?;
    let is_symlink = sym.file_type().is_symlink();
    let (symlink_target, broken, meta) = if is_symlink {
        let raw = fs::read_link(path).ok();
        let target_meta = fs::metadata(path).ok();
        let resolved = fs::canonicalize(path).ok().or_else(|| {
            raw.map(|r| {
                if r.is_absolute() {
                    r
                } else {
                    path.parent().map_or(r.clone(), |p| p.join(&r))
                }
            })
        });
        let is_broken = target_meta.is_none();
        (
            resolved.map(|p| display_path(&p)),
            is_broken,
            target_meta.unwrap_or(sym),
        )
    } else {
        (None, false, sym)
    };

    let perms = meta.permissions();
    #[cfg(unix)]
    let unix_mode = {
        use std::os::unix::fs::PermissionsExt;
        Some(perms.mode() & 0o777)
    };
    #[cfg(not(unix))]
    let unix_mode = None;

    Ok(EntryDetails {
        symlink_target,
        broken,
        readonly: perms.readonly(),
        unix_mode,
    })
}

/// Updates the read-only flag (Windows/all) or Unix permission bits (`0o000..=0o777`) for `path`.
pub fn set_permissions(
    path: &Path,
    readonly: Option<bool>,
    unix_mode: Option<u32>,
) -> io::Result<EntryDetails> {
    let sym = fs::symlink_metadata(path)?;
    if sym.file_type().is_symlink() && fs::metadata(path).is_err() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Cannot change permissions on a broken link",
        ));
    }

    if let Some(mode) = unix_mode {
        if mode > 0o777 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Permission mode must be within 0o000..=0o777",
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let current = fs::metadata(path)?.permissions().mode();
            let next = (current & !0o777) | (mode & 0o777);
            fs::set_permissions(path, fs::Permissions::from_mode(next))?;
        }
        #[cfg(not(unix))]
        {
            let _ = mode;
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Unix permission modes are not supported on this platform",
            ));
        }
    } else if let Some(ro) = readonly {
        let mut perms = fs::metadata(path)?.permissions();
        perms.set_readonly(ro);
        fs::set_permissions(path, perms)?;
    }

    inspect_entry(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_and_toggle_readonly_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("note.txt");
        fs::write(&file, "hello").unwrap();

        let initial = inspect_entry(&file).unwrap();
        assert!(!initial.readonly);
        assert_eq!(initial.symlink_target, None);

        let locked = set_permissions(&file, Some(true), None).unwrap();
        assert!(locked.readonly);

        let unlocked = set_permissions(&file, Some(false), None).unwrap();
        assert!(!unlocked.readonly);
    }

    #[cfg(unix)]
    #[test]
    fn inspects_good_and_broken_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("real.txt");
        fs::write(&target, "abc").unwrap();
        let good = tmp.path().join("good_link");
        let broken = tmp.path().join("broken_link");
        std::os::unix::fs::symlink(&target, &good).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("missing.txt"), &broken).unwrap();

        let details = inspect_entry(&good).unwrap();
        assert!(!details.broken);
        assert!(details.symlink_target.is_some());

        let broken_details = inspect_entry(&broken).unwrap();
        assert!(broken_details.broken);
        assert!(broken_details.symlink_target.is_some());
    }
}
