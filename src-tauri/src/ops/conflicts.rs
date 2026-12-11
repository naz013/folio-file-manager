//! Name collisions at the top level of a copy or move: an item in `sources` whose name is
//! already taken in the destination folder. The UI asks what to do about each one before
//! the operation starts; "replace" sends the existing item to the Recycle Bin (ADR 0003)
//! and never overwrites it.

use serde::Serialize;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use super::{bin_guard, comparable, noclobber};

/// An item and the existing one with its name, for the UI to compare.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub source: PathBuf,
    pub existing: PathBuf,
    pub name: String,
    pub source_is_dir: bool,
    pub existing_is_dir: bool,
    /// Size in bytes; 0 for a folder.
    pub source_size: u64,
    pub existing_size: u64,
    /// Milliseconds since the Unix epoch.
    pub source_modified: Option<i64>,
    pub existing_modified: Option<i64>,
    /// Identity of the existing item as shown, so a replace can refuse if another item has
    /// taken its place by the time the operation runs.
    pub existing_id: Option<String>,
    /// Whether the existing item may be replaced. False when identities are unavailable,
    /// the volume has no Recycle Bin or not enough room in it, or replacing would trash
    /// the source, another item in the batch, or the destination.
    pub can_replace: bool,
}

/// The items of `sources` that collide with a name in `dest`. Items already in `dest`
/// don't collide with themselves: copying them there makes a numbered copy, and moving
/// them is a no-op.
pub fn find(sources: &[PathBuf], dest: &Path) -> Vec<Conflict> {
    let bin = bin_guard::Probe::default();
    find_with(sources, dest, |p| bin.fits(p))
}

fn find_with(sources: &[PathBuf], dest: &Path, can_trash: impl Fn(&Path) -> bool) -> Vec<Conflict> {
    let held = OnceCell::new();
    let held = || held.get_or_init(|| Held::by(sources));
    sources
        .iter()
        .filter_map(|source| conflict(source, dest, &held, &can_trash))
        .collect()
}

/// Every item of a batch and every folder above one, as spelled and with links resolved.
/// Worked out once, so asking whether a folder holds any of them does not mean looking at
/// each item for each collision.
struct Held {
    spelled: HashSet<PathBuf>,
    real: HashSet<PathBuf>,
}

impl Held {
    fn by(items: &[PathBuf]) -> Self {
        let mut held = Self {
            spelled: HashSet::new(),
            real: HashSet::new(),
        };
        for item in items {
            let Ok(item) = comparable(item) else { continue };
            let up = |set: &mut HashSet<PathBuf>, path: &Path| {
                for above in path.ancestors() {
                    // What is above a folder already there is there too.
                    if !set.insert(above.to_path_buf()) {
                        break;
                    }
                }
            };
            if let Ok(real) = fs::canonicalize(&item) {
                up(&mut held.real, &real);
            }
            up(&mut held.spelled, &item);
        }
        held
    }
}

fn conflict<'a>(
    source: &Path,
    dest: &Path,
    held: &impl Fn() -> &'a Held,
    can_trash: &impl Fn(&Path) -> bool,
) -> Option<Conflict> {
    let name = source.file_name()?;
    let from_dest = source
        .parent()
        .is_some_and(|p| p == dest || noclobber::same_file(p, dest).unwrap_or(false));
    if from_dest {
        return None;
    }
    let existing = dest.join(name);
    let existing_meta = fs::symlink_metadata(&existing).ok()?;
    let source_meta = fs::symlink_metadata(source).ok()?;
    let millis = |m: &fs::Metadata| {
        m.modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_millis()).ok())
    };
    Some(Conflict {
        can_replace: can_replace(source, &existing, dest, held, can_trash),
        existing_id: super::identity(&existing),
        source: source.to_path_buf(),
        name: name.to_string_lossy().into_owned(),
        source_is_dir: source_meta.is_dir(),
        existing_is_dir: existing_meta.is_dir(),
        source_size: if source_meta.is_dir() {
            0
        } else {
            source_meta.len()
        },
        existing_size: if existing_meta.is_dir() {
            0
        } else {
            existing_meta.len()
        },
        source_modified: millis(&source_meta),
        existing_modified: millis(&existing_meta),
        existing,
    })
}

fn can_replace<'a>(
    source: &Path,
    existing: &Path,
    dest: &Path,
    held: &impl Fn() -> &'a Held,
    can_trash: &impl Fn(&Path) -> bool,
) -> bool {
    // Without identities the existing item can't be told apart from the source, and
    // without a bin that can hold it, it would not be recoverable.
    if super::identity(source).is_none() || super::identity(existing).is_none() {
        return false;
    }
    if !can_trash(existing) {
        return false;
    }
    if noclobber::same_file(source, existing).unwrap_or(true) {
        return false;
    }
    let (Ok(existing), Ok(source), Ok(dest)) =
        (comparable(existing), comparable(source), comparable(dest))
    else {
        return false;
    };
    // Resolving links too: a folder reached through a link is still the same folder.
    let real = |p: &Path| fs::canonicalize(p).ok();
    let holds = |inner: &Path, outer: &Path| {
        inner.starts_with(outer)
            || matches!((real(inner), real(outer)), (Some(i), Some(o)) if i.starts_with(&o))
    };
    // The existing item must not be, or hold, any of the items being copied or moved,
    // and the source must not hold the destination (which would fail right after trashing).
    let held = held();
    let holds_another =
        held.spelled.contains(&existing) || real(&existing).is_some_and(|e| held.real.contains(&e));
    !holds(&source, &existing)
        && !holds(&dest, &existing)
        && !holds(&dest, &source)
        && !holds_another
}

/// The existing items to send to the Recycle Bin for the sources the user chose to
/// `replace`, each paired with the verified identity of the item they were shown. Every
/// one must be a real collision that may be replaced, and still the exact item shown.
pub fn to_replace(
    sources: &[PathBuf],
    replace: &[(PathBuf, Option<String>)],
    dest: &Path,
) -> io::Result<Vec<(PathBuf, String)>> {
    let bin = bin_guard::Probe::default();
    to_replace_with(sources, replace, dest, |p| bin.fits(p))
}

fn to_replace_with(
    sources: &[PathBuf],
    replace: &[(PathBuf, Option<String>)],
    dest: &Path,
    can_trash: impl Fn(&Path) -> bool,
) -> io::Result<Vec<(PathBuf, String)>> {
    if replace.is_empty() {
        return Ok(Vec::new());
    }
    let found = find_with(sources, dest, can_trash);
    let by_source: HashMap<&PathBuf, &Conflict> = found.iter().map(|c| (&c.source, c)).collect();
    let mut seen_ids = HashSet::new();
    let mut doomed: Vec<(PathBuf, String)> = Vec::new();
    for (source, shown) in replace {
        let c = by_source.get(source).ok_or_else(|| {
            io::Error::new(
                ErrorKind::InvalidInput,
                format!("Nothing to replace for \"{}\"", source.display()),
            )
        })?;
        if !c.can_replace {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                format!("\"{}\" can't be replaced by this", c.name),
            ));
        }
        let Some(shown_id) = shown.as_deref() else {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "\"{}\" could not be verified, so it was not replaced",
                    c.name
                ),
            ));
        };
        if c.existing_id.as_deref() != Some(shown_id) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "\"{}\" changed since it was shown, so it was not replaced",
                    c.name
                ),
            ));
        }
        // The same existing item (duplicate sources or case-differing spellings on
        // case-insensitive volumes) is trashed once.
        if seen_ids.insert(shown_id.to_owned()) {
            doomed.push((c.existing.clone(), shown_id.to_owned()));
        }
    }
    Ok(doomed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn file(path: &Path, content: &str) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        path.to_path_buf()
    }

    #[test]
    fn a_name_taken_in_the_destination_is_a_conflict_with_both_sides() {
        let t = tmp();
        let src = file(&t.path().join("a").join("f.txt"), "new");
        file(&t.path().join("dest").join("f.txt"), "older and longer");

        let found = find(std::slice::from_ref(&src), &t.path().join("dest"));

        assert_eq!(found.len(), 1);
        let c = &found[0];
        assert_eq!((c.source_size, c.existing_size), (3, 16));
        assert_eq!(c.name, "f.txt");
        assert!(c.can_replace);
        assert!(c.source_modified.is_some() && c.existing_modified.is_some());
    }

    #[test]
    fn free_names_and_items_already_in_the_destination_are_not_conflicts() {
        let t = tmp();
        let free = file(&t.path().join("a").join("free.txt"), "x");
        let there = file(&t.path().join("dest").join("f.txt"), "x");

        assert!(find(&[free, there], &t.path().join("dest")).is_empty());
    }

    #[test]
    fn a_folder_cannot_replace_one_that_holds_it() {
        let t = tmp();
        // Moving /p/x/y/x into /p, where /p/x exists and holds the source.
        let src = file(
            &t.path().join("p").join("x").join("y").join("x").join("f"),
            "f",
        );
        let src = src.parent().unwrap().to_path_buf();

        let found = find(&[src], &t.path().join("p"));

        assert_eq!(found.len(), 1);
        assert!(
            !found[0].can_replace,
            "trashing /p/x would trash the source"
        );
    }

    #[test]
    fn an_item_cannot_replace_a_second_name_for_itself() {
        let t = tmp();
        let src = file(&t.path().join("a").join("f.txt"), "same file");
        fs::create_dir_all(t.path().join("dest")).unwrap();
        fs::hard_link(&src, t.path().join("dest").join("f.txt")).unwrap();

        let found = find(std::slice::from_ref(&src), &t.path().join("dest"));

        assert_eq!(found.len(), 1);
        assert!(!found[0].can_replace, "it would trash the source too");
    }

    #[test]
    fn to_replace_names_only_what_the_user_chose_and_refuses_the_rest() {
        let t = tmp();
        let a = file(&t.path().join("s").join("a.txt"), "a");
        let b = file(&t.path().join("s").join("b.txt"), "b");
        file(&t.path().join("dest").join("a.txt"), "old a");
        file(&t.path().join("dest").join("b.txt"), "old b");
        let dest = t.path().join("dest");

        let found = find(&[a.clone(), b.clone()], &dest);
        let a_id = found
            .iter()
            .find(|c| c.source == a)
            .unwrap()
            .existing_id
            .clone();
        let chosen = [(a.clone(), a_id.clone())];
        let doomed = to_replace(&[a.clone(), b.clone()], &chosen, &dest).unwrap();
        assert_eq!(doomed, [(dest.join("a.txt"), a_id.unwrap())]);

        let stranger = t.path().join("elsewhere.txt");
        assert!(to_replace(&[a, b], &[(stranger, None)], &dest).is_err());
    }

    #[test]
    fn replace_refuses_when_the_existing_item_changed_since_it_was_shown() {
        let t = tmp();
        let src = file(&t.path().join("s").join("f.txt"), "new");
        let existing = file(&t.path().join("dest").join("f.txt"), "old");
        let dest = t.path().join("dest");
        let shown = find(std::slice::from_ref(&src), &dest)[0]
            .existing_id
            .clone();
        assert!(shown.is_some());
        // Another item takes the name before the operation runs.
        // (Made first and renamed over, so it can't be handed the old file's inode.)
        let other = file(&t.path().join("dest").join("other.txt"), "somebody else's");
        fs::remove_file(&existing).unwrap();
        fs::rename(&other, &existing).unwrap();

        let chosen = [(src.clone(), shown)];
        let err = to_replace(std::slice::from_ref(&src), &chosen, &dest).unwrap_err();

        assert!(
            err.to_string().contains("changed since it was shown"),
            "{err}"
        );
    }

    #[test]
    fn one_item_that_holds_another_source_is_found_among_many() {
        let t = tmp();
        let dest = t.path().join("dest");
        // `dest/box` holds one of the sources, so it alone may not be replaced.
        let inner = file(&dest.join("box").join("inner.txt"), "inside");
        let outer = t.path().join("from").join("box");
        fs::create_dir_all(&outer).unwrap();
        let mut sources = vec![outer.clone(), inner];
        for i in 0..2_000 {
            let name = format!("{i}.txt");
            sources.push(file(&t.path().join("from").join(&name), "new"));
            file(&dest.join(&name), "old");
        }
        let found = find_with(&sources, &dest, |_| true);
        assert!(
            !found
                .iter()
                .find(|c| c.source == outer)
                .unwrap()
                .can_replace
        );
        assert_eq!(found.iter().filter(|c| c.can_replace).count(), 2_000);
    }

    #[test]
    fn replace_refuses_an_existing_item_that_holds_another_source() {
        let t = tmp();
        let a = file(&t.path().join("a").join("x").join("f.txt"), "a");
        let a = a.parent().unwrap().to_path_buf();
        let inner = file(&t.path().join("dest").join("x").join("f.txt"), "inner");
        let dest = t.path().join("dest");

        // `dest/x` collides with `a/x`, and also holds the second source.
        let found = find(&[a, inner], &dest);

        let clash = found.iter().find(|c| c.name == "x").unwrap();
        assert!(!clash.can_replace);
    }

    #[test]
    fn duplicate_sources_replace_once() {
        let t = tmp();
        let src = file(&t.path().join("s").join("f.txt"), "new");
        file(&t.path().join("dest").join("f.txt"), "old");
        let dest = t.path().join("dest");
        let id = find(std::slice::from_ref(&src), &dest)[0]
            .existing_id
            .clone();
        let chosen = [(src.clone(), id.clone()), (src.clone(), id.clone())];

        let doomed = to_replace(&[src.clone(), src], &chosen, &dest).unwrap();

        assert_eq!(doomed, [(dest.join("f.txt"), id.unwrap())]);
    }

    #[test]
    fn replace_refuses_when_shown_identity_is_missing() {
        let t = tmp();
        let src = file(&t.path().join("s").join("f.txt"), "new");
        file(&t.path().join("dest").join("f.txt"), "old");
        let dest = t.path().join("dest");

        let err =
            to_replace(std::slice::from_ref(&src), &[(src.clone(), None)], &dest).unwrap_err();

        assert!(err.to_string().contains("could not be verified"), "{err}");
    }

    #[test]
    fn replace_refuses_when_shown_identity_does_not_match() {
        let t = tmp();
        let src = file(&t.path().join("s").join("f.txt"), "new");
        file(&t.path().join("dest").join("f.txt"), "old");
        let dest = t.path().join("dest");

        let chosen = [(src.clone(), Some("wrong-id".to_owned()))];
        let err = to_replace(std::slice::from_ref(&src), &chosen, &dest).unwrap_err();

        assert!(
            err.to_string().contains("changed since it was shown"),
            "{err}"
        );
    }

    #[test]
    fn volume_without_bin_or_room_cannot_be_replaced() {
        let t = tmp();
        let src = file(&t.path().join("s").join("f.txt"), "new");
        let existing = file(&t.path().join("dest").join("f.txt"), "old content");
        let dest = t.path().join("dest");
        let id = super::super::identity(&existing);
        assert!(id.is_some());

        // Simulates a removable drive, disabled bin, or item larger than bin room.
        let found = find_with(std::slice::from_ref(&src), &dest, |_| false);
        assert_eq!(found.len(), 1);
        assert!(!found[0].can_replace);

        let err = to_replace_with(
            std::slice::from_ref(&src),
            &[(src.clone(), id)],
            &dest,
            |_| false,
        )
        .unwrap_err();
        assert!(err.to_string().contains("can't be replaced"), "{err}");
    }

    #[test]
    fn conflict_check_uses_bin_guard_room_limit() {
        let t = tmp();
        let src = file(&t.path().join("s").join("f.txt"), "new");
        file(&t.path().join("dest").join("f.txt"), "0123456789");
        let dest = t.path().join("dest");
        let held = bin_guard::Held::new();

        let no_bin = find_with(std::slice::from_ref(&src), &dest, |p| {
            bin_guard::fits_in_bin_with(&held, p, |_| "v".into(), |_| None)
        });
        assert!(!no_bin[0].can_replace);

        let too_small = find_with(std::slice::from_ref(&src), &dest, |p| {
            bin_guard::fits_in_bin_with(&held, p, |_| "v".into(), |_| Some(5))
        });
        assert!(!too_small[0].can_replace);

        let fits = find_with(std::slice::from_ref(&src), &dest, |p| {
            bin_guard::fits_in_bin_with(&held, p, |_| "v".into(), |_| Some(10))
        });
        assert!(fits[0].can_replace);
    }

    #[test]
    fn can_replace_refuses_when_dest_is_inside_source() {
        let t = tmp();
        let src = t.path().join("foo");
        let dest = src.join("sub");
        file(&dest.join("foo").join("inside.txt"), "x");

        let found = find(std::slice::from_ref(&src), &dest);
        assert_eq!(found.len(), 1);
        assert!(
            !found[0].can_replace,
            "copying/moving a folder into itself must not trash anything first"
        );
    }

    #[test]
    #[cfg(windows)]
    fn to_replace_deduplicates_case_differing_aliases_to_same_existing_file() {
        let t = tmp();
        let upper = file(&t.path().join("a").join("Report.pdf"), "1");
        let lower = file(&t.path().join("b").join("report.pdf"), "2");
        file(&t.path().join("dest").join("report.pdf"), "old");
        let dest = t.path().join("dest");

        let found = find(&[upper.clone(), lower.clone()], &dest);
        assert_eq!(found.len(), 2);
        let chosen: Vec<_> = found
            .iter()
            .map(|c| (c.source.clone(), c.existing_id.clone()))
            .collect();

        let doomed = to_replace(&[upper, lower], &chosen, &dest).unwrap();
        assert_eq!(doomed.len(), 1, "same existing file must be trashed once");
    }
}
