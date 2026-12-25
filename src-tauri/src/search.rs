//! Searching a folder and everything below it by name and size. Matches are handed over in
//! batches while the walk goes on, and the walk stops as soon as it is cancelled.

use crate::cleanup;
use crate::fs::{self, Entry};
use serde::Serialize;
use std::fs as stdfs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A search stops after this many matches: more than a list can usefully show.
pub const MAX_HITS: usize = 5_000;
/// Files larger than this are skipped during in-file content search.
pub const MAX_CONTENT_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// Leading bytes inspected for NUL bytes to skip binary files quickly.
const BINARY_PROBE_BYTES: usize = 8 * 1024;
/// Buffer size for streaming file reads and upper bound for a single line chunk.
const MAX_LINE_BYTES: usize = 64 * 1024;
/// Maximum characters returned in a matching line snippet.
const MAX_SNIPPET_CHARS: usize = 140;

/// Matches are sent when this many are ready, or when [`FLUSH_EVERY`] has passed.
const BATCH: usize = 64;
const FLUSH_EVERY: Duration = Duration::from_millis(80);

/// What to look for. Empty `text` matches every name, so a size range can be searched alone.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    /// Part of a name, or a pattern with `*` (any run of characters) and `?` (any one
    /// character) that has to match the whole name. Case does not matter.
    pub text: String,
    /// Files smaller than this are left out. Folders have no size, so a size limit leaves
    /// them out too.
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    /// Items last changed before this time (milliseconds since 1970) are left out. One with
    /// no readable time is left out too.
    #[serde(default)]
    pub modified_since: Option<u64>,
    pub hidden: bool,
    /// When true, search inside plain-text files instead of matching filenames.
    #[serde(default)]
    pub contents: bool,
}

/// One match, with what a listing row needs.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<u64>,
    pub hidden: bool,
    /// First matching line (1-based) when `query.contents` is true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Trimmed excerpt of the first matching line when `query.contents` is true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
}

/// How a search ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// Items looked at, matching or not.
    pub scanned: u64,
    pub cancelled: bool,
    /// Stopped at [`MAX_HITS`]: there are more matches than were sent.
    pub truncated: bool,
}

/// Whether `name` (already lower case) matches the lower-case `pattern` as a whole.
fn wildcard(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n) = (0, 0);
    // Where the last `*` was, and how much of the name it has taken so far.
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&c) if c == '?' || c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((sp, sn)) => {
                    star = Some((sp, sn + 1));
                    p = sp + 1;
                    n = sn + 1;
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// A query ready to test names against.
pub(crate) struct Matcher {
    text: Vec<char>,
    plain: String,
    pattern: bool,
    min_size: Option<u64>,
    max_size: Option<u64>,
    modified_since: Option<u64>,
}

impl Matcher {
    pub(crate) fn new(q: &Query) -> Self {
        let plain = q.text.trim().to_lowercase();
        Self {
            text: plain.chars().collect(),
            pattern: plain.contains(['*', '?']),
            plain,
            min_size: q.min_size,
            max_size: q.max_size,
            modified_since: q.modified_since,
        }
    }

    /// Whether the item was changed late enough.
    pub(crate) fn date_fits(&self, entry: &Entry) -> bool {
        self.modified_since
            .is_none_or(|since| entry.modified.is_some_and(|m| m >= since))
    }

    pub(crate) fn name_fits(&self, name: &str) -> bool {
        if self.plain.is_empty() {
            return true;
        }
        let lower = name.to_lowercase();
        if self.pattern {
            wildcard(&self.text, &lower.chars().collect::<Vec<_>>())
        } else {
            lower.contains(&self.plain)
        }
    }

    fn needs_size(&self) -> bool {
        self.min_size.is_some() || self.max_size.is_some()
    }

    fn size_fits(&self, entry: &Entry) -> bool {
        if !self.needs_size() {
            return true;
        }
        !entry.is_dir
            && self.min_size.is_none_or(|m| entry.size >= m)
            && self.max_size.is_none_or(|m| entry.size <= m)
    }
}

/// Trims and bounds a matching line so IPC payloads and UI rows stay compact.
fn format_snippet(line: &str) -> String {
    let mut chars = line.trim().chars();
    let mut out: String = chars.by_ref().take(MAX_SNIPPET_CHARS).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

/// Allocation-free ASCII case-insensitive substring match with a UTF-8 fallback.
fn line_matches(buf: &[u8], needle_lower: &str) -> bool {
    if needle_lower.is_ascii() {
        let needle = needle_lower.as_bytes();
        return needle.is_empty()
            || buf
                .windows(needle.len())
                .any(|w| w.eq_ignore_ascii_case(needle));
    }
    String::from_utf8_lossy(buf)
        .to_lowercase()
        .contains(needle_lower)
}

/// Streams `path` line by line for a case-insensitive match of `needle_lower`.
/// Skips binary files (NUL byte in the leading probe), bounds reads to
/// [`MAX_CONTENT_FILE_BYTES`] and line buffers to [`MAX_LINE_BYTES`], and checks `cancel`.
fn find_in_file(path: &Path, needle_lower: &str, cancel: &AtomicBool) -> Option<(u32, String)> {
    if needle_lower.is_empty() || needle_lower.len() > MAX_LINE_BYTES / 2 {
        return None;
    }
    let file = stdfs::File::open(path).ok()?;
    let mut reader = BufReader::with_capacity(MAX_LINE_BYTES, file.take(MAX_CONTENT_FILE_BYTES));
    let probe = reader.fill_buf().ok()?;
    if probe.is_empty() || probe[..probe.len().min(BINARY_PROBE_BYTES)].contains(&0) {
        return None;
    }

    let overlap = needle_lower.len().saturating_sub(1);
    let mut line_buf: Vec<u8> = Vec::new();
    let mut line_no: u32 = 1;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let avail = reader.fill_buf().ok()?;
        if avail.is_empty() {
            if !line_buf.is_empty() && line_matches(&line_buf, needle_lower) {
                return Some((line_no, format_snippet(&String::from_utf8_lossy(&line_buf))));
            }
            return None;
        }
        let mut offset = 0;
        while offset < avail.len() {
            if line_no.is_multiple_of(256) && cancel.load(Ordering::Relaxed) {
                return None;
            }
            let slice = &avail[offset..];
            if let Some(nl) = slice.iter().position(|&b| b == b'\n') {
                let take = (MAX_LINE_BYTES.saturating_sub(line_buf.len())).min(nl);
                line_buf.extend_from_slice(&slice[..take]);
                if line_matches(&line_buf, needle_lower) {
                    return Some((line_no, format_snippet(&String::from_utf8_lossy(&line_buf))));
                }
                // Check any remainder of a line that exceeded MAX_LINE_BYTES before the newline.
                let mut pos = take;
                while pos < nl {
                    let keep = overlap.min(line_buf.len());
                    line_buf.drain(..line_buf.len() - keep);
                    let chunk = (MAX_LINE_BYTES.saturating_sub(line_buf.len())).min(nl - pos);
                    line_buf.extend_from_slice(&slice[pos..pos + chunk]);
                    if line_matches(&line_buf, needle_lower) {
                        return Some((
                            line_no,
                            format_snippet(&String::from_utf8_lossy(&line_buf)),
                        ));
                    }
                    pos += chunk;
                }
                line_buf.clear();
                line_no = line_no.saturating_add(1);
                offset += nl + 1;
            } else {
                let space = MAX_LINE_BYTES.saturating_sub(line_buf.len());
                let take = space.min(slice.len());
                line_buf.extend_from_slice(&slice[..take]);
                offset += take;
                if line_buf.len() >= MAX_LINE_BYTES {
                    if line_matches(&line_buf, needle_lower) {
                        return Some((
                            line_no,
                            format_snippet(&String::from_utf8_lossy(&line_buf)),
                        ));
                    }
                    let keep = overlap.min(line_buf.len());
                    line_buf.drain(..line_buf.len() - keep);
                }
            }
        }
        let consumed = avail.len();
        reader.consume(consumed);
    }
}

/// Evaluates one directory entry against `query` / `matcher`, queuing child folders as needed.
fn match_item(
    item: &stdfs::DirEntry,
    query: &Query,
    matcher: &Matcher,
    content_mode: bool,
    cancel: &AtomicBool,
    folders: &mut Vec<PathBuf>,
) -> Option<Hit> {
    let name = item.file_name().to_string_lossy().into_owned();
    let kind = item.file_type().ok()?;
    let path = item.path();
    let is_dir = kind.is_dir();
    let is_symlink = kind.is_symlink();
    let named = !content_mode && matcher.name_fits(&name);
    if !content_mode && !is_dir && !named {
        return None;
    }
    if content_mode && is_symlink {
        return None;
    }
    let meta = item.metadata().ok()?;
    let entry = fs::entry_from(name, &meta);
    if entry.hidden && !query.hidden {
        return None;
    }
    // A folder whose content is only in the cloud is listed by its name but not walked into:
    // listing it makes the sync provider fetch it.
    if is_dir && !is_symlink && !cleanup::cloud_only_attributes(&meta) {
        folders.push(path.clone());
    }
    if content_mode {
        if !kind.is_file()
            || entry.size == 0
            || entry.size > MAX_CONTENT_FILE_BYTES
            || cleanup::cloud_only_attributes(&meta)
            || !matcher.size_fits(&entry)
            || !matcher.date_fits(&entry)
        {
            return None;
        }
        let (line_no, snippet) = find_in_file(&path, &matcher.plain, cancel)?;
        return Some(Hit {
            path: path.to_string_lossy().into_owned(),
            name: entry.name,
            is_dir: false,
            size: entry.size,
            modified: entry.modified,
            hidden: entry.hidden,
            line: Some(line_no),
            snippet: Some(snippet),
        });
    }
    if !named || !matcher.size_fits(&entry) || !matcher.date_fits(&entry) {
        return None;
    }
    Some(Hit {
        path: path.to_string_lossy().into_owned(),
        name: entry.name,
        is_dir: entry.is_dir,
        size: entry.size,
        modified: entry.modified,
        hidden: entry.hidden,
        line: None,
        snippet: None,
    })
}

/// Searches `root` and everything below it, handing matches to `send` in batches. Links are
/// never followed, so a loop can't trap the walk, and a folder that can't be read is skipped.
/// `send` returns false when nobody is listening any more, which stops the walk like a cancel.
pub fn search(
    root: &Path,
    query: &Query,
    cancel: &AtomicBool,
    send: &mut dyn FnMut(Vec<Hit>) -> bool,
) -> Outcome {
    let matcher = Matcher::new(query);
    let content_mode = query.contents && !matcher.plain.is_empty();
    let mut out = Outcome {
        scanned: 0,
        cancelled: false,
        truncated: false,
    };
    let mut found = 0_usize;
    let mut batch: Vec<Hit> = Vec::new();
    let mut last = Instant::now();
    let mut folders: Vec<PathBuf> = vec![root.to_path_buf()];

    'walk: while let Some(folder) = folders.pop() {
        // A cancel is looked at before each folder too: on a share that went away every
        // folder still waiting would block on the disk before the next item is checked.
        if cancel.load(Ordering::Relaxed) {
            out.cancelled = true;
            break;
        }
        let Ok(read) = stdfs::read_dir(&folder) else {
            continue;
        };
        for item in read {
            if cancel.load(Ordering::Relaxed) {
                out.cancelled = true;
                break 'walk;
            }
            let Ok(item) = item else { continue };
            out.scanned += 1;
            // Matches are rare in a big tree: don't hold one back until the next.
            if !batch.is_empty()
                && (content_mode || out.scanned.is_multiple_of(256))
                && last.elapsed() >= FLUSH_EVERY
            {
                if !send(std::mem::take(&mut batch)) {
                    out.cancelled = true;
                    break 'walk;
                }
                last = Instant::now();
            }
            let Some(hit) = match_item(&item, query, &matcher, content_mode, cancel, &mut folders)
            else {
                if content_mode && cancel.load(Ordering::Relaxed) {
                    out.cancelled = true;
                    break 'walk;
                }
                continue;
            };
            batch.push(hit);
            found += 1;
            if found >= MAX_HITS {
                out.truncated = true;
                break 'walk;
            }
            if batch.len() >= BATCH || last.elapsed() >= FLUSH_EVERY {
                if !send(std::mem::take(&mut batch)) {
                    out.cancelled = true;
                    break 'walk;
                }
                last = Instant::now();
            }
        }
    }
    if !batch.is_empty() && !send(batch) {
        out.cancelled = true;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{create_dir_all, write};

    fn run(root: &Path, query: &Query) -> (Vec<String>, Outcome) {
        let mut names = Vec::new();
        let out = search(root, query, &AtomicBool::new(false), &mut |hits| {
            names.extend(hits.into_iter().map(|h| h.name));
            true
        });
        names.sort();
        (names, out)
    }

    fn q(text: &str) -> Query {
        Query {
            text: text.into(),
            ..Query::default()
        }
    }

    fn tree() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        create_dir_all(tmp.path().join("a/b")).unwrap();
        write(tmp.path().join("Report.TXT"), "x").unwrap();
        write(tmp.path().join("a/report-2.txt"), "12345").unwrap();
        write(tmp.path().join("a/b/notes.md"), "").unwrap();
        write(tmp.path().join("a/b/big.bin"), vec![0_u8; 2000]).unwrap();
        tmp
    }

    #[test]
    fn wildcards_match_the_whole_name() {
        let w = |p: &str, n: &str| {
            wildcard(
                &p.chars().collect::<Vec<_>>(),
                &n.chars().collect::<Vec<_>>(),
            )
        };
        assert!(w("*.txt", "a.txt"));
        assert!(w("a*c*e", "abcde"));
        assert!(w("a?c", "abc"));
        assert!(w("*", ""));
        assert!(!w("a?c", "ac"));
        assert!(!w("*.txt", "a.txt.bak"));
        assert!(!w("a*b", "abc"));
    }

    #[test]
    fn finds_names_in_subfolders_ignoring_case() {
        let tmp = tree();
        let (names, out) = run(tmp.path(), &q("REPORT"));
        assert_eq!(names, ["Report.TXT", "report-2.txt"]);
        assert!(!out.cancelled && !out.truncated);
    }

    #[test]
    fn a_pattern_matches_the_whole_name() {
        let tmp = tree();
        assert_eq!(run(tmp.path(), &q("*.md")).0, ["notes.md"]);
        assert_eq!(run(tmp.path(), &q("report")).0.len(), 2);
        assert_eq!(run(tmp.path(), &q("report?")).0, Vec::<String>::new());
    }

    #[test]
    fn folders_match_by_name() {
        let tmp = tree();
        assert_eq!(run(tmp.path(), &q("b")).0, ["b", "big.bin"]);
    }

    #[test]
    fn size_limits_leave_out_folders_and_other_sizes() {
        let tmp = tree();
        let query = Query {
            min_size: Some(3),
            max_size: Some(1000),
            ..Query::default()
        };
        assert_eq!(run(tmp.path(), &query).0, ["report-2.txt"]);
        let big = Query {
            min_size: Some(1000),
            ..Query::default()
        };
        assert_eq!(run(tmp.path(), &big).0, ["big.bin"]);
    }

    #[test]
    fn a_date_limit_leaves_out_older_items_before_they_are_counted() {
        let tmp = tree();
        let old = std::time::SystemTime::now() - Duration::from_hours(40 * 24);
        let file = std::fs::File::options()
            .write(true)
            .open(tmp.path().join("a/report-2.txt"))
            .unwrap();
        file.set_modified(old).unwrap();
        drop(file);
        let week_ago = std::time::SystemTime::now() - Duration::from_hours(7 * 24);
        let since = u64::try_from(
            week_ago
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis(),
        )
        .unwrap();
        let query = Query {
            modified_since: Some(since),
            ..q("report")
        };
        assert_eq!(run(tmp.path(), &query).0, ["Report.TXT"]);
    }

    #[test]
    fn hidden_items_and_what_is_below_them_are_left_out_unless_asked_for() {
        let tmp = tree();
        create_dir_all(tmp.path().join(".git")).unwrap();
        write(tmp.path().join(".git/report-3.txt"), "").unwrap();
        write(tmp.path().join(".report-4.txt"), "").unwrap();
        assert_eq!(run(tmp.path(), &q("report")).0.len(), 2);
        let all = Query {
            hidden: true,
            ..q("report")
        };
        assert_eq!(run(tmp.path(), &all).0.len(), 4);
    }

    #[test]
    fn a_cancelled_search_stops_and_says_so() {
        let tmp = tree();
        let cancel = AtomicBool::new(true);
        let mut sent = 0;
        let out = search(tmp.path(), &q(""), &cancel, &mut |h| {
            sent += h.len();
            true
        });
        assert!(out.cancelled);
        assert_eq!(sent, 0);
    }

    /// A folder marked offline holds files that are only in the cloud: walking into it would
    /// make the sync provider fetch its listing.
    #[cfg(windows)]
    #[test]
    fn a_cloud_only_folder_is_not_walked_into() {
        use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
        use windows::core::HSTRING;

        let tmp = tree();
        let folder = tmp.path().join("a");
        assert_eq!(run(tmp.path(), &q("notes")).0, ["notes.md"]);
        // SAFETY: the path is an owned HSTRING that outlives the call.
        unsafe { SetFileAttributesW(&HSTRING::from(folder.as_os_str()), FILE_ATTRIBUTE_OFFLINE) }
            .unwrap();
        assert_eq!(run(tmp.path(), &q("notes")).0, Vec::<String>::new());
        assert_eq!(
            run(tmp.path(), &q("a")).0,
            ["a"],
            "it is still listed by name"
        );
    }

    #[test]
    fn a_closed_listener_stops_the_walk() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..200 {
            write(tmp.path().join(format!("f{i}.txt")), "").unwrap();
        }
        let mut calls = 0;
        let out = search(tmp.path(), &q("f"), &AtomicBool::new(false), &mut |_| {
            calls += 1;
            false
        });
        assert!(out.cancelled);
        assert_eq!(calls, 1);
    }

    #[test]
    fn results_are_capped() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..(MAX_HITS + 10) {
            write(tmp.path().join(format!("f{i}")), "").unwrap();
        }
        let (names, out) = run(tmp.path(), &q("f"));
        assert_eq!(names.len(), MAX_HITS);
        assert!(out.truncated);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let tmp = tree();
        std::os::unix::fs::symlink(tmp.path(), tmp.path().join("a/loop")).unwrap();
        let (names, _) = run(tmp.path(), &q("notes"));
        assert_eq!(names, ["notes.md"]);
    }

    #[test]
    fn content_search_finds_line_snippet_and_skips_binaries() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path().join("readme.txt"),
            "first line\n   Hello Folio World!   \nthird line\n",
        )
        .unwrap();
        write(tmp.path().join("image.bin"), b"\x00\x01\x02hello folio\x00").unwrap();
        write(tmp.path().join("other.txt"), "nothing relevant here\n").unwrap();

        let query = Query {
            text: "folio".into(),
            contents: true,
            ..Default::default()
        };
        let mut hits = Vec::new();
        let out = search(tmp.path(), &query, &AtomicBool::new(false), &mut |b| {
            hits.extend(b);
            true
        });
        assert!(!out.cancelled);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "readme.txt");
        assert_eq!(hits[0].line, Some(2));
        assert_eq!(hits[0].snippet.as_deref(), Some("Hello Folio World!"));
    }

    #[cfg(windows)]
    #[test]
    fn content_search_skips_cloud_only_files_without_reading() {
        use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
        use windows::core::HSTRING;

        let tmp = tempfile::tempdir().unwrap();
        let cloud = tmp.path().join("cloud.txt");
        write(&cloud, "secret needle\n").unwrap();
        // SAFETY: owned HSTRING outlives the call.
        unsafe { SetFileAttributesW(&HSTRING::from(cloud.as_os_str()), FILE_ATTRIBUTE_OFFLINE) }
            .unwrap();

        let query = Query {
            text: "needle".into(),
            contents: true,
            ..Default::default()
        };
        let mut hits = Vec::new();
        search(tmp.path(), &query, &AtomicBool::new(false), &mut |b| {
            hits.extend(b);
            true
        });
        assert_eq!(hits.len(), 0);
    }

    #[test]
    fn content_search_handles_long_single_line_across_chunk_boundary() {
        let tmp = tempfile::tempdir().unwrap();
        let mut data = vec![b'a'; MAX_LINE_BYTES - 3];
        data.extend_from_slice(b"NEEDLE");
        data.extend_from_slice(b"zzzz");
        write(tmp.path().join("minified.js"), data).unwrap();

        let query = Query {
            text: "needle".into(),
            contents: true,
            ..Default::default()
        };
        let mut hits = Vec::new();
        let out = search(tmp.path(), &query, &AtomicBool::new(false), &mut |b| {
            hits.extend(b);
            true
        });
        assert!(!out.cancelled);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, Some(1));
    }
}
