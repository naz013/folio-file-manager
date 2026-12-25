//! Directory listing and file metadata.

use serde::ser::{Serialize, SerializeTuple, Serializer};
use std::fs;
use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

/// Whether a directory entry is a symbolic link / NTFS junction, and whether its target resolves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LinkKind {
    #[default]
    None,
    Valid,
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    /// Size in bytes; 0 for directories (folder sizes come from the scanner later).
    pub size: u64,
    /// Last modification time in milliseconds since the Unix epoch.
    pub modified: Option<u64>,
    pub hidden: bool,
    pub link: LinkKind,
}

const FLAG_DIR: u8 = 1;
const FLAG_HIDDEN: u8 = 2;
const FLAG_SYMLINK: u8 = 4;
const FLAG_BROKEN: u8 = 8;

/// Serialized as a compact tuple `[name, flags, size, modified]` to keep large
/// listings small over IPC (decoded in src/lib/api/fs.ts). The UI rebuilds paths
/// from the folder path, so they are not sent per entry.
impl Serialize for Entry {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let link_flags = match self.link {
            LinkKind::None => 0,
            LinkKind::Valid => FLAG_SYMLINK,
            LinkKind::Broken => FLAG_SYMLINK | FLAG_BROKEN,
        };
        let flags = if self.is_dir { FLAG_DIR } else { 0 }
            | if self.hidden { FLAG_HIDDEN } else { 0 }
            | link_flags;
        let mut t = s.serialize_tuple(4)?;
        t.serialize_element(&self.name)?;
        t.serialize_element(&flags)?;
        t.serialize_element(&self.size)?;
        t.serialize_element(&self.modified)?;
        t.end()
    }
}

fn modified_ms(meta: &fs::Metadata) -> Option<u64> {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The entry for an item called `name` with metadata `meta`.
pub fn entry_from(name: String, meta: &fs::Metadata) -> Entry {
    Entry {
        hidden: is_hidden(&name, meta),
        is_dir: meta.is_dir(),
        size: if meta.is_dir() { 0 } else { meta.len() },
        modified: modified_ms(meta),
        link: if meta.file_type().is_symlink() {
            LinkKind::Valid
        } else {
            LinkKind::None
        },
        name,
    }
}

/// Lists a directory, folders first, then case-insensitive by name.
///
/// Uses `DirEntry::metadata` (non-following on all platforms, and zero extra syscalls on Windows)
/// so symlinks and junctions are detected cheaply and broken links stay visible.
pub fn list_dir(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let sym_meta = e.metadata().ok()?;
            if !sym_meta.file_type().is_symlink() {
                return Some(entry_from(name, &sym_meta));
            }
            let hidden = is_hidden(&name, &sym_meta);
            if let Ok(target) = fs::metadata(e.path()) {
                Some(Entry {
                    hidden,
                    is_dir: target.is_dir(),
                    size: if target.is_dir() { 0 } else { target.len() },
                    modified: modified_ms(&target).or_else(|| modified_ms(&sym_meta)),
                    link: LinkKind::Valid,
                    name,
                })
            } else {
                Some(Entry {
                    hidden,
                    is_dir: sym_meta.is_dir(),
                    size: 0,
                    modified: modified_ms(&sym_meta),
                    link: LinkKind::Broken,
                    name,
                })
            }
        })
        .collect();

    // Lowercase each name once instead of on every comparison.
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
    Ok(entries)
}

#[cfg(windows)]
fn is_hidden(name: &str, meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    name.starts_with('.') || meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _meta: &fs::Metadata) -> bool {
    name.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_folders_first_then_by_name() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("b.txt"), "hello").unwrap();
        fs::write(tmp.path().join("A.txt"), "").unwrap();
        fs::create_dir(tmp.path().join("zeta")).unwrap();
        fs::write(tmp.path().join(".dotfile"), "").unwrap();

        let entries = list_dir(tmp.path()).unwrap();
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["zeta", ".dotfile", "A.txt", "b.txt"]);

        let b = entries.iter().find(|e| e.name == "b.txt").unwrap();
        assert_eq!(b.size, 5);
        assert!(!b.is_dir);
        assert!(b.modified.is_some());
        assert!(
            entries
                .iter()
                .find(|e| e.name == ".dotfile")
                .unwrap()
                .hidden
        );
    }

    #[test]
    fn missing_directory_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(list_dir(&tmp.path().join("nope")).is_err());
    }

    #[test]
    fn serializes_as_compact_tuple() {
        let e = Entry {
            name: "a.txt".into(),
            is_dir: false,
            size: 5,
            modified: Some(7),
            hidden: true,
            link: LinkKind::None,
        };
        assert_eq!(serde_json::to_string(&e).unwrap(), r#"["a.txt",2,5,7]"#);

        let broken_link = Entry {
            name: "dead".into(),
            is_dir: false,
            size: 0,
            modified: None,
            hidden: false,
            link: LinkKind::Broken,
        };
        assert_eq!(
            serde_json::to_string(&broken_link).unwrap(),
            r#"["dead",12,0,null]"#
        );
    }

    #[cfg(unix)]
    #[test]
    fn list_dir_keeps_broken_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("real.txt");
        fs::write(&target, "abc").unwrap();
        let good = tmp.path().join("good_link");
        let broken = tmp.path().join("broken_link");
        std::os::unix::fs::symlink(&target, &good).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("missing.txt"), &broken).unwrap();

        let entries = list_dir(tmp.path()).unwrap();
        let g = entries.iter().find(|e| e.name == "good_link").unwrap();
        assert_eq!(g.link, LinkKind::Valid);
        assert_eq!(g.size, 3);

        let b = entries.iter().find(|e| e.name == "broken_link").unwrap();
        assert_eq!(b.link, LinkKind::Broken);
    }
}
