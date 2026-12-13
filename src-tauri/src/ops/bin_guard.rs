//! What a delete may hand to the OS trash. The shell deletes for good, without asking, what
//! its bin can't take: a drive with no bin (network, removable, "Don't move files to the
//! Recycle Bin") or a file or folder bigger than the room left. Those are held back and reported, so a
//! delete is never silently a permanent one (ADR 0003).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use crate::platform::Capacity;

/// Whether `path` is inside an operating system's bin: Windows' `$Recycle.Bin`, or on other
/// systems the freedesktop trash and macOS `.Trash`, `.Trashes`. (A folder called `.Trash`
/// on a Windows drive is only a folder.)
pub fn in_bin(path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    if parts.iter().any(|p| p == "$recycle.bin") {
        return true;
    }
    if cfg!(windows) {
        return false;
    }
    // Only where the systems put them: a folder of the user's own that is called .Trash
    // (or .trash-cache) is only a folder.
    let uid_trash = |p: &str| {
        p.strip_prefix(".trash-")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    parts.iter().any(|p| p == ".trashes" || uid_trash(p))
        || parts
            .windows(3)
            .any(|w| w[0] == ".local" && w[1] == "share" && w[2] == "trash")
        // The macOS and old desktop ~/.Trash, directly in a home folder.
        || (parts.len() >= 3
            && matches!(parts[0].as_str(), "home" | "users")
            && parts[2] == ".trash")
        // A volume's own .Trash, at its top: /.Trash, or /Volumes/<name>/.Trash.
        || parts.first().is_some_and(|p| p == ".trash")
        || (parts.len() >= 3 && parts[0] == "volumes" && parts[2] == ".trash")
}

/// The size of `path`, a file or a folder's whole tree, counting no further once it passes
/// `cap` (the answer is then more than `cap`). Links are not followed and count for nothing;
/// what can't be read counts for nothing too.
fn size_up_to(path: &Path, cap: u64) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() || crate::cleanup::cloud_only_attributes(&meta) {
        return 0;
    }
    let mut total = 0_u64;
    let mut folders = vec![path.to_path_buf()];
    while let Some(dir) = folders.pop() {
        let read = match std::fs::read_dir(&dir) {
            Ok(read) => read,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return cap.saturating_add(1),
        };
        for entry in read.flatten() {
            let Ok(m) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if m.is_file() {
                total = total.saturating_add(m.len());
                if total > cap {
                    return total;
                }
            } else if m.is_dir() && !crate::cleanup::cloud_only_attributes(&m) {
                folders.push(entry.path());
            }
        }
    }
    total
}

/// What jobs running now have set aside in each bin, by volume: room that is not yet used
/// in the bin itself, so a job asking later does not count it twice over. Without it two
/// jobs on different lanes, each fitting the room on its own, could together overflow a bin,
/// and Windows deletes the oldest things in an overflowing bin for good.
pub struct Held(Mutex<Counts>);

/// Per volume: what is set aside now, and the total ever given back. A job whose screen
/// began before another one ended read the bin's room without that job's files in it, so
/// what was given back since counts against it too.
#[derive(Default)]
struct Counts {
    held: HashMap<String, u64>,
    given_back: HashMap<String, u64>,
}

impl Counts {
    fn used_since(&self, key: &str, back_then: u64) -> u64 {
        self.held.get(key).copied().unwrap_or(0).saturating_add(
            self.given_back
                .get(key)
                .copied()
                .unwrap_or(0)
                .saturating_sub(back_then),
        )
    }
}

fn is_in_bin(path: &Path, real_parent: Option<&Path>) -> bool {
    in_bin(path)
        || real_parent
            .zip(path.file_name())
            .is_some_and(|(real, name)| in_bin(&real.join(name)))
}

impl Held {
    pub fn new() -> Self {
        Self(Mutex::new(Counts::default()))
    }

    fn lock(&self) -> MutexGuard<'_, Counts> {
        // A panic elsewhere cannot leave the counts half-written, so they are still good.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for Held {
    fn default() -> Self {
        Self::new()
    }
}

/// What is known of a folder that items are in: its volume, and where it really is.
struct Folder {
    key: String,
    real: Option<PathBuf>,
}

/// The room set aside by one [`screen`], given back when it is dropped (the job is over).
pub struct Reservation<'a> {
    held: &'a Held,
    taken: HashMap<String, u64>,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut all = self.held.lock();
        for (key, bytes) in self.taken.drain() {
            if let Some(left) = all.held.get_mut(&key) {
                *left = left.saturating_sub(bytes);
                if *left == 0 {
                    all.held.remove(&key);
                }
            }
            let total = all.given_back.entry(key).or_insert(0);
            *total = total.saturating_add(bytes);
        }
    }
}

/// What every job in this process has set aside.
static HELD: LazyLock<Held> = LazyLock::new(Held::new);

/// What was sent on and what was held back, and why. Dropping it gives the room back.
pub struct Screened<'a> {
    pub go: Vec<PathBuf>,
    /// On a volume with no bin, or already in a bin.
    pub no_bin: usize,
    /// A file or folder that does not fit in the room the bin has left.
    pub no_room: usize,
    /// Those `no_room` items, for [`Screened::why_no_room`].
    too_big: Vec<TooBig>,
    _room: Reservation<'a>,
}

/// An item held back for room, and how much its bin could still take.
struct TooBig {
    path: PathBuf,
    left: u64,
}

impl Screened<'_> {
    /// Says for the biggest item held back for room how big it is, what its bin can hold and
    /// what to do. `None` if nothing was, or if that can't be told. It reads every held
    /// folder through, so ask once the rest has been moved.
    pub fn why_no_room(&self) -> Option<String> {
        self.why_no_room_with(crate::platform::recycle_capacity)
    }

    fn why_no_room_with(&self, capacity_of: impl Fn(&Path) -> Option<Capacity>) -> Option<String> {
        // The screen stopped counting once an item was too big; count the whole of each now.
        // All of `u64` means something in it can't be read. The biggest is the one explained:
        // if any item can never fit, it does not, and emptying the bin must not be advised.
        let (size, TooBig { path, left }) = self
            .too_big
            .iter()
            .map(|item| (size_up_to(&item.path, u64::MAX), item))
            .filter(|(size, _)| *size < u64::MAX)
            .min_by_key(|(size, _)| std::cmp::Reverse(*size))?;
        let Capacity {
            bytes: capacity,
            by_policy,
        } = capacity_of(path)?;
        // No bigger than the room: it changed since the screen.
        if size <= *left {
            return None;
        }
        let name = path.file_name()?.to_string_lossy();
        let others = match self.too_big.len() - 1 {
            0 => String::new(),
            n => format!(" (and {n} more)"),
        };
        // The size limit, in the MB that Windows asks for, that would let this item in.
        let needed = capacity
            .saturating_sub(*left)
            .saturating_add(size)
            .div_ceil(1 << 20);
        let what = if size > capacity {
            format!(
                "\"{name}\"{others} is {}, more than the {} its drive's Recycle Bin can hold.",
                readable(size),
                readable(capacity),
            )
        } else {
            format!(
                "\"{name}\"{others} is {}, but its drive's Recycle Bin has only {} left of {}.",
                readable(size),
                readable(*left),
                readable(capacity),
            )
        };
        let empty = size <= capacity;
        let how = match (by_policy, empty) {
            (true, true) => {
                "Empty the Recycle Bin. A policy on this computer sets its limit.".into()
            }
            (true, false) => "A policy on this computer sets that limit.".into(),
            (false, true) => format!(
                "Empty the Recycle Bin, or open its Properties and set Custom size for the \
                 drive to at least {needed} MB."
            ),
            (false, false) => format!(
                "To raise the limit, open the Recycle Bin's Properties, select the drive and \
                 set Custom size to at least {needed} MB."
            ),
        };
        Some(format!("{what} {how}"))
    }
}

/// `bytes` in the decimal units the file list shows.
fn readable(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut unit = 0;
    let mut scale = 1000_u64;
    while unit < UNITS.len() - 1 && bytes / scale >= 1000 {
        unit += 1;
        scale *= 1000;
    }
    let tenths = bytes.saturating_add(scale / 20) / (scale / 10);
    format!("{}.{} {}", tenths / 10, tenths % 10, UNITS[unit])
}

/// Keeps what the bin can take, setting its room aside until the result is dropped.
/// `key_of` names the volume an item is on (the same whatever the path's spelling) and
/// `room_of` is the room that volume's bin has left, or `None` where it has no bin; it is
/// asked once for each volume. Files and the whole of each folder count against that room,
/// together with what other jobs have set aside in [`Held`].
pub fn screen_with(
    held: &Held,
    targets: Vec<PathBuf>,
    key_of: impl Fn(&Path) -> String,
    room_of: impl Fn(&Path) -> Option<u64>,
) -> Screened<'_> {
    let mut go = Vec::new();
    let mut no_bin = 0;
    let mut too_big = Vec::new();
    // The volume of each folder, and the room each volume's bin had when first asked
    // (`None`: no bin there).
    let mut folders: HashMap<PathBuf, Folder> = HashMap::new();
    // Per volume: its room, and what had been given back when that was read.
    let mut rooms: HashMap<String, (Option<u64>, u64)> = HashMap::new();
    // Set aside as the items are counted, so a panic or an early return gives it back.
    let mut reservation = Reservation {
        held,
        taken: HashMap::new(),
    };
    for path in targets {
        let folder = path.parent().map_or_default(Path::to_path_buf);
        let here = folders.entry(folder.clone()).or_insert_with(|| Folder {
            key: key_of(&path),
            // Where the shell will find it: links followed, short names spelled out.
            real: std::fs::canonicalize(&folder).ok(),
        });
        if is_in_bin(&path, here.real.as_deref()) {
            no_bin += 1;
            continue;
        }
        let key = here.key.clone();
        let &mut (room, back_then) = rooms.entry(key.clone()).or_insert_with(|| {
            // Noted before the room is read, so nothing given back after it is missed.
            let back = held.lock().given_back.get(&key).copied().unwrap_or(0);
            (room_of(&path), back)
        });
        let Some(room) = room else {
            no_bin += 1;
            continue;
        };
        let size = size_up_to(&path, room);
        let mut all = held.lock();
        let used = all.used_since(&key, back_then);
        let left = room.saturating_sub(used);
        if size > left {
            too_big.push(TooBig { path, left });
            continue;
        }
        *all.held.entry(key.clone()).or_insert(0) += size;
        *reservation.taken.entry(key).or_insert(0) += size;
        go.push(path);
    }
    // What is left once everything that goes has been counted, items after a held one too.
    let all = held.lock();
    for item in &mut too_big {
        let folder = item.path.parent().map_or_default(Path::to_path_buf);
        if let Some(here) = folders.get(&folder)
            && let Some(&(Some(room), back_then)) = rooms.get(&here.key)
        {
            item.left = room.saturating_sub(all.used_since(&here.key, back_then));
        }
    }
    drop(all);
    Screened {
        go,
        no_bin,
        no_room: too_big.len(),
        too_big,
        _room: reservation,
    }
}

/// One question to a fresh [`Probe`], with the bins stood in for.
#[cfg(test)]
pub fn fits_in_bin_with(
    held: &Held,
    path: &Path,
    key_of: impl Fn(&Path) -> String,
    room_of: impl Fn(&Path) -> Option<u64>,
) -> bool {
    Probe::default().fits_with(held, path, key_of, room_of)
}

/// Whether items can be moved to their volumes' Recycle Bins right now, without reserving
/// room: not already in a bin (even through a link), the volume has a bin, and each item on
/// its own fits in the room left after what running jobs have set aside. Where each folder
/// really is and the room each bin has left are asked for once, as in [`screen_with`]:
/// asking the system for the room takes milliseconds, which adds up to minutes over a large
/// folder. The answers go stale, so a probe is for one round of questions only; what is
/// moved is still screened when it is moved.
#[derive(Default)]
pub struct Probe {
    folders: RefCell<HashMap<PathBuf, Rc<Folder>>>,
    /// Per volume: its room (`None`: no bin) and what had been given back when it was read.
    rooms: RefCell<HashMap<String, (Option<u64>, u64)>>,
}

impl Probe {
    pub fn fits(&self, path: &Path) -> bool {
        self.fits_with(
            &HELD,
            path,
            |p| crate::platform::bin_volume(p).key,
            crate::platform::recycle_limit,
        )
    }

    fn fits_with(
        &self,
        held: &Held,
        path: &Path,
        key_of: impl Fn(&Path) -> String,
        room_of: impl Fn(&Path) -> Option<u64>,
    ) -> bool {
        let folder = path.parent().map_or_default(Path::to_path_buf);
        let here = Rc::clone(
            self.folders
                .borrow_mut()
                .entry(folder.clone())
                .or_insert_with(|| {
                    Rc::new(Folder {
                        key: key_of(path),
                        real: std::fs::canonicalize(&folder).ok(),
                    })
                }),
        );
        if is_in_bin(path, here.real.as_deref()) {
            return false;
        }
        let &mut (room, back_then) = self
            .rooms
            .borrow_mut()
            .entry(here.key.clone())
            .or_insert_with(|| {
                // Noted before the room is read, so nothing given back after it is missed.
                let back = held.lock().given_back.get(&here.key).copied().unwrap_or(0);
                (room_of(path), back)
            });
        let Some(room) = room else {
            return false;
        };
        let size = size_up_to(path, room);
        let used = held.lock().used_since(&here.key, back_then);
        size <= room.saturating_sub(used)
    }
}

/// [`screen_with`] for the bins of this computer and what all jobs here have set aside.
pub fn screen(targets: Vec<PathBuf>) -> Screened<'static> {
    screen_with(
        &HELD,
        targets,
        |p| crate::platform::bin_volume(p).key,
        crate::platform::recycle_limit,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_probe_asks_each_volume_for_its_room_once() {
        let t = tempfile::tempdir().unwrap();
        let small = file(t.path(), "small", 10);
        let big = file(t.path(), "big", 200);
        let asked = std::cell::Cell::new(0);
        let held = Held::new();
        let probe = Probe::default();
        let fits = |path: &Path| {
            probe.fits_with(
                &held,
                path,
                |_| "v".to_owned(),
                |_| {
                    asked.set(asked.get() + 1);
                    Some(100)
                },
            )
        };
        assert!(fits(&small));
        assert!(!fits(&big));
        assert!(
            fits(&small),
            "one item's room is not set aside for the next"
        );
        assert_eq!(asked.get(), 1);
    }

    fn file(dir: &Path, name: &str, size: usize) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, vec![0_u8; size]).unwrap();
        p
    }

    /// Every path on one volume, with the room given.
    fn screen_in(held: &Held, paths: Vec<PathBuf>, room: Option<u64>) -> Screened<'_> {
        screen_with(held, paths, |_| "v".into(), |_| room)
    }

    #[test]
    fn a_drive_without_a_bin_holds_everything_back() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(dir.path(), "a", 1);
        let held = Held::new();
        let got = screen_in(&held, vec![a], None);
        assert_eq!(got.go.len(), 0);
        assert_eq!(got.no_bin, 1);
    }

    #[test]
    fn what_is_already_in_a_bin_is_not_sent_again() {
        let dir = tempfile::tempdir().unwrap();
        let inside = dir.path().join("$Recycle.Bin").join("S-1-5-21");
        std::fs::create_dir_all(&inside).unwrap();
        let binned = file(&inside, "$R1.txt", 1);
        let fine = file(dir.path(), "fine", 1);
        let held = Held::new();
        let got = screen_in(&held, vec![binned, fine.clone()], Some(u64::MAX));
        assert_eq!(got.go, vec![fine]);
        assert_eq!(got.no_bin, 1);
    }

    #[test]
    fn files_are_counted_together_against_the_room_left() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(dir.path(), "a", 60);
        let b = file(dir.path(), "b", 60);
        let c = file(dir.path(), "c", 30);
        let held = Held::new();
        let got = screen_in(&held, vec![a.clone(), b, c.clone()], Some(100));
        assert_eq!(got.go, vec![a, c]);
        assert_eq!(got.no_room, 1);
        assert_eq!(got.no_bin, 0);
    }

    #[test]
    fn a_folder_counts_by_everything_in_it_and_a_missing_item_is_left_to_the_job() {
        let dir = tempfile::tempdir().unwrap();
        let small = dir.path().join("small");
        std::fs::create_dir(&small).unwrap();
        file(&small, "a", 5);
        let big = dir.path().join("big");
        std::fs::create_dir_all(big.join("deep/er")).unwrap();
        file(&big.join("deep/er"), "b", 50);
        let gone = dir.path().join("gone");
        let held = Held::new();
        let got = screen_in(&held, vec![small.clone(), big, gone.clone()], Some(20));
        assert_eq!(got.go, vec![small, gone]);
        assert_eq!(got.no_room, 1);
    }

    #[test]
    fn an_item_bigger_than_the_bin_is_told_the_limit_it_needs() {
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("films");
        std::fs::create_dir(&big).unwrap();
        file(&big, "a", 1_500_000);
        file(&big, "b", 1_500_000);
        let held = Held::new();
        let got = screen_in(&held, vec![big], Some(2_000_000));
        let why = got.why_no_room_with(limit(2_000_000)).unwrap();
        assert_eq!(
            why,
            "\"films\" is 3.0 MB, more than the 2.0 MB its drive's Recycle Bin can hold. \
             To raise the limit, open the Recycle Bin's Properties, select the drive and \
             set Custom size to at least 3 MB."
        );
    }

    #[test]
    fn an_item_too_big_for_what_is_left_is_told_to_empty_the_bin() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(dir.path(), "a", 3_000_000);
        let b = file(dir.path(), "b", 3_000_000);
        let held = Held::new();
        let got = screen_in(&held, vec![a, b], Some(1_000_000));
        let why = got.why_no_room_with(limit(5_000_000)).unwrap();
        assert_eq!(
            why,
            "\"a\" (and 1 more) is 3.0 MB, but its drive's Recycle Bin has only 1.0 MB left \
             of 5.0 MB. Empty the Recycle Bin, or open its Properties and set Custom size \
             for the drive to at least 7 MB."
        );
    }

    #[test]
    fn nothing_is_explained_without_a_limit_or_an_item_held_for_room() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(dir.path(), "a", 60);
        let held = Held::new();
        let fits = screen_in(&held, vec![a.clone()], Some(100));
        assert_eq!(fits.why_no_room_with(limit(100)), None);
        drop(fits);
        let too_big = screen_in(&held, vec![a], Some(10));
        assert_eq!(too_big.why_no_room_with(|_| None), None);
    }

    #[test]
    fn an_item_that_can_never_fit_is_the_one_explained() {
        let dir = tempfile::tempdir().unwrap();
        let smaller = file(dir.path(), "smaller", 3_000_000);
        let huge = file(dir.path(), "huge", 6_000_000);
        let held = Held::new();
        let got = screen_in(&held, vec![smaller, huge], Some(1_000_000));
        let why = got.why_no_room_with(limit(5_000_000)).unwrap();
        assert!(why.starts_with("\"huge\" (and 1 more)"), "{why}");
        assert!(!why.contains("Empty"), "{why}");
    }

    #[test]
    fn a_policy_limit_is_not_said_to_be_raisable() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(dir.path(), "a", 60);
        let held = Held::new();
        let got = screen_in(&held, vec![a], Some(10));
        let why = got
            .why_no_room_with(|_| {
                Some(Capacity {
                    bytes: 10,
                    by_policy: true,
                })
            })
            .unwrap();
        assert!(
            why.contains("policy") && !why.contains("Custom size"),
            "{why}"
        );
    }

    fn limit(bytes: u64) -> impl Fn(&Path) -> Option<Capacity> {
        move |_| {
            Some(Capacity {
                bytes,
                by_policy: false,
            })
        }
    }

    #[test]
    fn sizes_read_as_in_the_file_list() {
        assert_eq!(readable(999), "999 B");
        assert_eq!(readable(54_808_000_000), "54.8 GB");
        assert_eq!(readable(1_000_000_000_000), "1.0 TB");
    }

    #[test]
    fn a_volume_is_asked_about_once() {
        let dir = tempfile::tempdir().unwrap();
        let paths = (0..5)
            .map(|i| file(dir.path(), &format!("f{i}"), 1))
            .collect();
        let asked = std::cell::Cell::new(0);
        let held = Held::new();
        let got = screen_with(
            &held,
            paths,
            |_| "v".into(),
            |_| {
                asked.set(asked.get() + 1);
                Some(u64::MAX)
            },
        );
        assert_eq!(got.go.len(), 5);
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn the_room_of_one_volume_is_not_spent_by_another() {
        let held = Held::new();
        let got = screen_with(
            &held,
            vec![PathBuf::from("x:/a"), PathBuf::from("y:/b")],
            |p| if p.starts_with("x:") { "x" } else { "y" }.into(),
            |p| Some(if p.starts_with("x:") { 0 } else { 10 }),
        );
        assert_eq!(got.go.len(), 2);
    }

    #[test]
    fn jobs_at_the_same_time_cannot_both_fill_one_bin() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(dir.path(), "a", 60);
        let b = file(dir.path(), "b", 60);
        let held = Held::new();
        let first = screen_in(&held, vec![a.clone()], Some(100));
        let second = screen_in(&held, vec![b.clone()], Some(100));
        assert_eq!(first.go, vec![a]);
        assert_eq!((second.go.len(), second.no_room), (0, 1));
        // The room comes back when the first job is over.
        drop(first);
        let third = screen_in(&held, vec![b.clone()], Some(100));
        assert_eq!(third.go, vec![b]);
    }

    #[test]
    fn room_given_back_while_a_screen_runs_still_counts() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(dir.path(), "a", 60);
        let b = file(dir.path(), "b", 60);
        let held = Held::new();
        let first = screen_in(&held, vec![a], Some(100));
        let first = RefCell::new(Some(first));
        // The second job reads the room while the first is still running; the first ends
        // before the second has counted its files. Its 60 is in the bin by then, but the
        // room that was read does not show it.
        let second = screen_with(
            &held,
            vec![b],
            |_| "v".into(),
            |_| {
                let room = Some(100);
                first.borrow_mut().take();
                room
            },
        );
        assert_eq!((second.go.len(), second.no_room), (0, 1));
    }

    #[test]
    fn a_link_into_a_bin_is_held_back() {
        let dir = tempfile::tempdir().unwrap();
        let inside = dir.path().join("$Recycle.Bin").join("S-1");
        std::fs::create_dir_all(&inside).unwrap();
        let held_file = file(&inside, "$R1", 1);
        let link = dir.path().join("link");
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&inside)
                .output()
                .unwrap();
            assert!(made.status.success());
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&inside, &link).unwrap();
        let held = Held::new();
        let got = screen_in(&held, vec![link.join("$R1")], Some(u64::MAX));
        assert!(held_file.exists());
        assert_eq!((got.go.len(), got.no_bin), (0, 1));
    }

    #[test]
    fn a_held_back_item_sets_nothing_aside() {
        let dir = tempfile::tempdir().unwrap();
        let big = file(dir.path(), "big", 500);
        let small = file(dir.path(), "small", 60);
        let held = Held::new();
        let first = screen_in(&held, vec![big], Some(100));
        assert_eq!(first.no_room, 1);
        let second = screen_in(&held, vec![small.clone()], Some(100));
        assert_eq!(second.go, vec![small]);
    }

    #[test]
    fn what_is_set_aside_is_given_back_even_with_nothing_left_over() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(dir.path(), "a", 10);
        let held = Held::new();
        drop(screen_in(&held, vec![a], Some(100)));
        assert!(held.lock().held.is_empty());
    }

    #[test]
    fn bin_paths_are_told_by_their_folder_names() {
        assert!(in_bin(Path::new("C:/$RECYCLE.BIN/S-1/$R1")));
        assert!(!in_bin(Path::new("C:/Users/a/Trash/x")));
        assert!(!in_bin(Path::new("C:/a/$Recycle.Bin.bak/x")));
        #[cfg(not(windows))]
        {
            assert!(in_bin(Path::new("/home/a/.local/share/Trash/files/x")));
            assert!(in_bin(Path::new("/home/a/.Trash/x")));
            assert!(in_bin(Path::new("/Volumes/X/.Trashes/501/x")));
            assert!(in_bin(Path::new("/Users/a/.Trash/x")));
            assert!(in_bin(Path::new("/media/a/disk/.Trash-1000/files/x")));
            assert!(!in_bin(Path::new("/home/a/Trash/x")));
            assert!(!in_bin(Path::new("/home/a/proj/.trash-cache/x")));
            assert!(!in_bin(Path::new("/home/a/notes/.Trash/x")));
        }
        #[cfg(windows)]
        assert!(!in_bin(Path::new("D:\\stuff\\.Trash\\x")));
    }

    #[test]
    fn fits_in_bin_respects_no_bin_room_and_held_without_mutating_state() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(dir.path(), "item", 60);
        let held = Held::new();

        assert!(!fits_in_bin_with(&held, &f, |_| "v".into(), |_| None));
        assert!(!fits_in_bin_with(&held, &f, |_| "v".into(), |_| Some(50)));
        assert!(fits_in_bin_with(&held, &f, |_| "v".into(), |_| Some(60)));
        // Read-only check must not reserve or record anything as given_back.
        assert!(held.lock().held.is_empty());
        assert!(held.lock().given_back.is_empty());

        // An active reservation reduces the remaining room seen by fits_in_bin_with.
        let _active = screen_in(&held, vec![file(dir.path(), "busy", 50)], Some(100));
        assert!(!fits_in_bin_with(&held, &f, |_| "v".into(), |_| Some(100)));
        assert!(fits_in_bin_with(&held, &f, |_| "v".into(), |_| Some(110)));
    }

    #[test]
    fn fits_in_bin_counts_room_given_back_during_room_check() {
        let dir = tempfile::tempdir().unwrap();
        let a = file(dir.path(), "a", 60);
        let b = file(dir.path(), "b", 60);
        let held = Held::new();
        let first = RefCell::new(Some(screen_in(&held, vec![a], Some(100))));

        // First job finishes (giving back 60 bytes) while room_of is reading a stale 100.
        let fits = fits_in_bin_with(
            &held,
            &b,
            |_| "v".into(),
            |_| {
                drop(first.borrow_mut().take());
                Some(100)
            },
        );
        assert!(!fits, "room released after snapshot must still count");
    }
}
