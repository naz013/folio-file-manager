//! Moves between volumes, where a rename is impossible: copy the tree, flush and verify
//! each destination file's written content before finalizing, then remove from the source
//! only what was copied and has not changed since.
//!
//! The copy is built under a `.folio-partial` name and only renamed once complete.
//! Each copied file is flushed with `sync_data` and read back to verify its BLAKE3 hash
//! and length before the copy succeeds; a verification failure cleans up the partial
//! destination and leaves every source file untouched.
//! The source is never removed recursively. Files that appear or change during the
//! move, and files that cannot be removed, stay where they are and are reported, so
//! every file always has at least one complete copy.
//!
//! Links (symlinks, junctions) are recreated at the destination and then removed
//! from the source; what they point to is never copied or removed. Where a link
//! can't be recreated, it stays in the source and is reported.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::noclobber;

/// What a file looked like when it was copied. A file that no longer matches was
/// written to after the copy started, so its source must not be removed.
///
/// Size and modified time can be preserved by a writer (or be too coarse, as on FAT),
/// so the stamp also holds what user code can't set back: the file's change time and
/// identity. This is best effort; a write between the last check and the remove can
/// still be missed.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: SystemTime,
    change: platform::Change,
}

impl Stamp {
    fn of(path: &Path) -> io::Result<Self> {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_file() {
            return Err(io::Error::new(ErrorKind::InvalidData, "Not a regular file"));
        }
        Ok(Self {
            len: meta.len(),
            modified: meta.modified()?,
            change: platform::change(path, &meta)?,
        })
    }
}

struct CopiedFile {
    src: PathBuf,
    dst: PathBuf,
    src_stamp: Stamp,
    dst_stamp: Stamp,
}

struct CopiedLink {
    path: PathBuf,
    target: PathBuf,
}

#[cfg(test)]
type AfterFlushHook = Box<dyn FnMut(&Path, &Path) -> io::Result<()>>;

/// The record of a finished copy, consumed by [`remove_copied`].
#[derive(Default)]
pub struct CopyLog {
    files: Vec<CopiedFile>,
    /// Source folders, children before parents, so they can be removed in order.
    dirs: Vec<PathBuf>,
    /// Links recreated at the destination; only the link itself is removed. Nothing
    /// below a link is copied or removed.
    links: Vec<CopiedLink>,
    /// Links that couldn't be recreated here; they stay in the source.
    skipped: Vec<PathBuf>,
    /// Everything created at the destination, for removing a failed copy.
    made: super::Created,
    /// Links in the copy that could not be pointed into it; see `Observe::not_repointed`.
    not_repointed: Vec<PathBuf>,
    /// Set by `built` for `renamed`: whether the finished top-level file was untouched
    /// before its final rename.
    untouched: bool,
    /// Test hook run on each destination file after `sync_data` and before read-back
    /// verification, so tests can simulate storage corruption or truncation.
    #[cfg(test)]
    after_flush: Option<AfterFlushHook>,
}

/// Moves `src` into `dest_dir` as `name` (or the next free name) across volumes.
/// Returns where it went (`None` when it was a link that can't be recreated here)
/// and the source paths that were left behind.
#[cfg(test)]
pub fn move_by_copy(
    src: &Path,
    dest_dir: &Path,
    name: &str,
) -> io::Result<(Option<PathBuf>, Vec<PathBuf>)> {
    move_by_copy_noted(src, dest_dir, name, &[]).map(|(target, left, _)| (target, left))
}

/// Like [`move_by_copy`], and also returns the links in the moved folder that should
/// point into it but could not be repointed, so they dangle now that the source is gone.
pub fn move_by_copy_noted(
    src: &Path,
    dest_dir: &Path,
    name: &str,
    siblings: &[PathBuf],
) -> io::Result<(Option<PathBuf>, Vec<PathBuf>, Vec<PathBuf>)> {
    let (target, mut copied) = copy_tracked(src, dest_dir, name, siblings)?;
    let dangling = std::mem::take(&mut copied.not_repointed);
    Ok((target, remove_copied(copied), dangling))
}

/// Copies `src` into `dest_dir` as `name` (or the next free name), recording each
/// file's stamp before it is read. It is the plain tree copy ([`super::copy_tree`]):
/// built under a `.folio-partial` name, renamed once complete, and a failure removes
/// what it created. Links are recreated, never followed (see [`super::copy_link`]).
pub fn copy_tracked(
    src: &Path,
    dest_dir: &Path,
    name: &str,
    siblings: &[PathBuf],
) -> io::Result<(Option<PathBuf>, CopyLog)> {
    let mut log = CopyLog::default();
    let target = super::copy_tree(src, dest_dir, name, siblings, &mut log)?;
    Ok((target, log))
}

impl super::Observe for CopyLog {
    fn made(&mut self) -> &mut super::Created {
        &mut self.made
    }

    fn skipped(&mut self) -> &mut Vec<PathBuf> {
        &mut self.skipped
    }

    fn copy_file(&mut self, src: &Path, dst: &Path) -> io::Result<()> {
        let src_stamp = Stamp::of(src)?;
        #[cfg(test)]
        {
            let hook = &mut self.after_flush;
            copy_file_verified_with(src, dst, |d| match hook {
                Some(f) => f(src, d),
                None => Ok(()),
            })?;
        }
        #[cfg(not(test))]
        copy_file_verified(src, dst)?;
        self.made.file(dst)?;
        self.files.push(CopiedFile {
            src: src.to_path_buf(),
            dst: dst.to_path_buf(),
            src_stamp,
            dst_stamp: Stamp::of(dst)?,
        });
        Ok(())
    }

    fn not_repointed(&mut self, at: PathBuf) {
        self.not_repointed.push(at);
    }

    fn link(&mut self, src: &Path, target: PathBuf) {
        self.links.push(CopiedLink {
            path: src.to_path_buf(),
            target,
        });
    }

    fn folder(&mut self, src: &Path) {
        self.dirs.push(src.to_path_buf());
    }

    fn built(&mut self, temp: &Path) {
        // A copied file is restamped after its rename only if nothing touched it in
        // between, so a stranger's write is never taken for ours.
        self.untouched = self
            .files
            .iter()
            .find(|f| f.dst == temp)
            .is_some_and(|f| Stamp::of(temp).is_ok_and(|s| s == f.dst_stamp));
    }

    fn renamed(&mut self, temp: &Path, target: &Path) {
        self.repoint(temp, target, self.untouched);
    }
}

impl CopyLog {
    /// Points the record at the copy's final name. Renaming a file can change its own
    /// stamp (NTFS updates the change time), so a renamed top-level file is restamped
    /// when `restamp` and its size, modified time and identity still match; otherwise
    /// the old stamp stays and the copy is never taken back.
    fn repoint(&mut self, temp: &Path, target: &Path, restamp: bool) {
        for file in &mut self.files {
            if let Ok(rest) = file.dst.strip_prefix(temp) {
                if rest.as_os_str().is_empty() {
                    file.dst = target.to_path_buf();
                    if let Some(stamp) = restamp.then(|| Stamp::of(target).ok()).flatten()
                        && stamp.len == file.dst_stamp.len
                        && stamp.modified == file.dst_stamp.modified
                        && stamp.change.same_identity(file.dst_stamp.change)
                    {
                        file.dst_stamp = stamp;
                    }
                } else {
                    file.dst = target.join(rest);
                }
            }
        }
    }
}

/// Removes the copied sources that are unchanged since the copy, then the links and
/// folders, non-recursively. Returns what stayed in the source.
pub fn remove_copied(copied: CopyLog) -> Vec<PathBuf> {
    let mut left = copied.skipped;
    for file in copied.files {
        if !remove_source_file(&file, &|p| remove_even_read_only(p, |p| fs::remove_file(p))) {
            left.push(file.src);
        }
    }
    for link in copied.links {
        let unchanged = fs::read_link(&link.path).is_ok_and(|t| t == link.target);
        if !unchanged || platform::remove_link(&link.path).is_err() {
            left.push(link.path);
        }
    }
    for dir in copied.dirs {
        // Fails when something stayed inside; only report it when that wasn't a
        // file already reported (a file was added during the move, for example).
        let removed = remove_even_read_only(&dir, |p| fs::remove_dir(p)).is_ok();
        if !removed && !left.iter().any(|p| p.starts_with(&dir)) {
            left.push(dir);
        }
    }
    left
}

/// Returns true when the source is gone, false when it stayed. `remove` is the remove
/// call, swappable so tests can make it fail after it took effect.
fn remove_source_file(file: &CopiedFile, remove: &dyn Fn(&Path) -> io::Result<()>) -> bool {
    match Stamp::of(&file.src) {
        Ok(stamp) if stamp == file.src_stamp => {}
        // Gone already: nothing to keep.
        Err(e) if e.kind() == ErrorKind::NotFound => return true,
        // Changed since the copy, or no longer a file: the copy is stale, keep the source.
        _ => return false,
    }
    // The source goes only if the copy is still there and unchanged since we verified it:
    // someone (a cleanup, another program) may have removed or truncated it while the move
    // ran, and then the source is the only intact copy.
    if !Stamp::of(&file.dst).is_ok_and(|s| s == file.dst_stamp) {
        return false;
    }
    // Without a change time or file id (FAT, `exFAT`: most USB sticks and SD cards) on
    // either volume, a same-size save inside the 2 s mtime resolution would pass, so
    // compare contents.
    if (!file.src_stamp.change.is_strong() || !file.dst_stamp.change.is_strong())
        && !same_content(&file.src, &file.dst).unwrap_or(false)
    {
        return false;
    }
    if remove(&file.src).is_ok() {
        return true;
    }
    // A remove can fail after it took effect (a network share dropping the reply), so
    // only a source that is verifiably still here and unchanged counts as kept.
    match Stamp::of(&file.src) {
        Ok(stamp) if stamp == file.src_stamp => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return true,
        _ => return false,
    }
    // The source is in use or protected and stays as the one complete copy, so take
    // back ours, unless someone has written to it meanwhile. This deletes only the file
    // this move just created, never user data, so it doesn't go to the trash (ADR 0003).
    if Stamp::of(&file.dst).is_ok_and(|s| s == file.dst_stamp)
        && (file.dst_stamp.change.is_strong()
            || same_content(&file.src, &file.dst).unwrap_or(false))
    {
        let _ = remove_even_read_only(&file.dst, |p| fs::remove_file(p));
    }
    false
}

/// Identity and look of a destination file we created, captured from its open handle
/// before closing so cleanup and verification never act on a different file swapped in.
struct FileSnapshot {
    id: Option<(u64, u128)>,
    len: Option<u64>,
    modified: Option<SystemTime>,
}

impl FileSnapshot {
    fn of(file: &fs::File) -> Self {
        let meta = file.metadata().ok();
        Self {
            id: noclobber::file_id_of(file).ok(),
            len: meta.as_ref().map(fs::Metadata::len),
            modified: meta.and_then(|m| m.modified().ok()),
        }
    }

    fn matches_handle(&self, file: &fs::File) -> bool {
        let Some(expected_id) = self.id else {
            return false;
        };
        if noclobber::file_id_of(file).ok() != Some(expected_id) {
            return false;
        }
        if expected_id.1 == 0 {
            let Ok(meta) = file.metadata() else {
                return false;
            };
            return Some(meta.len()) == self.len && meta.modified().ok() == self.modified;
        }
        true
    }

    fn matches_path(&self, path: &Path) -> bool {
        let Some(expected_id) = self.id else {
            return false;
        };
        let Ok(meta) = fs::symlink_metadata(path) else {
            return false;
        };
        if !meta.is_file() || noclobber::file_id(path).ok() != Some(expected_id) {
            return false;
        }
        if expected_id.1 == 0 {
            return Some(meta.len()) == self.len && meta.modified().ok() == self.modified;
        }
        true
    }
}

/// Buffer size for streaming copy and read-back verification: small files avoid
/// allocating a full 1 MiB buffer while large files stream at full sequential speed.
fn copy_buf_len(file_len: u64) -> usize {
    const MIN: usize = 8 * 1024;
    const MAX: usize = 1024 * 1024;
    usize::try_from(file_len).unwrap_or(MAX).clamp(MIN, MAX)
}

/// Copies `src` to a new file at `dst` (failing with `AlreadyExists` if taken), flushes
/// the destination data with `sync_data`, and reads `dst` back to verify its BLAKE3 hash
/// and byte length match what was copied. On any failure after creation, removes `dst` if
/// it is still the file we created.
#[cfg(not(test))]
fn copy_file_verified(src: &Path, dst: &Path) -> io::Result<()> {
    copy_file_verified_with(src, dst, |_| Ok(()))
}

fn copy_file_verified_with(
    src: &Path,
    dst: &Path,
    after_flush: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    super::progress::checkpoint()?;
    let src_meta = fs::symlink_metadata(src)?;
    if !src_meta.is_file() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Not a regular file",
        ));
    }
    if crate::cleanup::cloud_only_attributes(&src_meta) {
        return Err(io::Error::new(
            ErrorKind::Unsupported,
            "This file is only in the cloud. Make it available on this computer first, so Folio doesn't download it.",
        ));
    }
    let src_id = noclobber::file_id(src).ok();
    let mut from = platform::open_regular_nofollow(src)?;
    let from_meta = from.metadata()?;
    if !from_meta.is_file() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Not a regular file",
        ));
    }
    if let Some(id) = src_id
        && id.1 != 0
        && noclobber::file_id_of(&from).ok() != Some(id)
    {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Source file changed before copy",
        ));
    }

    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut to = opts.open(dst)?;
    let mut buf = vec![0_u8; copy_buf_len(from_meta.len())];
    let deferred_perms = platform::deferred_permissions(&from_meta);

    let copied = write_and_flush(
        src,
        dst,
        &mut from,
        &from_meta,
        &mut to,
        &mut buf,
        deferred_perms.is_none(),
    );
    let dst_snap = FileSnapshot::of(&to);
    drop(to);

    let (expected_hash, expected_len) = match copied {
        Ok(pair) => pair,
        Err(e) => return Err(remove_if_ours_or_note(dst, &dst_snap, e)),
    };

    if let Err(e) = after_flush(dst).and_then(|()| {
        verify_destination(
            src,
            dst,
            &dst_snap,
            expected_hash,
            expected_len,
            &mut buf,
            deferred_perms,
        )
    }) {
        return Err(remove_if_ours_or_note(dst, &dst_snap, e));
    }

    Ok(())
}

/// Streams `from` into `to` while computing its BLAKE3 hash and updating progress,
/// preserves modified time, platform metadata and permissions, and flushes written data
/// with `sync_data`.
fn write_and_flush(
    src: &Path,
    dst: &Path,
    from: &mut fs::File,
    from_meta: &fs::Metadata,
    to: &mut fs::File,
    buf: &mut [u8],
    apply_permissions: bool,
) -> io::Result<(blake3::Hash, u64)> {
    use std::io::{Read, Write};

    let mut hasher = blake3::Hasher::new();
    let mut written = 0_u64;
    loop {
        super::progress::checkpoint()?;
        let n = from.read(buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        to.write_all(&buf[..n])?;
        written = written.saturating_add(n as u64);
        super::progress::add_bytes(n as u64);
    }
    platform::copy_metadata(src, dst, from, from_meta, to);
    if let Ok(modified) = from_meta.modified() {
        let _ = to.set_modified(modified);
    }
    to.sync_data()?;
    if apply_permissions {
        to.set_permissions(from_meta.permissions())?;
    }
    Ok((hasher.finalize(), written))
}

/// Reads back `dst` after `sync_data` and confirms its file identity, byte length, and
/// BLAKE3 hash match what was written. Applies `deferred_perms` on the verified handle
/// when the source mode lacked owner-read on Unix.
fn verify_destination(
    src: &Path,
    dst: &Path,
    dst_snap: &FileSnapshot,
    expected_hash: blake3::Hash,
    expected_len: u64,
    buf: &mut [u8],
    deferred_perms: Option<fs::Permissions>,
) -> io::Result<()> {
    use std::io::Read;

    let meta = fs::symlink_metadata(dst)?;
    if !meta.is_file() {
        return Err(integrity_error(
            src,
            "destination is no longer a regular file",
        ));
    }
    let mut reader = platform::open_regular_nofollow(dst)?;
    if !reader.metadata()?.is_file() {
        return Err(integrity_error(
            src,
            "destination is no longer a regular file",
        ));
    }
    if !dst_snap.matches_handle(&reader) {
        return Err(integrity_error(
            src,
            "destination file changed during verification",
        ));
    }
    let mut hasher = blake3::Hasher::new();
    let mut read_len = 0_u64;
    loop {
        super::progress::checkpoint()?;
        let n = reader.read(buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        read_len = read_len.saturating_add(n as u64);
    }
    if read_len != expected_len || hasher.finalize() != expected_hash {
        return Err(integrity_error(
            src,
            "destination content does not match source",
        ));
    }
    if let Some(perms) = deferred_perms {
        reader.set_permissions(perms)?;
    }
    Ok(())
}

fn integrity_error(src: &Path, reason: &str) -> io::Error {
    let name = src.file_name().unwrap_or(src.as_os_str()).to_string_lossy();
    io::Error::new(
        ErrorKind::InvalidData,
        format!("Could not verify \"{name}\" after copying ({reason}); original file was kept"),
    )
}

/// Removes a partial destination file we created, never touching a different file that
/// replaced it. Retries briefly if held open by an indexer or antivirus, and notes the
/// leftover path in the error if our partial file could not be removed.
fn remove_if_ours_or_note(dst: &Path, dst_snap: &FileSnapshot, err: io::Error) -> io::Error {
    if !dst_snap.matches_path(dst) {
        return err;
    }
    let mut wait = std::time::Duration::from_millis(20);
    let mut retries = 3;
    loop {
        match remove_even_read_only(dst, |p| fs::remove_file(p)) {
            Ok(()) => return err,
            Err(e) if super::is_held_open(&e) && retries > 0 => {
                retries -= 1;
                std::thread::sleep(wait);
                wait *= 2;
                if !dst_snap.matches_path(dst) {
                    return err;
                }
            }
            Err(_) => {
                return if dst_snap.matches_path(dst) {
                    io::Error::new(
                        err.kind(),
                        format!("{err}. Part of the copy remains at \"{}\"", dst.display()),
                    )
                } else {
                    err
                };
            }
        }
    }
}

/// True when both files hold the same bytes.
fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    use std::io::Read;
    let (mut a, mut b) = (fs::File::open(a)?, fs::File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut buf_a, mut buf_b) = (vec![0; 64 * 1024], vec![0; 64 * 1024]);
    loop {
        let n = a.read(&mut buf_a)?;
        if n == 0 {
            return Ok(b.read(&mut buf_b)? == 0);
        }
        b.read_exact(&mut buf_b[..n])?;
        if buf_a[..n] != buf_b[..n] {
            return Ok(false);
        }
    }
}

/// Removes a link itself (a symlink or junction); what it points to is kept. Refuses
/// anything that is not a link.
pub(super) fn remove_link(path: &Path) -> io::Result<()> {
    platform::remove_link(path)
}

fn not_a_link() -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, "Not a link")
}

/// Runs `remove`, and on Windows retries with the read-only attribute cleared if that
/// is what blocks it. The attribute is restored when the remove still fails.
pub(super) fn remove_even_read_only(
    path: &Path,
    remove: impl Fn(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let err = match remove(path) {
        Ok(()) => return Ok(()),
        Err(e) if cfg!(windows) && e.kind() == ErrorKind::PermissionDenied => e,
        Err(e) => return Err(e),
    };
    // On Unix a denied remove is about the folder, not the file's mode, so clearing
    // the attribute (making the file world-writable) could never help.
    // Never through a link: the attribute to clear would be its target's.
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(err);
    }
    let mut perms = meta.permissions();
    if !perms.readonly() {
        return Err(err);
    }
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "Windows only: clears the attribute so a moved read-only item can leave its source"
    )]
    perms.set_readonly(false);
    fs::set_permissions(path, perms.clone())?;
    remove(path).inspect_err(|_| {
        perms.set_readonly(true);
        let _ = fs::set_permissions(path, perms);
    })
}

#[cfg(windows)]
mod platform {
    use std::fs::{self, Metadata};
    use std::io;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FILE_ID_INFO, FILE_INFO_BY_HANDLE_CLASS, FileBasicInfo, FileIdInfo,
        GetFileInformationByHandleEx, GetVolumeInformationByHandleW, SetFileInformationByHandle,
    };

    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const FILE_SHARE_ALL: u32 = 0x7;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

    /// NTFS change time (updated by any write, including one that restores the
    /// modified time) and the 128-bit file id. Either is `None` where the file system
    /// doesn't have it.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub struct Change {
        time: Option<i64>,
        id: Option<[u8; 16]>,
        /// The volume keeps a real change time and file id (NTFS, `ReFS`). FAT and `exFAT`
        /// answer the queries with made-up or coarse values, so they don't count.
        strong: bool,
    }

    impl Change {
        pub fn is_strong(self) -> bool {
            self.strong && self.time.is_some() && self.id.is_some()
        }

        pub fn same_identity(self, other: Self) -> bool {
            self.strong == other.strong && self.id.is_some() && self.id == other.id
        }

        #[cfg(test)]
        pub fn with_weak(mut self) -> Self {
            self.strong = false;
            self
        }
    }

    pub fn open_regular_nofollow(path: &Path) -> io::Result<fs::File> {
        fs::File::open(path)
    }

    pub fn deferred_permissions(_meta: &Metadata) -> Option<fs::Permissions> {
        None
    }

    /// Preserves `HIDDEN`/`SYSTEM` attributes and the `Zone.Identifier` Mark-of-the-Web
    /// alternate stream (best effort; non-NTFS volumes like FAT/exFAT don't support ADS).
    pub fn copy_metadata(
        src: &Path,
        dst: &Path,
        _from: &fs::File,
        from_meta: &Metadata,
        to: &fs::File,
    ) {
        let extra = from_meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM);
        if extra != 0 {
            let handle = HANDLE(to.as_raw_handle());
            // SAFETY: `to` keeps the handle open and `FILE_BASIC_INFO` matches `FileBasicInfo`.
            if let Some(mut basic) = unsafe { info::<FILE_BASIC_INFO>(handle, FileBasicInfo) } {
                basic.FileAttributes |= extra;
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "FILE_BASIC_INFO is 40 bytes"
                )]
                let size = size_of::<FILE_BASIC_INFO>() as u32;
                // SAFETY: `to` keeps the handle open and `basic` is a valid `FILE_BASIC_INFO`.
                let _ = unsafe {
                    SetFileInformationByHandle(
                        handle,
                        FileBasicInfo,
                        (&raw const basic).cast(),
                        size,
                    )
                };
            }
        }
        if let Ok(mark) = fs::read(zone_stream(src)) {
            let _ = fs::write(zone_stream(dst), mark);
        }
    }

    fn zone_stream(file: &Path) -> PathBuf {
        let mut path = file.as_os_str().to_owned();
        path.push(":Zone.Identifier");
        PathBuf::from(path)
    }

    pub fn change(path: &Path, _meta: &Metadata) -> io::Result<Change> {
        // Attributes-only access: no data is read (a cloud placeholder isn't downloaded)
        // and it doesn't conflict with how other programs have the file open. A fresh
        // handle also makes SMB fetch current values instead of its cached ones.
        let file = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_ALL)
            .open(path)?;
        let handle = HANDLE(file.as_raw_handle());
        // SAFETY: `file` keeps the handle open, and each class is paired with its struct.
        let (basic, id) = unsafe {
            (
                info::<FILE_BASIC_INFO>(handle, FileBasicInfo),
                info::<FILE_ID_INFO>(handle, FileIdInfo),
            )
        };
        Ok(Change {
            time: basic.map(|i| i.ChangeTime),
            id: id.map(|i| i.FileId.Identifier),
            strong: matches!(file_system(handle).as_deref(), Some("NTFS" | "ReFS")),
        })
    }

    /// The name of the file system holding `handle`'s file, such as "NTFS" or "exFAT".
    fn file_system(handle: HANDLE) -> Option<String> {
        let mut name = [0u16; 32];
        // SAFETY: `handle` is open (the caller holds its `File`) and `name` is a local
        // buffer the call writes a NUL-terminated string into, bounded by its length.
        unsafe { GetVolumeInformationByHandleW(handle, None, None, None, None, Some(&mut name)) }
            .ok()?;
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        Some(String::from_utf16_lossy(&name[..len]))
    }

    /// One `GetFileInformationByHandleEx` query; `None` if the file system lacks it.
    ///
    /// # Safety
    /// `handle` must be open, and `T` must be the struct that `class` writes.
    unsafe fn info<T: Default>(handle: HANDLE, class: FILE_INFO_BY_HANDLE_CLASS) -> Option<T> {
        let mut out = T::default();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "these structs are a few dozen bytes"
        )]
        let size = size_of::<T>() as u32;
        // SAFETY: the caller guarantees `handle` is open and `T` is what `class` writes;
        // `out` is a local `T` of exactly `size` bytes.
        unsafe { GetFileInformationByHandleEx(handle, class, (&raw mut out).cast(), size) }
            .ok()
            .map(|()| out)
    }

    /// Removes a symlink or junction itself; the folder or file it points to is kept.
    pub fn remove_link(path: &Path) -> io::Result<()> {
        let meta = fs::symlink_metadata(path)?;
        // Something else took the name since the link was made: not ours to remove.
        if !meta.file_type().is_symlink() {
            return Err(super::not_a_link());
        }
        let attributes = meta.file_attributes();
        if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
            fs::remove_file(path)
        } else {
            fs::remove_dir(path)
        }
    }
}

#[cfg(unix)]
mod platform {
    use std::fs::{self, Metadata};
    use std::io;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::path::Path;

    /// The inode's change time (set by every write, including one that restores the
    /// modified time) and its number.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub struct Change {
        ctime: (i64, i64),
        ino: u64,
    }

    impl Change {
        /// Every Unix file system, FAT drivers included, keeps a ctime and an inode.
        #[expect(clippy::unused_self, reason = "same signature as the Windows version")]
        pub fn is_strong(self) -> bool {
            true
        }

        pub fn same_identity(self, other: Self) -> bool {
            self.ino == other.ino
        }
    }

    pub fn open_regular_nofollow(path: &Path) -> io::Result<fs::File> {
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
    }

    /// When a source lacks the owner-read bit (readable via group/other/ACL), defer
    /// applying its mode until read-back verification has opened the destination handle.
    pub fn deferred_permissions(meta: &Metadata) -> Option<fs::Permissions> {
        let perms = meta.permissions();
        (perms.mode() & 0o400 == 0).then_some(perms)
    }

    /// Preserves extended attributes (such as macOS Finder tags) through the already-open
    /// file descriptors on a best-effort basis; volumes without xattr support (FAT/exFAT)
    /// are ignored.
    pub fn copy_metadata(
        _src: &Path,
        _dst: &Path,
        from: &fs::File,
        _from_meta: &Metadata,
        to: &fs::File,
    ) {
        use xattr::FileExt;
        let Ok(names) = from.list_xattr() else {
            return;
        };
        for name in names {
            if let Ok(Some(value)) = from.get_xattr(&name) {
                let _ = to.set_xattr(&name, &value);
            }
        }
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "same signature as the Windows version, which can fail"
    )]
    pub fn change(_path: &Path, meta: &Metadata) -> io::Result<Change> {
        Ok(Change {
            ctime: (meta.ctime(), meta.ctime_nsec()),
            ino: meta.ino(),
        })
    }

    /// Removes a symlink itself; what it points to is kept.
    pub fn remove_link(path: &Path) -> io::Result<()> {
        // Something else took the name since the link was made: not ours to remove.
        if !fs::symlink_metadata(path)?.file_type().is_symlink() {
            return Err(super::not_a_link());
        }
        fs::remove_file(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_source_stays_when_its_copy_was_removed_before_it_could_go() {
        let t = tempfile::tempdir().unwrap();
        let (src, dst) = (t.path().join("a.txt"), t.path().join("b.txt"));
        fs::write(&src, "a").unwrap();
        fs::write(&dst, "a").unwrap();
        let file = CopiedFile {
            src_stamp: Stamp::of(&src).unwrap(),
            dst_stamp: Stamp::of(&dst).unwrap(),
            src: src.clone(),
            dst: dst.clone(),
        };
        fs::remove_file(&dst).unwrap();
        assert!(!remove_source_file(&file, &|p| fs::remove_file(p)));
        assert!(src.exists());
    }

    fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::write(src.join("sub").join("b.txt"), "b").unwrap();
        let dst = t.path().join("dst");
        (t, src, dst)
    }

    fn set_readonly(p: &Path, ro: bool) {
        let mut perms = fs::metadata(p).unwrap().permissions();
        perms.set_readonly(ro);
        fs::set_permissions(p, perms).unwrap();
    }

    /// `copy_tracked` to an exact path, which must be free.
    fn copy_tracked(src: &Path, dst: &Path) -> io::Result<CopyLog> {
        let name = dst.file_name().unwrap().to_str().unwrap();
        let (target, copied) = super::copy_tracked(src, dst.parent().unwrap(), name, &[])?;
        assert_eq!(target.as_deref(), Some(dst));
        Ok(copied)
    }

    /// `move_by_copy` to an exact path, which must be free.
    fn move_by_copy(src: &Path, dst: &Path) -> io::Result<Vec<PathBuf>> {
        let name = dst.file_name().unwrap().to_str().unwrap();
        let (target, left) = super::move_by_copy(src, dst.parent().unwrap(), name)?;
        assert_eq!(target.as_deref(), Some(dst));
        Ok(left)
    }

    fn set_modified(p: &Path, time: SystemTime) {
        fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    #[test]
    fn unchanged_tree_is_moved_completely() {
        let (_t, src, dst) = tree();
        let left = move_by_copy(&src, &dst).unwrap();
        assert!(left.is_empty(), "{left:?}");
        assert!(!src.exists());
        assert_eq!(
            fs::read_to_string(dst.join("sub").join("b.txt")).unwrap(),
            "b"
        );
    }

    #[test]
    fn single_file_is_moved() {
        let (_t, src, dst) = tree();
        let left = move_by_copy(&src.join("a.txt"), &dst).unwrap();
        assert!(left.is_empty(), "{left:?}");
        assert!(!src.join("a.txt").exists());
        assert_eq!(fs::read_to_string(&dst).unwrap(), "a");
    }

    #[test]
    fn file_added_after_copy_is_not_deleted() {
        let (_t, src, dst) = tree();
        let copied = copy_tracked(&src, &dst).unwrap();
        fs::write(src.join("sub").join("new.txt"), "new").unwrap();

        let left = remove_copied(copied);

        assert_eq!(
            fs::read_to_string(src.join("sub").join("new.txt")).unwrap(),
            "new"
        );
        assert!(!src.join("a.txt").exists() && !src.join("sub").join("b.txt").exists());
        assert_eq!(left, vec![src.join("sub")]);
    }

    #[test]
    fn file_modified_after_copy_is_not_deleted() {
        let (_t, src, dst) = tree();
        let copied = copy_tracked(&src, &dst).unwrap();
        // Same length, different content and time: only the timestamp gives it away.
        let a = src.join("a.txt");
        let before = fs::metadata(&a).unwrap().modified().unwrap();
        fs::write(&a, "A").unwrap();
        set_modified(&a, before + Duration::from_secs(2));

        let left = remove_copied(copied);

        assert_eq!(fs::read_to_string(src.join("a.txt")).unwrap(), "A");
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "a");
        assert_eq!(left, vec![src.join("a.txt")]);
        assert!(!src.join("sub").exists());
    }

    #[test]
    fn same_size_rewrite_with_restored_mtime_is_not_deleted() {
        let (_t, src, dst) = tree();
        let a = src.join("a.txt");
        let before = fs::metadata(&a).unwrap().modified().unwrap();
        let copied = copy_tracked(&src, &dst).unwrap();
        // A tag editor that "preserves timestamps": same size, same mtime, new content.
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&a, "A").unwrap();
        set_modified(&a, before);

        let left = remove_copied(copied);

        assert_eq!(fs::read_to_string(&a).unwrap(), "A");
        assert_eq!(left, vec![a]);
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_move_copy_removes_its_partial_and_keeps_the_source() {
        use std::os::windows::fs::OpenOptionsExt;
        let (t, src, _dst) = tree();
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        // No sharing at all: the copy of b.txt fails halfway through the tree.
        let guard = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(src.join("sub").join("b.txt"))
            .unwrap();

        let res = super::move_by_copy(&src, &dest, "src");

        drop(guard);
        assert!(res.is_err());
        assert_eq!(
            fs::read_dir(&dest).unwrap().count(),
            0,
            "partial copy removed"
        );
        assert_eq!(fs::read_to_string(src.join("a.txt")).unwrap(), "a");
        assert_eq!(
            fs::read_to_string(src.join("sub").join("b.txt")).unwrap(),
            "b"
        );
    }

    #[test]
    fn a_renamed_single_file_is_still_taken_back_when_its_source_stays() {
        let (_t, src, dst) = tree();
        let copied = copy_tracked(&src.join("a.txt"), &dst).unwrap();
        let refuse = |_: &Path| Err(io::Error::other("in use"));

        assert!(!remove_source_file(&copied.files[0], &refuse));
        assert!(
            !dst.exists(),
            "the stamp follows the rename, so our copy is recognised"
        );
    }

    #[test]
    fn same_content_compares_bytes() {
        let (_t, src, _dst) = tree();
        let (a, b) = (src.join("a.txt"), src.join("sub").join("b.txt"));
        assert!(same_content(&a, &a).unwrap());
        assert!(
            !same_content(&a, &b).unwrap(),
            "same length, different bytes"
        );
        fs::write(&b, "ab").unwrap();
        assert!(!same_content(&a, &b).unwrap(), "different length");
    }

    #[cfg(windows)]
    #[test]
    fn temp_volume_has_a_strong_change_stamp() {
        // The temp folder is on NTFS on every supported Windows setup.
        let (_t, src, _dst) = tree();
        assert!(Stamp::of(&src.join("a.txt")).unwrap().change.is_strong());
    }

    #[test]
    fn destination_is_kept_when_a_failed_remove_took_effect() {
        let (_t, src, dst) = tree();
        let copied = copy_tracked(&src.join("a.txt"), &dst).unwrap();
        // A network share deletes the file, then the reply is lost.
        let flaky = |p: &Path| {
            fs::remove_file(p)?;
            Err(io::Error::other("connection reset"))
        };

        assert!(remove_source_file(&copied.files[0], &flaky));
        assert_eq!(fs::read_to_string(&dst).unwrap(), "a");
    }

    #[test]
    fn destination_is_kept_when_source_changes_during_a_failed_remove() {
        let (_t, src, dst) = tree();
        let a = src.join("a.txt");
        let copied = copy_tracked(&a, &dst).unwrap();
        let rewrite = |p: &Path| {
            fs::write(p, "rewritten")?;
            Err(io::Error::other("in use"))
        };

        assert!(!remove_source_file(&copied.files[0], &rewrite));
        assert_eq!(fs::read_to_string(&a).unwrap(), "rewritten");
        assert_eq!(fs::read_to_string(&dst).unwrap(), "a");
    }

    #[cfg(windows)]
    #[test]
    fn read_only_folder_is_moved() {
        let (_t, src, dst) = tree();
        set_readonly(&src.join("sub"), true);

        let left = move_by_copy(&src, &dst).unwrap();

        assert!(left.is_empty(), "{left:?}");
        assert!(!src.exists());
        let _ = fs::metadata(dst.join("sub")).map(|_| set_readonly(&dst.join("sub"), false));
    }

    #[test]
    fn file_resized_after_copy_is_not_deleted() {
        let (_t, src, dst) = tree();
        let copied = copy_tracked(&src, &dst).unwrap();
        fs::write(src.join("a.txt"), "longer").unwrap();
        let left = remove_copied(copied);
        assert_eq!(fs::read_to_string(src.join("a.txt")).unwrap(), "longer");
        assert_eq!(left, vec![src.join("a.txt")]);
    }

    #[test]
    fn read_only_source_is_moved_and_keeps_attribute() {
        let (_t, src, dst) = tree();
        set_readonly(&src.join("a.txt"), true);

        let left = move_by_copy(&src, &dst).unwrap();

        assert!(left.is_empty(), "{left:?}");
        assert!(!src.exists());
        let moved = dst.join("a.txt");
        assert!(fs::metadata(&moved).unwrap().permissions().readonly());
        set_readonly(&moved, false);
    }

    #[cfg(windows)]
    #[test]
    fn source_in_use_stays_as_the_only_copy() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_t, src, dst) = tree();
        // Readers may share, deleters may not: the copy succeeds, the remove fails.
        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ
            .open(src.join("a.txt"))
            .unwrap();

        let left = move_by_copy(&src, &dst).unwrap();

        assert_eq!(left, vec![src.join("a.txt")]);
        assert!(!dst.join("a.txt").exists(), "exactly one copy must remain");
        assert_eq!(fs::read_to_string(src.join("a.txt")).unwrap(), "a");
        assert_eq!(
            fs::read_to_string(dst.join("sub").join("b.txt")).unwrap(),
            "b"
        );
        assert!(!src.join("sub").exists());
        drop(handle);
    }

    #[cfg(windows)]
    #[test]
    fn read_only_source_in_use_keeps_its_attribute() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_t, src, dst) = tree();
        let ro = src.join("a.txt");
        set_readonly(&ro, true);
        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&ro)
            .unwrap();

        let left = move_by_copy(&src, &dst).unwrap();

        assert_eq!(left, vec![ro.clone()]);
        assert!(fs::metadata(&ro).unwrap().permissions().readonly());
        assert!(!dst.join("a.txt").exists());
        drop(handle);
        set_readonly(&ro, false);
    }

    #[cfg(windows)]
    #[test]
    fn our_copy_is_kept_if_written_to_before_rollback() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_t, src, dst) = tree();
        let copied = copy_tracked(&src, &dst).unwrap();
        fs::write(dst.join("a.txt"), "edited at destination").unwrap();
        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(src.join("a.txt"))
            .unwrap();

        let left = remove_copied(copied);

        assert_eq!(left, vec![src.join("a.txt")]);
        assert_eq!(
            fs::read_to_string(dst.join("a.txt")).unwrap(),
            "edited at destination"
        );
        drop(handle);
    }

    #[cfg(unix)]
    #[test]
    fn link_is_recreated_and_its_target_is_never_copied() {
        let (t, src, dst) = tree();
        let outside = t.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep.txt"), "keep").unwrap();
        std::os::unix::fs::symlink(&outside, src.join("link")).unwrap();

        let left = move_by_copy(&src, &dst).unwrap();

        assert!(left.is_empty(), "{left:?}");
        assert!(!src.exists());
        assert_eq!(fs::read_link(dst.join("link")).unwrap(), outside);
        assert_eq!(
            fs::read_to_string(outside.join("keep.txt")).unwrap(),
            "keep"
        );
    }

    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(made.status.success());
    }

    #[cfg(windows)]
    fn is_link(path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
    }

    #[cfg(windows)]
    #[test]
    fn a_top_level_junction_moves_without_touching_its_target() {
        let (t, src, _dst) = tree();
        let outside = t.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep.txt"), "keep").unwrap();
        let link = src.join("door");
        junction(&link, &outside);

        let (target, left) = super::move_by_copy(&link, t.path(), "moved").unwrap();

        assert_eq!(target, Some(t.path().join("moved")));
        assert!(left.is_empty(), "{left:?}");
        assert!(fs::symlink_metadata(&link).is_err(), "source link gone");
        assert!(is_link(&t.path().join("moved")));
        assert_eq!(
            fs::read_to_string(outside.join("keep.txt")).unwrap(),
            "keep"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_tree_with_a_junction_moves_and_leaves_nothing_behind() {
        let (t, src, dst) = tree();
        let outside = t.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep.txt"), "keep").unwrap();
        junction(&src.join("link"), &outside);

        let left = move_by_copy(&src, &dst).unwrap();

        assert!(left.is_empty(), "{left:?}");
        assert!(!src.exists(), "the whole source folder is gone");
        assert!(is_link(&dst.join("link")));
        assert_eq!(
            fs::read_to_string(dst.join("link").join("keep.txt")).unwrap(),
            "keep"
        );
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "a");
        assert_eq!(
            fs::read_to_string(outside.join("keep.txt")).unwrap(),
            "keep"
        );
    }

    #[cfg(windows)]
    #[test]
    fn removing_a_link_never_clears_its_targets_read_only_flag() {
        use std::cell::Cell;
        let t = tempfile::tempdir().unwrap();
        let folder = t.path().join("folder");
        fs::create_dir(&folder).unwrap();
        set_readonly(&folder, true);
        let link = t.path().join("link");
        junction(&link, &folder);
        let calls = Cell::new(0);

        let res = remove_even_read_only(&link, |_| {
            calls.set(calls.get() + 1);
            Err(ErrorKind::PermissionDenied.into())
        });

        assert!(res.is_err());
        assert_eq!(calls.get(), 1, "no retry through the link");
        assert!(fs::metadata(&folder).unwrap().permissions().readonly());
        set_readonly(&folder, false);
    }

    fn move_by_copy_with_hook(
        src: &Path,
        dest_dir: &Path,
        name: &str,
        hook: impl FnMut(&Path, &Path) -> io::Result<()> + 'static,
    ) -> io::Result<(Option<PathBuf>, Vec<PathBuf>)> {
        let mut log = CopyLog {
            after_flush: Some(Box::new(hook)),
            ..CopyLog::default()
        };
        let target = super::super::copy_tree(src, dest_dir, name, &[], &mut log)?;
        Ok((target, remove_copied(log)))
    }

    #[test]
    fn corrupted_destination_preserves_source_and_cleans_up_partial() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("important.bin");
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        let original = b"verified payload bytes 0123456789";
        fs::write(&src, original).unwrap();

        let err = move_by_copy_with_hook(&src, &dest, "important.bin", |_src, dst| {
            let mut bytes = fs::read(dst)?;
            bytes[0] ^= 0xFF;
            fs::write(dst, bytes)
        })
        .unwrap_err();

        assert_eq!(err.kind(), ErrorKind::InvalidData);
        let msg = err.to_string();
        assert!(msg.contains("important.bin"), "{msg}");
        assert!(msg.contains("original file was kept"), "{msg}");
        assert_eq!(fs::read(&src).unwrap(), original);
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    }

    #[test]
    fn truncated_destination_preserves_source_and_cleans_up_partial() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("report.txt");
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        let original = "complete document contents that must not be lost";
        fs::write(&src, original).unwrap();

        let err = move_by_copy_with_hook(&src, &dest, "report.txt", |_src, dst| {
            fs::OpenOptions::new().write(true).open(dst)?.set_len(5)
        })
        .unwrap_err();

        assert_eq!(err.kind(), ErrorKind::InvalidData);
        assert_eq!(fs::read_to_string(&src).unwrap(), original);
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    }

    #[test]
    fn corrupted_file_mid_tree_preserves_all_sources_and_cleans_up_partial_tree() {
        let (t, src, _dst) = tree();
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();

        let err = move_by_copy_with_hook(&src, &dest, "src", |s, dst| {
            if s.file_name().is_some_and(|n| n == "b.txt") {
                fs::write(dst, "X")?;
            }
            Ok(())
        })
        .unwrap_err();

        assert_eq!(err.kind(), ErrorKind::InvalidData);
        assert!(err.to_string().contains("b.txt"), "{err}");
        assert_eq!(fs::read_to_string(src.join("a.txt")).unwrap(), "a");
        assert_eq!(
            fs::read_to_string(src.join("sub").join("b.txt")).unwrap(),
            "b"
        );
        assert_eq!(
            fs::read_dir(&dest).unwrap().count(),
            0,
            "entire partial tree must be removed on verification failure"
        );
    }

    #[test]
    fn corrupted_readonly_destination_is_cleaned_up_and_preserves_source() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("locked.txt");
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(&src, "precious").unwrap();
        set_readonly(&src, true);

        let err = move_by_copy_with_hook(&src, &dest, "locked.txt", |_src, dst| {
            set_readonly(dst, false);
            fs::write(dst, "corrupt!")?;
            set_readonly(dst, true);
            Ok(())
        })
        .unwrap_err();

        assert_eq!(err.kind(), ErrorKind::InvalidData);
        assert_eq!(fs::read_to_string(&src).unwrap(), "precious");
        assert!(fs::metadata(&src).unwrap().permissions().readonly());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
        set_readonly(&src, false);
    }

    #[test]
    fn destination_truncated_before_source_removal_preserves_source() {
        let (_t, src, dst) = tree();
        let a = src.join("a.txt");
        fs::write(&a, "full content").unwrap();
        let copied = copy_tracked(&src, &dst).unwrap();

        fs::OpenOptions::new()
            .write(true)
            .open(dst.join("a.txt"))
            .unwrap()
            .set_len(2)
            .unwrap();

        let left = remove_copied(copied);

        assert_eq!(left, vec![a.clone()]);
        assert_eq!(fs::read_to_string(&a).unwrap(), "full content");
    }

    #[test]
    fn multi_chunk_move_reports_exact_progress_without_double_counting() {
        use std::sync::Arc;
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("large.bin");
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        // > 1 MiB so the copy and verification loops each span multiple chunks.
        let payload: Vec<u8> = (0..1_200_000_usize)
            .map(|i| u8::try_from(i % 251).unwrap())
            .collect();
        fs::write(&src, &payload).unwrap();

        let progress = Arc::new(super::super::progress::Progress::default());
        progress.set_totals(payload.len() as u64, 1);

        let (target, left) = super::super::progress::scope(&progress, || {
            super::move_by_copy(&src, &dest, "large.bin").unwrap()
        });

        assert!(left.is_empty(), "{left:?}");
        assert!(!src.exists());
        assert_eq!(progress.bytes(), payload.len() as u64);
        assert_eq!(fs::read(target.unwrap()).unwrap(), payload);
    }

    #[test]
    fn cancel_during_verification_aborts_cleans_up_and_preserves_source() {
        use std::sync::Arc;
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("cancel.bin");
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(&src, "do not delete me").unwrap();

        let progress = Arc::new(super::super::progress::Progress::default());
        let trigger = Arc::clone(&progress);

        let err = super::super::progress::scope(&progress, || {
            move_by_copy_with_hook(&src, &dest, "cancel.bin", move |_src, _dst| {
                trigger.cancel();
                Ok(())
            })
        })
        .unwrap_err();

        assert!(super::super::progress::is_cancelled_error(&err), "{err}");
        assert_eq!(fs::read_to_string(&src).unwrap(), "do not delete me");
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    }

    #[test]
    fn zero_byte_file_cross_volume_move_succeeds_and_verifies() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("empty.txt");
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(&src, "").unwrap();

        let (target, left) = super::move_by_copy(&src, &dest, "empty.txt").unwrap();

        assert!(left.is_empty(), "{left:?}");
        assert!(!src.exists());
        assert_eq!(fs::read(target.unwrap()).unwrap(), b"");
    }

    #[test]
    fn remove_if_ours_never_deletes_foreign_file_when_id_is_zero_or_missing() {
        let t = tempfile::tempdir().unwrap();
        let foreign = t.path().join("foreign.txt");
        fs::write(&foreign, "user data").unwrap();

        let missing_id = FileSnapshot {
            id: None,
            len: Some(9),
            modified: fs::metadata(&foreign).unwrap().modified().ok(),
        };
        let _ = remove_if_ours_or_note(&foreign, &missing_id, io::Error::other("boom"));
        assert_eq!(fs::read_to_string(&foreign).unwrap(), "user data");

        let zero_id_mismatch = FileSnapshot {
            id: Some((1, 0)),
            len: Some(999),
            modified: None,
        };
        let _ = remove_if_ours_or_note(&foreign, &zero_id_mismatch, io::Error::other("boom"));
        assert_eq!(fs::read_to_string(&foreign).unwrap(), "user data");
    }

    #[test]
    fn verify_destination_rejects_swapped_destination_file_and_preserves_replacement() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("orig.txt");
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(&src, "original").unwrap();

        let swapped_path = std::sync::Arc::new(std::sync::Mutex::new(None));
        let swapped_clone = std::sync::Arc::clone(&swapped_path);
        let err = move_by_copy_with_hook(&src, &dest, "orig.txt", move |_s, dst| {
            // Replace our newly-created partial file with a different file (new file id).
            // Made while the old file still exists, so it gets a new file id: removing first lets
            // Linux hand the same inode straight back, and the swap would go unnoticed by id.
            let swap = dst.with_extension("swap");
            fs::write(&swap, "foreign replacement")?;
            fs::rename(&swap, dst)?;
            *swapped_clone.lock().unwrap() = Some(dst.to_path_buf());
            Ok(())
        })
        .unwrap_err();

        assert_eq!(err.kind(), ErrorKind::InvalidData);
        assert!(
            err.to_string().contains("changed during verification"),
            "{err}"
        );
        assert_eq!(fs::read_to_string(&src).unwrap(), "original");
        let replacement = swapped_path.lock().unwrap().clone().unwrap();
        assert_eq!(
            fs::read_to_string(&replacement).unwrap(),
            "foreign replacement",
            "cleanup must never delete a foreign file swapped in at dst"
        );
    }

    #[cfg(windows)]
    #[test]
    fn cloud_only_source_is_refused_without_hydrating_or_deleting() {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Storage::FileSystem::SetFileAttributesW;
        use windows::core::PCWSTR;
        const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;

        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("cloud.txt");
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(&src, "placeholder").unwrap();

        let wide: Vec<u16> = src
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is NUL-terminated and outlives the call.
        unsafe {
            SetFileAttributesW(
                PCWSTR(wide.as_ptr()),
                windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(
                    FILE_ATTRIBUTE_OFFLINE,
                ),
            )
        }
        .unwrap();

        let err = super::move_by_copy(&src, &dest, "cloud.txt").unwrap_err();

        assert_eq!(err.kind(), ErrorKind::Unsupported);
        assert!(err.to_string().contains("only in the cloud"), "{err}");
        assert!(src.exists());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn single_file_cleanup_failure_reports_leftover_partial_path() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("held.txt");
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(&src, "keep me").unwrap();

        let held: std::sync::Arc<std::sync::Mutex<Option<fs::File>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let held_clone = std::sync::Arc::clone(&held);
        let err = move_by_copy_with_hook(&src, &dest, "held.txt", move |_s, dst| {
            // Corrupt dst, then hold it open without delete sharing so cleanup cannot remove it.
            fs::write(dst, "bad!!!!")?;
            let lock = fs::OpenOptions::new()
                .read(true)
                .share_mode(1) // FILE_SHARE_READ (no delete share)
                .open(dst)?;
            *held_clone.lock().unwrap() = Some(lock);
            Ok(())
        })
        .unwrap_err();

        drop(held.lock().unwrap().take());
        assert_eq!(err.kind(), ErrorKind::InvalidData);
        assert!(
            err.to_string().contains("Part of the copy remains at"),
            "{err}"
        );
        assert_eq!(fs::read_to_string(&src).unwrap(), "keep me");
    }

    #[cfg(windows)]
    #[test]
    fn cross_volume_move_preserves_windows_hidden_and_zone_identifier() {
        use std::os::windows::ffi::OsStrExt;
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW};
        use windows::core::PCWSTR;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("downloaded.txt");
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(&src, "hello").unwrap();

        let mut ads = src.as_os_str().to_owned();
        ads.push(":Zone.Identifier");
        fs::write(PathBuf::from(&ads), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();

        let wide: Vec<u16> = src
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is NUL-terminated and outlives the call.
        unsafe {
            SetFileAttributesW(
                PCWSTR(wide.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_HIDDEN),
            )
        }
        .unwrap();

        let (target, left) = super::move_by_copy(&src, &dest, "downloaded.txt").unwrap();
        let moved = target.unwrap();

        assert!(left.is_empty(), "{left:?}");
        assert!(!src.exists());
        assert_ne!(
            fs::metadata(&moved).unwrap().file_attributes() & FILE_ATTRIBUTE_HIDDEN,
            0,
            "HIDDEN attribute must be preserved"
        );
        let mut dst_ads = moved.as_os_str().to_owned();
        dst_ads.push(":Zone.Identifier");
        assert_eq!(
            fs::read_to_string(PathBuf::from(&dst_ads)).unwrap(),
            "[ZoneTransfer]\r\nZoneId=3\r\n"
        );
    }

    #[cfg(windows)]
    #[test]
    fn weak_dst_stamp_checks_content_before_deleting_strong_src() {
        let t = tempfile::tempdir().unwrap();
        let (src, dst) = (t.path().join("a.txt"), t.path().join("b.txt"));
        fs::write(&src, "aaaa").unwrap();
        fs::write(&dst, "aaaa").unwrap();
        let before = fs::metadata(&dst).unwrap().modified().unwrap();
        fs::write(&dst, "XXXX").unwrap();
        set_modified(&dst, before);
        let actual_dst = Stamp::of(&dst).unwrap();
        let dst_stamp = Stamp {
            change: actual_dst.change.with_weak(),
            ..actual_dst
        };
        let file = CopiedFile {
            src_stamp: Stamp::of(&src).unwrap(),
            dst_stamp,
            src: src.clone(),
            dst: dst.clone(),
        };
        assert!(file.src_stamp.change.is_strong());
        assert!(!file.dst_stamp.change.is_strong());
        assert!(!same_content(&src, &dst).unwrap());

        assert!(
            !remove_source_file(&file, &|p| fs::remove_file(p)),
            "strong src must not be deleted when weak dst content differs"
        );
        assert_eq!(fs::read_to_string(&src).unwrap(), "aaaa");
    }

    #[cfg(unix)]
    #[test]
    fn cross_volume_move_preserves_unix_xattrs() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("tagged.txt");
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(&src, "hello").unwrap();

        if xattr::set(&src, "user.folio_test", b"tag-value").is_err() {
            // Some tmpfs/container mounts disallow user.* xattrs; skip cleanly.
            return;
        }

        let (target, left) = super::move_by_copy(&src, &dest, "tagged.txt").unwrap();
        let moved = target.unwrap();

        assert!(left.is_empty(), "{left:?}");
        assert!(!src.exists());
        assert_eq!(
            xattr::get(&moved, "user.folio_test").unwrap().as_deref(),
            Some(b"tag-value".as_slice())
        );
    }
}
