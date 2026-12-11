//! Checksums of one file, read in pieces so a large one costs no more memory than a small one.
//! A file that is only in the cloud is refused before a byte of it is read: hashing it would
//! download it.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use md5::{Digest, Md5};
use serde::Serialize;
use sha1::Sha1;
use sha2::Sha256;

/// How much is read at a time; a cancel is noticed between pieces.
const PIECE: usize = 1024 * 1024;

/// The checksums of a file, in lowercase hex.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Digests {
    pub sha256: String,
    /// Only when the older ones were asked for.
    pub sha1: Option<String>,
    pub md5: Option<String>,
}

/// Reads the file once and computes SHA-256, and SHA-1 and MD5 too when `older` is set.
/// `None` if `cancel` was set before the end.
///
/// Fails with [`crate::preview::CLOUD_ONLY`] for a placeholder (or a link to one), for anything
/// that is not a plain file, and for a file that changed while it was being read.
pub fn digests(path: &Path, older: bool, cancel: &AtomicBool) -> io::Result<Option<Digests>> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    if crate::preview::cloud_only(path) {
        return Err(io::Error::other(crate::preview::CLOUD_ONLY));
    }
    // Asked before opening: opening a pipe would wait for someone to write to it.
    if !std::fs::metadata(path)?.is_file() {
        return Err(not_a_file());
    }
    let mut file = File::open(path)?;
    // Asked again of what was opened: it may have been swapped for a placeholder since.
    let before = file.metadata()?;
    if crate::cleanup::cloud_only_attributes(&before) {
        return Err(io::Error::other(crate::preview::CLOUD_ONLY));
    }
    if !before.is_file() {
        return Err(not_a_file());
    }

    let Some(found) = read_all(&mut file, older, cancel)? else {
        return Ok(None);
    };

    // A checksum of a file half way through a download matches nothing: better said than shown.
    let after = file.metadata()?;
    if after.len() != before.len() || after.modified().ok() != before.modified().ok() {
        return Err(io::Error::other("The file changed while it was being read"));
    }
    Ok(Some(found))
}

fn not_a_file() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "This is not a file")
}

fn read_all(
    source: &mut impl Read,
    older: bool,
    cancel: &AtomicBool,
) -> io::Result<Option<Digests>> {
    let mut sha256 = Sha256::new();
    let mut extra = older.then(|| (Sha1::new(), Md5::new()));
    let mut piece = vec![0; PIECE];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = match source.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        sha256.update(&piece[..n]);
        if let Some((sha1, md5)) = &mut extra {
            sha1.update(&piece[..n]);
            md5.update(&piece[..n]);
        }
    }
    let (sha1, md5) = match extra {
        Some((sha1, md5)) => (Some(hex(&sha1.finalize())), Some(hex(&md5.finalize()))),
        None => (None, None),
    };
    Ok(Some(Digests {
        sha256: hex(&sha256.finalize()),
        sha1,
        md5,
    }))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        // Writing to a String cannot fail.
        let _ = write!(out, "{b:02x}");
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const MILLION: usize = 1_000_000;
    /// Three whole pieces and a few bytes of a fourth.
    const LONG: usize = 3 * PIECE + 5;

    fn expected(sha256: &str, sha1: &str, md5: &str) -> Digests {
        Digests {
            sha256: sha256.into(),
            sha1: Some(sha1.into()),
            md5: Some(md5.into()),
        }
    }

    fn empty() -> Digests {
        expected(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "da39a3ee5e6b4b0d3255bfef95601890afd80709",
            "d41d8cd98f00b204e9800998ecf8427e",
        )
    }

    fn abc() -> Digests {
        expected(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "a9993e364706816aba3e25717850c26c9cd0d89d",
            "900150983cd24fb0d6963f7d28e17f72",
        )
    }

    /// The published vectors for a million times `a`.
    fn million_a() -> Digests {
        expected(
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f",
            "7707d6ae4e027c70eea2a935c2296f21",
        )
    }

    /// The bytes `i % 251` for `LONG` bytes, so no two pieces are alike; the hashes are from
    /// Python's `hashlib`.
    fn long_file() -> (Vec<u8>, Digests) {
        let bytes = (0..=250u8).cycle().take(LONG).collect();
        let digests = expected(
            "b01669d77761c4dfdfc8fb927821087bcf5c9ef1f917c4f1f8504e529f19edab",
            "2e9a2143beea54b151b9922328b9b996b921188d",
            "028bfcc1395093c0df0dc731de96e1b5",
        );
        (bytes, digests)
    }

    fn hash(path: &Path, older: bool) -> io::Result<Option<Digests>> {
        digests(path, older, &AtomicBool::new(false))
    }

    /// Hands out at most `most` bytes a read, and records what each read was offered.
    struct Pieces<'a> {
        left: &'a [u8],
        most: usize,
        offered: Vec<usize>,
        /// Fail every other read with `Interrupted`.
        interrupt: bool,
        /// Set this flag during the first read.
        cancel: Option<&'a AtomicBool>,
    }

    impl<'a> Pieces<'a> {
        fn new(left: &'a [u8], most: usize) -> Self {
            Self {
                left,
                most,
                offered: Vec::new(),
                interrupt: false,
                cancel: None,
            }
        }
    }

    impl Read for Pieces<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.offered.push(buf.len());
            if self.interrupt && self.offered.len() % 2 == 1 {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if let Some(flag) = self.cancel {
                flag.store(true, Ordering::Relaxed);
            }
            let n = self.most.min(buf.len()).min(self.left.len());
            buf[..n].copy_from_slice(&self.left[..n]);
            self.left = &self.left[n..];
            Ok(n)
        }
    }

    #[test]
    fn an_empty_file_and_abc_match_the_published_vectors() {
        let t = tempfile::tempdir().unwrap();
        for (name, content, want) in [("empty", "", empty()), ("abc", "abc", abc())] {
            let file = t.path().join(name);
            fs::write(&file, content).unwrap();
            assert_eq!(hash(&file, true).unwrap(), Some(want), "{name}");
        }
    }

    #[test]
    fn a_file_longer_than_several_pieces_matches_an_independent_implementation() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("long.bin");
        let (bytes, want) = long_file();
        fs::write(&file, bytes).unwrap();
        assert_eq!(hash(&file, true).unwrap(), Some(want));
    }

    #[test]
    fn sha1_and_md5_are_computed_only_when_asked_for() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("abc");
        fs::write(&file, "abc").unwrap();
        let want = Digests {
            sha1: None,
            md5: None,
            ..abc()
        };
        assert_eq!(hash(&file, false).unwrap(), Some(want));
    }

    #[test]
    fn the_source_is_streamed_in_bounded_pieces_and_short_reads_do_not_change_the_hash() {
        let bytes = vec![b'a'; MILLION];
        let mut source = Pieces::new(&bytes, 4093);
        let found = read_all(&mut source, true, &AtomicBool::new(false)).unwrap();
        assert_eq!(found, Some(million_a()));
        assert!(source.offered.len() > MILLION / 4093);
        assert!(source.offered.iter().all(|&len| len <= PIECE));
    }

    #[test]
    fn an_interrupted_read_is_tried_again() {
        let mut source = Pieces::new(b"abc", 1);
        source.interrupt = true;
        let found = read_all(&mut source, true, &AtomicBool::new(false)).unwrap();
        assert_eq!(found, Some(abc()));
    }

    #[test]
    fn a_read_error_is_reported_not_hashed_over() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("the disk went away"))
            }
        }
        let err = read_all(&mut Broken, false, &AtomicBool::new(false)).unwrap_err();
        assert_eq!(err.to_string(), "the disk went away");
    }

    #[test]
    fn a_cancel_during_the_read_stops_before_the_next_piece() {
        let bytes = vec![0; 100];
        let cancel = AtomicBool::new(false);
        let mut source = Pieces::new(&bytes, 10);
        source.cancel = Some(&cancel);
        assert_eq!(read_all(&mut source, true, &cancel).unwrap(), None);
        assert_eq!(source.offered.len(), 1);
    }

    #[test]
    fn a_cancel_before_the_start_touches_nothing() {
        let t = tempfile::tempdir().unwrap();
        // A missing file would be an error if it were looked at.
        let found = digests(&t.path().join("missing"), true, &AtomicBool::new(true));
        assert_eq!(found.unwrap(), None);
    }

    #[test]
    fn a_folder_and_a_missing_file_are_errors() {
        let t = tempfile::tempdir().unwrap();
        let folder = hash(t.path(), false).unwrap_err();
        assert_eq!(folder.kind(), io::ErrorKind::InvalidInput);
        let missing = hash(&t.path().join("missing"), false).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_read_only_file_with_a_non_ascii_name_in_a_long_path_is_hashed() {
        let t = tempfile::tempdir().unwrap();
        let mut folder = t.path().to_path_buf();
        for _ in 0..6 {
            folder.push("d".repeat(50));
        }
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Відбиток 校验 é.txt");
        fs::write(&file, "abc").unwrap();
        assert!(file.as_os_str().len() > 260);
        let writable = fs::metadata(&file).unwrap().permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&file, read_only).unwrap();

        let found = hash(&file, true);
        // Put back so the temp dir can be removed.
        fs::set_permissions(&file, writable).unwrap();

        assert_eq!(found.unwrap(), Some(abc()));
    }

    /// Opens `path` so that no one else can read, write or delete it.
    #[cfg(windows)]
    fn hold_exclusively(path: &Path) -> File {
        use std::os::windows::fs::OpenOptionsExt;
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .unwrap();
        assert!(File::open(path).is_err(), "nobody else can open it now");
        held
    }

    /// Marks `path` the way a cloud provider marks a file whose content is not on this disk.
    #[cfg(windows)]
    fn make_placeholder(path: &Path) {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
        use windows::core::PCWSTR;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `wide` is NUL-terminated and outlives the call.
        unsafe { SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_OFFLINE) }.unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_cloud_only_placeholder_is_refused_without_being_opened() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("cloud.bin");
        fs::write(&file, "placeholder").unwrap();
        make_placeholder(&file);
        // Any attempt to open it for reading would fail with a sharing violation instead.
        let _held = hold_exclusively(&file);

        for older in [false, true] {
            let err = hash(&file, older).unwrap_err();
            assert_eq!(err.to_string(), crate::preview::CLOUD_ONLY);
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_link_to_a_cloud_only_placeholder_is_refused_without_opening_it() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("cloud.bin");
        let link = t.path().join("link.bin");
        fs::write(&file, "placeholder").unwrap();
        make_placeholder(&file);
        // Needs Developer Mode or elevation; without it there is no link to test.
        if std::os::windows::fs::symlink_file(&file, &link).is_err() {
            eprintln!("skipped: cannot make a symlink here");
            return;
        }
        let _held = hold_exclusively(&file);

        let err = hash(&link, true).unwrap_err();
        assert_eq!(err.to_string(), crate::preview::CLOUD_ONLY);
    }

    #[cfg(windows)]
    #[test]
    fn a_locked_file_is_an_error_and_not_taken_for_a_cloud_one() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("locked.bin");
        fs::write(&file, "abc").unwrap();
        let _held = hold_exclusively(&file);

        let err = hash(&file, false).unwrap_err();
        // ERROR_SHARING_VIOLATION
        assert_eq!(err.raw_os_error(), Some(32), "{err}");
    }
}
