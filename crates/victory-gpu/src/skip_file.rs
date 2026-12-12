//! `VICTORY_SKIP_DATEI=<path>`, default **OFF**/unset: group IDs whose draws
//! and dispatches are **not recorded at all**.
//!
//! The difference to [`crate::pipeline::is_skipped`] (`VICTORY_SKIP_PIPELINES`,
//! the hashes of `VICTORY_SKIP_FILE`) is where the decision falls: there it
//! falls **after** recording, here **before** it. A skipped draw therefore
//! costs no recording time either - a world frame's `steps` are paid per draw.
//!
//! The file is a list as `rx580/skip/*.txt` shows:
//!
//! ```text
//! # a comment (everything from # to the end of the line)
//! 002f8eb4802deb36        the group ID: 16 hex digits, upper or lower case
//!
//! 008f3e09ac72b1e0        blank lines do not count
//! ```
//!
//! One ID per line. A line that is not an ID (and not a comment or blank) is
//! counted as `ignored` and otherwise left out - so the `%0` and `@name=value`
//! lines of an existing skip list may stay in the file.
//!
//! A group ID is the **first stage hash** of a pipeline: the 16 hex digits the
//! `first bind` line prints as `hash=` for the pipeline's first stage (vertex
//! for a draw, compute for a dispatch). A list can therefore be cut out of an
//! old run (`RUST_LOG=info` and grep for `first bind`).
//!
//! What is **not** skipped: present copies, `Clear*`, resolve, the composer,
//! the write back to the title. Only `draw`, `draw_indexed`, `dispatch`,
//! `dispatch_mesh` and the indirect way ([`crate::draw`]).
//!
//! ## Reloading
//!
//! When the file changes (`mtime`), it is read again **before** the next frame
//! draws: [`frame`] hangs on the present ([`crate::host::Host::present_planes`],
//! beside `crate::n19_bary::tick`). No thread of its own, no waiting, no lock in
//! the draw path: the draw path reads **one** `AtomicPtr` to an unchangeable,
//! sorted table and searches it binary. A reload builds a new table and swaps
//! the pointer; the old one stays (one reload per file change, not per frame).
//!
//! ## Counter line
//!
//! One line every 10 s while the switch is on:
//!
//! ```text
//! skip_file: ids=<n> draws=<n> dispatches=<n> ignored=<n>
//! ```
//!
//! `ids` is the number of IDs in the list, `draws`/`dispatches` are those left
//! out since the last line, `ignored` is the number of lines of the file that
//! were not an ID. A file that cannot be read leaves an **empty** list: nothing
//! is skipped then (no silent running on with an old list).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

use crate::object::This;

/// A parsed list: the IDs, ascending and without duplicates, and the lines that
/// were neither an ID nor a comment or blank.
pub(crate) struct Ids {
    pub(crate) ids: Vec<u64>,
    pub(crate) ignored: u64,
}

/// What the draw path asks about, for the counter line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Draw,
    Dispatch,
}

impl Kind {
    /// The kind of an indirect command (`kind` of
    /// [`crate::draw::State::execute_indirect`]: 2 is a dispatch, 0, 1 and 10
    /// are draws).
    pub(crate) fn of_indirect(kind: u32) -> Self {
        if kind == 2 { Self::Dispatch } else { Self::Draw }
    }
}

/// The table in force; `null` = none read yet.
static TABLE: AtomicPtr<Ids> = AtomicPtr::new(std::ptr::null_mut());
/// Draws left out since the last counter line.
static LEFT_OUT_DRAWS: AtomicU64 = AtomicU64::new(0);
/// Dispatches left out since the last counter line.
static LEFT_OUT_DISPATCHES: AtomicU64 = AtomicU64::new(0);

/// The path from `VICTORY_SKIP_DATEI` (`None`: switch off or empty).
///
/// The switch carries a path, so "set and not empty" is what turns it on;
/// unset is the default and means off. [`crate::switch::flag_on`] cannot apply
/// here: it accepts only `1`, `on`, `true` and `yes`, none of which is a file.
pub(crate) fn path() -> Option<&'static Path> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        let raw = std::env::var_os("VICTORY_SKIP_DATEI")?;
        if raw.is_empty() {
            return None;
        }
        let path = PathBuf::from(raw);
        tracing::info!(
            path = %path.display(),
            "skip file: the draws and dispatches of these group IDs are not recorded"
        );
        Some(path)
    })
    .as_deref()
}

/// Whether the switch does anything at all: **one** `OnceLock` load per draw
/// while it is off. Default OFF.
#[inline]
pub(crate) fn on() -> bool {
    path().is_some()
}

/// The 16 hex digits of `text` as a number. `None` for everything else (also
/// `noset`, a short ID or a line without one). Pure, for the tests.
pub(crate) fn hex16(text: &str) -> Option<u64> {
    let text = text.trim();
    if text.len() != 16 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(text, 16).ok()
}

/// The IDs in `text`: one per line, `#` begins a comment, blank lines do not
/// count, upper and lower case are the same. Everything else is counted as
/// `ignored`. Ascending and without duplicates. Pure, for the tests.
pub(crate) fn parse(text: &str) -> Ids {
    let mut ids: Vec<u64> = Vec::new();
    let mut ignored = 0;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        match hex16(line) {
            Some(id) => ids.push(id),
            None => ignored += 1,
        }
    }
    ids.sort_unstable();
    ids.dedup();
    Ids { ids, ignored }
}

/// Whether `id` is in `ids` (ascending). Pure, for the tests: exactly the
/// decision [`skipped`] makes in the draw path.
pub(crate) fn listed(ids: &[u64], id: Option<u64>) -> bool {
    id.is_some_and(|id| ids.binary_search(&id).is_ok())
}

/// The table in force, without a lock (one `Acquire` load).
fn table() -> Option<&'static Ids> {
    let p = TABLE.load(Ordering::Acquire);
    // SAFETY: the pointer comes from `Box::into_raw` in `set` and is never
    // freed; the table is unchangeable afterwards.
    (!p.is_null()).then(|| unsafe { &*p })
}

/// Puts a new table in force (the old one stays, see the module head).
fn set(ids: Ids) {
    let boxed = Box::into_raw(Box::new(ids));
    TABLE.store(boxed, Ordering::Release);
}

/// Reads `path`; `None` if the file could not be read.
fn read(path: &Path) -> Option<Ids> {
    std::fs::read_to_string(path).ok().map(|text| parse(&text))
}

/// The state of the file [`frame`] saw last.
struct Stand {
    mtime: Option<std::time::SystemTime>,
    /// When it last looked (ms, [`crate::host::now_ms`]).
    checked: u64,
}

static STAND: std::sync::Mutex<Option<Stand>> = std::sync::Mutex::new(None);

/// How often `mtime` is looked at at most (ms). The present calls [`frame`]
/// once per frame; a `metadata` per frame would be needlessly expensive.
const GAP_MS: u64 = 100;

/// Once per present (`host.rs`, `present_planes`): reload the file if it
/// changed, and print the counter line. **Not** in the draw path.
pub(crate) fn frame() {
    let Some(path) = path() else {
        return;
    };
    let now = crate::host::now_ms();
    reload(path, now);
    line(path, now);
}

/// Reads the file again when its `mtime` changed.
fn reload(path: &Path, now: u64) {
    let mut stand = STAND.lock().unwrap_or_else(|e| e.into_inner());
    let s = stand.get_or_insert_with(|| Stand { mtime: None, checked: 0 });
    if now.saturating_sub(s.checked) < GAP_MS {
        return;
    }
    s.checked = now;
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    if mtime == s.mtime && !TABLE.load(Ordering::Relaxed).is_null() {
        return;
    }
    s.mtime = mtime;
    match read(path) {
        Some(ids) => {
            let n = ids.ids.len();
            let ignored = ids.ignored;
            set(ids);
            tracing::info!(
                path = %path.display(),
                ids = n,
                ignored,
                "skip file read"
            );
        }
        None => {
            // No file: the list is empty and nothing is skipped - the line
            // says why.
            set(Ids { ids: Vec::new(), ignored: 0 });
            tracing::warn!(
                path = %path.display(),
                "skip file not readable: nothing is left out"
            );
        }
    }
}

/// The counter line: one every 10 s while the switch is on.
fn line(path: &Path, now: u64) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = now | 1;
    let last = LAST.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 10_000 {
        return;
    }
    if LAST
        .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let (ids, ignored) = table().map_or((0, 0), |t| (t.ids.len(), t.ignored));
    tracing::info!(
        "skip_file: ids={ids} draws={} dispatches={} ignored={ignored} path={}",
        LEFT_OUT_DRAWS.swap(0, Ordering::Relaxed),
        LEFT_OUT_DISPATCHES.swap(0, Ordering::Relaxed),
        path.display()
    );
}

/// The decision in the draw path: if the group ID of this pipeline is in the
/// list, the draw or dispatch is thrown away **before** recording. With the
/// switch off the call costs a `OnceLock` load; with it on an `AtomicPtr` load
/// and a binary search over the IDs.
#[inline]
pub(crate) fn skipped(this: This, kind: Kind) -> bool {
    if !on() {
        return false;
    }
    let Some(table) = table() else {
        return false;
    };
    let id = crate::pipeline::first_hash(this).and_then(hex16);
    if !listed(&table.ids, id) {
        return false;
    }
    match kind {
        Kind::Draw => LEFT_OUT_DRAWS.fetch_add(1, Ordering::Relaxed),
        Kind::Dispatch => LEFT_OUT_DISPATCHES.fetch_add(1, Ordering::Relaxed),
    };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (a) The parser: comments, blank lines, upper and lower case, and the
    /// lines that are no ID.
    #[test]
    fn the_parser_reads_ids_and_counts_the_rest() {
        let text = "# rt resolve\n\
                    002F8EB4802DEB36\n\
                    \n\
                    #  another comment\n\
                    008f3e09ac72b1e0   # with a comment behind it\n\
                    \n\n\
                    002f8eb4802deb36\n\
                    %0\n\
                    @ambient=0.8\n\
                    ff\n\
                    noset\n\
                    eeeeee02DEB36\n";
        let list = parse(text);
        // Upper and lower case are the same ID; the duplicate falls away; the
        // step and value lines of an existing list are no IDs.
        assert_eq!(list.ids, vec![0x002f_8eb4_802d_eb36, 0x008f_3e09_ac72_b1e0]);
        // `%0`, `@ambient=0.8`, `ff`, `noset` and the 13-digit ID: five lines.
        assert_eq!(list.ignored, 5);
        // Ascending, so that `listed` may search binary.
        assert!(list.ids.windows(2).all(|w| w[0] < w[1]));
        // An empty file is an empty list, not an error.
        assert!(parse("").ids.is_empty());
        assert_eq!(parse("").ignored, 0);
        assert!(parse("# only a comment\n\n").ids.is_empty());
        // Exactly 16 hex digits, not 15 and not 17.
        assert_eq!(hex16("002f8eb4802deb36"), Some(0x002f_8eb4_802d_eb36));
        assert_eq!(hex16(" 002F8EB4802DEB36 "), Some(0x002f_8eb4_802d_eb36));
        assert_eq!(hex16("02f8eb4802deb36"), None);
        assert_eq!(hex16("002f8eb4802deb360"), None);
        assert_eq!(hex16("noset"), None);
        assert_eq!(hex16("002f8eb4802deb3g"), None);
    }

    /// (b) The decision against a list: hit and miss.
    #[test]
    fn the_list_decides_hits_and_misses() {
        let ids = parse("# two groups\n002f8eb4802deb36\n008f3e09ac72b1e0\n").ids;
        // Hits, both.
        assert!(listed(&ids, Some(0x002f_8eb4_802d_eb36)));
        assert!(listed(&ids, Some(0x008f_3e09_ac72_b1e0)));
        // Misses: another ID, no pipeline (`noset`), an empty list.
        assert!(!listed(&ids, Some(0x002f_8eb4_802d_eb37)));
        assert!(!listed(&ids, Some(0)));
        assert!(!listed(&ids, None));
        assert!(!listed(&[], Some(0x002f_8eb4_802d_eb36)));
        // The number in the file is the number of the pipeline: the way over
        // `hex16` must be the one of the draw map label.
        assert!(listed(&ids, hex16("002F8EB4802DEB36")));
        assert!(!listed(&ids, hex16("noset")));
    }

    /// (c) With the switch off nothing is left out, and an indirect dispatch is
    /// not counted as a draw.
    #[test]
    fn off_leaves_everything_running_and_indirect_keeps_its_kind() {
        // No path in the test environment, and `path()` is read once per
        // process: the switch stays off for the whole test run.
        assert!(!on());
        // A pipeline that was never set is never left out, whatever the list
        // holds.
        assert!(!skipped(std::ptr::null(), Kind::Draw));
        assert!(!skipped(std::ptr::null(), Kind::Dispatch));
        assert_eq!(Kind::of_indirect(2), Kind::Dispatch);
        for kind in [0, 1, 10] {
            assert_eq!(Kind::of_indirect(kind), Kind::Draw);
        }
    }
}
