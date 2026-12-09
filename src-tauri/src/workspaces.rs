//! Saved workspaces: named sets of open tabs and dual-pane state, persisted in SQLite in
//! local app data. Workspaces only store paths and UI layout metadata; they never create,
//! modify, or delete user files.

use crate::session::WindowTabs;
use crate::slow;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_NAME: usize = 60;

/// How long a single folder availability check may wait before treating an unresponsive
/// share or unmounted drive as unavailable.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// Virtual Folio screens (Settings, Tags, Storage, etc.) are always available without
/// checking the filesystem.
const VIRTUAL_PREFIX: &str = "folio:";

/// A window's saved layout: its tabs (with per-tab view, sidebar folds, and sort) plus
/// dual-pane state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceLayout {
    #[serde(flatten)]
    pub tabs: WindowTabs,
    #[serde(default)]
    pub dual_pane: bool,
    #[serde(default)]
    pub second_path: String,
}

impl WorkspaceLayout {
    fn sanitized(self) -> Result<Self, String> {
        let Some(tabs) = self.tabs.sanitized() else {
            return Err("A workspace needs at least one open tab".into());
        };
        Ok(Self {
            tabs,
            dual_pane: self.dual_pane,
            second_path: self.second_path.trim().to_owned(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: i64,
    pub name: String,
    pub layout: WorkspaceLayout,
}

/// The result of resolving a workspace against the current filesystem before switching to it.
/// The stored workspace definition is never modified by resolution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedWorkspace {
    pub id: i64,
    pub name: String,
    pub layout: WorkspaceLayout,
    /// Tab paths from the workspace that are currently missing or unmounted.
    pub missing_tabs: Vec<String>,
    /// The second pane's saved path when dual-pane is enabled and that folder is unavailable.
    pub missing_second: Option<String>,
    /// True when every tab in the workspace was unavailable and we fell back to `fallback`.
    pub fell_back: bool,
}

pub struct Workspaces {
    conn: Mutex<Connection>,
}

fn check_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A workspace needs a name".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!(
            "A workspace name can have at most {MAX_NAME} characters"
        ));
    }
    Ok(name)
}

fn norm_name(name: &str) -> String {
    name.trim().to_lowercase()
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

fn is_available(path: &str) -> bool {
    Path::new(path).is_dir()
}

/// Resolves a workspace's paths against `exists`, skipping unavailable tabs without mutating
/// the saved workspace. If all tabs are unavailable, opens a single tab at `fallback`.
pub fn resolve_with<F>(workspace: &Workspace, fallback: &str, mut exists: F) -> ResolvedWorkspace
where
    F: FnMut(&str) -> bool,
{
    let src = &workspace.layout.tabs;
    let mut tabs = Vec::with_capacity(src.tabs.len());
    let mut views = Vec::new();
    let mut collapsed = Vec::new();
    let mut sorts = Vec::new();
    let mut missing_tabs = Vec::new();
    let mut active = None;
    let had_views = !src.views.is_empty();
    let had_collapsed = !src.collapsed.is_empty();
    let had_sorts = !src.sorts.is_empty();

    for (i, path) in src.tabs.iter().enumerate() {
        let ok = path.starts_with(VIRTUAL_PREFIX) || exists(path);
        if ok {
            if i == src.active {
                active = Some(tabs.len());
            }
            tabs.push(path.clone());
            if had_views {
                views.push(src.views.get(i).cloned().unwrap_or_default());
            }
            if had_collapsed {
                collapsed.push(src.collapsed.get(i).cloned().unwrap_or_default());
            }
            if had_sorts {
                sorts.push(src.sorts.get(i).cloned().unwrap_or_default());
            }
        } else {
            missing_tabs.push(path.clone());
        }
    }

    let fell_back = tabs.is_empty();
    if fell_back {
        let fb = fallback.trim();
        if !fb.is_empty() {
            tabs.push(fb.to_owned());
        } else if let Some(first) = src.tabs.first() {
            tabs.push(first.clone());
        }
        views.clear();
        collapsed.clear();
        sorts.clear();
    }

    let resolved_active = active.unwrap_or_else(|| src.active.min(tabs.len().saturating_sub(1)));

    let mut second_path = workspace.layout.second_path.clone();
    let mut missing_second = None;
    if workspace.layout.dual_pane && !second_path.is_empty() && !exists(&second_path) {
        missing_second = Some(second_path);
        second_path = if fallback.trim().is_empty() {
            tabs.get(resolved_active).cloned().unwrap_or_default()
        } else {
            fallback.trim().to_owned()
        };
    }

    ResolvedWorkspace {
        id: workspace.id,
        name: workspace.name.clone(),
        layout: WorkspaceLayout {
            tabs: WindowTabs {
                tabs,
                active: resolved_active,
                views,
                collapsed,
                sorts,
            },
            dual_pane: workspace.layout.dual_pane,
            second_path,
        },
        missing_tabs,
        missing_second,
        fell_back,
    }
}

/// Resolves a workspace against the real filesystem using read-only directory checks.
#[cfg(test)]
pub fn resolve(workspace: &Workspace, fallback: &str) -> ResolvedWorkspace {
    resolve_with(workspace, fallback, is_available)
}

/// Resolves a workspace concurrently off the async worker threads, using [`slow::LISTINGS`]
/// with a short timeout per distinct path so dead network shares fail fast without blocking
/// the UI or runtime.
pub async fn resolve_async(workspace: &Workspace, fallback: &str) -> ResolvedWorkspace {
    let mut unique = HashSet::new();
    for p in &workspace.layout.tabs.tabs {
        if !p.starts_with(VIRTUAL_PREFIX) {
            unique.insert(p.clone());
        }
    }
    if workspace.layout.dual_pane && !workspace.layout.second_path.is_empty() {
        unique.insert(workspace.layout.second_path.clone());
    }

    let mut probes = tokio::task::JoinSet::new();
    for path in unique {
        probes.spawn(async move {
            let probe_path = path.clone();
            let ok = slow::LISTINGS
                .within(PROBE_TIMEOUT, move || is_available(&probe_path))
                .await
                .unwrap_or(false);
            (path, ok)
        });
    }

    let mut available = HashSet::new();
    while let Some(joined) = probes.join_next().await {
        if let Ok((path, true)) = joined {
            available.insert(path);
        }
    }

    resolve_with(workspace, fallback, |p| available.contains(p))
}

impl Workspaces {
    /// Opens the workspace store in `file`, or an in-memory one.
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
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS workspaces (
                 id         INTEGER PRIMARY KEY AUTOINCREMENT,
                 name       TEXT NOT NULL,
                 norm_name  TEXT NOT NULL UNIQUE,
                 layout     TEXT NOT NULL,
                 updated_at INTEGER NOT NULL DEFAULT 0
             );",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// All saved workspaces, ordered alphabetically by name.
    pub fn list(&self) -> Vec<Workspace> {
        let conn = self.conn();
        let Ok(mut stmt) = conn
            .prepare("SELECT id, name, layout FROM workspaces ORDER BY name COLLATE NOCASE, id")
        else {
            return Vec::new();
        };
        stmt.query_map([], |r| {
            let id: i64 = r.get(0)?;
            let name: String = r.get(1)?;
            let json: String = r.get(2)?;
            Ok((id, name, json))
        })
        .map_or_default(|rows| {
            rows.filter_map(Result::ok)
                .filter_map(|(id, name, json)| {
                    let layout = serde_json::from_str::<WorkspaceLayout>(&json).ok()?;
                    Some(Workspace { id, name, layout })
                })
                .collect()
        })
    }

    /// Looks up one workspace by `id`.
    pub fn get(&self, id: i64) -> Result<Workspace, String> {
        let row: Option<(i64, String, String)> = self
            .conn()
            .query_row(
                "SELECT id, name, layout FROM workspaces WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((id, name, json)) = row else {
            return Err("That workspace no longer exists".into());
        };
        let layout = serde_json::from_str::<WorkspaceLayout>(&json)
            .map_err(|_| "That workspace could not be read".to_owned())?;
        Ok(Workspace { id, name, layout })
    }

    /// Creates a new workspace (`id` is `None`) or replaces an existing one (`id` is `Some`).
    pub fn save(
        &self,
        id: Option<i64>,
        name: &str,
        layout: WorkspaceLayout,
    ) -> Result<Workspace, String> {
        let name = check_name(name)?;
        let norm = norm_name(name);
        let layout = layout.sanitized()?;
        let json = serde_json::to_string(&layout).map_err(|e| e.to_string())?;
        let now = unix_now();
        let conn = self.conn();

        let dup_msg = || format!("A workspace named \"{name}\" already exists");

        let saved_id = if let Some(id) = id {
            let changed = conn
                .execute(
                    "UPDATE workspaces SET name = ?2, norm_name = ?3, layout = ?4, updated_at = ?5 WHERE id = ?1",
                    params![id, name, norm, json, now],
                )
                .map_err(|e| map_unique_err(&e, dup_msg))?;
            if changed == 0 {
                return Err("That workspace no longer exists".into());
            }
            id
        } else {
            conn.execute(
                "INSERT INTO workspaces (name, norm_name, layout, updated_at) VALUES (?1, ?2, ?3, ?4)",
                params![name, norm, json, now],
            )
            .map_err(|e| map_unique_err(&e, dup_msg))?;
            conn.last_insert_rowid()
        };

        Ok(Workspace {
            id: saved_id,
            name: name.to_owned(),
            layout,
        })
    }

    /// Updates the layout of an existing workspace without changing its name.
    pub fn update_layout(&self, id: i64, layout: WorkspaceLayout) -> Result<Workspace, String> {
        let layout = layout.sanitized()?;
        let json = serde_json::to_string(&layout).map_err(|e| e.to_string())?;
        let now = unix_now();
        let conn = self.conn();
        let changed = conn
            .execute(
                "UPDATE workspaces SET layout = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, json, now],
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err("That workspace no longer exists".into());
        }
        let name: String = conn
            .query_row(
                "SELECT name FROM workspaces WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(Workspace { id, name, layout })
    }

    /// Renames an existing workspace without changing its saved layout.
    pub fn rename(&self, id: i64, name: &str) -> Result<Workspace, String> {
        let name = check_name(name)?;
        let norm = norm_name(name);
        let now = unix_now();
        let conn = self.conn();
        let dup_msg = || format!("A workspace named \"{name}\" already exists");
        let changed = conn
            .execute(
                "UPDATE workspaces SET name = ?2, norm_name = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, name, norm, now],
            )
            .map_err(|e| map_unique_err(&e, dup_msg))?;
        if changed == 0 {
            return Err("That workspace no longer exists".into());
        }
        let json: String = conn
            .query_row(
                "SELECT layout FROM workspaces WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let layout = serde_json::from_str::<WorkspaceLayout>(&json)
            .map_err(|_| "That workspace could not be read".to_owned())?;
        Ok(Workspace {
            id,
            name: name.to_owned(),
            layout,
        })
    }

    /// Removes a saved workspace. Never touches user files.
    pub fn delete(&self, id: i64) -> Result<(), String> {
        self.conn()
            .execute("DELETE FROM workspaces WHERE id = ?1", params![id])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

fn map_unique_err<F: FnOnce() -> String>(err: &rusqlite::Error, dup: F) -> String {
    if let rusqlite::Error::SqliteFailure(f, _) = err
        && f.code == rusqlite::ErrorCode::ConstraintViolation
    {
        return dup();
    }
    err.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(
        paths: &[&str],
        active: usize,
        dual_pane: bool,
        second_path: &str,
    ) -> WorkspaceLayout {
        WorkspaceLayout {
            tabs: WindowTabs {
                tabs: paths.iter().map(ToString::to_string).collect(),
                active,
                views: vec!["list".into(); paths.len()],
                collapsed: vec!["tags".into(); paths.len()],
                sorts: vec!["modified:desc".into(); paths.len()],
            },
            dual_pane,
            second_path: second_path.to_owned(),
        }
    }

    #[test]
    fn workspaces_persist_across_reopen_and_sort_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("workspaces.sqlite");

        {
            let store = Workspaces::open(Some(&db)).unwrap();
            store
                .save(None, "Taxes", layout(&["C:\\Taxes"], 0, false, ""))
                .unwrap();
            store
                .save(
                    None,
                    "photo import",
                    layout(&["E:\\DCIM", "C:\\Pictures"], 1, true, "C:\\Exports"),
                )
                .unwrap();
        }

        let reopened = Workspaces::open(Some(&db)).unwrap();
        let all = reopened.list();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, "photo import");
        assert!(all[0].layout.dual_pane);
        assert_eq!(all[0].layout.second_path, "C:\\Exports");
        assert_eq!(all[0].layout.tabs.active, 1);
        assert_eq!(all[1].name, "Taxes");
    }

    #[test]
    fn names_are_trimmed_validated_and_unique_case_insensitively() {
        let store = Workspaces::open(None).unwrap();
        let l = layout(&["C:\\Work"], 0, false, "");
        assert!(store.save(None, "   ", l.clone()).is_err());
        assert!(
            store
                .save(None, &"a".repeat(MAX_NAME + 1), l.clone())
                .is_err()
        );

        let ws = store.save(None, "  Work  ", l.clone()).unwrap();
        assert_eq!(ws.name, "Work");
        assert!(store.save(None, "work", l).is_err());
    }

    #[test]
    fn update_rename_and_delete_round_trip() {
        let store = Workspaces::open(None).unwrap();
        let ws = store
            .save(None, "Project A", layout(&["C:\\A"], 0, false, ""))
            .unwrap();

        let updated = store
            .update_layout(ws.id, layout(&["C:\\A", "C:\\B"], 1, true, "C:\\C"))
            .unwrap();
        assert_eq!(updated.name, "Project A");
        assert_eq!(updated.layout.tabs.tabs, ["C:\\A", "C:\\B"]);
        assert!(updated.layout.dual_pane);
        assert_eq!(updated.layout.second_path, "C:\\C");

        let renamed = store.rename(ws.id, "Project X").unwrap();
        assert_eq!(renamed.name, "Project X");
        assert_eq!(renamed.layout.tabs.tabs, ["C:\\A", "C:\\B"]);

        store.delete(ws.id).unwrap();
        assert_eq!(store.list(), [] as [Workspace; 0]);
        assert!(store.get(ws.id).is_err());
    }

    #[test]
    fn resolve_skips_missing_folders_without_modifying_workspace() {
        let store = Workspaces::open(None).unwrap();
        let ws = store
            .save(
                None,
                "Photo Import",
                WorkspaceLayout {
                    tabs: WindowTabs {
                        tabs: vec![
                            "E:\\DCIM".into(),
                            "C:\\Pictures".into(),
                            "folio:tags".into(),
                            "E:\\Exports".into(),
                        ],
                        active: 1,
                        views: vec![
                            "grid".into(),
                            "gallery".into(),
                            String::new(),
                            "list".into(),
                        ],
                        collapsed: vec![
                            String::new(),
                            "drives".into(),
                            String::new(),
                            String::new(),
                        ],
                        sorts: vec![
                            "name:asc".into(),
                            "modified:desc".into(),
                            String::new(),
                            "size:desc".into(),
                        ],
                    },
                    dual_pane: true,
                    second_path: "E:\\Backup".into(),
                },
            )
            .unwrap();

        let resolved = resolve_with(&ws, "C:\\Home", |p| p == "C:\\Pictures");
        assert!(!resolved.fell_back);
        assert_eq!(resolved.layout.tabs.tabs, ["C:\\Pictures", "folio:tags"]);
        assert_eq!(resolved.layout.tabs.active, 0);
        assert_eq!(resolved.layout.tabs.views, ["gallery", ""]);
        assert_eq!(resolved.layout.tabs.collapsed, ["drives", ""]);
        assert_eq!(resolved.layout.tabs.sorts, ["modified:desc", ""]);
        assert_eq!(resolved.missing_tabs, ["E:\\DCIM", "E:\\Exports"]);
        assert_eq!(resolved.missing_second.as_deref(), Some("E:\\Backup"));
        assert!(resolved.layout.dual_pane);
        assert_eq!(resolved.layout.second_path, "C:\\Home");

        // The stored workspace definition is completely untouched.
        let stored = store.get(ws.id).unwrap();
        assert_eq!(stored.layout.tabs.tabs.len(), 4);
        assert_eq!(stored.layout.second_path, "E:\\Backup");
    }

    #[test]
    fn resolve_falls_back_to_home_when_all_tabs_are_missing() {
        let ws = Workspace {
            id: 1,
            name: "Offline Drive".into(),
            layout: layout(&["Z:\\One", "Z:\\Two"], 1, false, ""),
        };

        let resolved = resolve_with(&ws, "C:\\Users\\me", |_| false);
        assert!(resolved.fell_back);
        assert_eq!(resolved.layout.tabs.tabs, ["C:\\Users\\me"]);
        assert_eq!(resolved.layout.tabs.active, 0);
        assert_eq!(resolved.missing_tabs, ["Z:\\One", "Z:\\Two"]);
    }

    #[test]
    fn resolve_rejects_virtual_second_path() {
        let ws = Workspace {
            id: 1,
            name: "Virtual Second".into(),
            layout: layout(&["C:\\Work"], 0, true, "folio:tags"),
        };

        let resolved = resolve_with(&ws, "C:\\Home", |p| p == "C:\\Work");
        assert_eq!(resolved.missing_second.as_deref(), Some("folio:tags"));
        assert_eq!(resolved.layout.second_path, "C:\\Home");
    }

    #[test]
    fn resolve_uses_real_filesystem_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("present");
        std::fs::create_dir(&existing).unwrap();
        let missing = dir.path().join("absent");
        let existing_str = existing.to_string_lossy().into_owned();
        let missing_str = missing.to_string_lossy().into_owned();
        let fallback_str = dir.path().to_string_lossy().into_owned();

        let ws = Workspace {
            id: 1,
            name: "Mixed".into(),
            layout: layout(&[&missing_str, &existing_str], 0, true, &missing_str),
        };

        let resolved = resolve(&ws, &fallback_str);
        assert_eq!(resolved.layout.tabs.tabs, [existing_str]);
        assert_eq!(resolved.missing_tabs, [missing_str.as_str()]);
        assert_eq!(resolved.missing_second, Some(missing_str));
        assert_eq!(resolved.layout.second_path, fallback_str);
        // Never creates missing user folders.
        assert!(!missing.exists());
    }
}
