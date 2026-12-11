//! Comparing two folders. The walk only reads: it never follows a link or junction, never
//! lists a folder or reads a file that is only in the cloud, and reports what it could not
//! read instead of guessing. [`plan`] checks what a "copy to the other folder" would take,
//! again from disk, before the operations queue touches anything.

use crate::ops::conflicts::{self, Conflict};
use crate::{checksum, cleanup, fs};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::fs as stdfs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// At most this many differing rows, and as many identical ones, are sent: more than a
/// person can go through, and a bound on what the window has to hold.
pub const MAX_ROWS: usize = 50_000;

const BATCH: usize = 256;
const FLUSH_EVERY: Duration = Duration::from_millis(100);

/// Times this close are the same: FAT and exFAT drives keep them to two seconds.
const SAME_TIME_MS: u64 = 2_000;

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    /// Read files of equal size and compare their SHA-256, instead of trusting their times.
    pub contents: bool,
    /// Compare hidden items too.
    pub hidden: bool,
}

/// What an item is, seen from the left folder to the right one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Only in the right folder.
    Added,
    /// Only in the left folder.
    Removed,
    Modified,
    Identical,
    /// Could not be compared; [`Row::note`] says why.
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Right,
}

/// Why a row needs a word of explanation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Note {
    /// A link or junction: compared by where it points, never followed.
    Link,
    /// A file on one side, a folder or a link on the other.
    Kind,
    /// Only in the cloud, so its content was not read.
    Cloud,
    /// A name that is not valid Unicode, which the window can't send back to be copied.
    Name,
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// Path below the compared folders.
    pub path: String,
    pub status: Status,
    pub is_dir: bool,
    pub left_size: Option<u64>,
    pub right_size: Option<u64>,
    pub left_modified: Option<u64>,
    pub right_modified: Option<u64>,
    /// The side changed later, when the two times differ.
    pub newer: Option<Side>,
    pub note: Option<Note>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub scanned: u64,
    /// Identical items found, including any past [`MAX_ROWS`].
    pub identical: u64,
    pub cancelled: bool,
    /// More rows were found than were sent.
    pub truncated: bool,
}

fn refused(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn is_real_dir(meta: &stdfs::Metadata) -> bool {
    meta.is_dir() && !meta.file_type().is_symlink()
}

/// Both must be real folders on this disk, and neither inside the other.
fn check_roots(left: &Path, right: &Path) -> io::Result<()> {
    for root in [left, right] {
        let meta = stdfs::symlink_metadata(root)?;
        if meta.file_type().is_symlink() {
            return Err(refused(format!(
                "\"{}\" is a link; Folio does not follow links when comparing",
                name_of(root)
            )));
        }
        if !meta.is_dir() {
            return Err(refused(format!("\"{}\" is not a folder", name_of(root))));
        }
        if cleanup::cloud_only_attributes(&meta) {
            return Err(refused(format!(
                "\"{}\" is only in the cloud; comparing it would download it",
                name_of(root)
            )));
        }
    }
    let (a, b) = (stdfs::canonicalize(left)?, stdfs::canonicalize(right)?);
    if a == b {
        return Err(refused("Both sides are the same folder"));
    }
    if a.starts_with(&b) || b.starts_with(&a) {
        return Err(refused("One folder is inside the other"));
    }
    Ok(())
}

type Listing = BTreeMap<OsString, stdfs::Metadata>;

/// Everything in `dir`, links as themselves. Any failure fails the whole listing: half a
/// listing would show the rest as missing.
fn list(dir: &Path) -> io::Result<Listing> {
    stdfs::read_dir(dir)?
        .map(|item| {
            let item = item?;
            Ok((item.file_name(), item.metadata()?))
        })
        .collect()
}

type Pair = (OsString, Option<stdfs::Metadata>, Option<stdfs::Metadata>);

/// Matches the names of two listings: exactly first, then, where the system ignores letter
/// case, by their lower case.
fn pair(left: Listing, mut right: Listing) -> Vec<Pair> {
    let mut pairs: Vec<Pair> = Vec::new();
    let mut alone = Vec::new();
    for (name, meta) in left {
        match right.remove(&name) {
            Some(other) => pairs.push((name, Some(meta), Some(other))),
            None => alone.push((name, meta)),
        }
    }
    let folded: HashMap<String, OsString> = if cfg!(windows) {
        right
            .keys()
            .map(|n| (n.to_string_lossy().to_lowercase(), n.clone()))
            .collect()
    } else {
        HashMap::new()
    };
    for (name, meta) in alone {
        let other = folded
            .get(&name.to_string_lossy().to_lowercase())
            .and_then(|n| right.remove(n));
        pairs.push((name, Some(meta), other));
    }
    pairs.extend(right.into_iter().map(|(n, m)| (n, None, Some(m))));
    pairs.sort_by_cached_key(|(n, ..)| n.to_string_lossy().to_lowercase());
    pairs
}

fn millis(meta: &stdfs::Metadata) -> Option<u64> {
    let since = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

fn size(meta: &stdfs::Metadata) -> Option<u64> {
    meta.is_file().then_some(meta.len())
}

fn row(
    path: String,
    status: Status,
    a: Option<&stdfs::Metadata>,
    b: Option<&stdfs::Metadata>,
) -> Row {
    let (left_modified, right_modified) = (a.and_then(millis), b.and_then(millis));
    let newer = match (left_modified, right_modified) {
        (Some(l), Some(r)) if l.abs_diff(r) > SAME_TIME_MS => {
            Some(if l > r { Side::Left } else { Side::Right })
        }
        _ => None,
    };
    Row {
        path,
        status,
        is_dir: a.or(b).is_some_and(is_real_dir),
        left_size: a.and_then(size),
        right_size: b.and_then(size),
        left_modified,
        right_modified,
        newer,
        note: None,
    }
}

fn noted(mut row: Row, note: Note) -> Row {
    row.note = Some(note);
    row
}

/// What comparing one name came to.
enum Found {
    Row(Row),
    /// A folder on both sides: compare what is in it.
    Walk,
    Cancelled,
}

struct Walk<'a> {
    left: &'a Path,
    right: &'a Path,
    options: Options,
    cancel: &'a AtomicBool,
}

impl Walk<'_> {
    fn compare_one(
        &self,
        rel: &Path,
        a: Option<&stdfs::Metadata>,
        b: Option<&stdfs::Metadata>,
    ) -> Found {
        let path = rel.to_string_lossy().into_owned();
        let (Some(a), Some(b)) = (a, b) else {
            let status = if a.is_some() {
                Status::Removed
            } else {
                Status::Added
            };
            let found = row(path, status, a, b);
            let meta = a.or(b);
            return Found::Row(match meta {
                Some(m) if m.file_type().is_symlink() => noted(found, Note::Link),
                Some(m) if cleanup::cloud_only_attributes(m) => noted(found, Note::Cloud),
                _ => found,
            });
        };
        let (link_a, link_b) = (a.file_type().is_symlink(), b.file_type().is_symlink());
        if link_a || link_b {
            if !(link_a && link_b) {
                return Found::Row(noted(
                    row(path, Status::Modified, Some(a), Some(b)),
                    Note::Kind,
                ));
            }
            let target = |root: &Path| stdfs::read_link(root.join(rel)).ok();
            let status = match (target(self.left), target(self.right)) {
                (Some(x), Some(y)) if x == y => Status::Identical,
                (Some(_), Some(_)) => Status::Modified,
                _ => Status::Skipped,
            };
            return Found::Row(noted(row(path, status, Some(a), Some(b)), Note::Link));
        }
        let cloud = cleanup::cloud_only_attributes(a) || cleanup::cloud_only_attributes(b);
        if a.is_dir() && b.is_dir() {
            // Listing a folder that is only in the cloud makes the sync provider fetch it.
            if cloud {
                return Found::Row(noted(
                    row(path, Status::Skipped, Some(a), Some(b)),
                    Note::Cloud,
                ));
            }
            return Found::Walk;
        }
        if a.is_dir() || b.is_dir() {
            return Found::Row(noted(
                row(path, Status::Modified, Some(a), Some(b)),
                Note::Kind,
            ));
        }
        if !a.is_file() || !b.is_file() {
            return Found::Row(noted(
                row(path, Status::Skipped, Some(a), Some(b)),
                Note::Unreadable,
            ));
        }
        self.compare_files(path, rel, a, b, cloud)
    }

    fn compare_files(
        &self,
        path: String,
        rel: &Path,
        a: &stdfs::Metadata,
        b: &stdfs::Metadata,
        cloud: bool,
    ) -> Found {
        let mut found = row(path, Status::Identical, Some(a), Some(b));
        if a.len() != b.len() {
            found.status = Status::Modified;
        } else if self.options.contents && !cloud {
            let hash = |root: &Path| checksum::digests(&root.join(rel), false, self.cancel);
            match hash(self.left).and_then(|x| Ok((x, hash(self.right)?))) {
                Ok((Some(x), Some(y))) => {
                    if x.sha256 != y.sha256 {
                        found.status = Status::Modified;
                    }
                }
                Ok(_) => return Found::Cancelled,
                Err(_) => {
                    found.status = Status::Skipped;
                    found.note = Some(Note::Unreadable);
                }
            }
        } else if found.left_modified.is_none()
            || found.right_modified.is_none()
            || found.newer.is_some()
        {
            found.status = Status::Modified;
        }
        if cloud {
            found.note = Some(Note::Cloud);
        }
        Found::Row(found)
    }
}

/// Collects rows and hands them to `send` in batches, up to [`MAX_ROWS`] of each sort.
struct Sink<'a> {
    send: &'a mut dyn FnMut(Vec<Row>) -> bool,
    batch: Vec<Row>,
    last: Instant,
    differing: usize,
    out: Outcome,
}

impl Sink<'_> {
    fn push(&mut self, row: Row) {
        let sent = if row.status == Status::Identical {
            self.out.identical += 1;
            usize::try_from(self.out.identical).unwrap_or(usize::MAX)
        } else {
            self.differing += 1;
            self.differing
        };
        if sent > MAX_ROWS {
            self.out.truncated = true;
            return;
        }
        self.batch.push(row);
        if self.batch.len() >= BATCH {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if !self.batch.is_empty() && !(self.send)(std::mem::take(&mut self.batch)) {
            self.out.cancelled = true;
        }
        self.last = Instant::now();
    }
}

/// Compares everything below `left` with everything below `right`. A folder that is only on
/// one side is one row; its contents are not walked. `send` returns false when nobody is
/// listening any more, which stops the walk like a cancel.
///
/// Fails if the two can't be compared at all.
pub fn compare(
    left: &Path,
    right: &Path,
    options: Options,
    cancel: &AtomicBool,
    send: &mut dyn FnMut(Vec<Row>) -> bool,
) -> io::Result<Outcome> {
    check_roots(left, right)?;
    let walk = Walk {
        left,
        right,
        options,
        cancel,
    };
    let mut sink = Sink {
        send,
        batch: Vec::new(),
        last: Instant::now(),
        differing: 0,
        out: Outcome::default(),
    };
    let mut folders = vec![PathBuf::new()];
    'walk: while let Some(folder) = folders.pop() {
        if cancel.load(Ordering::Relaxed) || sink.out.cancelled {
            sink.out.cancelled = true;
            break;
        }
        let listings = list(&left.join(&folder)).and_then(|a| Ok((a, list(&right.join(&folder))?)));
        let (a, b) = match listings {
            Ok(both) => both,
            Err(e) if folder.as_os_str().is_empty() => return Err(e),
            Err(_) => {
                let mut skipped = row(
                    folder.to_string_lossy().into_owned(),
                    Status::Skipped,
                    None,
                    None,
                );
                skipped.is_dir = true;
                sink.push(noted(skipped, Note::Unreadable));
                continue;
            }
        };
        let mut below = Vec::new();
        for (name, a, b) in pair(a, b) {
            if cancel.load(Ordering::Relaxed) || sink.out.cancelled {
                sink.out.cancelled = true;
                break 'walk;
            }
            // Left out only when hidden wherever it is: hidden on one side is still there.
            let hidden = |m: &Option<stdfs::Metadata>| {
                m.as_ref()
                    .is_none_or(|m| fs::entry_from(name.to_string_lossy().into_owned(), m).hidden)
            };
            if !options.hidden && hidden(&a) && hidden(&b) {
                continue;
            }
            sink.out.scanned += 1;
            let rel = folder.join(&name);
            match walk.compare_one(&rel, a.as_ref(), b.as_ref()) {
                Found::Row(mut row) => {
                    if rel.to_str().is_none() {
                        row.note = Some(Note::Name);
                    }
                    sink.push(row);
                }
                Found::Walk => below.push(rel),
                Found::Cancelled => {
                    sink.out.cancelled = true;
                    break 'walk;
                }
            }
            if sink.last.elapsed() >= FLUSH_EVERY {
                sink.flush();
            }
        }
        folders.extend(below.into_iter().rev());
    }
    sink.flush();
    Ok(sink.out)
}

/// One item a "copy to the other folder" would take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Path below the compared folders.
    pub path: String,
    pub source: PathBuf,
}

/// The items that go into one folder of the other side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub dest: PathBuf,
    pub items: Vec<Item>,
}

impl Group {
    pub fn sources(&self) -> Vec<PathBuf> {
        self.items.iter().map(|i| i.source.clone()).collect()
    }
}

/// The folder `rel` below `root`, checking that every step down is a real folder: a link or
/// junction put there since the comparison would send the copy somewhere else.
fn real_folder(root: &Path, rel: &Path) -> io::Result<PathBuf> {
    let mut at = root.to_path_buf();
    for part in rel.components() {
        at.push(part);
        let ok = stdfs::symlink_metadata(&at)
            .is_ok_and(|m| is_real_dir(&m) && !cleanup::cloud_only_attributes(&m));
        if !ok {
            return Err(changed(&at));
        }
    }
    Ok(at)
}

fn changed(path: &Path) -> io::Error {
    refused(format!(
        "\"{}\" changed since the folders were compared. Compare them again.",
        name_of(path)
    ))
}

/// Copying a folder reads every file in it, so one that holds anything only in the cloud is
/// refused rather than downloaded. Links are not entered, and a cloud-only folder is not
/// listed.
fn refuse_cloud_inside(folder: &Path) -> io::Result<()> {
    let mut folders = vec![folder.to_path_buf()];
    while let Some(at) = folders.pop() {
        for (name, meta) in list(&at)? {
            if cleanup::cloud_only_attributes(&meta) {
                return Err(refused(format!(
                    "\"{}\" holds items that are only in the cloud. Nothing was copied: make them \
                     available on this device first.",
                    name_of(folder)
                )));
            }
            if is_real_dir(&meta) {
                folders.push(at.join(name));
            }
        }
    }
    Ok(())
}

/// Where each of `rels` under `from` is to be copied under `to`. All or nothing: any item
/// that is gone, is a link or only in the cloud, or would replace a folder or put one where
/// something already is, fails the whole plan.
pub fn plan(from: &Path, to: &Path, rels: &[String]) -> io::Result<Vec<Group>> {
    check_roots(from, to)?;
    let mut groups: BTreeMap<PathBuf, Vec<Item>> = BTreeMap::new();
    let mut seen = std::collections::HashSet::new();
    // Each folder is checked once, however many of its items are taken.
    let mut checked: HashMap<&Path, PathBuf> = HashMap::new();
    for text in rels {
        let rel = Path::new(text);
        let plain = rel.components().all(|c| matches!(c, Component::Normal(_)));
        let parent = rel.parent().filter(|_| plain && rel.file_name().is_some());
        let Some(parent) = parent else {
            return Err(refused(format!("\"{text}\" is not an item in the folder")));
        };
        if !seen.insert(rel) {
            continue;
        }
        let dest = if let Some(dest) = checked.get(parent) {
            dest.clone()
        } else {
            real_folder(from, parent)?;
            let dest = real_folder(to, parent)?;
            checked.insert(parent, dest.clone());
            dest
        };
        let source = from.join(rel);
        let meta = stdfs::symlink_metadata(&source).map_err(|_| changed(&source))?;
        let copyable = meta.is_file() || is_real_dir(&meta);
        if !copyable || cleanup::cloud_only_attributes(&meta) {
            return Err(changed(&source));
        }
        if meta.is_dir() {
            refuse_cloud_inside(&source)?;
        }
        let target = to.join(rel);
        // Replacing a file that is only in the cloud may leave nothing in the Recycle Bin.
        if let Ok(there) = stdfs::symlink_metadata(&target)
            && !(meta.is_file() && there.is_file() && !cleanup::cloud_only_attributes(&there))
        {
            return Err(changed(&target));
        }
        groups.entry(dest).or_default().push(Item {
            path: text.clone(),
            source,
        });
    }
    Ok(groups
        .into_iter()
        .map(|(dest, items)| Group { dest, items })
        .collect())
}

/// An item to be copied whose name is already taken on the other side.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clash {
    /// Path below the compared folders.
    pub path: String,
    pub conflict: Conflict,
}

/// The questions to ask before copying `rels` from `from` to `to`.
pub fn clashes(from: &Path, to: &Path, rels: &[String]) -> io::Result<Vec<Clash>> {
    let mut found = Vec::new();
    for group in plan(from, to, rels)? {
        let paths: HashMap<&Path, &str> = group
            .items
            .iter()
            .map(|i| (i.source.as_path(), i.path.as_str()))
            .collect();
        for conflict in conflicts::find(&group.sources(), &group.dest) {
            if let Some(path) = paths.get(conflict.source.as_path()) {
                found.push(Clash {
                    path: (*path).to_owned(),
                    conflict,
                });
            }
        }
    }
    Ok(found)
}

/// Gives each copied file the modified time of its source, so a second comparison sees the
/// two as the same. Windows and macOS copies keep it already; Linux ones don't.
pub fn keep_times(pairs: &[(PathBuf, PathBuf)]) {
    let mut left: Vec<(PathBuf, PathBuf)> = pairs.to_vec();
    while let Some((from, to)) = left.pop() {
        let (Ok(a), Ok(b)) = (stdfs::symlink_metadata(&from), stdfs::symlink_metadata(&to)) else {
            continue;
        };
        if is_real_dir(&a) && is_real_dir(&b) && !cleanup::cloud_only_attributes(&a) {
            let Ok(items) = stdfs::read_dir(&from) else {
                continue;
            };
            left.extend(items.flatten().map(|i| (i.path(), to.join(i.file_name()))));
        } else if a.is_file() && b.is_file() && a.len() == b.len() {
            let _ = set_time_if_off(&to, &a, &b);
        }
    }
}

fn set_time_if_off(to: &Path, from: &stdfs::Metadata, now: &stdfs::Metadata) -> io::Result<()> {
    let wanted: SystemTime = from.modified()?;
    if millis(from)
        .zip(millis(now))
        .is_some_and(|(a, b)| a.abs_diff(b) <= SAME_TIME_MS)
    {
        return Ok(());
    }
    // Unix lets the owner set the time through a read handle, so a read-only copy gets it
    // too; Windows needs write access (and its copies keep the time already).
    stdfs::File::options()
        .read(true)
        .write(cfg!(windows))
        .open(to)?
        .set_modified(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops;

    /// A time well in the past that every file made by [`write`] carries.
    const BASE_MS: u64 = 1_700_000_000_000;

    const PLAIN: Options = Options {
        contents: false,
        hidden: false,
    };
    const CONTENTS: Options = Options {
        contents: true,
        hidden: false,
    };
    const HIDDEN: Options = Options {
        contents: false,
        hidden: true,
    };

    fn set_ms(path: &Path, ms: u64) {
        stdfs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_millis(ms))
            .unwrap();
    }

    fn time_of(path: &Path) -> u64 {
        millis(&stdfs::symlink_metadata(path).unwrap()).unwrap()
    }

    fn write(path: &Path, content: &str) {
        stdfs::create_dir_all(path.parent().unwrap()).unwrap();
        stdfs::write(path, content).unwrap();
        set_ms(path, BASE_MS);
    }

    /// A temp dir with an empty `left` and `right` in it.
    fn sides() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let (left, right) = (t.path().join("left"), t.path().join("right"));
        stdfs::create_dir(&left).unwrap();
        stdfs::create_dir(&right).unwrap();
        (t, left, right)
    }

    /// `a/b` written with this system's separator, as rows write it.
    fn rel(path: &str) -> String {
        path.split('/')
            .collect::<PathBuf>()
            .to_string_lossy()
            .into_owned()
    }

    fn rels(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| rel(p)).collect()
    }

    fn run(left: &Path, right: &Path, options: Options) -> (Vec<Row>, Outcome) {
        let mut rows = Vec::new();
        let outcome = compare(
            left,
            right,
            options,
            &AtomicBool::new(false),
            &mut |batch| {
                rows.extend(batch);
                true
            },
        )
        .unwrap();
        rows.sort_by(|a, b| a.path.cmp(&b.path));
        (rows, outcome)
    }

    type Brief = (String, Status, Option<Note>);

    fn brief(rows: &[Row]) -> Vec<Brief> {
        rows.iter()
            .map(|r| (r.path.clone(), r.status, r.note))
            .collect()
    }

    fn want(path: &str, status: Status, note: Option<Note>) -> Brief {
        (rel(path), status, note)
    }

    fn row_of<'a>(rows: &'a [Row], path: &str) -> &'a Row {
        let path = rel(path);
        rows.iter()
            .find(|r| r.path == path)
            .unwrap_or_else(|| panic!("no row for {path}: {rows:?}"))
    }

    /// A junction on Windows (needs no rights), a symlink elsewhere.
    fn link_dir(link: &Path, target: &Path) {
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .unwrap();
            assert!(made.status.success(), "mklink /J failed");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    #[cfg(windows)]
    fn set_attributes(path: &Path, attributes: u32) {
        use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW};
        use windows::core::HSTRING;
        // SAFETY: the HSTRING is NUL-terminated and outlives the call.
        unsafe {
            SetFileAttributesW(
                &HSTRING::from(path.as_os_str()),
                FILE_FLAGS_AND_ATTRIBUTES(attributes),
            )
        }
        .unwrap();
    }

    /// Marks `path` the way a cloud provider marks what is not on this disk.
    #[cfg(windows)]
    fn make_placeholder(path: &Path) {
        const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
        set_attributes(path, FILE_ATTRIBUTE_OFFLINE);
    }

    /// Opens a file or folder so that no one else can read, list, write or delete it.
    #[cfg(windows)]
    fn hold_exclusively(path: &Path) -> stdfs::File {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        let held = stdfs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .unwrap();
        if path.is_dir() {
            assert!(stdfs::read_dir(path).is_err(), "nobody else can list it");
        } else {
            assert!(stdfs::File::open(path).is_err(), "nobody else can open it");
        }
        held
    }

    // Statuses

    #[cfg(windows)]
    #[test]
    fn a_folder_holding_something_only_in_the_cloud_is_not_copied() {
        let (_t, left, right) = sides();
        write(&left.join("only/deep/a.bin"), "online");
        make_placeholder(&left.join("only/deep/a.bin"));
        let _held = hold_exclusively(&left.join("only/deep/a.bin"));
        let refused = plan(&left, &right, &rels(&["only"])).unwrap_err();
        assert!(
            refused.to_string().contains("only in the cloud"),
            "{refused}"
        );

        write(&left.join("tree/sub/b.bin"), "online");
        make_placeholder(&left.join("tree/sub"));
        let _held = hold_exclusively(&left.join("tree/sub"));
        let refused = plan(&left, &right, &rels(&["tree"])).unwrap_err();
        assert!(
            refused.to_string().contains("only in the cloud"),
            "{refused}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_file_only_in_the_cloud_is_not_replaced() {
        let (_t, left, right) = sides();
        write(&left.join("a.txt"), "newer");
        write(&right.join("a.txt"), "online");
        make_placeholder(&right.join("a.txt"));
        assert!(plan(&left, &right, &rels(&["a.txt"])).is_err());
    }

    #[test]
    fn items_are_added_removed_modified_or_identical_seen_from_the_left() {
        let (_t, left, right) = sides();
        write(&left.join("gone.txt"), "left only");
        write(&right.join("new.txt"), "right only!");
        write(&left.join("sub/size.txt"), "short");
        write(&right.join("sub/size.txt"), "much longer");
        write(&left.join("sub/deeper/same.txt"), "same");
        write(&right.join("sub/deeper/same.txt"), "same");

        let (rows, out) = run(&left, &right, PLAIN);

        assert_eq!(
            brief(&rows),
            [
                want("gone.txt", Status::Removed, None),
                want("new.txt", Status::Added, None),
                want("sub/deeper/same.txt", Status::Identical, None),
                want("sub/size.txt", Status::Modified, None),
            ]
        );
        let gone = row_of(&rows, "gone.txt");
        assert_eq!((gone.left_size, gone.right_size), (Some(9), None));
        let new = row_of(&rows, "new.txt");
        assert_eq!((new.left_size, new.right_size), (None, Some(11)));
        let size = row_of(&rows, "sub/size.txt");
        assert_eq!((size.left_size, size.right_size), (Some(5), Some(11)));
        assert_eq!(size.newer, None);
        // Four rows and the two folders walked into.
        assert_eq!((out.scanned, out.identical), (6, 1));
        assert!(!out.cancelled && !out.truncated);
    }

    #[test]
    fn times_up_to_two_seconds_apart_are_the_same_and_beyond_that_one_side_is_newer() {
        let (_t, left, right) = sides();
        for (name, l, r) in [
            ("at_limit", BASE_MS, BASE_MS + 2_000),
            ("left_newer", BASE_MS + 2_001, BASE_MS),
            ("right_newer", BASE_MS, BASE_MS + 2_001),
        ] {
            write(&left.join(name), "abc");
            write(&right.join(name), "abc");
            set_ms(&left.join(name), l);
            set_ms(&right.join(name), r);
        }

        let (rows, _) = run(&left, &right, PLAIN);

        let got: Vec<_> = rows.iter().map(|r| (r.status, r.newer)).collect();
        assert_eq!(
            got,
            [
                (Status::Identical, None),
                (Status::Modified, Some(Side::Left)),
                (Status::Modified, Some(Side::Right)),
            ]
        );
        assert_eq!(rows[1].left_modified, Some(BASE_MS + 2_001));
        assert_eq!(rows[1].right_modified, Some(BASE_MS));
    }

    #[test]
    fn the_content_check_finds_a_difference_that_size_and_time_hide() {
        let (_t, left, right) = sides();
        write(&left.join("differs.bin"), "aaaa");
        write(&right.join("differs.bin"), "aaab");
        write(&left.join("touched.bin"), "same");
        write(&right.join("touched.bin"), "same");
        set_ms(&right.join("touched.bin"), BASE_MS + 60_000);

        let (by_time, _) = run(&left, &right, PLAIN);
        assert_eq!(row_of(&by_time, "differs.bin").status, Status::Identical);
        assert_eq!(row_of(&by_time, "touched.bin").status, Status::Modified);

        let (by_content, _) = run(&left, &right, CONTENTS);
        assert_eq!(row_of(&by_content, "differs.bin").status, Status::Modified);
        assert_eq!(row_of(&by_content, "touched.bin").status, Status::Identical);
        // The later time is still reported for an identical file.
        assert_eq!(row_of(&by_content, "touched.bin").newer, Some(Side::Right));
    }

    #[cfg(windows)]
    #[test]
    fn a_file_the_content_check_cannot_read_is_skipped_not_called_identical() {
        let (_t, left, right) = sides();
        write(&left.join("locked.bin"), "abc");
        write(&right.join("locked.bin"), "abc");
        let _held = hold_exclusively(&right.join("locked.bin"));

        let (rows, _) = run(&left, &right, CONTENTS);

        assert_eq!(
            brief(&rows),
            [want("locked.bin", Status::Skipped, Some(Note::Unreadable))]
        );
    }

    #[test]
    fn a_file_facing_a_folder_is_modified_with_a_note_and_the_folder_is_not_walked() {
        let (_t, left, right) = sides();
        write(&left.join("thing"), "a file");
        write(&right.join("thing/inside.txt"), "x");

        let (rows, out) = run(&left, &right, PLAIN);

        assert_eq!(
            brief(&rows),
            [want("thing", Status::Modified, Some(Note::Kind))]
        );
        assert_eq!(out.scanned, 1);
    }

    #[test]
    fn a_folder_on_one_side_only_is_a_single_row_and_is_not_walked() {
        let (_t, left, right) = sides();
        write(&left.join("only_left/a/b.txt"), "x");
        write(&right.join("only_right/c.txt"), "y");

        let (rows, out) = run(&left, &right, PLAIN);

        assert_eq!(
            brief(&rows),
            [
                want("only_left", Status::Removed, None),
                want("only_right", Status::Added, None),
            ]
        );
        assert!(rows.iter().all(|r| r.is_dir));
        assert!(rows.iter().all(|r| r.left_size.or(r.right_size).is_none()));
        assert_eq!(out.scanned, 2);
    }

    #[cfg(windows)]
    #[test]
    fn names_that_differ_only_in_case_are_one_item_on_windows() {
        let (_t, left, right) = sides();
        write(&left.join("Folder/Report.TXT"), "abc");
        write(&right.join("folder/report.txt"), "abc");
        write(&left.join("Ünïcode.txt"), "abc");
        write(&right.join("ÜNÏCODE.txt"), "abcd");

        let (rows, _) = run(&left, &right, CONTENTS);

        assert_eq!(
            brief(&rows),
            [
                want("Folder/Report.TXT", Status::Identical, None),
                want("Ünïcode.txt", Status::Modified, None),
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn long_non_ascii_paths_and_read_only_files_are_compared_and_planned() {
        let (_t, left, right) = sides();
        let deep: PathBuf = std::iter::repeat_n("дуже-довга-тека-校验".repeat(3), 6).collect();
        let name = deep.join("звіт é.txt");
        write(&left.join(&name), "abc");
        write(&right.join(&name), "abd");
        assert!(left.join(&name).as_os_str().len() > 260);
        let writable = stdfs::metadata(left.join(&name)).unwrap().permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        stdfs::set_permissions(left.join(&name), read_only).unwrap();

        let (rows, _) = run(&left, &right, CONTENTS);
        let text = name.to_string_lossy().into_owned();
        let planned = plan(&left, &right, std::slice::from_ref(&text));
        // Put back so the temp dir can be removed.
        stdfs::set_permissions(left.join(&name), writable).unwrap();

        assert_eq!(brief(&rows), [(text, Status::Modified, None)]);
        assert_eq!(planned.unwrap()[0].dest, right.join(&deep));
    }

    // Hidden items

    #[test]
    fn hidden_items_are_left_out_unless_asked_for() {
        let (_t, left, right) = sides();
        write(&left.join(".both"), "1");
        write(&right.join(".both"), "22");
        write(&left.join(".lonely"), "1");
        write(&right.join(".folder/a.txt"), "1");
        write(&left.join("seen.txt"), "1");

        let (without, out) = run(&left, &right, PLAIN);
        assert_eq!(brief(&without), [want("seen.txt", Status::Removed, None)]);
        assert_eq!(out.scanned, 1);

        let (with, _) = run(&left, &right, HIDDEN);
        assert_eq!(
            brief(&with),
            [
                want(".both", Status::Modified, None),
                want(".folder", Status::Added, None),
                want(".lonely", Status::Removed, None),
                want("seen.txt", Status::Removed, None),
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn an_item_hidden_on_one_side_only_is_still_compared() {
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        let (_t, left, right) = sides();
        for name in ["half.txt", "both.txt"] {
            write(&left.join(name), "abc");
            write(&right.join(name), "abc");
        }
        for path in [
            left.join("half.txt"),
            left.join("both.txt"),
            right.join("both.txt"),
        ] {
            set_attributes(&path, FILE_ATTRIBUTE_HIDDEN);
        }

        let (rows, _) = run(&left, &right, PLAIN);

        assert_eq!(brief(&rows), [want("half.txt", Status::Identical, None)]);
    }

    // Links and junctions

    #[test]
    fn links_are_compared_by_where_they_point_and_never_walked() {
        let (t, left, right) = sides();
        let (one, two) = (t.path().join("one"), t.path().join("two"));
        write(&one.join("inside.txt"), "same");
        write(&two.join("inside.txt"), "same");
        link_dir(&left.join("same_target"), &one);
        link_dir(&right.join("same_target"), &one);
        // Equal contents behind them: only the targets differ.
        link_dir(&left.join("other_target"), &one);
        link_dir(&right.join("other_target"), &two);
        // A link facing a real folder with the very same contents.
        link_dir(&left.join("facing_folder"), &one);
        write(&right.join("facing_folder/inside.txt"), "same");
        link_dir(&left.join("only_left"), &one);

        let (rows, out) = run(&left, &right, CONTENTS);

        assert_eq!(
            brief(&rows),
            [
                want("facing_folder", Status::Modified, Some(Note::Kind)),
                want("only_left", Status::Removed, Some(Note::Link)),
                want("other_target", Status::Modified, Some(Note::Link)),
                want("same_target", Status::Identical, Some(Note::Link)),
            ]
        );
        assert_eq!(out.scanned, 4, "nothing behind a link was looked at");
    }

    #[test]
    fn a_link_as_a_root_is_refused_and_so_are_the_same_or_nested_roots() {
        let (t, left, right) = sides();
        write(&left.join("inner/a.txt"), "a");
        write(&t.path().join("file.txt"), "a");
        let door = t.path().join("door");
        link_dir(&door, &right);
        let through = t.path().join("through");
        link_dir(&through, t.path());

        let refusal = |a: &Path, b: &Path| check_roots(a, b).unwrap_err().to_string();

        assert!(refusal(&door, &left).contains("is a link"));
        assert!(refusal(&left, &door).contains("is a link"));
        assert_eq!(refusal(&left, &left), "Both sides are the same folder");
        // The same folder under another name.
        assert_eq!(
            refusal(&left, &through.join("left")),
            "Both sides are the same folder"
        );
        let nested = "One folder is inside the other";
        assert_eq!(refusal(&left, &left.join("inner")), nested);
        assert_eq!(refusal(&left.join("inner"), &left), nested);
        assert_eq!(refusal(&through.join("left/inner"), &left), nested);
        assert!(refusal(&left, &t.path().join("file.txt")).contains("is not a folder"));
        assert!(check_roots(&left, &t.path().join("missing")).is_err());
        // Neighbours whose names merely start alike are fine.
        let longer = t.path().join("left-2");
        stdfs::create_dir(&longer).unwrap();
        check_roots(&left, &longer).unwrap();
        // Both entry points use the check.
        let cancel = AtomicBool::new(false);
        assert!(compare(&left, &left, PLAIN, &cancel, &mut |_| true).is_err());
        assert!(plan(&left, &left, &rels(&["inner"])).is_err());
    }

    // Unreadable folders

    #[cfg(windows)]
    #[test]
    fn a_folder_that_cannot_be_listed_is_skipped_and_never_reported_as_one_sided() {
        let (_t, left, right) = sides();
        for side in [&left, &right] {
            write(&side.join("shut_left/a.txt"), "a");
            write(&side.join("shut_right/b.txt"), "b");
        }
        let _one = hold_exclusively(&left.join("shut_left"));
        let _two = hold_exclusively(&right.join("shut_right"));

        let (rows, _) = run(&left, &right, PLAIN);

        assert_eq!(
            brief(&rows),
            [
                want("shut_left", Status::Skipped, Some(Note::Unreadable)),
                want("shut_right", Status::Skipped, Some(Note::Unreadable)),
            ]
        );
        assert!(rows.iter().all(|r| r.is_dir));
    }

    #[cfg(windows)]
    #[test]
    fn a_root_that_cannot_be_listed_fails_the_comparison() {
        let (_t, left, right) = sides();
        write(&left.join("a.txt"), "a");
        let _held = hold_exclusively(&right);

        let mut sent = 0;
        let result = compare(&left, &right, PLAIN, &AtomicBool::new(false), &mut |r| {
            sent += r.len();
            true
        });

        assert!(result.is_err());
        assert_eq!(sent, 0, "nothing is shown as removed");
    }

    // Cloud-only placeholders

    #[cfg(windows)]
    #[test]
    fn a_cloud_only_file_is_not_read_even_by_the_content_check() {
        let (_t, left, right) = sides();
        write(&left.join("a.bin"), "aaaa");
        write(&right.join("a.bin"), "bbbb");
        write(&left.join("lonely.bin"), "x");
        make_placeholder(&left.join("a.bin"));
        make_placeholder(&left.join("lonely.bin"));
        // Reading it would fail with a sharing violation and show as unreadable.
        let _held = hold_exclusively(&left.join("a.bin"));

        let (rows, _) = run(&left, &right, CONTENTS);

        assert_eq!(
            brief(&rows),
            [
                want("a.bin", Status::Identical, Some(Note::Cloud)),
                want("lonely.bin", Status::Removed, Some(Note::Cloud)),
            ]
        );
    }

    /// The window's `toCopy` takes rows without a note, and [`plan`] then refuses the whole
    /// copy because the source is only in the cloud.
    #[cfg(windows)]
    #[test]
    fn a_cloud_only_file_of_another_size_is_still_noted_as_cloud() {
        let (_t, left, right) = sides();
        write(&left.join("a.bin"), "longer content");
        write(&right.join("a.bin"), "short");
        set_ms(&left.join("a.bin"), BASE_MS + 60_000);
        make_placeholder(&left.join("a.bin"));

        let (rows, _) = run(&left, &right, PLAIN);

        assert_eq!(
            brief(&rows),
            [want("a.bin", Status::Modified, Some(Note::Cloud))]
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_cloud_only_folder_is_never_listed_and_a_cloud_only_root_is_refused() {
        let (t, left, right) = sides();
        write(&left.join("cloud/a.txt"), "a");
        write(&right.join("cloud/b.txt"), "b");
        write(&right.join("lonely_cloud/c.txt"), "c");
        make_placeholder(&right.join("cloud"));
        make_placeholder(&right.join("lonely_cloud"));
        // Listing either would fail, and show as unreadable instead.
        let _one = hold_exclusively(&right.join("cloud"));
        let _two = hold_exclusively(&right.join("lonely_cloud"));

        let (rows, out) = run(&left, &right, CONTENTS);

        assert_eq!(
            brief(&rows),
            [
                want("cloud", Status::Skipped, Some(Note::Cloud)),
                want("lonely_cloud", Status::Added, Some(Note::Cloud)),
            ]
        );
        assert_eq!(out.scanned, 2);

        let cloud_root = t.path().join("cloud_root");
        stdfs::create_dir(&cloud_root).unwrap();
        make_placeholder(&cloud_root);
        let refusal = check_roots(&left, &cloud_root).unwrap_err().to_string();
        assert!(refusal.contains("only in the cloud"), "{refusal}");
    }

    // Cancelling, batching and bounds

    fn many(dir: &Path, count: usize) {
        for i in 0..count {
            stdfs::write(dir.join(format!("f{i:04}")), "x").unwrap();
        }
    }

    #[test]
    fn every_row_arrives_across_batches() {
        let (_t, left, right) = sides();
        many(&left, BATCH * 2 + 5);

        let (rows, out) = run(&left, &right, PLAIN);

        assert_eq!(rows.len(), BATCH * 2 + 5);
        assert!(!out.cancelled);
    }

    #[test]
    fn a_comparison_cancelled_before_it_starts_sends_nothing() {
        let (_t, left, right) = sides();
        write(&left.join("a.txt"), "a");

        let mut sent = 0;
        let out = compare(&left, &right, PLAIN, &AtomicBool::new(true), &mut |r| {
            sent += r.len();
            true
        })
        .unwrap();

        assert!(out.cancelled);
        assert_eq!((out.scanned, sent), (0, 0));
    }

    #[test]
    fn a_cancel_during_the_walk_stops_within_the_folder() {
        let (_t, left, right) = sides();
        let total = BATCH * 3;
        many(&left, total);
        let cancel = AtomicBool::new(false);

        let out = compare(&left, &right, PLAIN, &cancel, &mut |_| {
            cancel.store(true, Ordering::Relaxed);
            true
        })
        .unwrap();

        assert!(out.cancelled);
        assert!(out.scanned < total as u64, "{}", out.scanned);
    }

    #[test]
    fn a_listener_that_is_gone_stops_the_walk_like_a_cancel() {
        let (_t, left, right) = sides();
        let total = BATCH * 3;
        many(&left, total);

        let out = compare(&left, &right, PLAIN, &AtomicBool::new(false), &mut |_| {
            false
        })
        .unwrap();

        assert!(out.cancelled);
        assert!(
            out.scanned < total as u64,
            "went on to compare all {} items after nobody was listening",
            out.scanned
        );
    }

    #[test]
    fn rows_are_bounded_separately_for_differing_and_identical_items() {
        let (mut differing, mut identical) = (0, 0);
        let mut send = |rows: Vec<Row>| {
            for r in rows {
                if r.status == Status::Identical {
                    identical += 1;
                } else {
                    differing += 1;
                }
            }
            true
        };
        let mut sink = Sink {
            send: &mut send,
            batch: Vec::new(),
            last: Instant::now(),
            differing: 0,
            out: Outcome::default(),
        };
        let of = |status| row("x".into(), status, None, None);
        for _ in 0..MAX_ROWS {
            sink.push(of(Status::Added));
            sink.push(of(Status::Identical));
        }
        assert!(!sink.out.truncated, "exactly the bound is not truncated");
        sink.push(of(Status::Identical));
        sink.push(of(Status::Removed));
        sink.flush();
        let out = sink.out;

        assert!(out.truncated);
        assert_eq!(out.identical, MAX_ROWS as u64 + 1, "counted past the bound");
        assert_eq!((differing, identical), (MAX_ROWS, MAX_ROWS));
    }

    #[test]
    fn a_row_is_serialized_the_way_the_window_reads_it() {
        let (_t, left, right) = sides();
        write(&left.join("a.txt"), "ab");

        let (rows, _) = run(&left, &right, PLAIN);

        assert_eq!(
            serde_json::to_value(&rows[0]).unwrap(),
            serde_json::json!({
                "path": "a.txt", "status": "removed", "isDir": false,
                "leftSize": 2, "rightSize": null,
                "leftModified": BASE_MS, "rightModified": null,
                "newer": null, "note": null,
            })
        );
    }

    // Planning a copy

    #[test]
    fn a_plan_groups_items_by_the_folder_they_go_into_and_takes_each_once() {
        let (_t, left, right) = sides();
        write(&left.join("a.txt"), "a");
        write(&left.join("sub/b.txt"), "b");
        write(&left.join("sub/folder/c.txt"), "c");
        stdfs::create_dir(right.join("sub")).unwrap();

        let items = rels(&["a.txt", "sub/b.txt", "sub/folder", "a.txt"]);
        let groups = plan(&left, &right, &items).unwrap();

        let got: Vec<(PathBuf, Vec<String>)> = groups
            .into_iter()
            .map(|g| (g.dest, g.items.into_iter().map(|i| i.path).collect()))
            .collect();
        assert_eq!(
            got,
            [
                (right.clone(), rels(&["a.txt"])),
                (right.join("sub"), rels(&["sub/b.txt", "sub/folder"])),
            ]
        );
    }

    #[test]
    fn a_plan_refuses_anything_that_is_not_a_plain_path_inside_the_folder() {
        let (t, left, right) = sides();
        write(&left.join("a.txt"), "a");
        write(&left.join("sub/b.txt"), "b");
        write(&t.path().join("outside.txt"), "o");
        let absolute = t.path().join("outside.txt").to_string_lossy().into_owned();
        let mut bad: Vec<String> = [
            "",
            ".",
            "..",
            "../outside.txt",
            "sub/..",
            "sub/../../outside.txt",
            "./a.txt",
            "/a.txt",
        ]
        .map(String::from)
        .to_vec();
        bad.push(absolute);
        if cfg!(windows) {
            let windows_only = [
                "C:a.txt",
                "C:",
                r"\a.txt",
                r"..\outside.txt",
                r"\\server\share\a.txt",
                r"\\?\C:\a.txt",
            ];
            bad.extend(windows_only.map(String::from));
        }

        for text in bad {
            // A good item beside it does not get through either.
            let result = plan(&left, &right, &["a.txt".into(), text.clone()]);
            let message = result.expect_err(&text).to_string();
            assert!(message.contains("is not an item"), "{text:?}: {message}");
        }
    }

    #[test]
    fn a_plan_fails_whole_when_an_item_is_gone_or_would_land_on_something_else() {
        let (_t, left, right) = sides();
        write(&left.join("good.txt"), "g");
        write(&left.join("folder_on_folder/a"), "a");
        write(&right.join("folder_on_folder/b"), "b");
        write(&left.join("folder_on_file/a"), "a");
        write(&right.join("folder_on_file"), "file");
        write(&left.join("file_on_folder"), "file");
        stdfs::create_dir(right.join("file_on_folder")).unwrap();
        write(&left.join("no_parent_there/a.txt"), "a");

        for item in [
            "missing.txt",
            "folder_on_folder",
            "folder_on_file",
            "file_on_folder",
            "no_parent_there/a.txt",
        ] {
            let result = plan(&left, &right, &rels(&["good.txt", item]));
            let message = result.expect_err(item).to_string();
            assert!(message.contains("Compare them again"), "{item}: {message}");
        }
        // A file over a file is the one clash a copy may have.
        write(&right.join("good.txt"), "older");
        assert_eq!(plan(&left, &right, &rels(&["good.txt"])).unwrap().len(), 1);
    }

    #[test]
    fn a_plan_refuses_a_link_as_the_item_or_as_what_it_would_land_on() {
        let (t, left, right) = sides();
        let outside = t.path().join("outside");
        stdfs::create_dir(&outside).unwrap();
        link_dir(&left.join("link"), &outside);
        write(&left.join("on_link"), "file");
        link_dir(&right.join("on_link"), &outside);
        write(&left.join("folder_on_link/a"), "a");
        link_dir(&right.join("folder_on_link"), &outside);

        for item in ["link", "on_link", "folder_on_link"] {
            assert!(plan(&left, &right, &rels(&[item])).is_err(), "{item}");
        }
    }

    #[test]
    fn a_junction_swapped_into_a_parent_after_comparing_makes_the_plan_refuse() {
        for swapped_side in ["left", "right"] {
            for swapped in [&["top"][..], &["top", "mid"]] {
                let (t, left, right) = sides();
                write(&left.join("top/mid/a.txt"), "new");
                stdfs::create_dir_all(right.join("top/mid")).unwrap();
                let (rows, _) = run(&left, &right, PLAIN);
                let items = vec![rows[0].path.clone()];
                assert_eq!(items, rels(&["top/mid/a.txt"]));
                plan(&left, &right, &items).unwrap();

                // The folder moves away and a junction to it takes its place: the same
                // files are still there to be found through it.
                let mut folder = t.path().join(swapped_side);
                folder.extend(swapped);
                let elsewhere = t.path().join("elsewhere");
                stdfs::rename(&folder, &elsewhere).unwrap();
                link_dir(&folder, &elsewhere);

                let message = plan(&left, &right, &items).unwrap_err().to_string();
                assert!(
                    message.contains("Compare them again"),
                    "{swapped_side} {swapped:?}: {message}"
                );
                assert!(clashes(&left, &right, &items).is_err());
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_plan_refuses_a_cloud_only_item_or_a_cloud_only_folder_on_the_way() {
        let (_t, left, right) = sides();
        write(&left.join("file.bin"), "x");
        write(&left.join("from_cloud/a.txt"), "a");
        stdfs::create_dir(right.join("from_cloud")).unwrap();
        write(&left.join("to_cloud/a.txt"), "a");
        stdfs::create_dir(right.join("to_cloud")).unwrap();
        make_placeholder(&left.join("file.bin"));
        make_placeholder(&left.join("from_cloud"));
        make_placeholder(&right.join("to_cloud"));

        for item in ["file.bin", "from_cloud/a.txt", "to_cloud/a.txt"] {
            assert!(plan(&left, &right, &rels(&[item])).is_err(), "{item}");
        }
    }

    // Copying what was planned (the queue job's building blocks)

    #[test]
    fn only_taken_names_are_asked_about() {
        let (_t, left, right) = sides();
        write(&left.join("free.txt"), "f");
        write(&left.join("sub/taken.txt"), "new content");
        write(&right.join("sub/taken.txt"), "old");

        let found = clashes(&left, &right, &rels(&["free.txt", "sub/taken.txt"])).unwrap();

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, rel("sub/taken.txt"));
        assert_eq!(found[0].conflict.source, left.join(rel("sub/taken.txt")));
        assert_eq!(
            found[0].conflict.existing,
            right.join("sub").join("taken.txt")
        );
    }

    #[test]
    fn copying_a_plan_overwrites_nothing_and_what_was_copied_then_compares_identical() {
        let (_t, left, right) = sides();
        write(&left.join("new.txt"), "new");
        write(&left.join("sub/folder/deep.txt"), "deep");
        write(&left.join("sub/taken.txt"), "the newer one");
        write(&right.join("sub/taken.txt"), "old");
        let items = rels(&["new.txt", "sub/folder", "sub/taken.txt"]);

        // No replacement was chosen for the taken name.
        let mut done = ops::Copied::default();
        for group in plan(&left, &right, &items).unwrap() {
            ops::copy_into_with(&group.sources(), &group.dest, &mut done).unwrap();
        }
        keep_times(&done.pairs);

        let taken = right.join("sub").join("taken.txt");
        assert_eq!(stdfs::read_to_string(&taken).unwrap(), "old");
        assert_eq!(done.pairs.len(), 3);
        let (_, beside) = done
            .pairs
            .iter()
            .find(|(from, _)| from.ends_with("taken.txt"))
            .unwrap();
        assert_ne!(beside, &taken);
        assert_eq!(stdfs::read_to_string(beside).unwrap(), "the newer one");

        let (rows, _) = run(&left, &right, CONTENTS);
        for path in ["new.txt", "sub/folder/deep.txt"] {
            // A folder that was copied is on both sides now, so it is walked.
            assert_eq!(row_of(&rows, path).status, Status::Identical, "{path}");
        }
    }

    #[test]
    fn copies_are_given_their_sources_times_all_the_way_down() {
        let (_t, left, right) = sides();
        let later = BASE_MS + 3_600_000;
        for name in ["file.txt", "folder/a/deep.txt"] {
            write(&left.join(name), "abc");
            write(&right.join(name), "abc");
            set_ms(&right.join(name), later);
        }
        // Not a copy of its source, and one already close enough: both are left alone.
        write(&left.join("folder/other_size"), "abc");
        write(&right.join("folder/other_size"), "abcdef");
        set_ms(&right.join("folder/other_size"), later);
        write(&left.join("folder/close"), "abc");
        write(&right.join("folder/close"), "abc");
        set_ms(&right.join("folder/close"), BASE_MS + 1_500);

        keep_times(&[
            (left.join("file.txt"), right.join("file.txt")),
            (left.join("folder"), right.join("folder")),
            (left.join("missing"), right.join("missing")),
        ]);

        assert_eq!(time_of(&right.join("file.txt")), BASE_MS);
        assert_eq!(time_of(&right.join("folder/a/deep.txt")), BASE_MS);
        assert_eq!(time_of(&right.join("folder/other_size")), later);
        assert_eq!(time_of(&right.join("folder/close")), BASE_MS + 1_500);
    }

    #[test]
    fn keeping_times_never_goes_through_a_link() {
        let (t, left, right) = sides();
        let outside = t.path().join("outside");
        write(&outside.join("a.txt"), "abc");
        set_ms(&outside.join("a.txt"), BASE_MS + 3_600_000);
        write(&left.join("folder/door/a.txt"), "abc");
        stdfs::create_dir(right.join("folder")).unwrap();
        link_dir(&right.join("folder").join("door"), &outside);

        keep_times(&[(left.join("folder"), right.join("folder"))]);

        assert_eq!(time_of(&outside.join("a.txt")), BASE_MS + 3_600_000);
    }
}
