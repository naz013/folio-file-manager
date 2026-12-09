//! The Recycle Bin / Trash as the sidebar shows it: what is in it, restoring items, and
//! deleting them for good. Permanent deletion is only ever what the user asks for here,
//! after a confirmation in the UI (ADR 0003); nothing else in Folio uses it.

use serde::{Deserialize, Serialize};

/// How many items are deleted between two progress reports.
#[cfg(not(target_os = "macos"))]
const PURGE_BATCH: usize = 20;

/// One item in the bin.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BinItem {
    /// The system's identifier of the item, to pass back to restore or delete it.
    pub id: String,
    pub name: String,
    /// Where it was before it was deleted.
    pub original: String,
    /// When it was deleted, in seconds since 1970.
    pub deleted: i64,
}

/// An item as it was listed: all three must still match for it to be acted on.
#[derive(Deserialize, Debug)]
pub struct BinRef {
    pub id: String,
    pub original: String,
    pub deleted: i64,
}

/// What an item weighs, read apart from the listing because the system is slow to say.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct BinSize {
    pub id: String,
    /// Bytes for a file; `None` for a folder or when the system can't say.
    pub size: Option<u64>,
    /// How many entries a folder holds.
    pub entries: Option<usize>,
}

/// The backend-independent rules of the bin, so they are testable without a real bin.
#[cfg_attr(
    all(target_os = "macos", not(test)),
    expect(
        dead_code,
        reason = "the macOS stub of the bin does not act on items yet"
    )
)]
mod logic {
    use super::BinRef;
    use std::path::{Path, PathBuf};

    /// What the rules need to know about a listed item.
    pub trait Listed: Clone {
        fn id(&self) -> String;
        fn original(&self) -> PathBuf;
        fn deleted(&self) -> i64;
        fn name(&self) -> String;
    }

    /// The listed items that `refs` name. Each must match exactly (id, original place and
    /// time of deletion), so an id the system has since given to another item never picks
    /// it; if any is missing or changed, nothing is picked.
    pub fn pick<T: Listed>(listed: &[T], refs: &[BinRef]) -> Result<Vec<T>, String> {
        let mut picked = Vec::new();
        for r in refs {
            let item = listed.iter().find(|i| {
                i.id() == r.id
                    && i.original().to_string_lossy() == r.original
                    && i.deleted() == r.deleted
            });
            match item {
                Some(item) => picked.push(item.clone()),
                None => return Err("The Recycle Bin has changed since it was listed".into()),
            }
        }
        Ok(picked)
    }

    /// What is at an item's original place right now.
    #[derive(Debug, PartialEq, Eq)]
    pub enum Slot {
        Free,
        /// Something is there (a broken link included).
        Taken,
        /// The folder it was in no longer exists.
        ParentMissing,
    }

    /// Looks at the disk: a link counts as something being there, and so does anything
    /// that can't be told apart from it (an error other than "not found"). A place that
    /// isn't absolute is never free.
    pub fn probe(place: &Path) -> Slot {
        if !place.is_absolute() {
            return Slot::ParentMissing;
        }
        match std::fs::symlink_metadata(place) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if place.parent().is_some_and(Path::is_dir) {
                    Slot::Free
                } else {
                    Slot::ParentMissing
                }
            }
            Ok(_) | Err(_) => Slot::Taken,
        }
    }
    /// Puts the items back where they were, newest first, one at a time. Nothing is
    /// overwritten, merged into or created: an item whose place is taken, or whose folder
    /// is gone, stays in the bin, and of items deleted from the same place only the newest
    /// comes back. The rest are still restored; the error names the ones left behind.
    pub fn restore<T: Listed>(
        mut items: Vec<T>,
        slot: &dyn Fn(&Path) -> Slot,
        put_back: &mut dyn FnMut(T) -> Result<(), String>,
    ) -> Result<(), String> {
        items.sort_by_key(|i| std::cmp::Reverse(i.deleted()));
        let mut taken: Vec<String> = Vec::new();
        let mut orphans: Vec<String> = Vec::new();
        let mut restored: Vec<PathBuf> = Vec::new();
        for item in items {
            let place = item.original();
            let state = if restored.contains(&place) {
                Slot::Taken
            } else {
                slot(&place)
            };
            match state {
                Slot::Taken => taken.push(item.name()),
                Slot::ParentMissing => orphans.push(format!(
                    "{} (its folder {} is gone)",
                    item.name(),
                    place.parent().unwrap_or(&place).display()
                )),
                Slot::Free => {
                    put_back(item)?;
                    restored.push(place);
                }
            }
        }
        let mut problems = Vec::new();
        if !taken.is_empty() {
            taken.truncate(5);
            problems.push(format!(
                "Not restored, because something is already in their place: {}",
                taken.join(", ")
            ));
        }
        if !orphans.is_empty() {
            orphans.truncate(5);
            problems.push(format!(
                "Not restored, because the folder they were in no longer exists: {}. They are still in the bin; recreate the folder and try again",
                orphans.join(", ")
            ));
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join(". "))
        }
    }

    /// Deletes `items` for good in batches, saying how many are gone after each. Stops at
    /// the first failure and reports how many were already deleted.
    pub fn purge<T: Clone>(
        items: &[T],
        batch_size: usize,
        delete: &mut dyn FnMut(Vec<T>) -> Result<(), String>,
        progress: &mut dyn FnMut(usize),
    ) -> Result<(), String> {
        let mut done = 0;
        for batch in items.chunks(batch_size.max(1)) {
            delete(batch.to_vec()).map_err(|e| {
                format!(
                    "{e}. {done} of {} items were deleted before this.",
                    items.len()
                )
            })?;
            done += batch.len();
            progress(done);
        }
        Ok(())
    }
}
#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
mod system {
    use super::{BinItem, BinRef, BinSize, logic};
    use trash::os_limited;
    use trash::{TrashItem, TrashItemSize};

    fn describe(item: &TrashItem) -> BinItem {
        BinItem {
            id: item.id.to_string_lossy().into_owned(),
            name: item.name.to_string_lossy().into_owned(),
            original: item.original_path().to_string_lossy().into_owned(),
            deleted: item.time_deleted,
        }
    }

    pub fn sizes() -> Result<Vec<BinSize>, String> {
        Ok(os_limited::list()
            .map_err(|e| e.to_string())?
            .iter()
            .map(|item| {
                let (size, entries) = match os_limited::metadata(item).map(|m| m.size) {
                    Ok(TrashItemSize::Bytes(b)) => (Some(b), None),
                    Ok(TrashItemSize::Entries(n)) => (None, Some(n)),
                    Err(_) => (None, None),
                };
                BinSize {
                    id: item.id.to_string_lossy().into_owned(),
                    size,
                    entries,
                }
            })
            .collect())
    }

    pub fn list() -> Result<Vec<BinItem>, String> {
        let mut items: Vec<BinItem> = os_limited::list()
            .map_err(|e| e.to_string())?
            .iter()
            .map(describe)
            .collect();
        // Latest first.
        items.sort_by_key(|i| std::cmp::Reverse(i.deleted));
        Ok(items)
    }

    impl logic::Listed for TrashItem {
        fn id(&self) -> String {
            self.id.to_string_lossy().into_owned()
        }
        fn original(&self) -> std::path::PathBuf {
            self.original_path()
        }
        fn deleted(&self) -> i64 {
            self.time_deleted
        }
        fn name(&self) -> String {
            self.name.to_string_lossy().into_owned()
        }
    }

    fn pick(refs: &[BinRef]) -> Result<Vec<TrashItem>, String> {
        let listed = os_limited::list().map_err(|e| e.to_string())?;
        logic::pick(&listed, refs)
    }

    /// Puts the items back where they were; see [`logic::restore`] for the rules.
    pub fn restore(refs: &[BinRef]) -> Result<(), String> {
        logic::restore(pick(refs)?, &logic::probe, &mut |item| {
            let place = item.original_path();
            os_limited::restore_all([item]).map_err(|e| e.to_string())?;
            // The system can report success for a restore it was told to abort.
            if std::fs::symlink_metadata(&place).is_err() {
                return Err(format!("{} was not restored", place.display()));
            }
            Ok(())
        })
    }

    /// Deletes the items for good, a few at a time, saying how many are gone after each
    /// batch. Stops at the first failure; what was already deleted stays deleted.
    pub fn purge(refs: &[BinRef], progress: &mut dyn FnMut(usize)) -> Result<(), String> {
        let items = pick(refs)?;
        logic::purge(
            &items,
            super::PURGE_BATCH,
            &mut |batch| os_limited::purge_all(batch).map_err(|e| e.to_string()),
            progress,
        )
    }
}
/// A bin that is a plain folder of the deleted things themselves (macOS `~/.Trash`). It
/// records no original place and no time of deletion in a form that can be read, so the
/// modified time stands in for the latter and the former is unknown (empty).
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(
        dead_code,
        reason = "only macOS, and the tests, use a plain-folder bin"
    )
)]
mod folder_bin {
    use super::{BinItem, BinRef, BinSize, logic};
    use std::path::{Component, Path, PathBuf};

    /// Finder's own bookkeeping files, not items.
    const BOOKKEEPING: [&str; 2] = [".DS_Store", ".localized"];

    impl logic::Listed for BinItem {
        fn id(&self) -> String {
            self.id.clone()
        }
        fn original(&self) -> PathBuf {
            PathBuf::from(&self.original)
        }
        fn deleted(&self) -> i64 {
            self.deleted
        }
        fn name(&self) -> String {
            self.name.clone()
        }
    }

    pub fn list_in(dir: &Path) -> Result<Vec<BinItem>, String> {
        let mut items = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
            // A name that is not valid text could not be named back; leave it to Finder.
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if BOOKKEEPING.contains(&name.as_str()) {
                continue;
            }
            let deleted = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|d| i64::try_from(d.as_secs()).ok())
                .unwrap_or(0);
            items.push(BinItem {
                id: name.clone(),
                name,
                original: String::new(),
                deleted,
            });
        }
        items.sort_by_key(|i| std::cmp::Reverse(i.deleted));
        Ok(items)
    }

    pub fn sizes_in(dir: &Path) -> Result<Vec<BinSize>, String> {
        Ok(list_in(dir)?
            .into_iter()
            .map(|item| {
                let path = dir.join(&item.id);
                let meta = std::fs::symlink_metadata(&path).ok();
                let (size, entries) = match meta {
                    Some(m) if m.is_dir() => {
                        (None, std::fs::read_dir(&path).ok().map(Iterator::count))
                    }
                    Some(m) => (Some(m.len()), None),
                    None => (None, None),
                };
                BinSize {
                    id: item.id,
                    size,
                    entries,
                }
            })
            .collect())
    }

    /// An id is the item's name directly in the bin; anything that could point elsewhere
    /// is refused.
    fn inside(dir: &Path, id: &str) -> Result<PathBuf, String> {
        let mut parts = Path::new(id).components();
        match (parts.next(), parts.next()) {
            (Some(Component::Normal(_)), None) if !id.contains(['/', '\\']) => Ok(dir.join(id)),
            _ => Err("That is not an item in the Trash".into()),
        }
    }

    /// Deletes the items for good; the same rules as everywhere: only items that still
    /// match the listing, a batch at a time, stopping at the first failure. A link is
    /// removed itself, never followed.
    pub fn purge_in(
        dir: &Path,
        refs: &[BinRef],
        progress: &mut dyn FnMut(usize),
    ) -> Result<(), String> {
        let items = logic::pick(&list_in(dir)?, refs)?;
        let paths = items
            .iter()
            .map(|i| inside(dir, &i.id))
            .collect::<Result<Vec<_>, _>>()?;
        logic::purge(
            &paths,
            // One at a time, so a failure reports exactly how many are gone.
            1,
            &mut |batch| {
                for path in batch {
                    let is_dir = std::fs::symlink_metadata(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?
                        .is_dir();
                    if is_dir {
                        std::fs::remove_dir_all(&path)
                    } else {
                        std::fs::remove_file(&path)
                    }
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                }
                Ok(())
            },
            progress,
        )
    }
}

#[cfg(not(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
)))]
mod system {
    use super::{BinItem, BinRef, BinSize, folder_bin};
    use std::path::PathBuf;

    const NO: &str = "The Trash can't be listed on this system yet";

    /// Finder keeps where an item came from in its own database, which Folio can't read,
    /// so putting back is left to Finder; deleting for good works like anywhere else.
    const NO_RESTORE: &str = "Folio can't tell where Trash items came from on macOS. \
        Use Finder's Put Back, or drag the item out of the Trash";

    #[cfg(target_os = "macos")]
    pub(super) fn trash_dir() -> Result<PathBuf, String> {
        std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(|h| PathBuf::from(h).join(".Trash"))
            .ok_or_else(|| NO.to_string())
    }

    #[cfg(not(target_os = "macos"))]
    fn trash_dir() -> Result<PathBuf, String> {
        Err(NO.into())
    }

    pub fn list() -> Result<Vec<BinItem>, String> {
        folder_bin::list_in(&trash_dir()?)
    }

    pub fn sizes() -> Result<Vec<BinSize>, String> {
        folder_bin::sizes_in(&trash_dir()?)
    }

    pub fn restore(_refs: &[BinRef]) -> Result<(), String> {
        Err(NO_RESTORE.into())
    }

    pub fn purge(refs: &[BinRef], progress: &mut dyn FnMut(usize)) -> Result<(), String> {
        folder_bin::purge_in(&trash_dir()?, refs, progress)
    }
}
pub use system::{list, purge, restore, sizes};

#[cfg(test)]
mod tests {
    use super::*;

    use super::logic::{self, Listed, Slot};
    use std::path::{Path, PathBuf};

    #[derive(Clone, Debug)]
    struct Fake {
        id: &'static str,
        original: &'static str,
        deleted: i64,
    }

    impl Listed for Fake {
        fn id(&self) -> String {
            self.id.into()
        }
        fn original(&self) -> PathBuf {
            PathBuf::from(self.original)
        }
        fn deleted(&self) -> i64 {
            self.deleted
        }
        fn name(&self) -> String {
            self.id.into()
        }
    }

    fn fake(id: &'static str, original: &'static str, deleted: i64) -> Fake {
        Fake {
            id,
            original,
            deleted,
        }
    }

    fn r(id: &str, original: &str, deleted: i64) -> BinRef {
        BinRef {
            id: id.into(),
            original: original.into(),
            deleted,
        }
    }

    /// The real `~/.Trash` of the machine, only read. A runner may not let the app in, so
    /// a refusal is fine; what is listed when it does is not.
    #[test]
    fn probe_counts_a_broken_link_as_taken_and_a_file_parent_as_not_free() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, "x").unwrap();
        // Unix says "not a directory" rather than "not found": never free, either way.
        assert_ne!(logic::probe(&file.join("child")), Slot::Free);
        assert_eq!(logic::probe(Path::new("relative.txt")), Slot::ParentMissing);
        let link = dir.path().join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("nowhere"), &link).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_file(dir.path().join("nowhere"), &link).is_err() {
            return; // no right to make links here
        }
        assert_eq!(logic::probe(&link), Slot::Taken);
    }

    #[test]
    fn a_folder_bin_id_must_be_one_plain_name() {
        let dir = tempfile::tempdir().unwrap();
        for id in ["a/", "a\\b", "", ".", "..", "../a"] {
            let r = BinRef {
                id: id.into(),
                original: String::new(),
                deleted: 0,
            };
            assert!(
                folder_bin::purge_in(dir.path(), &[r], &mut |_| {}).is_err(),
                "{id}"
            );
        }
    }

    #[test]
    fn a_folder_bin_purge_reports_exactly_what_went_before_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["a", "b"] {
            std::fs::write(dir.path().join(n), "x").unwrap();
        }
        let items = folder_bin::list_in(dir.path()).unwrap();
        let refs: Vec<BinRef> = items
            .iter()
            .map(|i| BinRef {
                id: i.id.clone(),
                original: i.original.clone(),
                deleted: i.deleted,
            })
            .collect();
        // One goes missing between the listing and the delete.
        let second = dir.path().join(&refs[1].id);
        let mut seen = Vec::new();
        let err = folder_bin::purge_in(dir.path(), &refs, &mut |n| {
            seen.push(n);
            std::fs::remove_file(&second).unwrap();
        })
        .unwrap_err();
        assert_eq!(seen, [1]);
        assert!(
            err.contains("1 of 2 items were deleted before this"),
            "{err}"
        );
    }
    #[test]
    #[cfg(target_os = "macos")]
    fn the_real_trash_is_found_under_home_and_listed_safely() {
        let dir = system::trash_dir().unwrap();
        assert!(dir.ends_with(".Trash"));
        assert!(dir.starts_with(std::env::var_os("HOME").unwrap()));
        if let Ok(items) = list() {
            for i in &items {
                assert!(!i.id.contains('/') && !i.id.is_empty());
                assert_ne!(i.id, ".DS_Store");
                assert_eq!(i.original, "");
            }
            // Latest first.
            assert!(items.windows(2).all(|w| w[0].deleted >= w[1].deleted));
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_real_trash_never_purges_a_forged_item_and_restore_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("keep.txt");
        std::fs::write(&file, "x").unwrap();
        let forged = BinRef {
            id: file.to_string_lossy().into_owned(),
            original: String::new(),
            deleted: 0,
        };
        assert!(purge(&[forged], &mut |_| {}).is_err());
        assert!(file.exists());
        let err = restore(&[]).unwrap_err();
        assert!(err.contains("Put Back"), "{err}");
    }
    #[test]
    fn a_folder_bin_lists_items_without_finders_bookkeeping() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".DS_Store"), "x").unwrap();
        std::fs::write(dir.path().join("a.txt"), "12345").unwrap();
        std::fs::create_dir(dir.path().join("d")).unwrap();
        std::fs::write(dir.path().join("d").join("f"), "x").unwrap();
        let items = folder_bin::list_in(dir.path()).unwrap();
        let mut names: Vec<_> = items.iter().map(|i| i.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["a.txt", "d"]);
        let sizes = folder_bin::sizes_in(dir.path()).unwrap();
        let of = |id: &str| sizes.iter().find(|s| s.id == id).unwrap();
        assert_eq!(of("a.txt").size, Some(5));
        assert_eq!(of("d").entries, Some(1));
    }

    #[test]
    fn a_folder_bin_purges_only_what_still_matches_the_listing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "x").unwrap();
        std::fs::write(dir.path().join("b.txt"), "x").unwrap();
        let a = folder_bin::list_in(dir.path())
            .unwrap()
            .into_iter()
            .find(|i| i.id == "a.txt")
            .unwrap();
        let good = BinRef {
            id: a.id.clone(),
            original: a.original.clone(),
            deleted: a.deleted,
        };
        let stale = BinRef {
            id: a.id.clone(),
            original: a.original.clone(),
            deleted: a.deleted + 1,
        };
        assert!(folder_bin::purge_in(dir.path(), &[stale], &mut |_| {}).is_err());
        assert!(dir.path().join("a.txt").exists());
        let mut seen = Vec::new();
        folder_bin::purge_in(dir.path(), &[good], &mut |n| seen.push(n)).unwrap();
        assert_eq!(seen, [1]);
        assert!(!dir.path().join("a.txt").exists());
        assert!(dir.path().join("b.txt").exists());
    }

    #[test]
    fn a_folder_bin_refuses_ids_that_leave_the_bin() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let outside = dir.path().join("keep.txt");
        std::fs::write(&outside, "x").unwrap();
        let forged = BinRef {
            id: "../keep.txt".into(),
            original: String::new(),
            deleted: 0,
        };
        assert!(folder_bin::purge_in(&bin, &[forged], &mut |_| {}).is_err());
        assert!(outside.exists());
    }
    #[test]
    fn pick_needs_id_place_and_time_to_match() {
        let listed = [fake("a", "/x/a", 1), fake("b", "/x/b", 2)];
        let got = logic::pick(&listed, &[r("b", "/x/b", 2)]).unwrap();
        assert_eq!(got[0].id, "b");
        // An id reused by another item (other place or time) is not picked.
        assert!(logic::pick(&listed, &[r("a", "/x/other", 1)]).is_err());
        assert!(logic::pick(&listed, &[r("a", "/x/a", 9)]).is_err());
    }

    #[test]
    fn pick_picks_nothing_if_one_ref_is_gone() {
        let listed = [fake("a", "/x/a", 1)];
        let refs = [r("a", "/x/a", 1), r("gone", "/x/g", 1)];
        assert!(logic::pick(&listed, &refs).is_err());
    }

    #[test]
    fn restore_of_one_place_brings_back_the_newest_only() {
        let items = vec![
            fake("old", "/x/f", 1),
            fake("new", "/x/f", 3),
            fake("mid", "/x/f", 2),
        ];
        let mut back = Vec::new();
        let err = logic::restore(items, &|_| Slot::Free, &mut |i| {
            back.push(i.id);
            Ok(())
        })
        .unwrap_err();
        assert_eq!(back, ["new"]);
        assert!(err.contains("mid") && err.contains("old"), "{err}");
    }

    #[test]
    fn restore_leaves_a_taken_place_and_does_the_rest() {
        let items = vec![fake("a", "/x/a", 1), fake("b", "/x/b", 2)];
        let mut back = Vec::new();
        let slot = |p: &Path| {
            if p.ends_with("a") {
                Slot::Taken
            } else {
                Slot::Free
            }
        };
        let err = logic::restore(items, &slot, &mut |i| {
            back.push(i.id);
            Ok(())
        })
        .unwrap_err();
        assert_eq!(back, ["b"]);
        assert!(err.contains("already in their place: a"), "{err}");
    }

    #[test]
    fn restore_with_a_missing_folder_keeps_the_item_and_says_so() {
        let items = vec![fake("a", "/gone/a", 1)];
        let mut called = false;
        let err = logic::restore(items, &|_| Slot::ParentMissing, &mut |_| {
            called = true;
            Ok(())
        })
        .unwrap_err();
        assert!(!called);
        assert!(
            err.contains("no longer exists") && err.contains("still in the bin"),
            "{err}"
        );
    }

    #[test]
    fn probe_tells_free_taken_and_missing_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("here.txt");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(logic::probe(&file), Slot::Taken);
        assert_eq!(logic::probe(&dir.path().join("free.txt")), Slot::Free);
        assert_eq!(
            logic::probe(&dir.path().join("no").join("f.txt")),
            Slot::ParentMissing
        );
    }

    #[test]
    fn a_failed_restore_stops_with_the_error() {
        let items = vec![fake("a", "/x/a", 2), fake("b", "/x/b", 1)];
        let mut tries = 0;
        let err = logic::restore(items, &|_| Slot::Free, &mut |_| {
            tries += 1;
            Err("disk error".into())
        })
        .unwrap_err();
        assert_eq!((err.as_str(), tries), ("disk error", 1));
    }

    #[test]
    fn a_partial_purge_says_how_many_went() {
        let items: Vec<u32> = (0..5).collect();
        let mut seen = Vec::new();
        let mut calls = 0;
        let err = logic::purge(
            &items,
            2,
            &mut |_| {
                calls += 1;
                if calls == 3 {
                    Err("locked".into())
                } else {
                    Ok(())
                }
            },
            &mut |n| seen.push(n),
        )
        .unwrap_err();
        assert_eq!(seen, [2, 4]);
        assert_eq!(err, "locked. 4 of 5 items were deleted before this.");
    }

    #[test]
    fn a_full_purge_reports_every_batch() {
        let items: Vec<u32> = (0..5).collect();
        let mut seen = Vec::new();
        logic::purge(&items, 2, &mut |_| Ok(()), &mut |n| seen.push(n)).unwrap();
        assert_eq!(seen, [2, 4, 5]);
    }
    #[test]
    fn a_path_is_not_an_item_in_the_bin() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("keep.txt");
        std::fs::write(&file, "x").unwrap();
        let forged = BinRef {
            id: file.to_string_lossy().into_owned(),
            original: file.to_string_lossy().into_owned(),
            deleted: 0,
        };
        assert!(purge(&[forged], &mut |_| {}).is_err());
        assert!(file.exists());
    }

    /// Puts a file in the real Recycle Bin: `cargo test -- --ignored a_taken_place`.
    #[test]
    #[ignore = "uses the real Recycle Bin"]
    #[cfg(windows)]
    fn a_taken_place_keeps_the_item_in_the_bin() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("folio-bin-unit-test.txt");
        std::fs::write(&file, "gone").unwrap();
        crate::ops::trash(std::slice::from_ref(&file)).unwrap();
        // Something else takes the place.
        std::fs::write(&file, "mine").unwrap();
        let item = list()
            .unwrap()
            .into_iter()
            .find(|i| i.original == file.to_string_lossy())
            .expect("in the bin");
        let r = BinRef {
            id: item.id.clone(),
            original: item.original.clone(),
            deleted: item.deleted,
        };
        assert!(restore(std::slice::from_ref(&r)).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
        // Tidy up: this one item goes for good.
        purge(&[r], &mut |_| {}).unwrap();
    }
}
