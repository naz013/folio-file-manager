//! Archives: files and folders packed into a zip, and a zip, tar (plain, gzip or xz) or 7z
//! unpacked into a new folder.
//!
//! Both build their result under a temporary name and give it its real name only when it is
//! complete, so a failed or cancelled job leaves nothing half-made at the real name, and
//! only what this module made is ever removed. Both report progress, pause and cancel
//! through [`progress`](super::progress), like a copy.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::read::GzDecoder;
use lzma_rust2::XzReader;
use sevenz_rust2::{ArchiveReader as SevenReader, Password};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use crate::civil::{civil_from_days, days_from_civil};
use crate::cleanup::is_cloud_only;
use crate::platform::{self, clock};

use super::{PARTIAL, made, progress, validate_name};

/// Bytes moved between a checkpoint and the next.
const CHUNK: usize = 64 * 1024;
/// A file this big is written with the 64-bit zip fields, which a reader of 32-bit ones
/// can't open; smaller files stay readable by everything.
const BIG_FILE: u64 = u32::MAX as u64 / 2;

/// One thing going into an archive.
struct Item {
    path: PathBuf,
    /// Its name inside the archive: `/` between parts, relative to the folder it came from.
    name: String,
    is_dir: bool,
    size: u64,
    modified: Option<SystemTime>,
}

/// What [`compress`] made.
#[derive(Debug)]
pub struct Packed {
    pub path: PathBuf,
    /// Links, and items whose names are not text, that were left out: an archive holds the
    /// files themselves.
    pub skipped: usize,
}

/// What [`extract`] made.
#[derive(Debug)]
pub struct Unpacked {
    pub path: PathBuf,
    pub files: usize,
    /// Entries that were left out: links, names that point outside the folder, and names
    /// Windows can't keep.
    pub skipped: usize,
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Everything in `sources`, folders first-to-last as they are met. Links, and names that are
/// not text, are counted and left out; a folder that can't be read, or a file that is only in
/// the cloud, is an error.
fn gather(sources: &[PathBuf]) -> io::Result<(Vec<Item>, usize)> {
    let mut items = Vec::new();
    let mut links = 0;
    let mut cloud = 0_usize;
    let mut work: Vec<(PathBuf, String)> = sources
        .iter()
        .rev()
        .map(|p| (p.clone(), name_of(p)))
        .collect();
    while let Some((path, name)) = work.pop() {
        progress::checkpoint()?;
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            links += 1;
        } else if meta.is_dir() {
            let mut children = fs::read_dir(&path)?
                .map(|e| e.map(|e| e.file_name()))
                .collect::<io::Result<Vec<_>>>()?;
            children.sort();
            items.push(Item {
                path: path.clone(),
                name: name.clone(),
                is_dir: true,
                size: 0,
                modified: meta.modified().ok(),
            });
            for child in children.into_iter().rev() {
                // A name that isn't text can't be stored as it is, and a lossy one could
                // collide with another.
                let Some(text) = child.to_str() else {
                    links += 1;
                    continue;
                };
                work.push((path.join(&child), format!("{name}/{text}")));
            }
        } else if !meta.is_file() {
            // A pipe or device would block the read, and holds no file's content.
            links += 1;
        } else if is_cloud_only(&path) {
            // Reading it would download it, however big it is.
            cloud += 1;
        } else {
            items.push(Item {
                path,
                name,
                is_dir: false,
                size: meta.len(),
                modified: meta.modified().ok(),
            });
        }
    }
    if cloud > 0 {
        return Err(io::Error::new(
            ErrorKind::Unsupported,
            format!(
                "{cloud} file{} only in the cloud. Make {} available on this computer first, so Folio doesn't download {}.",
                if cloud == 1 { " is" } else { "s are" },
                if cloud == 1 { "it" } else { "them" },
                if cloud == 1 { "it" } else { "them" },
            ),
        ));
    }
    Ok((items, links))
}

/// A zip timestamp for `time`, in the wall-clock time of the local zone as zip keeps it; none
/// for what a zip can't hold (before 1980).
fn zip_time(time: SystemTime) -> Option<DateTime> {
    let utc = i64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let secs = utc + clock::offset_at_utc(utc);
    let (year, month, day) = civil_from_days(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400);
    DateTime::from_date_and_time(
        u16::try_from(year).ok()?,
        month,
        day,
        u8::try_from(rest / 3600).ok()?,
        u8::try_from(rest % 3600 / 60).ok()?,
        u8::try_from(rest % 60).ok()?,
    )
    .ok()
}

/// The time of a zip timestamp, which is wall-clock time in the local zone.
fn system_time(stamp: DateTime) -> Option<SystemTime> {
    let days = days_from_civil(i64::from(stamp.year()), stamp.month(), stamp.day());
    let secs = days * 86_400
        + i64::from(stamp.hour()) * 3600
        + i64::from(stamp.minute()) * 60
        + i64::from(stamp.second());
    let utc = secs - clock::offset_at_wall(secs);
    Some(UNIX_EPOCH + Duration::from_secs(u64::try_from(utc).ok()?))
}

fn write_archive(file: &mut File, items: &[Item]) -> io::Result<()> {
    let mut zip = ZipWriter::new(BufWriter::new(file));
    let mut buffer = vec![0_u8; CHUNK];
    for item in items {
        progress::checkpoint()?;
        let mut options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .large_file(item.size > BIG_FILE);
        if let Some(stamp) = item.modified.and_then(zip_time) {
            options = options.last_modified_time(stamp);
        }
        if item.is_dir {
            zip.add_directory(&item.name, options)?;
        } else {
            zip.start_file(&item.name, options)?;
            let mut source = File::open(&item.path)?;
            loop {
                progress::checkpoint()?;
                let n = source.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                zip.write_all(&buffer[..n])?;
                progress::add_bytes(n as u64);
            }
            // A file that changed on the way would be stored torn.
            let now = source.metadata()?;
            if now.len() != item.size || now.modified().ok() != item.modified {
                return Err(io::Error::other(format!(
                    "\"{}\" changed while it was being compressed",
                    item.name
                )));
            }
        }
        progress::add_item();
    }
    zip.finish()?.flush()
}

/// Packs `sources` (files and folders, all from one folder) into a new archive `dir/name`,
/// or the next free name. Links are left out and counted.
pub fn compress(sources: &[PathBuf], dir: &Path, name: &str) -> io::Result<Packed> {
    let (items, skipped) = gather(sources)?;
    if let Some(p) = progress::current() {
        p.set_totals(items.iter().map(|i| i.size).sum(), items.len() as u64);
    }
    let temp = made::stage_with(dir, name, |file| write_archive(file, &items))?;
    let path = made::finish(&temp, dir, name)?;
    Ok(Packed { path, skipped })
}

/// Room kept free beyond what an unpacking needs.
const ROOM_MARGIN: u64 = 64 << 20;

#[expect(
    clippy::cast_precision_loss,
    reason = "a size shown to one decimal place"
)]
fn show_size(bytes: u64) -> String {
    const GB: u64 = 1 << 30;
    const MB: u64 = 1 << 20;
    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    }
}

/// Refuses an unpacking that needs more than `free` bytes (plus a margin), when that is known.
fn check_room(need: u64, free: Option<u64>) -> io::Result<()> {
    match free {
        Some(free) if need.saturating_add(ROOM_MARGIN) > free => Err(io::Error::new(
            ErrorKind::StorageFull,
            format!(
                "This archive unpacks to {} but only {} is free",
                show_size(need),
                show_size(free)
            ),
        )),
        _ => Ok(()),
    }
}

/// The "downloaded from the internet" mark of `archive` (a hidden stream on NTFS), if it has one.
#[cfg(windows)]
fn web_mark(archive: &Path) -> Option<Vec<u8>> {
    fs::read(stream_of(archive)).ok()
}

#[cfg(not(windows))]
fn web_mark(_archive: &Path) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
fn stream_of(file: &Path) -> PathBuf {
    let mut path = file.as_os_str().to_owned();
    path.push(":Zone.Identifier");
    PathBuf::from(path)
}

/// A new temporary folder in `dir`, named after `name`, that this call made.
fn stage_folder(dir: &Path, name: &str) -> io::Result<PathBuf> {
    for n in 0..100 {
        let temp = dir.join(format!("{name}.{}-{n}{PARTIAL}", std::process::id()));
        match fs::create_dir(&temp) {
            Ok(()) => return Ok(temp),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::from(ErrorKind::AlreadyExists))
}

/// An entry that is left out still counts as done, so progress reaches its total.
fn skip(skipped: &mut usize, size: u64) {
    *skipped += 1;
    progress::add_bytes(size);
    progress::add_item();
}

/// What a zip entry that can't be read means to the user.
fn unreadable(e: zip::result::ZipError) -> io::Error {
    use zip::result::ZipError;
    match e {
        ZipError::UnsupportedArchive(why) if why.contains("assword") => io::Error::new(
            ErrorKind::Unsupported,
            "This archive is password protected, which Folio can't open",
        ),
        ZipError::UnsupportedArchive(_) | ZipError::CompressionMethodNotSupported(_) => {
            io::Error::new(
                ErrorKind::Unsupported,
                "This archive uses a compression method Folio can't read (it reads stored and deflate)",
            )
        }
        other => other.into(),
    }
}

fn is_link(mode: Option<u32>) -> bool {
    mode.is_some_and(|m| m & 0o170_000 == 0o120_000)
}

/// What an unpacking made, so that a failed one removes that and nothing else.
#[derive(Default)]
struct Made {
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
}

impl Made {
    /// Creates `dir` and the folders above it that are missing, noting each one made.
    fn make_dirs(&mut self, dir: &Path) -> io::Result<()> {
        let mut missing = Vec::new();
        let mut at = Some(dir);
        while let Some(d) = at {
            if fs::symlink_metadata(d).is_ok() {
                break;
            }
            missing.push(d.to_path_buf());
            at = d.parent();
        }
        for d in missing.into_iter().rev() {
            match fs::create_dir(&d) {
                Ok(()) => self.dirs.push(d),
                Err(e) if e.kind() == ErrorKind::AlreadyExists && d.is_dir() => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Removes what was made, files then folders from the deepest, and finally the staging
    /// folder `root`. Anything someone else put there meanwhile stays, and the error says so.
    fn remove(&self, root: &Path, error: io::Error) -> io::Error {
        for file in &self.files {
            let _ = fs::remove_file(file);
        }
        for dir in self.dirs.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
        match fs::remove_dir(root) {
            Ok(()) => error,
            Err(_) => io::Error::new(
                error.kind(),
                format!(
                    "{error}. Something else was put in \"{}\" meanwhile, so it was left there",
                    root.display()
                ),
            ),
        }
    }
}

/// One entry of an archive on its way out, whatever the format.
struct Incoming {
    /// Its name below the folder, or none when the name is absolute or climbs out of it.
    relative: Option<PathBuf>,
    is_dir: bool,
    /// A link, device or anything else that is not a file or a folder: never created.
    other: bool,
    /// The size the archive says it has once unpacked.
    declared: u64,
    modified: Option<SystemTime>,
}

/// Writes the entries of any archive format into the staging folder, under the same rules:
/// nothing outside the folder, no links, nothing bigger than the archive said, and a record of
/// everything made so a failure can take it back.
struct Unpacker<'a> {
    root: &'a Path,
    skipped: usize,
    files: usize,
    made: Made,
    zone: Option<&'a [u8]>,
    write_chunk: &'a mut dyn FnMut(&mut File, &[u8]) -> io::Result<()>,
    buffer: Vec<u8>,
}

/// Reads `source` to its end, checking for pause and cancel as it goes.
fn drain(source: &mut dyn Read) -> io::Result<()> {
    let mut buffer = vec![0_u8; CHUNK];
    loop {
        progress::checkpoint()?;
        if source.read(&mut buffer)? == 0 {
            return Ok(());
        }
    }
}

impl Unpacker<'_> {
    /// Leaves `entry` out, reading past its content so a stop can still be asked for.
    fn leave_out(&mut self, source: &mut dyn Read, declared: u64) -> io::Result<()> {
        drain(&mut source.take(declared))?;
        skip(&mut self.skipped, declared);
        Ok(())
    }

    /// Writes `entry`, whose content is read from `source`.
    fn put(&mut self, entry: &Incoming, source: &mut dyn Read) -> io::Result<()> {
        progress::checkpoint()?;
        let declared = entry.declared;
        let Some(relative) = entry.relative.as_ref() else {
            return self.leave_out(source, declared);
        };
        // On Windows a name with `:` (a hidden stream), a device name or a trailing dot would
        // mean something else, or fail.
        let unfit = cfg!(windows)
            && relative
                .components()
                .any(|c| validate_name(&c.as_os_str().to_string_lossy()).is_err());
        if unfit || entry.other {
            return self.leave_out(source, declared);
        }
        let out = self.root.join(relative);
        if entry.is_dir {
            self.made.make_dirs(&out)?;
            progress::add_item();
            return Ok(());
        }
        if relative.as_os_str().is_empty() {
            // A file named "." has no name to be given.
            return self.leave_out(source, declared);
        }
        if let Some(parent) = out.parent() {
            self.made.make_dirs(parent)?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&out)
            .map_err(|e| {
                let why = if e.kind() == ErrorKind::AlreadyExists {
                    "the archive has another entry with this name (or one that differs only in letter case)".to_owned()
                } else {
                    e.to_string()
                };
                io::Error::new(e.kind(), format!("\"{}\": {why}", relative.display()))
            })?;
        self.made.files.push(out.clone());
        // The size in the archive bounds what is written, so an entry can't swell past it.
        let mut limited = source.take(declared.saturating_add(1));
        let mut written = 0_u64;
        loop {
            progress::checkpoint()?;
            let n = limited.read(&mut self.buffer)?;
            if n == 0 {
                break;
            }
            (self.write_chunk)(&mut file, &self.buffer[..n])?;
            written += n as u64;
            progress::add_bytes(n as u64);
        }
        if written != declared {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                format!(
                    "\"{}\" is not the size the archive says",
                    relative.display()
                ),
            ));
        }
        if let Some(time) = entry.modified {
            let _ = file.set_modified(time);
        }
        #[cfg(windows)]
        if let Some(mark) = self.zone {
            // A file that can't take the mark is still unpacked.
            let _ = fs::write(stream_of(&out), mark);
        }
        #[cfg(not(windows))]
        let _ = self.zone;
        self.files += 1;
        progress::add_item();
        Ok(())
    }
}

/// `name` as a path below the unpacking folder, for the formats that don't check names
/// themselves: none if it is absolute, has a drive, or climbs out with `..`. `.` parts go.
fn enclosed(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in Path::new(name).components() {
        match part {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

fn unpack_zip(zip: &mut ZipArchive<BufReader<File>>, un: &mut Unpacker) -> io::Result<()> {
    for i in 0..zip.len() {
        progress::checkpoint()?;
        let mut entry = zip.by_index(i).map_err(unreadable)?;
        let incoming = Incoming {
            // A name that is absolute or climbs out with `..` would write outside the folder.
            relative: entry.enclosed_name(),
            is_dir: entry.is_dir(),
            other: is_link(entry.unix_mode()),
            declared: entry.size(),
            modified: entry.last_modified().and_then(system_time),
        };
        un.put(&incoming, &mut entry)?;
    }
    Ok(())
}

/// How a tar is wrapped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Wrap {
    None,
    Gzip,
    Xz,
}

/// Memory an xz decoder may ask for, in KiB: more than the dictionary `xz -9` makes (64 MiB).
const XZ_MEMORY_KB: u32 = 96 << 10;

/// A reader of the tar inside `archive`, unwrapped.
fn open_tar(archive: &Path, wrap: Wrap) -> io::Result<Box<dyn Read>> {
    let file = BufReader::new(File::open(archive)?);
    Ok(match wrap {
        Wrap::None => Box::new(file),
        Wrap::Gzip => Box::new(GzDecoder::new(file)),
        Wrap::Xz => Box::new(XzReader::new_mem_limit(file, true, XZ_MEMORY_KB)),
    })
}

/// What one tar member is, for the rules above; `None` for the records that only describe
/// the member after them (the tar reader has already applied those).
fn tar_incoming<R: Read>(entry: &tar::Entry<R>) -> Option<Incoming> {
    let kind = entry.header().entry_type();
    if kind.is_pax_global_extensions()
        || kind.is_pax_local_extensions()
        || kind.is_gnu_longname()
        || kind.is_gnu_longlink()
    {
        return None;
    }
    let bytes = entry.path_bytes();
    let name = std::str::from_utf8(&bytes).ok();
    Some(Incoming {
        // A name that is not text can't be placed without guessing, so it is left out.
        relative: name.and_then(enclosed),
        // Old tars mark a folder only by the slash at the end of its name.
        is_dir: kind.is_dir() || (kind.is_file() && bytes.ends_with(b"/")),
        // Links of every kind, devices, pipes and sparse files hold no content to write.
        other: !(kind.is_file() || kind.is_dir() || kind.is_contiguous()),
        declared: entry.size(),
        modified: entry
            .header()
            .mtime()
            .ok()
            .and_then(|s| UNIX_EPOCH.checked_add(Duration::from_secs(s))),
    })
}

/// What a tar holds, counted by reading through it once: the bytes and entries that
/// [`unpack_tar`] will report, so the room is known before anything is written.
fn scan_tar(archive: &Path, wrap: Wrap) -> io::Result<(u64, u64)> {
    let mut tar = tar::Archive::new(open_tar(archive, wrap)?);
    let (mut bytes, mut items) = (0_u64, 0_u64);
    for entry in tar.entries()? {
        progress::checkpoint()?;
        let mut entry = entry?;
        if let Some(incoming) = tar_incoming(&entry) {
            bytes = bytes.saturating_add(incoming.declared);
            items += 1;
        }
        // Reading through the body, not stepping over it, so a stop can be asked for.
        drain(&mut entry)?;
    }
    Ok((bytes, items))
}

fn unpack_tar(archive: &Path, wrap: Wrap, un: &mut Unpacker) -> io::Result<()> {
    let mut tar = tar::Archive::new(open_tar(archive, wrap)?);
    for entry in tar.entries()? {
        progress::checkpoint()?;
        let mut entry = entry?;
        if let Some(incoming) = tar_incoming(&entry) {
            un.put(&incoming, &mut entry)?;
        }
    }
    // The reader stops at the end of the tar, short of the checksum a gzip or xz ends with.
    drain(&mut tar.into_inner())
}

/// What a 7z error that can't be read means to the user.
fn seven_unreadable(e: sevenz_rust2::Error) -> io::Error {
    use sevenz_rust2::Error;
    match e {
        Error::PasswordRequired | Error::MaybeBadPassword(_) => io::Error::new(
            ErrorKind::Unsupported,
            "This archive is password protected, which Folio can't open",
        ),
        Error::UnsupportedCompressionMethod(_) | Error::Unsupported(_) => io::Error::new(
            ErrorKind::Unsupported,
            "This archive uses a compression method Folio can't read (it reads LZMA and LZMA2)",
        ),
        Error::MaxMemLimited { .. } => io::Error::new(
            ErrorKind::OutOfMemory,
            "This archive needs more memory to open than Folio allows",
        ),
        Error::Io(e, _) | Error::FileOpen(e, _) => e,
        other => io::Error::new(ErrorKind::InvalidData, other.to_string()),
    }
}

/// Memory a 7z decoder may ask for, in KiB.
const SEVEN_MEMORY_KB: usize = 256 << 10;

fn open_seven(archive: &Path) -> io::Result<SevenReader<BufReader<File>>> {
    SevenReader::new_with_memory_limit(
        BufReader::new(File::open(archive)?),
        Password::empty(),
        SEVEN_MEMORY_KB,
    )
    .map_err(seven_unreadable)
}

/// The time of a 7z timestamp (100 ns ticks since 1601); none for one no clock can hold, where
/// the crate's own conversion would panic.
pub(crate) fn nt_system_time(time: sevenz_rust2::NtTime) -> Option<SystemTime> {
    const TICKS: u64 = 10_000_000;
    const UNIX_SECS: u64 = 11_644_473_600;
    let ticks = u64::from(time);
    let secs = (ticks / TICKS).checked_sub(UNIX_SECS)?;
    UNIX_EPOCH.checked_add(Duration::new(
        secs,
        u32::try_from(ticks % TICKS).ok()? * 100,
    ))
}

fn seven_is_link(attributes: u32) -> bool {
    const REPARSE_POINT: u32 = 0x400;
    const UNIX_EXTENSION: u32 = 0x8000;
    attributes & REPARSE_POINT != 0
        || (attributes & UNIX_EXTENSION != 0 && is_link(Some(attributes >> 16)))
}

fn unpack_seven(reader: &mut SevenReader<BufReader<File>>, un: &mut Unpacker) -> io::Result<()> {
    // A failure of ours (a cancel, a full disk) is kept here, because the 7z reader can only
    // pass on its own kind of error.
    let mut failure: Option<io::Error> = None;
    let result = reader.for_each_entries(|entry, source| {
        let incoming = Incoming {
            relative: enclosed(entry.name()),
            is_dir: entry.is_directory(),
            other: entry.is_anti_item()
                || (entry.has_windows_attributes && seven_is_link(entry.windows_attributes)),
            declared: if entry.is_directory() {
                0
            } else {
                entry.size()
            },
            modified: entry
                .has_last_modified_date
                .then(|| nt_system_time(entry.last_modified_date()))
                .flatten(),
        };
        match un.put(&incoming, source) {
            Ok(()) => Ok(true),
            Err(e) => {
                failure = Some(e);
                Err(sevenz_rust2::Error::Other("stopped".into()))
            }
        }
    });
    match (failure, result) {
        (Some(e), _) => Err(e),
        (None, Err(e)) => Err(seven_unreadable(e)),
        (None, Ok(())) => Ok(()),
    }
}

/// How an archive is packed.
enum Format {
    Zip,
    Tar(Wrap),
    Seven,
}

/// The format of `archive`, by its first bytes; its name decides only for a plain tar, which
/// has no mark that is certain, and otherwise the file is read as a zip, which says what is
/// wrong with it.
fn format_of(archive: &Path) -> io::Result<Format> {
    let mut head = Vec::new();
    File::open(archive)?.take(512).read_to_end(&mut head)?;
    Ok(if head.starts_with(b"7z\xBC\xAF\x27\x1C") {
        Format::Seven
    } else if head.starts_with(&[0x1F, 0x8B]) {
        Format::Tar(Wrap::Gzip)
    } else if head.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0]) {
        Format::Tar(Wrap::Xz)
    } else if head.get(257..262) == Some(b"ustar") || has_tar_extension(archive) {
        Format::Tar(Wrap::None)
    } else {
        Format::Zip
    })
}

fn has_tar_extension(archive: &Path) -> bool {
    archive
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("tar"))
}

/// The name of the folder an archive unpacks into: its own name without what makes it an
/// archive, and without a trailing dot or space, which Windows would drop.
fn folder_name(archive: &Path) -> String {
    const ENDINGS: [&str; 7] = [".tar.gz", ".tar.xz", ".tgz", ".txz", ".tar", ".zip", ".7z"];
    let file = name_of(archive);
    let lower = file.to_lowercase();
    let stem = ENDINGS
        .iter()
        .find(|e| lower.ends_with(**e))
        .map(|e| file[..file.len() - e.len()].to_owned())
        .or_else(|| {
            archive
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    let name = stem.trim_end_matches(['.', ' ']);
    if name.is_empty() { "Archive" } else { name }.to_owned()
}

/// Unpacks the archive at `archive` (zip, tar, tar.gz, tar.xz or 7z) into a new folder next to
/// it, named after it (or the next free name). Entries that are links or point outside the
/// folder are left out and counted.
pub fn extract(archive: &Path) -> io::Result<Unpacked> {
    extract_with(archive, &mut |file, chunk| file.write_all(chunk))
}

fn extract_with(
    archive: &Path,
    write_chunk: &mut impl FnMut(&mut File, &[u8]) -> io::Result<()>,
) -> io::Result<Unpacked> {
    let dir = archive
        .parent()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "No folder to unpack into"))?;
    let name = folder_name(archive);
    if is_cloud_only(archive) {
        return Err(io::Error::new(
            ErrorKind::Unsupported,
            "This archive is only in the cloud. Make it available on this computer first, so Folio doesn't download it.",
        ));
    }
    // What each format says it holds is checked against the room there is, before anything is
    // written: an archive can claim far more than its own size suggests.
    let format = format_of(archive)?;
    let mut zip = None;
    let mut seven = None;
    let (bytes, items) = match format {
        Format::Zip => {
            let mut z = ZipArchive::new(BufReader::new(File::open(archive)?))?;
            let mut bytes = 0_u64;
            for i in 0..z.len() {
                bytes = bytes.saturating_add(z.by_index_raw(i)?.size());
            }
            let items = z.len() as u64;
            zip = Some(z);
            (bytes, items)
        }
        Format::Tar(wrap) => scan_tar(archive, wrap)?,
        Format::Seven => {
            let r = open_seven(archive)?;
            let files = &r.archive().files;
            let bytes = files
                .iter()
                .filter(|f| !f.is_directory())
                .fold(0_u64, |sum, f| sum.saturating_add(f.size()));
            let items = files.len() as u64;
            seven = Some(r);
            (bytes, items)
        }
    };
    check_room(bytes, platform::free_space(dir))?;
    if let Some(p) = progress::current() {
        p.set_totals(bytes, items);
    }
    // A downloaded archive carries a mark that its files should too (Windows warns before
    // running them).
    let zone = web_mark(archive);
    let temp = stage_folder(dir, &name)?;
    let mut un = Unpacker {
        root: &temp,
        skipped: 0,
        files: 0,
        made: Made::default(),
        zone: zone.as_deref(),
        write_chunk,
        buffer: vec![0_u8; CHUNK],
    };
    let result = match (&mut zip, &mut seven, format) {
        (Some(z), _, _) => unpack_zip(z, &mut un),
        (_, Some(r), _) => unpack_seven(r, &mut un),
        (_, _, Format::Tar(wrap)) => unpack_tar(archive, wrap, &mut un),
        _ => Err(io::Error::from(ErrorKind::InvalidInput)),
    };
    let Unpacker {
        skipped,
        files,
        made,
        ..
    } = un;
    match result {
        Ok(()) => {
            let path = made::finish(&temp, dir, &name)?;
            Ok(Unpacked {
                path,
                files,
                skipped,
            })
        }
        Err(e) => Err(made.remove(&temp, e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn tree() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("docs/deep")).unwrap();
        fs::create_dir_all(tmp.path().join("docs/empty")).unwrap();
        fs::write(tmp.path().join("docs/a.txt"), "alpha").unwrap();
        fs::write(tmp.path().join("docs/deep/b.txt"), "beta".repeat(5000)).unwrap();
        fs::write(tmp.path().join("single.txt"), "one").unwrap();
        tmp
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                out.push(
                    p.strip_prefix(dir)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
                if p.is_dir() {
                    stack.push(p);
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn dates_round_trip_through_a_zip_time() {
        let t = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let back = system_time(zip_time(t).unwrap()).unwrap();
        // Zip seconds have a granularity of two.
        let off = back
            .duration_since(t)
            .unwrap_or_else(|e| e.duration())
            .as_secs();
        assert!(off <= 2, "{off}");
        assert!(
            zip_time(UNIX_EPOCH).is_none(),
            "1970 is before a zip's first year"
        );
    }

    #[test]
    fn a_folder_and_a_file_round_trip_with_empty_folders() {
        let tmp = tree();
        let packed = compress(
            &[tmp.path().join("docs"), tmp.path().join("single.txt")],
            tmp.path(),
            "out.zip",
        )
        .unwrap();
        assert_eq!(packed.path, tmp.path().join("out.zip"));
        assert_eq!(packed.skipped, 0);
        let unpacked = extract(&packed.path).unwrap();
        assert_eq!(unpacked.path, tmp.path().join("out"));
        assert_eq!(unpacked.files, 3);
        assert_eq!(
            names(&unpacked.path),
            [
                "docs",
                "docs/a.txt",
                "docs/deep",
                "docs/deep/b.txt",
                "docs/empty",
                "single.txt"
            ]
        );
        assert_eq!(
            fs::read(unpacked.path.join("docs/deep/b.txt")).unwrap(),
            "beta".repeat(5000).into_bytes()
        );
    }

    #[test]
    fn a_name_that_is_taken_gets_the_next_free_one_and_the_old_file_stays() {
        let tmp = tree();
        fs::write(tmp.path().join("out.zip"), "mine").unwrap();
        let packed = compress(&[tmp.path().join("single.txt")], tmp.path(), "out.zip").unwrap();
        assert_eq!(packed.path, tmp.path().join("out (2).zip"));
        assert_eq!(fs::read(tmp.path().join("out.zip")).unwrap(), b"mine");
        assert!(
            names(tmp.path()).iter().all(|n| !n.ends_with(PARTIAL)),
            "{:?}",
            names(tmp.path())
        );
    }

    #[test]
    fn a_zip_that_is_unpacked_twice_makes_two_folders() {
        let tmp = tree();
        let packed = compress(&[tmp.path().join("single.txt")], tmp.path(), "s.zip").unwrap();
        let first = extract(&packed.path).unwrap();
        let second = extract(&packed.path).unwrap();
        assert_eq!(first.path, tmp.path().join("s"));
        assert_eq!(second.path, tmp.path().join("s (2)"));
    }

    fn evil_zip(path: &Path) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file("../escaped.txt", options).unwrap();
        zip.write_all(b"x").unwrap();
        zip.start_file("/abs.txt", options).unwrap();
        zip.write_all(b"x").unwrap();
        zip.start_file("fine.txt", options).unwrap();
        zip.write_all(b"ok").unwrap();
        zip.add_symlink("link", "fine.txt", options).unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn names_that_climb_out_and_links_are_skipped_and_counted() {
        let tmp = tempfile::tempdir().unwrap();
        let inner = tmp.path().join("in");
        fs::create_dir(&inner).unwrap();
        evil_zip(&inner.join("evil.zip"));
        let unpacked = extract(&inner.join("evil.zip")).unwrap();
        // The name that climbs out and the link are left out; a leading `/` is harmless once
        // the name is taken as relative, so that entry may come through inside the folder.
        assert!(unpacked.skipped >= 2, "{}", unpacked.skipped);
        let got = names(&unpacked.path);
        assert!(got.contains(&"fine.txt".to_owned()), "{got:?}");
        assert!(
            got.iter().all(|n| n == "fine.txt" || n == "abs.txt"),
            "{got:?}"
        );
        assert!(!tmp.path().join("escaped.txt").exists());
        assert!(!inner.join("escaped.txt").exists());
    }

    #[test]
    fn a_broken_archive_leaves_nothing_behind() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("bad.zip"), "this is not a zip").unwrap();
        assert!(extract(&tmp.path().join("bad.zip")).is_err());
        assert_eq!(names(tmp.path()), ["bad.zip"]);
    }

    #[cfg(windows)]
    #[test]
    fn names_windows_would_misread_are_skipped_and_progress_still_finishes() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("odd.zip");
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for name in ["stream.txt:hidden", "CON", "dots.", "ok.txt"] {
            zip.start_file(name, options).unwrap();
            zip.write_all(b"data").unwrap();
        }
        zip.finish().unwrap();
        let p = Arc::new(progress::Progress::default());
        let unpacked = progress::scope(&p, || extract(&path)).unwrap();
        assert_eq!(unpacked.skipped, 3);
        assert_eq!(names(&unpacked.path), ["ok.txt"]);
        assert_eq!((p.items(), p.total_items()), (4, 4));
        assert_eq!(p.bytes(), p.total_bytes());
    }

    #[test]
    fn an_archive_that_is_not_one_is_refused_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("x.zip"), vec![0_u8; 10]).unwrap();
        assert!(extract(&tmp.path().join("x.zip")).is_err());
    }

    #[test]
    fn a_failed_unpack_removes_what_it_made_and_keeps_what_someone_else_put_there() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("stage");
        fs::create_dir(&root).unwrap();
        let mut made = Made::default();
        made.make_dirs(&root.join("a/b")).unwrap();
        fs::write(root.join("a/b/mine.txt"), "x").unwrap();
        made.files.push(root.join("a/b/mine.txt"));
        // Dropped in by another program while the unpacking ran.
        fs::write(root.join("a/theirs.txt"), "keep me").unwrap();
        let error = made.remove(&root, io::Error::other("boom"));
        assert!(error.to_string().contains("left there"), "{error}");
        assert_eq!(fs::read(root.join("a/theirs.txt")).unwrap(), b"keep me");
        assert!(!root.join("a/b").exists());
        assert!(!root.join("a/b/mine.txt").exists());
    }

    #[test]
    fn a_failed_unpack_with_nothing_foreign_leaves_no_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("stage");
        fs::create_dir(&root).unwrap();
        let mut made = Made::default();
        made.make_dirs(&root.join("a/b")).unwrap();
        let error = made.remove(&root, io::Error::other("boom"));
        assert_eq!(error.to_string(), "boom");
        assert!(!root.exists());
    }

    #[test]
    fn an_archive_that_would_not_fit_is_refused_before_anything_is_written() {
        assert!(check_room(10 << 30, Some(1 << 30)).is_err());
        assert!(check_room(1 << 20, Some(1 << 30)).is_ok());
        // Room that can't be told is not a reason to refuse.
        assert!(check_room(u64::MAX, None).is_ok());
        let tight = check_room((1 << 30) - 1, Some(1 << 30)).unwrap_err();
        assert_eq!(tight.kind(), ErrorKind::StorageFull);
    }

    #[cfg(windows)]
    #[test]
    fn a_downloaded_archive_marks_what_it_unpacks() {
        let tmp = tree();
        let packed = compress(&[tmp.path().join("single.txt")], tmp.path(), "z.zip").unwrap();
        fs::write(
            stream_of(&packed.path),
            "[ZoneTransfer]
ZoneId=3
",
        )
        .unwrap();
        let unpacked = extract(&packed.path).unwrap();
        let mark = fs::read(stream_of(&unpacked.path.join("single.txt"))).unwrap();
        assert!(String::from_utf8_lossy(&mark).contains("ZoneId=3"));
        // An archive without the mark gives none.
        let plain = compress(&[tmp.path().join("single.txt")], tmp.path(), "p.zip").unwrap();
        let again = extract(&plain.path).unwrap();
        assert!(fs::read(stream_of(&again.path.join("single.txt"))).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn pipes_are_left_out_of_a_pack_and_do_not_block_it() {
        let tmp = tree();
        let fifo = std::ffi::CString::new(tmp.path().join("docs/pipe").to_str().unwrap()).unwrap();
        // SAFETY: `fifo` is a NUL-terminated path that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let packed = compress(&[tmp.path().join("docs")], tmp.path(), "d.zip").unwrap();
        assert_eq!(packed.skipped, 1);
    }

    #[test]
    fn cancelling_leaves_no_archive_and_no_temporary_file() {
        let tmp = tree();
        let p = Arc::new(progress::Progress::default());
        p.cancel();
        let result = progress::scope(&p, || {
            compress(&[tmp.path().join("docs")], tmp.path(), "out.zip")
        });
        assert!(progress::is_cancelled_error(&result.unwrap_err()));
        assert!(!names(tmp.path()).iter().any(|n| n.starts_with("out")));
    }

    #[test]
    fn cancelling_an_unpack_removes_the_folder_it_began() {
        let tmp = tree();
        let packed = compress(&[tmp.path().join("docs")], tmp.path(), "d.zip").unwrap();
        let p = Arc::new(progress::Progress::default());
        p.cancel();
        let result = progress::scope(&p, || extract(&packed.path));
        assert!(progress::is_cancelled_error(&result.unwrap_err()));
        assert!(!names(tmp.path()).iter().any(|n| n.ends_with(PARTIAL)));
        assert!(!tmp.path().join("d").exists());
    }

    #[test]
    fn progress_counts_the_bytes_and_files_of_a_pack() {
        let tmp = tree();
        let p = Arc::new(progress::Progress::default());
        progress::scope(&p, || {
            compress(&[tmp.path().join("docs")], tmp.path(), "d.zip").unwrap();
        });
        assert_eq!(p.total_bytes(), 5 + 20_000);
        assert_eq!(p.bytes(), 5 + 20_000);
        // docs, docs/deep, docs/empty, a.txt, b.txt
        assert_eq!((p.items(), p.total_items()), (5, 5));
    }

    #[cfg(unix)]
    #[test]
    fn links_are_left_out_of_a_pack() {
        let tmp = tree();
        std::os::unix::fs::symlink(tmp.path().join("single.txt"), tmp.path().join("docs/link"))
            .unwrap();
        let packed = compress(&[tmp.path().join("docs")], tmp.path(), "d.zip").unwrap();
        assert_eq!(packed.skipped, 1);
        let unpacked = extract(&packed.path).unwrap();
        assert!(!unpacked.path.join("docs/link").exists());
    }

    #[test]
    fn extract_mid_stream_io_faults_leave_no_partial_and_preserve_existing() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        fs::create_dir_all(src.join("nested/deep")).unwrap();
        fs::write(src.join("first.txt"), "alpha").unwrap();
        // Larger than CHUNK (64 KiB) so unpack_into writes multiple chunks for one entry.
        fs::write(src.join("nested/big.bin"), vec![0xAB_u8; CHUNK * 2 + 123]).unwrap();
        fs::write(src.join("nested/deep/last.txt"), "omega").unwrap();

        let out_dir = tmp.path().join("out");
        fs::create_dir_all(out_dir.join("pack")).unwrap();
        let existing = out_dir.join("pack/keep.txt");
        fs::write(&existing, "existing user data").unwrap();

        let packed = compress(&[src], &out_dir, "pack.zip").unwrap();
        assert_eq!(packed.path, out_dir.join("pack.zip"));

        for kind in [ErrorKind::StorageFull, ErrorKind::PermissionDenied] {
            // Fail on chunk 0 (first.txt), chunks 1..=3 (all 3 chunks of big.bin), and
            // chunk 4 (deeply nested last.txt after big.bin completed).
            for fail_on_chunk in 0..=4 {
                let mut chunks_seen = 0_usize;
                let err = extract_with(&packed.path, &mut |file, chunk| {
                    if chunks_seen == fail_on_chunk {
                        // Simulate partial write before ENOSPC / PermissionDenied.
                        let prefix = &chunk[..chunk.len().min(16)];
                        let _ = file.write_all(prefix);
                        return Err(io::Error::new(kind, "injected mid-stream unpack fault"));
                    }
                    chunks_seen += 1;
                    file.write_all(chunk)
                })
                .unwrap_err();

                assert_eq!(err.kind(), kind, "chunk {fail_on_chunk}: {err}");
                let entries = names(&out_dir);
                assert!(
                    !entries.iter().any(|n| n.contains(PARTIAL)),
                    "chunk {fail_on_chunk} ({kind:?}): leftover .folio-partial in {entries:?}"
                );
                assert!(
                    !out_dir.join("pack (2)").exists(),
                    "chunk {fail_on_chunk} ({kind:?}): partial unpack promoted to final name"
                );
                assert_eq!(
                    fs::read_to_string(&existing).unwrap(),
                    "existing user data",
                    "existing folder content must never be corrupted"
                );
            }
        }
    }

    #[test]
    fn stage_with_mid_stream_io_faults_leave_no_partial_and_preserve_existing() {
        let tmp = tempfile::tempdir().unwrap();
        let existing = tmp.path().join("bundle.zip");
        fs::write(&existing, b"original archive bytes").unwrap();

        for kind in [ErrorKind::StorageFull, ErrorKind::PermissionDenied] {
            let err = made::stage_with(tmp.path(), "bundle.zip", |file| {
                file.write_all(b"partial zip header")?;
                Err(io::Error::new(kind, "injected mid-stream compress fault"))
            })
            .unwrap_err();

            assert_eq!(err.kind(), kind);
            let entries = names(tmp.path());
            assert!(
                !entries.iter().any(|n| n.contains(PARTIAL)),
                "leftover .folio-partial after {kind:?}: {entries:?}"
            );
            assert_eq!(
                fs::read(&existing).unwrap(),
                b"original archive bytes",
                "existing archive must never be corrupted"
            );
        }
    }
    use fixtures::{ALL, Fmt, Item};

    fn names_of(dir: &Path) -> Vec<String> {
        names(dir)
    }

    fn pack(fmt: Fmt, dir: &Path, stem: &str, items: &[Item]) -> PathBuf {
        let path = dir.join(format!("{stem}.{}", fmt.ext()));
        fixtures::make(fmt, &path, items);
        path
    }

    fn sample() -> Vec<Item<'static>> {
        static BIG: [u8; CHUNK * 2 + 123] = [0xAB; CHUNK * 2 + 123];
        vec![
            Item::Dir("docs"),
            Item::Dir("docs/empty"),
            Item::File("docs/a.txt", b"alpha"),
            Item::File("docs/deep/b.bin", &BIG),
            Item::File("single.txt", b"one"),
        ]
    }

    #[test]
    fn every_format_unpacks_into_a_folder_named_after_it_with_its_files_intact() {
        for fmt in ALL {
            let tmp = tempfile::tempdir().unwrap();
            let archive = pack(fmt, tmp.path(), "pack", &sample());
            let unpacked = extract(&archive).unwrap_or_else(|e| panic!("{fmt:?}: {e}"));
            assert_eq!(unpacked.path, tmp.path().join("pack"), "{fmt:?}");
            assert_eq!((unpacked.files, unpacked.skipped), (3, 0), "{fmt:?}");
            assert_eq!(
                names_of(&unpacked.path),
                [
                    "docs",
                    "docs/a.txt",
                    "docs/deep",
                    "docs/deep/b.bin",
                    "docs/empty",
                    "single.txt"
                ],
                "{fmt:?}"
            );
            assert_eq!(
                fs::read(unpacked.path.join("docs/deep/b.bin")).unwrap(),
                vec![0xAB; CHUNK * 2 + 123],
                "{fmt:?}"
            );
            // Nothing is left under a temporary name, and a second unpack is a second folder.
            assert!(names_of(tmp.path()).iter().all(|n| !n.ends_with(PARTIAL)));
            assert_eq!(
                extract(&archive).unwrap().path,
                tmp.path().join("pack (2)"),
                "{fmt:?}"
            );
        }
    }

    #[test]
    fn the_folder_is_named_without_any_of_the_archive_endings() {
        for (file, folder) in [
            ("a.tar.gz", "a"),
            ("A.TAR.XZ", "A"),
            ("a.tgz", "a"),
            ("a.txz", "a"),
            ("a.tar", "a"),
            ("a.7z", "a"),
            ("a.b.zip", "a.b"),
            ("a.tar.gz.", "a.tar.gz"),
            (".tar.gz", "Archive"),
        ] {
            assert_eq!(folder_name(Path::new(file)), folder, "{file}");
        }
    }

    #[test]
    fn names_that_climb_out_or_are_absolute_are_left_out_in_every_format() {
        for fmt in ALL {
            let tmp = tempfile::tempdir().unwrap();
            let inner = tmp.path().join("in");
            fs::create_dir(&inner).unwrap();
            let archive = pack(
                fmt,
                &inner,
                "evil",
                &[
                    Item::File("../escaped.txt", b"x"),
                    Item::File("a/../../escaped2.txt", b"x"),
                    Item::File("/abs.txt", b"x"),
                    Item::File("fine.txt", b"ok"),
                ],
            );
            let unpacked = extract(&archive).unwrap_or_else(|e| panic!("{fmt:?}: {e}"));
            assert_eq!(unpacked.skipped, 3, "{fmt:?}");
            assert_eq!(names_of(&unpacked.path), ["fine.txt"], "{fmt:?}");
            assert!(!tmp.path().join("escaped.txt").exists(), "{fmt:?}");
            assert!(!tmp.path().join("escaped2.txt").exists(), "{fmt:?}");
            assert!(!inner.join("escaped.txt").exists(), "{fmt:?}");
            assert!(!inner.join("abs.txt").exists(), "{fmt:?}");
            assert!(!Path::new("/abs.txt").exists(), "{fmt:?}");
        }
    }

    #[test]
    fn links_are_never_created_and_nothing_is_written_through_them() {
        for fmt in ALL {
            let tmp = tempfile::tempdir().unwrap();
            let outside = tmp.path().join("outside");
            fs::create_dir(&outside).unwrap();
            let archive = pack(
                fmt,
                tmp.path(),
                "links",
                &[
                    Item::Symlink("link", outside.to_str().unwrap()),
                    Item::Hardlink("hard", "fine.txt"),
                    // Written after a link of the same name, as an attack through it would be.
                    Item::File("link/payload.txt", b"x"),
                    Item::File("fine.txt", b"ok"),
                ],
            );
            let unpacked = extract(&archive).unwrap_or_else(|e| panic!("{fmt:?}: {e}"));
            let got = names_of(&unpacked.path);
            assert!(got.contains(&"fine.txt".to_owned()), "{fmt:?}: {got:?}");
            // A later entry below the link's name makes a real folder there, never a path
            // through the link.
            assert!(!got.contains(&"hard".to_owned()), "{fmt:?}: {got:?}");
            assert!(unpacked.skipped >= 2, "{fmt:?}: {}", unpacked.skipped);
            assert_eq!(names_of(&outside), Vec::<String>::new(), "{fmt:?}");
            for name in got {
                let meta = fs::symlink_metadata(unpacked.path.join(name)).unwrap();
                assert!(!meta.file_type().is_symlink(), "{fmt:?}");
            }
        }
    }

    #[test]
    fn cancelling_before_or_part_way_leaves_nothing_in_every_format() {
        for fmt in ALL {
            let tmp = tempfile::tempdir().unwrap();
            let archive = pack(fmt, tmp.path(), "c", &sample());
            let before = names_of(tmp.path());

            let p = Arc::new(progress::Progress::default());
            p.cancel();
            let err = progress::scope(&p, || extract(&archive)).unwrap_err();
            assert!(progress::is_cancelled_error(&err), "{fmt:?}: {err}");
            assert_eq!(names_of(tmp.path()), before, "{fmt:?}");

            // Cancelled once the first bytes are written.
            let p = Arc::new(progress::Progress::default());
            let stop = Arc::clone(&p);
            let err = progress::scope(&p, || {
                extract_with(&archive, &mut |file, chunk| {
                    stop.cancel();
                    file.write_all(chunk)
                })
            })
            .unwrap_err();
            assert!(progress::is_cancelled_error(&err), "{fmt:?}: {err}");
            assert_eq!(
                names_of(tmp.path()),
                before,
                "{fmt:?}: {:?}",
                names_of(tmp.path())
            );
        }
    }

    #[test]
    fn a_write_that_fails_part_way_leaves_nothing_in_every_format() {
        for fmt in ALL {
            let tmp = tempfile::tempdir().unwrap();
            let archive = pack(fmt, tmp.path(), "f", &sample());
            let before = names_of(tmp.path());
            for fail_on_chunk in [0_usize, 2, 4] {
                let mut seen = 0_usize;
                let err = extract_with(&archive, &mut |file, chunk| {
                    if seen == fail_on_chunk {
                        let _ = file.write_all(&chunk[..chunk.len().min(8)]);
                        return Err(io::Error::new(ErrorKind::StorageFull, "injected"));
                    }
                    seen += 1;
                    file.write_all(chunk)
                })
                .unwrap_err();
                assert_eq!(err.kind(), ErrorKind::StorageFull, "{fmt:?}: {err}");
                assert_eq!(names_of(tmp.path()), before, "{fmt:?} at {fail_on_chunk}");
            }
        }
    }

    #[test]
    fn a_cut_off_or_broken_archive_leaves_nothing_in_every_format() {
        for fmt in ALL {
            let tmp = tempfile::tempdir().unwrap();
            let whole = pack(fmt, tmp.path(), "whole", &sample());
            let bytes = fs::read(&whole).unwrap();
            fs::remove_file(&whole).unwrap();
            let cut = tmp.path().join(format!("cut.{}", fmt.ext()));
            fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
            assert!(extract(&cut).is_err(), "{fmt:?}");
            let junk = tmp.path().join(format!("junk.{}", fmt.ext()));
            fs::write(&junk, vec![0x5A_u8; 700]).unwrap();
            assert!(extract(&junk).is_err(), "{fmt:?}");
            assert_eq!(
                names_of(tmp.path()),
                [format!("cut.{}", fmt.ext()), format!("junk.{}", fmt.ext())],
                "{fmt:?}"
            );
        }
    }

    #[test]
    fn progress_reaches_its_totals_in_every_format() {
        for fmt in ALL {
            let tmp = tempfile::tempdir().unwrap();
            let mut items = sample();
            items.push(Item::Symlink("link", "single.txt"));
            let archive = pack(fmt, tmp.path(), "p", &items);
            let p = Arc::new(progress::Progress::default());
            let unpacked = progress::scope(&p, || extract(&archive)).unwrap();
            assert_eq!(unpacked.files, 3, "{fmt:?}");
            assert_eq!(p.items(), p.total_items(), "{fmt:?}");
            assert_eq!(p.bytes(), p.total_bytes(), "{fmt:?}");
            assert!(p.total_items() >= 5, "{fmt:?}");
        }
    }

    #[test]
    fn a_7z_with_a_time_no_clock_can_hold_unpacks_without_a_date() {
        use sevenz_rust2::{ArchiveEntry, ArchiveWriter, NtTime};
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("odd.7z");
        let mut writer = ArchiveWriter::create(&path).unwrap();
        let mut entry = ArchiveEntry::new_file("a.txt");
        entry.has_last_modified_date = true;
        entry.last_modified_date = NtTime::new(u64::MAX);
        writer.push_archive_entry(entry, Some(&b"x"[..])).unwrap();
        writer.finish().unwrap();
        let unpacked = extract(&path).unwrap();
        assert_eq!(names_of(&unpacked.path), ["a.txt"]);
        // Windows clocks stop well before u64::MAX ticks; Unix ones hold it (year ~58,000).
        #[cfg(windows)]
        assert!(nt_system_time(NtTime::new(u64::MAX)).is_none());
        #[cfg(not(windows))]
        let _ = nt_system_time(NtTime::new(u64::MAX));
        assert!(nt_system_time(NtTime::new(0)).is_none());
        assert!(nt_system_time(NtTime::UNIX_EPOCH).is_some());
    }

    #[test]
    fn a_tar_with_an_impossible_mtime_unpacks_without_a_date() {
        let tmp = tempfile::tempdir().unwrap();
        let mut header = tar::Header::new_gnu();
        header.set_size(1);
        header.set_mode(0o644);
        let old = header.as_old_mut();
        old.name[..5].copy_from_slice(b"a.txt");
        // A base-256 number: 0x80 and then every bit set.
        old.mtime = [
            0x80, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ];
        header.set_cksum();
        let mut builder = tar::Builder::new(Vec::new());
        builder.append(&header, &b"x"[..]).unwrap();
        let path = tmp.path().join("odd.tar");
        fs::write(&path, builder.into_inner().unwrap()).unwrap();
        let unpacked = extract(&path).unwrap();
        assert_eq!(names_of(&unpacked.path), ["a.txt"]);
    }

    #[test]
    fn a_tar_gz_with_a_bad_checksum_is_refused_and_leaves_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let path = pack(Fmt::TarGz, tmp.path(), "bad", &sample());
        let mut bytes = fs::read(&path).unwrap();
        // The gzip trailer: CRC-32 then length.
        let at = bytes.len() - 8;
        bytes[at] ^= 0xFF;
        fs::write(&path, bytes).unwrap();
        assert!(extract(&path).is_err());
        assert_eq!(names_of(tmp.path()), ["bad.tar.gz"]);
    }

    #[test]
    fn an_old_style_tar_folder_is_a_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let path = pack(
            Fmt::Tar,
            tmp.path(),
            "old",
            &[Item::File("dir/", b""), Item::File("dir/x.txt", b"x")],
        );
        let unpacked = extract(&path).unwrap();
        assert_eq!(names_of(&unpacked.path), ["dir", "dir/x.txt"]);
        assert!(unpacked.path.join("dir").is_dir());
    }

    #[test]
    fn cancelling_while_a_big_skipped_entry_is_read_past_stops_the_unpack() {
        for fmt in ALL {
            let tmp = tempfile::tempdir().unwrap();
            let big = vec![0_u8; CHUNK * 8];
            let archive = pack(
                fmt,
                tmp.path(),
                "s",
                &[Item::Symlink("link", "x"), Item::File("z.bin", &big)],
            );
            let before = names_of(tmp.path());
            let p = Arc::new(progress::Progress::default());
            let stop = Arc::clone(&p);
            let err = progress::scope(&p, || {
                extract_with(&archive, &mut |file, chunk| {
                    stop.cancel();
                    file.write_all(chunk)
                })
            })
            .unwrap_err();
            assert!(progress::is_cancelled_error(&err), "{fmt:?}: {err}");
            assert_eq!(names_of(tmp.path()), before, "{fmt:?}");
        }
    }

    #[test]
    fn the_format_is_read_from_the_file_not_its_name_and_short_names_work() {
        for fmt in ALL {
            let tmp = tempfile::tempdir().unwrap();
            let real = pack(fmt, tmp.path(), "real", &sample());
            let renamed = tmp.path().join("renamed.dat");
            fs::rename(&real, &renamed).unwrap();
            let unpacked = extract(&renamed).unwrap_or_else(|e| panic!("{fmt:?}: {e}"));
            assert_eq!(unpacked.path, tmp.path().join("renamed"), "{fmt:?}");
            assert_eq!(unpacked.files, 3, "{fmt:?}");
        }
        let tmp = tempfile::tempdir().unwrap();
        for (fmt, name) in [(Fmt::TarGz, "a.tgz"), (Fmt::TarXz, "b.txz")] {
            let path = tmp.path().join(name);
            fixtures::make(fmt, &path, &sample());
            let unpacked = extract(&path).unwrap();
            assert_eq!(unpacked.files, 3, "{name}");
            assert_eq!(unpacked.path.file_name().unwrap().len(), 1, "{name}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_downloaded_archive_of_every_format_marks_what_it_unpacks() {
        for fmt in ALL {
            let tmp = tempfile::tempdir().unwrap();
            let archive = pack(fmt, tmp.path(), "z", &[Item::File("a.txt", b"x")]);
            fs::write(stream_of(&archive), "[ZoneTransfer]\nZoneId=3\n").unwrap();
            let unpacked = extract(&archive).unwrap();
            let mark = fs::read(stream_of(&unpacked.path.join("a.txt"))).unwrap();
            assert!(
                String::from_utf8_lossy(&mark).contains("ZoneId=3"),
                "{fmt:?}"
            );
        }
    }
}

/// Archives built in tests, in every format that can be unpacked.
#[cfg(test)]
pub(crate) mod fixtures {
    use std::fs::File;
    use std::io::Write;
    use std::path::Path;

    /// The formats [`extract`](super::extract) reads besides zip.
    #[derive(Clone, Copy, Debug)]
    pub enum Fmt {
        Tar,
        TarGz,
        TarXz,
        SevenZ,
    }

    pub const ALL: [Fmt; 4] = [Fmt::Tar, Fmt::TarGz, Fmt::TarXz, Fmt::SevenZ];

    impl Fmt {
        pub fn ext(self) -> &'static str {
            match self {
                Self::Tar => "tar",
                Self::TarGz => "tar.gz",
                Self::TarXz => "tar.xz",
                Self::SevenZ => "7z",
            }
        }
    }

    pub enum Item<'a> {
        File(&'a str, &'a [u8]),
        Dir(&'a str),
        Symlink(&'a str, &'a str),
        Hardlink(&'a str, &'a str),
    }

    fn tar_bytes(items: &[Item]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for item in items {
            let mut header = tar::Header::new_gnu();
            let (name, kind, link, body): (&str, _, &str, &[u8]) = match item {
                Item::File(n, b) => (n, tar::EntryType::Regular, "", b),
                Item::Dir(n) => (n, tar::EntryType::Directory, "", &[]),
                Item::Symlink(n, t) => (n, tar::EntryType::Symlink, t, &[]),
                Item::Hardlink(n, t) => (n, tar::EntryType::Link, t, &[]),
            };
            // Written into the header as it is: the builder would refuse a `..` name, which is
            // what an attacker's tool does not do.
            let old = header.as_old_mut();
            old.name[..name.len()].copy_from_slice(name.as_bytes());
            old.linkname[..link.len()].copy_from_slice(link.as_bytes());
            header.set_entry_type(kind);
            header.set_size(body.len() as u64);
            header.set_mtime(1_700_000_000);
            header.set_mode(if matches!(kind, tar::EntryType::Directory) {
                0o755
            } else {
                0o644
            });
            header.set_cksum();
            builder.append(&header, body).unwrap();
        }
        builder.into_inner().unwrap()
    }

    fn seven(path: &Path, items: &[Item]) {
        use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
        let mut writer = ArchiveWriter::create(path).unwrap();
        for item in items {
            match item {
                Item::File(name, bytes) => {
                    writer
                        .push_archive_entry(ArchiveEntry::new_file(name), Some(*bytes))
                        .unwrap();
                }
                Item::Dir(name) => {
                    writer
                        .push_archive_entry(ArchiveEntry::new_directory(name), None::<&[u8]>)
                        .unwrap();
                }
                Item::Symlink(name, target) | Item::Hardlink(name, target) => {
                    let mut entry = ArchiveEntry::new_file(name);
                    // As 7-Zip on Unix marks a link: the mode in the top half.
                    entry.has_windows_attributes = true;
                    entry.windows_attributes = 0x8000 | (0o120_777 << 16);
                    writer
                        .push_archive_entry(entry, Some(target.as_bytes()))
                        .unwrap();
                }
            }
        }
        writer.finish().unwrap();
    }

    /// Writes an archive of `items` in format `fmt` to `path`.
    pub fn make(fmt: Fmt, path: &Path, items: &[Item]) {
        match fmt {
            Fmt::Tar => std::fs::write(path, tar_bytes(items)).unwrap(),
            Fmt::TarGz => {
                let mut enc = flate2::write::GzEncoder::new(
                    File::create(path).unwrap(),
                    flate2::Compression::fast(),
                );
                enc.write_all(&tar_bytes(items)).unwrap();
                enc.finish().unwrap();
            }
            Fmt::TarXz => {
                let mut enc = lzma_rust2::XzWriter::new(
                    File::create(path).unwrap(),
                    lzma_rust2::XzOptions::with_preset(1),
                )
                .unwrap();
                enc.write_all(&tar_bytes(items)).unwrap();
                enc.finish().unwrap();
            }
            Fmt::SevenZ => seven(path, items),
        }
    }
}
