//! The tag index (ADR 0002): tags and which files carry them, in SQLite, keyed by file
//! identity (volume and file id) so a tag survives a rename or move on its drive. Each
//! file's last known place is kept too, so a folder can ask which of its items are tagged
//! without looking up every one.

use crate::fs::{self as listing, Entry};
use crate::ops;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// The seven colour tags every index starts with, in the order of keys 1 to 7.
const COLORS: [(&str, &str); 7] = [
    ("Red", "red"),
    ("Orange", "orange"),
    ("Yellow", "yellow"),
    ("Green", "green"),
    ("Blue", "blue"),
    ("Purple", "purple"),
    ("Gray", "gray"),
];

/// Ids 1 to 7 are the colour tags; named tags come after.
const COLOR_TAGS: i64 = 7;
pub(crate) const MAX_NAME: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tag {
    pub id: i64,
    pub name: String,
    /// One of the seven colour names, or `None` for a plain named tag.
    pub color: Option<String>,
    /// How many items carry the tag.
    pub items: i64,
}

/// What `toggle` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Toggled {
    /// Whether the items that could be tagged have the tag now.
    pub on: bool,
    /// Items left out because their identity can't be read (some network shares, files
    /// that vanished).
    pub skipped: usize,
}

pub struct Tags {
    conn: Mutex<Connection>,
    /// Why this index is only in memory, if the one on disk can't be used.
    unsaved: Option<String>,
}

/// Drops a `native_base` made by a pre-release build, which lacks columns. `IF NOT EXISTS`
/// would leave it as it is and the index on `dir` would then fail the whole open. Nothing is
/// lost: without a base the next sync keeps what either side has.
fn drop_outdated_native_base(conn: &Connection) -> rusqlite::Result<()> {
    let columns: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('native_base')")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let outdated = !columns.is_empty()
        && ["norm", "dir"]
            .iter()
            .any(|needed| !columns.iter().any(|c| c == needed));
    if outdated {
        conn.execute_batch("DROP TABLE native_base;")?;
    }
    Ok(())
}

/// What a tags file says its format is.
const BACKUP_FORMAT: &str = "folio-tags";
const BACKUP_VERSION: u32 = 1;

/// The tags and what carries them, written to a file to keep or to take to another computer.
/// A file is named by its path, not its identity: the identity only means something on the
/// drive it came from.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub format: String,
    pub version: u32,
    /// The home folder when the file was written. Paths below it are moved to the new
    /// computer's home folder when the file is read in.
    #[serde(default)]
    pub home: Option<String>,
    pub tags: Vec<BackupTag>,
    pub files: Vec<BackupFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupTag {
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFile {
    pub path: String,
    /// Names of the tags it carries.
    pub tags: Vec<String>,
}

/// What reading a tags file in did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    /// Tags that were not there and were added.
    pub tags_created: usize,
    /// Files that now carry the tags the file gives them.
    pub files_tagged: usize,
    /// Files that are not at their place on this computer.
    pub missing: usize,
}

const NOT_A_BACKUP: &str = "This is not a Folio tags file";
const NEWER_BACKUP: &str = "This tags file was made by a newer Folio. Update Folio to read it";
/// More tags or files than this is not a person's tags file.
const MAX_BACKUP_TAGS: usize = 10_000;
const MAX_BACKUP_FILES: usize = 1_000_000;

impl Backup {
    /// Reads a tags file. What kind of file it is and which version made it are checked
    /// before the rest is read, so a newer file whose shape changed is still called newer.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Header {
            format: String,
            version: u32,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(|_| NOT_A_BACKUP.to_owned())?;
        if header.format != BACKUP_FORMAT {
            return Err(NOT_A_BACKUP.into());
        }
        if header.version > BACKUP_VERSION {
            return Err(NEWER_BACKUP.into());
        }
        serde_json::from_slice(bytes).map_err(|_| NOT_A_BACKUP.to_owned())
    }
}

/// A tag's name trimmed, and its colour, if both are fit for a tag.
fn check_tag<'a>(
    name: &'a str,
    color: Option<&'a str>,
) -> Result<(&'a str, Option<&'a str>), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A tag needs a name".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("A tag name can have at most {MAX_NAME} characters"));
    }
    check_color(color)?;
    Ok((name, color))
}

/// The hues a named tag can have; the shade 3 of each is the hue itself.
const HUES: [&str; 9] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink", "gray",
];

/// Whether `c` is a hue (`red`) or one of its shades 1 to 5 (`red-1`), as the palette in
/// `tokens.css` names them.
fn is_palette_color(c: &str) -> bool {
    HUES.contains(&c)
        || c.split_once('-').is_some_and(|(hue, shade)| {
            HUES.contains(&hue) && matches!(shade, "1" | "2" | "3" | "4" | "5")
        })
}

fn check_color(color: Option<&str>) -> Result<(), String> {
    match color {
        Some(c) if !is_palette_color(c) => Err(format!("\"{c}\" is not one of the tag colours")),
        _ => Ok(()),
    }
}

/// `path` with the exporting computer's home folder `from` swapped for this one's `to`, if
/// it is below it. Letter case is ignored in the match, as on Windows and macOS.
fn rehome(path: &str, from: Option<&str>, to: Option<&Path>) -> Option<PathBuf> {
    let from = from?.trim_end_matches(['\\', '/']);
    let to = to?;
    let head = path.get(..from.len())?;
    let rest = path.get(from.len()..)?;
    // Windows and macOS see `Ann` and `ann` as one folder; elsewhere they are two.
    let same = if cfg!(any(windows, target_os = "macos")) {
        head.to_lowercase() == from.to_lowercase()
    } else {
        head == from
    };
    if from.is_empty() || !same {
        return None;
    }
    if !(rest.is_empty() || rest.starts_with(['\\', '/'])) {
        return None;
    }
    let rest = rest.trim_start_matches(['\\', '/']);
    // A path written on Windows and read on another system: its separators are changed.
    let rest = if from.contains('\\') && !cfg!(windows) {
        rest.replace('\\', "/")
    } else {
        rest.to_owned()
    };
    Some(if rest.is_empty() {
        to.to_path_buf()
    } else {
        to.join(rest)
    })
}

/// `path` as text that two spellings of one path share: how folders and files are matched.
pub(crate) fn key(path: &Path) -> String {
    ops::comparable(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

impl Tags {
    /// Opens the index at `file`. Tags are not worth stopping for, so without a usable file
    /// the index is kept in memory, and [`unsaved`](Self::unsaved) says why.
    ///
    /// # Panics
    /// If not even an in-memory index opens.
    pub fn open_or_memory(file: Option<&Path>) -> Self {
        let why = match file.map(|f| Self::open(Some(f))) {
            Some(Ok(tags)) => return tags,
            // The message alone: the full error quotes the SQL.
            Some(Err(rusqlite::Error::SqlInputError { msg, .. })) => msg,
            Some(Err(e)) => e.to_string(),
            None => "the app data folder can't be found".to_owned(),
        };
        eprintln!("the tag index can't be opened ({why}); tags won't be kept");
        let mut tags = Self::open(None).expect("an in-memory index opens");
        tags.unsaved = Some(why);
        tags
    }

    /// Why changes to tags will be lost when Folio closes, if they will.
    pub fn unsaved(&self) -> Option<&str> {
        self.unsaved.as_deref()
    }

    /// Opens the index at `file`, or an in-memory one.
    pub fn open(file: Option<&Path>) -> rusqlite::Result<Self> {
        let conn = match file {
            Some(file) => {
                if let Some(dir) = file.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                Connection::open(file)?
            }
            None => Connection::open_in_memory()?,
        };
        conn.busy_timeout(Duration::from_secs(5))?;
        drop_outdated_native_base(&conn)?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS tags (
                 id    INTEGER PRIMARY KEY,
                 name  TEXT NOT NULL UNIQUE COLLATE NOCASE,
                 color TEXT
             );
             CREATE TABLE IF NOT EXISTS files (
                 identity TEXT PRIMARY KEY,
                 path     TEXT NOT NULL,
                 norm     TEXT NOT NULL,
                 dir      TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS files_dir ON files (dir);
             CREATE INDEX IF NOT EXISTS files_norm ON files (norm);
             CREATE TABLE IF NOT EXISTS file_tags (
                 identity TEXT NOT NULL REFERENCES files(identity) ON DELETE CASCADE,
                 tag_id   INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                 PRIMARY KEY (identity, tag_id)
             );
             -- The names a file's tags had when Folio and the system's tags last agreed (see
             -- tag_sync.rs). Kept apart from `files`, which drops a file with no tag.
             CREATE TABLE IF NOT EXISTS native_base (
                 identity TEXT PRIMARY KEY,
                 names    TEXT NOT NULL,
                 norm     TEXT NOT NULL,
                 dir      TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS native_base_dir ON native_base (dir);
             CREATE TABLE IF NOT EXISTS smart_folders (
                 id       INTEGER PRIMARY KEY,
                 name     TEXT NOT NULL UNIQUE COLLATE NOCASE,
                 criteria TEXT NOT NULL
             );",
        )?;
        for (id, (name, color)) in (1i64..).zip(COLORS) {
            conn.execute(
                "INSERT OR IGNORE INTO tags (id, name, color) VALUES (?1, ?2, ?3)",
                params![id, name, color],
            )?;
        }
        Ok(Self {
            conn: Mutex::new(conn),
            unsaved: None,
        })
    }

    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Every tag: the colour tags first, then the named ones by name.
    pub fn list(&self) -> Vec<Tag> {
        let conn = self.conn();
        let Ok(mut stmt) = conn.prepare(
            "SELECT t.id, t.name, t.color,
                    (SELECT COUNT(*) FROM file_tags f WHERE f.tag_id = t.id)
             FROM tags t
             ORDER BY CASE WHEN t.id <= 7 THEN 0 ELSE 1 END,
                      CASE WHEN t.id <= 7 THEN t.id ELSE 0 END, t.name",
        ) else {
            return Vec::new();
        };
        stmt.query_map([], |r| {
            Ok(Tag {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                items: r.get(3)?,
            })
        })
        .map_or_default(|rows| rows.filter_map(Result::ok).collect())
    }

    /// Adds a named tag, optionally with one of the seven colours.
    pub fn create(&self, name: &str, color: Option<&str>) -> Result<Tag, String> {
        let (name, color) = check_tag(name, color)?;
        let conn = self.conn();
        let made = conn.execute(
            "INSERT INTO tags (name, color) VALUES (?1, ?2)",
            params![name, color],
        );
        match made {
            // A named tag's id is always past the colour tags.
            Ok(_) => Ok(Tag {
                id: conn.last_insert_rowid(),
                name: name.to_owned(),
                color: color.map(str::to_owned),
                items: 0,
            }),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Err(format!("There is already a tag named \"{name}\""))
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// Gives a named tag another name. The colour tags keep theirs.
    pub fn rename(&self, id: i64, name: &str) -> Result<(), String> {
        if id <= COLOR_TAGS {
            return Err("The colour tags can't be renamed".into());
        }
        let (name, _) = check_tag(name, None)?;
        let conn = self.conn();
        match conn.execute("UPDATE tags SET name = ?2 WHERE id = ?1", params![id, name]) {
            Ok(0) => Err("That tag no longer exists".into()),
            Ok(_) => Ok(()),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Err(format!("There is already a tag named \"{name}\""))
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// Changes the colour of a named tag, or takes it away with `None`. A colour tag is its
    /// colour, so it stays as it is.
    pub fn recolor(&self, id: i64, color: Option<&str>) -> Result<(), String> {
        if id <= COLOR_TAGS {
            return Err("The colour tags can't change colour".into());
        }
        check_color(color)?;
        let conn = self.conn();
        match conn.execute(
            "UPDATE tags SET color = ?2 WHERE id = ?1",
            params![id, color],
        ) {
            Ok(0) => Err("That tag no longer exists".into()),
            Ok(_) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Removes a named tag from every file. The seven colour tags stay.
    pub fn delete(&self, id: i64) -> Result<(), String> {
        if id <= COLOR_TAGS {
            return Err("The colour tags can't be removed".into());
        }
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM tags WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        // Smart folders that used the tag must not match whatever tag gets its number next.
        crate::smart::forget_tag(&tx, id).map_err(|e| e.to_string())?;
        // Files left with no tag need no row.
        tx.execute(
            "DELETE FROM files WHERE identity NOT IN (SELECT identity FROM file_tags)",
            [],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Gives `tag` to every one of `paths`, or takes it from them if they all have it.
    /// Returns whether they have it now.
    pub fn toggle(&self, paths: &[PathBuf], tag: i64) -> Result<Toggled, String> {
        let items: Vec<(String, &PathBuf)> = paths
            .iter()
            .filter_map(|p| ops::identity(p).map(|id| (id, p)))
            .collect();
        if items.is_empty() {
            return Err("These items can't be tagged".into());
        }
        let skipped = paths.len() - items.len();
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let exists: bool = tx
            .query_row("SELECT 1 FROM tags WHERE id = ?1", params![tag], |_| {
                Ok(true)
            })
            .unwrap_or(false);
        if !exists {
            return Err("That tag no longer exists".into());
        }
        let has = |identity: &str| -> bool {
            tx.query_row(
                "SELECT 1 FROM file_tags WHERE identity = ?1 AND tag_id = ?2",
                params![identity, tag],
                |_| Ok(true),
            )
            .unwrap_or(false)
        };
        let all_have = items.iter().all(|(id, _)| has(id));
        for (identity, path) in &items {
            if all_have {
                tx.execute(
                    "DELETE FROM file_tags WHERE identity = ?1 AND tag_id = ?2",
                    params![identity, tag],
                )
                .map_err(|e| e.to_string())?;
                tx.execute(
                    "DELETE FROM files WHERE identity = ?1
                     AND NOT EXISTS (SELECT 1 FROM file_tags WHERE identity = ?1)",
                    params![identity],
                )
                .map_err(|e| e.to_string())?;
            } else {
                let dir = path.parent().map_or_default(key);
                tx.execute(
                    "INSERT INTO files (identity, path, norm, dir) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(identity) DO UPDATE SET path = ?2, norm = ?3, dir = ?4",
                    params![identity, path.to_string_lossy(), key(path), dir],
                )
                .map_err(|e| e.to_string())?;
                tx.execute(
                    "INSERT OR IGNORE INTO file_tags (identity, tag_id) VALUES (?1, ?2)",
                    params![identity, tag],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Toggled {
            on: !all_have,
            skipped,
        })
    }

    /// The tagged items directly in `dir`, as (name, tag ids). An entry counts only if the
    /// file at its place is still the one that was tagged.
    pub fn in_dir(&self, dir: &Path) -> Vec<(String, Vec<i64>)> {
        let rows: Vec<(String, String)> = {
            let conn = self.conn();
            let Ok(mut stmt) = conn.prepare("SELECT identity, path FROM files WHERE dir = ?1")
            else {
                return Vec::new();
            };
            stmt.query_map(params![key(dir)], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_or_default(|rows| rows.filter_map(Result::ok).collect())
        };
        let mut out: BTreeMap<String, Vec<i64>> = BTreeMap::new();
        for (identity, path) in rows {
            let path = PathBuf::from(path);
            if ops::identity(&path).as_deref() != Some(&identity) {
                continue;
            }
            let ids = self.tag_ids(&identity);
            if let (Some(name), false) = (path.file_name(), ids.is_empty()) {
                out.insert(name.to_string_lossy().into_owned(), ids);
            }
        }
        out.into_iter().collect()
    }

    /// Every item that carries `tag`, wherever it is, with its entry and all its tags. Items
    /// that are gone, or replaced by another file, are left out.
    pub fn files_with(&self, tag: i64) -> Vec<(PathBuf, Entry, Vec<i64>)> {
        let rows: Vec<(String, String)> = {
            let conn = self.conn();
            let Ok(mut stmt) = conn.prepare(
                "SELECT f.identity, f.path FROM files f
                 JOIN file_tags t ON t.identity = f.identity WHERE t.tag_id = ?1",
            ) else {
                return Vec::new();
            };
            stmt.query_map(params![tag], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_or_default(|rows| rows.filter_map(Result::ok).collect())
        };
        let mut found: Vec<(PathBuf, Entry, Vec<i64>)> = rows
            .into_iter()
            .filter_map(|(identity, path)| {
                let path = PathBuf::from(path);
                if ops::identity(&path).as_deref() != Some(&identity) {
                    return None;
                }
                let meta = std::fs::symlink_metadata(&path).ok()?;
                let name = path.file_name()?.to_string_lossy().into_owned();
                let tags = self.tag_ids(&identity);
                Some((path, listing::entry_from(name, &meta), tags))
            })
            .collect();
        found.sort_by_cached_key(|(_, e, _)| (!e.is_dir, e.name.to_lowercase()));
        found
    }

    /// Every tag, and every tagged item that is still where it was tagged, for a file.
    #[cfg(test)]
    pub fn backup(&self, home: Option<&Path>) -> Result<Backup, String> {
        self.backup_counted(home).map(|(backup, _)| backup)
    }

    /// Like [`backup`](Self::backup), and how many tagged items were left out because they
    /// are no longer where they were tagged (moved outside Folio, or on a drive that isn't
    /// connected): their paths can't be trusted to name the same file.
    pub fn backup_counted(&self, home: Option<&Path>) -> Result<(Backup, usize), String> {
        let rows: Vec<(String, String)> = {
            let conn = self.conn();
            let mut stmt = conn
                .prepare("SELECT identity, path FROM files")
                .map_err(|e| e.to_string())?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?
        };
        let names: HashMap<i64, String> = self.list().into_iter().map(|t| (t.id, t.name)).collect();
        let mut files = Vec::new();
        let mut left_out = 0;
        for (identity, path) in rows {
            if ops::identity(Path::new(&path)).as_deref() != Some(identity.as_str()) {
                left_out += 1;
                continue;
            }
            let tags: Vec<String> = self
                .tag_ids(&identity)
                .into_iter()
                .filter_map(|id| names.get(&id).cloned())
                .collect();
            if !tags.is_empty() {
                files.push(BackupFile { path, tags });
            }
        }
        files.sort_by_cached_key(|f| f.path.to_lowercase());
        let backup = Backup {
            format: BACKUP_FORMAT.to_owned(),
            version: BACKUP_VERSION,
            home: home.map(|h| h.to_string_lossy().into_owned()),
            tags: self
                .list()
                .into_iter()
                .map(|t| BackupTag {
                    name: t.name,
                    color: t.color,
                })
                .collect(),
            files,
        };
        Ok((backup, left_out))
    }

    /// Adds what `backup` holds to this index: the tags that are missing, and the tags on
    /// each file that is at its place here (after the old home folder is swapped for `home`).
    /// Nothing is taken away, so reading a file in twice, or into an index that has its own
    /// tags, only adds. It all happens or none of it does.
    pub fn restore(&self, backup: &Backup, home: Option<&Path>) -> Result<Restored, String> {
        if backup.format != BACKUP_FORMAT {
            return Err(NOT_A_BACKUP.into());
        }
        if backup.version > BACKUP_VERSION {
            return Err(NEWER_BACKUP.into());
        }
        if backup.tags.len() > MAX_BACKUP_TAGS || backup.files.len() > MAX_BACKUP_FILES {
            return Err(NOT_A_BACKUP.into());
        }
        // Where each file is looked for is settled before the index is locked: it touches
        // the disk, and a dead network path must not hold up every other tag command.
        let mut found: Vec<(String, PathBuf, &[String])> = Vec::new();
        let mut missing = 0;
        for file in &backup.files {
            let here = rehome(&file.path, backup.home.as_deref(), home);
            let hit = here
                .into_iter()
                .chain(std::iter::once(PathBuf::from(&file.path)))
                // A file names an absolute place; anything else would mean somewhere under
                // wherever this program happens to be running.
                .filter(|p| p.is_absolute() && !p.components().any(|c| c == Component::ParentDir))
                .find_map(|p| ops::identity(&p).map(|id| (id, p)));
            match hit {
                Some((identity, path)) => found.push((identity, path, &file.tags)),
                None => missing += 1,
            }
        }
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut ids: HashMap<String, i64> = {
            let mut stmt = tx
                .prepare("SELECT id, name FROM tags")
                .map_err(|e| e.to_string())?;
            stmt.query_map([], |r| {
                Ok((r.get::<_, String>(1)?.to_lowercase(), r.get(0)?))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?
        };
        let mut done = Restored {
            missing,
            ..Restored::default()
        };
        for tag in &backup.tags {
            let lower = tag.name.trim().to_lowercase();
            if lower.is_empty() || ids.contains_key(&lower) {
                continue;
            }
            // A colour this version doesn't know still gives a tag, without the colour. A
            // name that can't be a tag here is left out.
            let color = tag.color.as_deref();
            let Ok((name, color)) =
                check_tag(&tag.name, color).or_else(|_| check_tag(&tag.name, None))
            else {
                continue;
            };
            tx.execute(
                "INSERT INTO tags (name, color) VALUES (?1, ?2)",
                params![name, color],
            )
            .map_err(|e| e.to_string())?;
            ids.insert(lower, tx.last_insert_rowid());
            done.tags_created += 1;
        }
        for (identity, path, names) in found {
            let wanted: BTreeSet<i64> = names
                .iter()
                .filter_map(|n| ids.get(&n.trim().to_lowercase()).copied())
                .collect();
            if wanted.is_empty() {
                continue;
            }
            let dir = path.parent().map_or_default(key);
            tx.execute(
                "INSERT INTO files (identity, path, norm, dir) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(identity) DO UPDATE SET path = ?2, norm = ?3, dir = ?4",
                params![identity, path.to_string_lossy(), key(&path), dir],
            )
            .map_err(|e| e.to_string())?;
            let mut added = 0;
            for tag in wanted {
                added += tx
                    .execute(
                        "INSERT OR IGNORE INTO file_tags (identity, tag_id) VALUES (?1, ?2)",
                        params![identity, tag],
                    )
                    .map_err(|e| e.to_string())?;
            }
            // A file that already had all of them is not news.
            done.files_tagged += usize::from(added > 0);
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(done)
    }

    pub(crate) fn tag_ids(&self, identity: &str) -> Vec<i64> {
        let conn = self.conn();
        let Ok(mut stmt) =
            conn.prepare("SELECT tag_id FROM file_tags WHERE identity = ?1 ORDER BY tag_id")
        else {
            return Vec::new();
        };
        stmt.query_map(params![identity], |r| r.get(0))
            .map_or_default(|rows| rows.filter_map(Result::ok).collect())
    }

    /// `from` was renamed or moved to `to`: what was tagged there, or inside it, is now at
    /// the new place. The identity, and so the tags, don't change.
    pub fn relocated(&self, from: &Path, to: &Path) {
        self.relocated_all(&[(from.to_path_buf(), to.to_path_buf())]);
    }

    /// Several renames or moves at once, in the order they happened, in one transaction.
    pub fn relocated_all(&self, moves: &[(PathBuf, PathBuf)]) {
        let mut conn = self.conn();
        // Most people have no tags to follow.
        let any = conn
            .query_row("SELECT 1 FROM files LIMIT 1", [], |_| Ok(true))
            .unwrap_or(false);
        if !any {
            return;
        }
        let Ok(tx) = conn.transaction() else {
            return;
        };
        for (from, to) in moves {
            relocate(&tx, from, to);
        }
        let _ = tx.commit();
    }
}

fn relocate(tx: &rusqlite::Transaction<'_>, from: &Path, to: &Path) {
    let (from_key, to_key) = (key(from), key(to));
    let to_text = to.to_string_lossy();
    if from_key == to_key {
        // Only the case changed: the tags stay, and the name is spelled the new way.
        let _ = tx.execute(
            "UPDATE files SET path = ?2 WHERE norm = ?1",
            params![from_key, to_text],
        );
        return;
    }
    let sep = if from_key.contains('\\') { '\\' } else { '/' };
    let inside = format!("{from_key}{sep}");
    // Everything below `from_key` sorts between `inside` and the next character after the
    // separator, which an index can answer without scanning.
    let above = format!("{from_key}{}", char::from(sep as u8 + 1));
    let Ok(mut stmt) = tx.prepare(
        "SELECT identity, path, norm FROM files WHERE norm = ?1 OR (norm >= ?2 AND norm < ?3)",
    ) else {
        return;
    };
    let rows: Vec<(String, String, String)> = stmt
        .query_map(params![from_key, inside, above], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_or_default(|rows| rows.filter_map(Result::ok).collect());
    drop(stmt);
    for (identity, old, old_norm) in rows {
        let new = if old_norm == from_key {
            to_text.clone().into_owned()
        } else {
            // What lies below the moved folder keeps its own spelling.
            let rest: String = old.chars().skip(inside.chars().count()).collect();
            format!("{}{sep}{rest}", to_text.trim_end_matches(['\\', '/']))
        };
        let new_path = PathBuf::from(&new);
        let dir = new_path.parent().map_or_default(key);
        let _ = tx.execute(
            "UPDATE files SET path = ?2, norm = ?3, dir = ?4 WHERE identity = ?1",
            params![identity, new, key(&new_path), dir],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn index() -> Tags {
        Tags::open(None).unwrap()
    }

    fn file(path: &Path) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
        path.to_path_buf()
    }

    #[test]
    fn an_index_with_an_outdated_sync_table_opens_and_keeps_its_tags() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("docs");
        fs::create_dir_all(&folder).unwrap();
        let db = dir.path().join("tags.sqlite");
        let first = Tags::open(Some(&db)).unwrap();
        first.toggle(std::slice::from_ref(&folder), 1).unwrap();
        // The table as a pre-release build left it, with a row in it.
        first
            .conn()
            .execute_batch(
                "DROP TABLE native_base;
                 CREATE TABLE native_base (identity TEXT PRIMARY KEY, names TEXT NOT NULL);
                 INSERT INTO native_base VALUES ('1-1', '[]');",
            )
            .unwrap();
        drop(first);

        let again = Tags::open_or_memory(Some(&db));
        assert_eq!(again.unsaved(), None);
        assert_eq!(again.in_dir(dir.path()), [("docs".to_owned(), vec![1])]);
        again
            .conn()
            .prepare("SELECT identity, names, norm, dir FROM native_base")
            .unwrap();
    }

    #[test]
    fn an_index_that_cannot_be_opened_says_that_tags_are_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("tags.sqlite");
        fs::write(
            &db,
            "this is not a database, and is long enough to be read as one",
        )
        .unwrap();
        let tags = Tags::open_or_memory(Some(&db));
        assert!(
            tags.unsaved()
                .is_some_and(|why| why.contains("not a database"))
        );
        assert_eq!(
            tags.list().len(),
            7,
            "tagging still works until Folio closes"
        );
        assert!(Tags::open_or_memory(None).unsaved().is_some());
    }

    #[test]
    fn it_starts_with_the_seven_colour_tags() {
        let tags = index().list();
        let names: Vec<_> = tags.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            ["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Gray"]
        );
        assert_eq!(tags[0].id, 1);
        assert_eq!(tags[6].color.as_deref(), Some("gray"));
    }

    #[test]
    fn named_tags_are_added_checked_and_removed() {
        let t = index();
        let work = t.create("  Work  ", Some("red")).unwrap();
        assert_eq!(
            (work.name.as_str(), work.color.as_deref()),
            ("Work", Some("red"))
        );
        assert!(work.id > 7);
        assert!(
            t.create("work", None).is_err(),
            "names are unique, ignoring case"
        );
        assert!(t.create("   ", None).is_err());
        assert!(t.create("x", Some("magenta")).is_err());
        assert!(t.delete(3).is_err(), "colour tags stay");
        t.delete(work.id).unwrap();
        assert_eq!(t.list().len(), 7);
    }

    #[test]
    fn named_tags_are_renamed_and_recoloured_and_counted() {
        let t = index();
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let b = file(&dir.path().join("b.txt"));
        let work = t.create("Work", None).unwrap();
        let home = t.create("Home", Some("blue")).unwrap();
        t.toggle(&[a, b], work.id).unwrap();

        t.rename(work.id, "  Job ").unwrap();
        assert!(t.rename(work.id, "home").is_err(), "taken, ignoring case");
        assert!(t.rename(work.id, "  ").is_err());
        assert!(t.rename(3, "Mine").is_err(), "colour tags keep their names");
        assert!(t.rename(9999, "Ghost").is_err());
        t.rename(home.id, "HOME").unwrap();

        t.recolor(work.id, Some("green")).unwrap();
        t.recolor(home.id, None).unwrap();
        t.recolor(work.id, Some("pink-5")).unwrap();
        t.recolor(work.id, Some("teal")).unwrap();
        assert!(t.recolor(work.id, Some("pinkish")).is_err());
        assert!(t.recolor(work.id, Some("red-6")).is_err());
        assert!(t.recolor(work.id, Some("-1")).is_err());
        t.recolor(work.id, Some("green")).unwrap();
        assert!(
            t.recolor(3, Some("red")).is_err(),
            "a colour tag is its colour"
        );

        let list = t.list();
        let job = list.iter().find(|x| x.id == work.id).unwrap();
        assert_eq!(
            (job.name.as_str(), job.color.as_deref(), job.items),
            ("Job", Some("green"), 2)
        );
        let home = list.iter().find(|x| x.id == home.id).unwrap();
        assert_eq!((home.color.as_deref(), home.items), (None, 0));
    }

    /// The tags of the items directly in `dir`, as (name, tag names): ids differ between indexes.
    fn named(t: &Tags, dir: &Path) -> Vec<(String, Vec<String>)> {
        let names: HashMap<i64, String> = t.list().into_iter().map(|x| (x.id, x.name)).collect();
        t.in_dir(dir)
            .into_iter()
            .map(|(file, ids)| {
                let mut tags: Vec<String> = ids.iter().map(|i| names[i].clone()).collect();
                // Ids follow the order tags were made in, which differs between indexes.
                tags.sort();
                (file, tags)
            })
            .collect()
    }

    #[test]
    fn tags_survive_a_trip_through_a_file_into_a_fresh_index() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let b = file(&dir.path().join("b.txt"));
        file(&dir.path().join("untagged.txt"));
        let from = index();
        let work = from.create("Work", Some("blue")).unwrap();
        let later = from.create("Read later", None).unwrap();
        from.toggle(&[a.clone(), b.clone()], work.id).unwrap();
        from.toggle(std::slice::from_ref(&a), later.id).unwrap();
        from.toggle(std::slice::from_ref(&a), 1).unwrap();

        let text = serde_json::to_string_pretty(&from.backup(None).unwrap()).unwrap();
        let backup: Backup = serde_json::from_str(&text).unwrap();
        let to = index();
        let done = to.restore(&backup, None).unwrap();

        assert_eq!(
            done,
            Restored {
                tags_created: 2,
                files_tagged: 2,
                missing: 0
            }
        );
        assert_eq!(named(&to, dir.path()), named(&from, dir.path()));
        let work_there = to.list().into_iter().find(|t| t.name == "Work").unwrap();
        assert_eq!(work_there.color.as_deref(), Some("blue"));
    }

    #[test]
    fn files_are_found_below_the_new_home_folder() {
        let root = tempfile::tempdir().unwrap();
        let old_home = root.path().join("old");
        let new_home = root.path().join("new");
        let old = file(&old_home.join("docs/a.txt"));
        file(&new_home.join("docs/a.txt"));
        let from = index();
        from.toggle(&[old], 3).unwrap();
        let backup = from.backup(Some(&old_home)).unwrap();

        let to = index();
        let done = to.restore(&backup, Some(&new_home)).unwrap();
        assert_eq!(done.files_tagged, 1);
        assert_eq!(
            named(&to, &new_home.join("docs")),
            [("a.txt".to_owned(), vec!["Yellow".to_owned()])]
        );
        // The old place is not what was tagged.
        assert_eq!(named(&to, &old_home.join("docs")), []);
    }

    #[test]
    fn what_is_not_there_is_counted_and_nothing_is_taken_away() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let from = index();
        from.toggle(std::slice::from_ref(&a), 2).unwrap();
        let mut backup = from.backup(None).unwrap();
        backup.files.push(BackupFile {
            path: dir.path().join("gone.txt").to_string_lossy().into_owned(),
            tags: vec!["Red".into()],
        });

        let to = index();
        let own = file(&dir.path().join("own.txt"));
        to.toggle(&[own], 1).unwrap();
        let done = to.restore(&backup, None).unwrap();
        assert_eq!((done.files_tagged, done.missing), (1, 1));
        assert_eq!(
            named(&to, dir.path()),
            [
                ("a.txt".to_owned(), vec!["Orange".to_owned()]),
                ("own.txt".to_owned(), vec!["Red".to_owned()])
            ]
        );
        // Again: nothing changes.
        let again = to.restore(&backup, None).unwrap();
        assert_eq!(again.tags_created, 0);
        assert_eq!(named(&to, dir.path()).len(), 2);
    }

    #[test]
    fn a_file_that_is_not_a_tags_file_or_is_from_a_newer_version_is_refused() {
        let t = index();
        let mut backup = t.backup(None).unwrap();
        backup.format = "something-else".into();
        assert!(
            t.restore(&backup, None)
                .unwrap_err()
                .contains("not a Folio")
        );
        backup.format = BACKUP_FORMAT.into();
        backup.version = BACKUP_VERSION + 1;
        assert!(t.restore(&backup, None).unwrap_err().contains("newer"));
    }

    #[test]
    fn a_backup_leaves_out_files_that_were_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let t = index();
        t.toggle(std::slice::from_ref(&a), 1).unwrap();
        // A different file now has the name, so the tag does not belong to it. (Made first and
        // renamed over, so it can't be handed the old file's inode.)
        let other = file(&dir.path().join("other.txt"));
        fs::remove_file(&a).unwrap();
        fs::rename(&other, &a).unwrap();
        let (backup, left_out) = t.backup_counted(None).unwrap();
        assert!(backup.files.is_empty());
        assert_eq!(left_out, 1);
    }

    #[test]
    fn a_colour_this_version_does_not_know_still_gives_a_tag() {
        let t = index();
        let mut backup = t.backup(None).unwrap();
        backup.tags.push(BackupTag {
            name: "Future".into(),
            color: Some("magenta".into()),
        });
        assert_eq!(t.restore(&backup, None).unwrap().tags_created, 1);
        let made = t.list().into_iter().find(|x| x.name == "Future").unwrap();
        assert_eq!(made.color, None);
    }

    #[test]
    fn the_old_home_folder_is_swapped_only_on_a_folder_boundary() {
        let to = Path::new("/home/new");
        let home = Some("C:\\Users\\Ann");
        let swap = |p: &str| rehome(p, home, Some(to));
        assert_eq!(swap("C:\\Users\\Ann"), Some(to.to_path_buf()));
        // The same folder in another case: one folder only where the file system ignores case.
        assert_eq!(
            swap("c:\\users\\ann\\docs\\a.txt").is_some(),
            cfg!(any(windows, target_os = "macos"))
        );
        assert_eq!(swap("C:\\Users\\Anna\\a.txt"), None);
        assert_eq!(swap("D:\\other\\a.txt"), None);
        assert_eq!(rehome("C:\\Users\\Ann\\a.txt", None, Some(to)), None);
        #[cfg(not(windows))]
        assert_eq!(
            swap("C:\\Users\\Ann\\docs\\a.txt"),
            Some(to.join("docs/a.txt"))
        );
    }

    #[test]
    fn a_relative_or_climbing_path_in_a_file_is_never_followed() {
        let dir = tempfile::tempdir().unwrap();
        file(&dir.path().join("a.txt"));
        let t = index();
        let mut backup = t.backup(None).unwrap();
        for path in [
            "a.txt".to_owned(),
            "../a.txt".to_owned(),
            dir.path()
                .join("..")
                .join(dir.path().file_name().unwrap())
                .join("a.txt")
                .to_string_lossy()
                .into_owned(),
        ] {
            backup.files.push(BackupFile {
                path,
                tags: vec!["Red".into()],
            });
        }
        let done = t.restore(&backup, None).unwrap();
        assert_eq!((done.files_tagged, done.missing), (0, 3));
    }

    #[test]
    fn a_file_with_far_too_many_entries_is_refused() {
        let t = index();
        let mut backup = t.backup(None).unwrap();
        backup.tags = (0..=MAX_BACKUP_TAGS)
            .map(|i| BackupTag {
                name: format!("t{i}"),
                color: None,
            })
            .collect();
        assert!(
            t.restore(&backup, None)
                .unwrap_err()
                .contains("not a Folio")
        );
        assert_eq!(t.list().len(), 7, "nothing was added");
    }

    #[test]
    fn names_that_cannot_be_tags_are_left_out_and_the_rest_still_arrive() {
        let t = index();
        let mut backup = t.backup(None).unwrap();
        backup.tags.push(BackupTag {
            name: "x".repeat(MAX_NAME + 1),
            color: None,
        });
        backup.tags.push(BackupTag {
            name: "   ".into(),
            color: None,
        });
        backup.tags.push(BackupTag {
            name: "Fine".into(),
            color: None,
        });
        assert_eq!(t.restore(&backup, None).unwrap().tags_created, 1);
    }

    #[test]
    fn a_second_reading_reports_no_news() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let from = index();
        from.toggle(std::slice::from_ref(&a), 1).unwrap();
        let backup = from.backup(None).unwrap();
        let to = index();
        assert_eq!(to.restore(&backup, None).unwrap().files_tagged, 1);
        assert_eq!(to.restore(&backup, None).unwrap().files_tagged, 0);
    }

    #[test]
    fn a_tags_file_is_told_from_other_files_and_newer_ones_by_their_header() {
        assert!(
            Backup::parse(b"not json")
                .unwrap_err()
                .contains("not a Folio")
        );
        assert!(
            Backup::parse(br#"{"format":"other","version":1}"#)
                .unwrap_err()
                .contains("not a Folio")
        );
        // A newer file whose shape differs is still recognised as newer.
        let newer = br#"{"format":"folio-tags","version":9,"tags":{"changed":true}}"#;
        assert!(Backup::parse(newer).unwrap_err().contains("newer"));
        let ok = br#"{"format":"folio-tags","version":1,"tags":[],"files":[]}"#;
        assert!(Backup::parse(ok).is_ok());
    }

    #[test]
    fn toggle_tags_files_and_the_folder_lists_them() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let b = file(&dir.path().join("b.txt"));
        file(&dir.path().join("c.txt"));
        let t = index();

        assert!(t.toggle(&[a.clone(), b.clone()], 1).unwrap().on);
        assert!(t.toggle(std::slice::from_ref(&a), 4).unwrap().on);
        let listed = t.in_dir(dir.path());
        assert_eq!(
            listed,
            [
                ("a.txt".to_owned(), vec![1, 4]),
                ("b.txt".to_owned(), vec![1])
            ]
        );

        // All of them have it, so it comes off all of them.
        assert!(!t.toggle(&[a, b], 1).unwrap().on);
        assert_eq!(t.in_dir(dir.path()), [("a.txt".to_owned(), vec![4])]);
    }

    #[test]
    fn a_mix_gets_the_tag_instead_of_losing_it() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let b = file(&dir.path().join("b.txt"));
        let t = index();
        t.toggle(std::slice::from_ref(&a), 2).unwrap();
        assert!(
            t.toggle(&[a, b], 2).unwrap().on,
            "one lacked it, so both have it"
        );
        assert_eq!(t.in_dir(dir.path()).len(), 2);
    }

    #[test]
    fn tags_follow_a_file_that_was_renamed_or_moved() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let t = index();
        t.toggle(std::slice::from_ref(&a), 1).unwrap();

        let renamed = dir.path().join("renamed.txt");
        fs::rename(&a, &renamed).unwrap();
        t.relocated(&a, &renamed);
        assert_eq!(t.in_dir(dir.path()), [("renamed.txt".to_owned(), vec![1])]);

        let moved = dir.path().join("sub").join("renamed.txt");
        fs::create_dir_all(moved.parent().unwrap()).unwrap();
        fs::rename(&renamed, &moved).unwrap();
        t.relocated(&renamed, &moved);
        assert!(matches!(t.in_dir(dir.path()).as_slice(), []));
        assert_eq!(
            t.in_dir(&dir.path().join("sub")),
            [("renamed.txt".to_owned(), vec![1])]
        );
    }

    #[test]
    fn tags_follow_the_files_inside_a_folder_that_moved() {
        let dir = tempfile::tempdir().unwrap();
        let inner = file(&dir.path().join("old").join("deep").join("f.txt"));
        let t = index();
        t.toggle(std::slice::from_ref(&inner), 5).unwrap();

        let new = dir.path().join("new");
        fs::rename(dir.path().join("old"), &new).unwrap();
        t.relocated(&dir.path().join("old"), &new);
        assert_eq!(t.in_dir(&new.join("deep")), [("f.txt".to_owned(), vec![5])]);
    }

    #[test]
    fn another_file_in_the_place_of_a_tagged_one_is_not_tagged() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let t = index();
        t.toggle(std::slice::from_ref(&a), 1).unwrap();

        // Deleted and recreated: a different file now has the name.
        // (Made first and renamed over, so it can't be handed the old file's inode.)
        let other = file(&dir.path().join("other.txt"));
        fs::remove_file(&a).unwrap();
        fs::rename(&other, &a).unwrap();
        assert!(matches!(t.in_dir(dir.path()).as_slice(), []));
    }

    #[test]
    fn a_copy_does_not_carry_the_tags() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let t = index();
        t.toggle(std::slice::from_ref(&a), 1).unwrap();
        fs::copy(&a, dir.path().join("copy.txt")).unwrap();
        let listed = t.in_dir(dir.path());
        assert_eq!(listed, [("a.txt".to_owned(), vec![1])]);
    }

    #[test]
    fn files_with_a_tag_come_from_every_folder_and_skip_what_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("x").join("a.txt"));
        let b = file(&dir.path().join("y").join("B.txt"));
        let gone = file(&dir.path().join("z").join("gone.txt"));
        let other = file(&dir.path().join("z").join("other.txt"));
        let t = index();
        t.toggle(&[a.clone(), b.clone(), gone.clone()], 3).unwrap();
        t.toggle(std::slice::from_ref(&other), 4).unwrap();
        fs::remove_file(&gone).unwrap();

        let found = t.files_with(3);
        let names: Vec<_> = found.iter().map(|(_, e, _)| e.name.as_str()).collect();
        assert_eq!(names, ["a.txt", "B.txt"]);
        assert_eq!(found[0].0, a);
        assert_eq!(found[0].2, [3]);
    }

    #[test]
    fn a_case_only_rename_keeps_the_tag_and_shows_the_new_spelling() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let t = index();
        t.toggle(std::slice::from_ref(&a), 1).unwrap();
        let upper = dir.path().join("A.txt");
        fs::rename(&a, &upper).unwrap();
        t.relocated(&a, &upper);
        assert_eq!(t.in_dir(dir.path()), [("A.txt".to_owned(), vec![1])]);
    }

    #[test]
    fn folders_can_be_tagged_and_followed() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("docs");
        fs::create_dir_all(&folder).unwrap();
        let t = index();
        let done = t.toggle(std::slice::from_ref(&folder), 6).unwrap();
        assert_eq!((done.on, done.skipped), (true, 0));
        assert_eq!(t.in_dir(dir.path()), [("docs".to_owned(), vec![6])]);
    }

    #[test]
    fn items_that_cannot_be_tagged_are_counted() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let t = index();
        let done = t.toggle(&[a, dir.path().join("missing.txt")], 1).unwrap();
        assert_eq!((done.on, done.skipped), (true, 1));
    }

    #[test]
    fn many_moves_are_followed_in_one_go() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(&dir.path().join("a.txt"));
        let t = index();
        t.toggle(std::slice::from_ref(&a), 1).unwrap();
        let b = dir.path().join("b.txt");
        let c = dir.path().join("c.txt");
        fs::rename(&a, &c).unwrap();
        // a -> b, then b -> c, as two steps one after the other.
        t.relocated_all(&[(a, b.clone()), (b, c)]);
        assert_eq!(t.in_dir(dir.path()), [("c.txt".to_owned(), vec![1])]);
    }
}
