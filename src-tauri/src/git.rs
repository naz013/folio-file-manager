//! Non-blocking Git repository status lookup for the open folder.
//!
//! Runs `git status --porcelain=v1 -z -b --ignored=matching -- .` with `--no-optional-locks`
//! so it never contends with the user's own Git commands, skips network shares and non-Git
//! folders without spawning a process, and maps results to direct children of the open folder.

use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Prevents a console window from flashing when invoking `git` from a GUI app on Windows.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Status of a direct child entry in the open folder, ordered by visual priority so a folder
/// summarises its most notable nested change (`Conflict > Modified > Staged > Untracked > Ignored`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileStatus {
    Ignored,
    Untracked,
    Staged,
    Modified,
    Conflict,
}

/// Repository branch and per-entry Git statuses for one directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoStatus {
    pub branch: String,
    /// Direct child filename (within the queried folder) -> Git status.
    pub entries: HashMap<String, FileStatus>,
}

/// Walks ancestors of `dir` to locate the enclosing Git repository root (supporting both
/// standard `.git/` directories and `.git` worktree/submodule files).
pub fn find_repo_root(dir: &Path) -> Option<PathBuf> {
    for ancestor in dir.ancestors() {
        if ancestor.join(".git").exists() {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

/// Parses the branch name from a `git status --porcelain=v1 -b` header line (without leading `## `).
fn parse_branch(header: &str) -> String {
    let header = header.trim();
    if let Some(rest) = header
        .strip_prefix("No commits yet on ")
        .or_else(|| header.strip_prefix("Initial commit on "))
    {
        return rest.trim().to_owned();
    }
    if header.starts_with("HEAD (no branch)") {
        return "HEAD".to_owned();
    }
    if let Some((branch, _)) = header.split_once("...") {
        return branch.trim().to_owned();
    }
    header.to_owned()
}

fn classify_xy(x: u8, y: u8) -> Option<FileStatus> {
    match (x, y) {
        (b'!', b'!') => Some(FileStatus::Ignored),
        (b'?', b'?') => Some(FileStatus::Untracked),
        (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => Some(FileStatus::Conflict),
        (_, b'M' | b'D' | b'T' | b'A' | b'R' | b'C') => Some(FileStatus::Modified),
        (b'M' | b'A' | b'D' | b'R' | b'C' | b'T', _) => Some(FileStatus::Staged),
        _ => None,
    }
}

/// Parses NUL-delimited `git status --porcelain=v1 -z -b --ignored=matching` output for
/// directory `rel_dir` (slash-separated path relative to the repo root; empty at repo root).
fn parse_porcelain(raw: &[u8], rel_dir: &str) -> Option<RepoStatus> {
    let mut records = raw.split(|&b| b == 0);
    let first = records.next()?;
    let header = std::str::from_utf8(first).ok()?.strip_prefix("## ")?;
    let branch = parse_branch(header);

    let prefix = if rel_dir.is_empty() {
        String::new()
    } else {
        format!("{rel_dir}/")
    };

    let mut entries: HashMap<String, FileStatus> = HashMap::new();
    while let Some(rec) = records.next() {
        if rec.len() < 4 || rec[2] != b' ' {
            continue;
        }
        let x = rec[0];
        let y = rec[1];
        // In `-z` porcelain v1 mode, rename/copy records are followed by an extra NUL-terminated
        // record containing the original path.
        if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') {
            let _ = records.next();
        }
        let Some(status) = classify_xy(x, y) else {
            continue;
        };
        let path_str = String::from_utf8_lossy(&rec[3..]);
        let trimmed = path_str.trim_end_matches('/');
        let rest = if prefix.is_empty() {
            trimmed
        } else {
            let Some(r) = trimmed.strip_prefix(&prefix) else {
                continue;
            };
            r
        };
        let Some(child) = rest.split('/').next() else {
            continue;
        };
        if child.is_empty() {
            continue;
        }
        entries
            .entry(child.to_owned())
            .and_modify(|existing| {
                if status > *existing {
                    *existing = status;
                }
            })
            .or_insert(status);
    }

    Some(RepoStatus { branch, entries })
}

/// Queries Git status for `dir`. Returns `None` outside Git repositories, on network shares,
/// or when `git` is unavailable.
pub fn status(dir: &Path) -> Option<RepoStatus> {
    if crate::platform::is_network(dir) {
        return None;
    }
    let repo_root = find_repo_root(dir)?;
    let rel_dir: String = dir
        .strip_prefix(&repo_root)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");

    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).arg("--no-optional-locks").args([
        "status",
        "--porcelain=v1",
        "-z",
        "-b",
        "--ignored=matching",
        "--",
        ".",
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_porcelain(&output.stdout, &rel_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_branch_headers() {
        assert_eq!(parse_branch("main...origin/main [ahead 2]"), "main");
        assert_eq!(parse_branch("feature/9-git-status"), "feature/9-git-status");
        assert_eq!(parse_branch("No commits yet on main"), "main");
        assert_eq!(parse_branch("Initial commit on dev"), "dev");
        assert_eq!(parse_branch("HEAD (no branch)"), "HEAD");
    }

    #[test]
    fn parses_porcelain_at_repo_root_with_renames_and_bubble_up() {
        let raw = concat!(
            "## main...origin/main\0",
            " M README.md\0",
            "A  staged.rs\0",
            "?? untracked.txt\0",
            "!! target/\0",
            "R  new_name.rs\0old_name.rs\0",
            "UU conflict.rs\0",
            " M src/lib.rs\0",
            "?? src/extra.rs\0",
        )
        .as_bytes();

        let status = parse_porcelain(raw, "").unwrap();
        assert_eq!(status.branch, "main");
        assert_eq!(status.entries.get("README.md"), Some(&FileStatus::Modified));
        assert_eq!(status.entries.get("staged.rs"), Some(&FileStatus::Staged));
        assert_eq!(
            status.entries.get("untracked.txt"),
            Some(&FileStatus::Untracked)
        );
        assert_eq!(status.entries.get("target"), Some(&FileStatus::Ignored));
        assert_eq!(status.entries.get("new_name.rs"), Some(&FileStatus::Staged));
        assert!(!status.entries.contains_key("old_name.rs"));
        assert_eq!(
            status.entries.get("conflict.rs"),
            Some(&FileStatus::Conflict)
        );
        // Modified wins over Untracked when bubbling up to the `src` folder.
        assert_eq!(status.entries.get("src"), Some(&FileStatus::Modified));
    }

    #[test]
    fn scopes_porcelain_to_subdirectory() {
        let raw = concat!(
            "## dev\0",
            " M README.md\0",
            " M src/lib/app.ts\0",
            "!! src/lib/dist/\0",
        )
        .as_bytes();

        let status = parse_porcelain(raw, "src/lib").unwrap();
        assert_eq!(status.branch, "dev");
        assert_eq!(status.entries.len(), 2);
        assert_eq!(status.entries.get("app.ts"), Some(&FileStatus::Modified));
        assert_eq!(status.entries.get("dist"), Some(&FileStatus::Ignored));
    }

    #[test]
    fn find_repo_root_detects_git_dir_and_worktree_file() {
        let tmp = tempfile::tempdir().unwrap();
        let nested = tmp.path().join("a/b");
        std::fs::create_dir_all(&nested).unwrap();
        assert_eq!(find_repo_root(&nested), None);

        std::fs::write(tmp.path().join(".git"), "gitdir: ../real/.git").unwrap();
        assert_eq!(find_repo_root(&nested), Some(tmp.path().to_path_buf()));
    }

    #[test]
    fn status_returns_none_outside_git_repo() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(status(tmp.path()), None);
    }
}
