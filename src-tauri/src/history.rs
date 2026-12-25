//! Frecency-ranked folder navigation history persisted in SQLite in local app data.
//! Tracks visit count and last-visited timestamp (capped at `MAX_ENTRIES`) so `Ctrl+K`
//! jumps to frequently and recently used folders in 2–3 keystrokes.

use rusqlite::{Connection, params};
use serde::Serialize;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// Maximum number of distinct folders retained in history.
pub const MAX_ENTRIES: usize = 500;
/// Maximum number of local paths checked for existence per `top()` call (lazy pruning).
const LAZY_PRUNE_BUDGET: usize = 32;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisitEntry {
    pub path: String,
    pub visits: u64,
    pub last_visit: i64,
    pub score: f64,
}

pub struct History {
    conn: Mutex<Connection>,
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// Canonical deduplication key: case-insensitive on Windows, exact on Unix, without trailing
/// slashes (except drive roots `C:\` or POSIX `/`).
fn norm_key(path: &str) -> String {
    let trimmed = path.trim();
    #[cfg(windows)]
    {
        let mut s = trimmed.replace('/', "\\").to_lowercase();
        while s.len() > 3 && s.ends_with('\\') {
            s.pop();
        }
        s
    }
    #[cfg(not(windows))]
    {
        let mut s = trimmed.to_owned();
        while s.len() > 1 && s.ends_with('/') {
            s.pop();
        }
        s
    }
}

/// Smooth frecency score combining visit count and exponential-like recency decay.
/// Recent visits (< 24 h) receive up to a 4x boost over old visits.
#[must_use]
pub fn frecency_score(visits: u64, last_visit: i64, now: i64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "visit counts and timestamps are well within f64 mantissa precision for ranking"
    )]
    let (v, age_hours) = (
        visits.max(1) as f64,
        now.saturating_sub(last_visit) as f64 / 3600.0,
    );
    let recency = 1.0 + 3.0 / (1.0 + (age_hours.max(0.0) / 24.0));
    v * recency
}

/// Whether `path` looks like a network/UNC share or mapped network drive that must not be
/// probed synchronously.
fn is_remote_path(path: &str) -> bool {
    path.starts_with("\\\\")
        || path.starts_with("//")
        || crate::platform::is_network(Path::new(path))
}

impl History {
    /// Opens the history database at `file`, or an in-memory database when `None`.
    pub fn open(file: Option<&Path>) -> Result<Self, String> {
        let conn = match file {
            Some(path) => {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                Connection::open(path).map_err(|e| e.to_string())?
            }
            None => Connection::open_in_memory().map_err(|e| e.to_string())?,
        };
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS visits (
                 key TEXT PRIMARY KEY,
                 path TEXT NOT NULL,
                 visits INTEGER NOT NULL,
                 last_visit INTEGER NOT NULL
             );",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Records a visit to `path` at the current time and trims history to `MAX_ENTRIES`.
    pub fn record(&self, path: &str) -> Result<(), String> {
        self.record_at(path, unix_now())
    }

    /// Records a visit at an explicit Unix timestamp (used by tests).
    pub fn record_at(&self, path: &str, now: i64) -> Result<(), String> {
        let trimmed = path.trim();
        if trimmed.is_empty() || trimmed.starts_with("folio:") {
            return Ok(());
        }
        let key = norm_key(trimmed);
        let conn = self.lock();
        conn.execute(
            "INSERT INTO visits (key, path, visits, last_visit)
             VALUES (?1, ?2, 1, ?3)
             ON CONFLICT(key) DO UPDATE SET
                 path = excluded.path,
                 visits = visits.visits + 1,
                 last_visit = MAX(visits.last_visit, excluded.last_visit)",
            params![key, trimmed, now],
        )
        .map_err(|e| e.to_string())?;
        Self::prune_excess(&conn, now)?;
        Ok(())
    }

    /// Returns the top `limit` folders ordered by descending frecency score, lazily pruning
    /// missing local directories without stalling on network shares.
    pub fn top(&self, limit: usize) -> Result<Vec<VisitEntry>, String> {
        self.top_at(limit, unix_now(), |p| Path::new(p).is_dir())
    }

    /// Testable variant of `top()` with injectable clock and existence check.
    pub fn top_at<F>(
        &self,
        limit: usize,
        now: i64,
        mut exists: F,
    ) -> Result<Vec<VisitEntry>, String>
    where
        F: FnMut(&str) -> bool,
    {
        let conn = self.lock();
        let mut stmt = conn
            .prepare("SELECT key, path, visits, last_visit FROM visits")
            .map_err(|e| e.to_string())?;
        let mut rows: Vec<(String, VisitEntry)> = stmt
            .query_map([], |row| {
                let key: String = row.get(0)?;
                let path: String = row.get(1)?;
                let visits_i: i64 = row.get(2)?;
                let last_visit: i64 = row.get(3)?;
                let visits = u64::try_from(visits_i.max(1)).unwrap_or(1);
                Ok((
                    key,
                    VisitEntry {
                        path,
                        visits,
                        last_visit,
                        score: frecency_score(visits, last_visit, now),
                    },
                ))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        drop(conn);

        rows.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));

        let mut pruned_keys = Vec::new();
        let mut out = Vec::with_capacity(limit.min(rows.len()));
        let mut checked = 0usize;
        for (key, entry) in rows {
            if out.len() >= limit {
                break;
            }
            if !is_remote_path(&entry.path) && checked < LAZY_PRUNE_BUDGET {
                checked += 1;
                if !exists(&entry.path) {
                    pruned_keys.push(key);
                    continue;
                }
            }
            out.push(entry);
        }

        if !pruned_keys.is_empty() {
            let conn = self.lock();
            if let Ok(tx) = conn.unchecked_transaction() {
                for key in pruned_keys {
                    let _ = tx.execute("DELETE FROM visits WHERE key = ?1", params![key]);
                }
                let _ = tx.commit();
            }
        }
        Ok(out)
    }

    /// Clears all recorded navigation history.
    pub fn clear(&self) -> Result<(), String> {
        let conn = self.lock();
        conn.execute("DELETE FROM visits", [])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn prune_excess(conn: &Connection, now: i64) -> Result<(), String> {
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM visits", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if usize::try_from(count).unwrap_or(0) <= MAX_ENTRIES {
            return Ok(());
        }
        let mut stmt = conn
            .prepare("SELECT key, visits, last_visit FROM visits")
            .map_err(|e| e.to_string())?;
        let mut scored: Vec<(String, f64)> = stmt
            .query_map([], |r| {
                let key: String = r.get(0)?;
                let v = u64::try_from(r.get::<_, i64>(1)?.max(1)).unwrap_or(1);
                let t: i64 = r.get(2)?;
                Ok((key, frecency_score(v, t, now)))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        if let Ok(tx) = conn.unchecked_transaction() {
            for (key, _) in scored.into_iter().skip(MAX_ENTRIES) {
                let _ = tx.execute("DELETE FROM visits WHERE key = ?1", params![key]);
            }
            let _ = tx.commit();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frecency_ranks_frequent_and_recent_above_stale_single_visit() {
        let h = History::open(None).unwrap();
        let now = 1_700_000_000;
        // Old single visit (30 days ago)
        h.record_at("/old", now - 30 * 86_400).unwrap();
        // Frequent project folder (5 visits, 2 days ago)
        for i in 0..5 {
            h.record_at("/work/folio", now - 2 * 86_400 + i * 60)
                .unwrap();
        }
        // Single visit right now
        h.record_at("/just-now", now).unwrap();

        let top = h.top_at(10, now, |_| true).unwrap();
        assert_eq!(top.len(), 3);
        assert_eq!(top[0].path, "/work/folio");
        assert_eq!(top[0].visits, 5);
        assert_eq!(top[1].path, "/just-now");
        assert_eq!(top[2].path, "/old");
    }

    #[test]
    fn top_lazily_prunes_missing_local_paths_and_skips_remote_probes() {
        let h = History::open(None).unwrap();
        let now = 1_700_000_000;
        h.record_at("/gone", now).unwrap();
        h.record_at("/here", now - 10).unwrap();
        h.record_at(r"\\nas\share", now - 20).unwrap();

        let top = h.top_at(10, now, |p| p == "/here").unwrap();
        let paths: Vec<_> = top.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["/here", r"\\nas\share"]);

        // Confirm `/gone` was deleted from SQLite.
        let again = h.top_at(10, now, |_| true).unwrap();
        assert!(!again.iter().any(|e| e.path == "/gone"));
    }

    #[test]
    fn record_caps_history_at_max_entries_and_clear_empties_it() {
        let h = History::open(None).unwrap();
        let now = 1_700_000_000;
        for i in 0..(MAX_ENTRIES + 15) {
            h.record_at(&format!("/dir/{i}"), now + i64::try_from(i).unwrap())
                .unwrap();
        }
        let all = h.top_at(MAX_ENTRIES + 50, now + 1000, |_| true).unwrap();
        assert_eq!(all.len(), MAX_ENTRIES);

        h.clear().unwrap();
        assert_eq!(h.top_at(10, now + 1000, |_| true).unwrap(), Vec::new());
    }

    #[test]
    fn virtual_folio_paths_are_ignored() {
        let h = History::open(None).unwrap();
        h.record_at("folio:settings", 1000).unwrap();
        assert_eq!(h.top_at(10, 1000, |_| true).unwrap(), Vec::new());
    }
}
